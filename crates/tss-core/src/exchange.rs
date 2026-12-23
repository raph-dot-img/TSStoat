//! The encrypted conversations of the signed-in account: reads the sealed
//! messages in their order, seals what the user sends, and runs the orders about
//! keys. The engine works on its own thread, and [`Book`](crate::sealed::Book)
//! holds what the rest of the program needs to know.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use tss_crypto::wire::limits::{MAX_ENVELOPE, MAX_TEXT, MAX_TIMER_S};
use tss_crypto::wire::{Attachment, Body, Envelope, LogicalId, WireError};
use tss_crypto::{CryptoError, CryptoHandle, Draft, files};
use tss_ipc::{
    self as ipc, Command, ErrorCode, Event, MessageId, QrComparison, ReactionEmoji, Reply,
    RequestId, SendBlock, UndecryptableReason,
};
use tss_stoat::media::Upload;
use tss_stoat::model::{File, Message};
use tss_stoat::{HumanAction, Id, MessageQuery, Nonce};
use tss_store::{Batch, Space};

use crate::conversation::Privacy;
use crate::live::{Link, Live, PAGE, Result, failed, stoat};
use crate::media::sniff;
use crate::outbox::{self, FileSlot, Item, SharedDatabase, with_database};
use crate::qr;
use crate::sealed::{Form, Shown, Work, form, now, step};
use crate::secure::{
    self, Click, Incoming, Kind, Overview, SealedKind, Secure, SecureError, members_ref,
};
use crate::timeline::{Outgoing, name_of};
use crate::views;

/// Newest message of each channel that the program has read, with all the ones
/// before it.
const CURSORS: Space = Space::new("sealed_cursor");
const KEYS_WAIT: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_secs(5);
/// Waits after each failure to read a missed message.
const TRIES: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::ZERO,
];
const HOUR_MS: u64 = 3_600_000;

/// Order of the answers of the engine.
static TURN: AtomicU64 = AtomicU64::new(1);

/// What a job on the engine gives: its result, and the state after it.
type Answer<T, E> = (Result<T, E>, u64, BTreeMap<Id, Overview>);

/// A refusal of the engine, for the page and for the log.
pub(crate) trait Refusal: std::fmt::Display + From<SecureError> + Send + 'static {
    fn code(&self) -> ErrorCode;
}

impl Refusal for SecureError {
    fn code(&self) -> ErrorCode {
        error(self)
    }
}

fn refuse(failure: &impl Refusal) -> tss_ipc::ApiError {
    tracing::warn!(error = %failure, "the encryption refused an operation");
    failure.code().into()
}

pub(crate) fn error(error: &SecureError) -> ErrorCode {
    match error {
        SecureError::Outdated | SecureError::NotAllowed(_) => ErrorCode::Conflict,
        SecureError::NoOffer => ErrorCode::NotFound,
        SecureError::NotEditable => ErrorCode::BadRequest,
        SecureError::Crypto(CryptoError::Wire(WireError::TooLarge(_))) => ErrorCode::TooLarge,
        SecureError::Crypto(CryptoError::OfferExpired | CryptoError::OfferUsed) => {
            ErrorCode::Conflict
        }
        SecureError::Crypto(CryptoError::KeyChanged(_)) => ErrorCode::SendBlocked,
        SecureError::Crypto(_) => ErrorCode::EncryptionFailed,
        SecureError::Outbox(outbox::OutboxError::Closed) => ErrorCode::Locked,
        SecureError::Store(_)
        | SecureError::Outbox(_)
        | SecureError::Damaged
        | SecureError::InvalidId
        | SecureError::AnotherConversation => ErrorCode::Internal,
    }
}

/// Another try can work, without any change of the message.
fn is_passing(code: ErrorCode) -> bool {
    code.is_offline() || matches!(code, ErrorCode::RateLimited | ErrorCode::Locked)
}

/// Which conversations a job can change.
#[derive(Clone)]
pub(crate) enum Scope {
    One(Id),
    /// A key belongs to a person, not to a conversation.
    All,
}

/// A sealed message before its encryption.
struct ToSeal {
    draft: Draft,
    uploads: Vec<Upload>,
    replaces: Option<Id>,
    request: Option<RequestId>,
}

impl ToSeal {
    fn new(body: Body) -> Self {
        Self {
            draft: Draft::new(body),
            uploads: Vec::new(),
            replaces: None,
            request: None,
        }
    }
}

/// Opens the conversations of an account, if it has any keys.
pub(crate) async fn open(
    database: &SharedDatabase,
    instance: &str,
    user: &Id,
) -> secure::Result<Option<(Secure, BTreeMap<Id, Overview>)>> {
    let (database, instance, user) = (database.clone(), instance.to_owned(), user.clone());
    let job = move || {
        if !Secure::exists(&database)? {
            return Ok(None);
        }
        let mut secure = Secure::open(database, &instance, &user)?;
        secure.apply_deliveries(now())?;
        secure.expire(now())?;
        let overviews = secure.overviews()?;
        Ok(Some((secure, overviews)))
    };
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|_| SecureError::Damaged)?
}

impl Live {
    /// Makes the keys of a new account, then reads the history. It sends nothing.
    pub async fn start_encryption(self, secure: Option<Secure>) {
        let secure = match secure {
            Some(secure) => secure,
            None => {
                let Ok((instance, user)) = self
                    .lock()
                    .map(|link| (link.instance.clone(), link.state.me().clone()))
                else {
                    return;
                };
                let database = self.open.database.clone();
                let made = tokio::task::spawn_blocking(move || {
                    Secure::create(database, &instance, &user, now())
                });
                match made.await {
                    Ok(Ok(secure)) => secure,
                    Ok(Err(error)) => return tracing::error!(%error, "no keys were made"),
                    Err(_) => return,
                }
            }
        };
        let Ok(engine) = CryptoHandle::spawn(secure) else {
            return tracing::error!("the cryptography thread did not start");
        };
        if let Ok(mut link) = self.lock() {
            link.sealed.engine = Some(engine);
            link.sealed.ready.notify_waiters();
        }
        if let Ok(all) = self.engine(|secure| secure.all_messages()).await
            && let Ok(mut link) = self.lock()
        {
            link.sealed.load(all);
            self.emit(&link, [Event::Resync]);
        }
        self.catch_up();
        self.keep_time().await;
    }

    /// Erases the lines whose timer ends, and the offers that are too old.
    async fn keep_time(&self) {
        let mut last = now();
        loop {
            tokio::time::sleep(TICK).await;
            let time = now();
            let Ok(expired) = self.lock().map(|link| link.sealed.expired(time)) else {
                return;
            };
            for (channel, line) in expired {
                self.erase(&channel, &line).await;
            }
            if time.abs_diff(last) >= HOUR_MS {
                last = time;
                let _ = self
                    .change(Scope::All, move |secure| secure.expire(time))
                    .await;
            }
        }
    }

    /// Deletes a line from this device.
    pub async fn erase(&self, channel: &Id, line: &secure::Line) {
        let (place, author, id) = (channel.clone(), line.author.clone(), line.id);
        let erased = self.engine(move |secure| secure.forget_line(&place, &author, id));
        if let Err(error) = erased.await {
            return tracing::error!(code = ?error.code, "an expired message stays");
        }
        let Ok(mut link) = self.lock() else { return };
        let name = link.line_name(channel, line);
        link.sealed.erase(channel, line);
        let removed = name.map(|message| Event::MessageRemoved {
            channel: views::id(channel),
            message,
        });
        self.emit(&link, removed);
    }

    // The engine.

    /// Waits for the keys of a new account, which take about a second.
    async fn ready_engine(&self) -> Result<CryptoHandle<Secure>> {
        let ready = Arc::clone(&self.lock()?.sealed.ready);
        let ready = ready.notified();
        tokio::pin!(ready);
        ready.as_mut().enable();
        if let Some(engine) = self.lock()?.sealed.engine.clone() {
            return Ok(engine);
        }
        let _ = tokio::time::timeout(KEYS_WAIT, ready).await;
        let engine = self.lock()?.sealed.engine.clone();
        engine.ok_or_else(|| ErrorCode::EncryptionFailed.into())
    }

    pub async fn engine<T: Send + 'static, E: Refusal>(
        &self,
        job: impl FnOnce(&mut Secure) -> Result<T, E> + Send + 'static,
    ) -> Result<T> {
        let engine = self.ready_engine().await?;
        let result = engine.call(job).await.map_err(|_| ErrorCode::Internal)?;
        result.map_err(|failure| refuse(&failure))
    }

    /// Runs a job that can change the state of conversations, and shows the new
    /// state, also after an error.
    pub async fn change<T: Send + 'static, E: Refusal>(
        &self,
        scope: Scope,
        job: impl FnOnce(&mut Secure) -> Result<T, E> + Send + 'static,
    ) -> Result<T> {
        let engine = self.ready_engine().await?;
        let (result, turn, overviews): Answer<T, E> = engine
            .call(move |secure| {
                let result = job(secure);
                let turn = TURN.fetch_add(1, Ordering::Relaxed);
                let overviews = match &scope {
                    Scope::One(channel) => secure.overview(channel).map(|overview| {
                        overview
                            .map(|overview| (channel.clone(), overview))
                            .into_iter()
                            .collect()
                    }),
                    Scope::All => secure.overviews(),
                };
                match overviews {
                    Ok(overviews) => (result, turn, overviews),
                    Err(error) => (result.and(Err(error.into())), turn, BTreeMap::new()),
                }
            })
            .await
            .map_err(|_| ErrorCode::Internal)?;
        let mut link = self.lock()?;
        let channels: Vec<Id> = overviews.keys().cloned().collect();
        let before: Vec<_> = channels.iter().map(|c| link.security(c)).collect();
        link.sealed.update(turn, overviews);
        let changed = channels
            .iter()
            .zip(before)
            .filter(|(channel, before)| link.security(channel) != *before);
        let events: Vec<Event> = changed
            .map(|(channel, _)| link.channel_event(channel))
            .collect();
        self.emit(&link, events);
        result.map_err(|failure| refuse(&failure))
    }

    // Receiving.

    /// Reads what arrived while the program was not connected.
    pub fn catch_up(&self) {
        let Ok(mut link) = self.lock() else { return };
        if link.sealed.engine.is_none() || link.client.is_none() {
            return;
        }
        // Messages that arrived before the keys were ready.
        for (channel, message) in link.unread_envelopes() {
            self.add_work(&mut link, &channel, Work::Message(message));
        }
        for channel in link.sealed.channels() {
            if link.kind(&channel) == Some(Kind::Group) {
                self.add_work(&mut link, &channel, Work::Members);
            }
            link.sealed.gaps.insert(channel.clone());
            self.add_work(&mut link, &channel, Work::CatchUp);
        }
    }

    pub fn add_work(&self, link: &mut Link, channel: &Id, work: Work) {
        if link.sealed.add_work(channel, work) {
            self.spawn(Self::read_inbox, channel.clone());
        }
    }

    async fn read_inbox(self, channel: Id) {
        loop {
            let Some(work) = self
                .lock()
                .ok()
                .and_then(|mut link| link.sealed.next_work(&channel))
            else {
                return;
            };
            match work {
                Work::Message(message) => self.read_one(&channel, &message, true).await,
                Work::Page(messages, done) => {
                    for message in messages {
                        self.read_one(&channel, &message, false).await;
                    }
                    let _ = done.send(());
                }
                Work::CatchUp => self.read_missed(&channel).await,
                Work::Members => {
                    let _ = self.give_members(&channel).await;
                }
            }
        }
    }

    /// Gives the members of the group to the engine, if they changed.
    async fn give_members(&self, channel: &Id) -> Result<()> {
        // One at a time, or an old list could arrive last.
        let turn = Arc::clone(&self.lock()?.members_turn);
        let _turn = turn.lock().await;
        let members = {
            let link = self.lock()?;
            if link.kind(channel) != Some(Kind::Group) {
                return Ok(());
            }
            let members = link.members(channel);
            if link.sealed.members.get(channel) == Some(&members) {
                return Ok(());
            }
            members
        };
        let (place, given) = (channel.clone(), members.clone());
        self.change(Scope::One(channel.clone()), move |secure| {
            secure.set_members(&place, &given, now())
        })
        .await?;
        self.lock()?.sealed.members.insert(channel.clone(), members);
        Ok(())
    }

    /// Reads a message, and shows it if the page can already have its place.
    async fn read_one(&self, channel: &Id, id: &Id, live: bool) {
        let Some(message) = self
            .lock()
            .ok()
            .and_then(|link| link.timeline.seen(id).cloned())
        else {
            return;
        };
        let read = self.read_envelope(&message).await;
        let Ok(mut link) = self.lock() else { return };
        match read {
            Ok(()) if live && !link.sealed.gaps.contains(channel) => {
                self.spawn(Self::save_cursor, (channel.clone(), id.clone()));
            }
            Ok(()) => {}
            Err(_) => {
                // The next connection tries again.
                link.sealed.gaps.insert(channel.clone());
            }
        }
        let events = link.message_events(&message);
        self.emit(&link, events);
    }

    /// Reads all the messages after the last known one.
    async fn read_missed(&self, channel: &Id) {
        let place = channel.clone();
        let cursor = with_database(&self.open.database, move |database| {
            Ok(database.get(CURSORS, place.as_str().as_bytes())?)
        });
        let cursor = cursor.await.ok().flatten();
        let Some(mut cursor) = cursor
            .and_then(|bytes| String::from_utf8(bytes.to_vec()).ok())
            .and_then(|text| Id::parse(text).ok())
        else {
            // Nothing was read here before, so nothing was missed.
            if let Ok(mut link) = self.lock() {
                link.sealed.gaps.remove(channel);
            }
            return;
        };
        let mut found = false;
        loop {
            let Ok(client) = self.lock().and_then(|link| link.client()) else {
                return;
            };
            let start = cursor.clone();
            let query = MessageQuery::After(start.clone());
            let Ok(mut page) = client.fetch_messages(channel, &query).await else {
                return;
            };
            let full = page.messages.len() + page.rejected >= PAGE;
            page.messages.sort_by(|a, b| a.id.cmp(&b.id));
            for message in page.messages {
                if message.id <= cursor {
                    continue;
                }
                cursor = message.id.clone();
                let (is_new, delivered) = {
                    let Ok(mut link) = self.lock() else { return };
                    let is_new = link.is_unread_envelope(&message);
                    (is_new, link.see(message.clone()))
                };
                match delivered {
                    Some(delivered) => self.settle(delivered).await,
                    None if is_new => {
                        found = true;
                        if self.insist(&message).await.is_err() {
                            return;
                        }
                    }
                    None => {}
                }
            }
            self.clone()
                .save_cursor((channel.clone(), cursor.clone()))
                .await;
            // The instance can give the same page for ever.
            if !full || cursor == start {
                break;
            }
        }
        let Ok(mut link) = self.lock() else { return };
        link.sealed.gaps.remove(channel);
        if found {
            self.emit(&link, [Event::Resync]);
        }
    }

    /// Reads a missed message. If it still fails with a working connection, it counts
    /// as damaged, because it must not hide the ones that follow. The page can ask for
    /// it again.
    async fn insist(&self, message: &Message) -> Result<()> {
        for wait in TRIES {
            match self.read_envelope(message).await {
                Ok(()) => return Ok(()),
                Err(error) if is_passing(error.code) => return Err(error),
                Err(_) => tokio::time::sleep(wait).await,
            }
        }
        let mut link = self.lock()?;
        let damaged = Shown::Unreadable(UndecryptableReason::Damaged);
        link.sealed.note(message, Some(damaged));
        Ok(())
    }

    /// Only the reader of the channel moves the position: a message that this program
    /// sent says nothing about the ones before it.
    async fn save_cursor(self, (channel, message): (Id, Id)) {
        self.move_cursor(channel, message, true).await;
    }

    async fn start_cursor(self, (channel, message): (Id, Id)) {
        self.move_cursor(channel, message, false).await;
    }

    async fn move_cursor(&self, channel: Id, message: Id, advance: bool) {
        let message = secure::position(&message, now());
        let saved = with_database(&self.open.database, move |database| {
            let key = channel.as_str().as_bytes();
            let known = database.get(CURSORS, key)?;
            if known.is_none_or(|known| advance && known.as_slice() < message.as_str().as_bytes()) {
                let mut batch = Batch::new();
                batch.put(CURSORS, key, message.as_str().as_bytes());
                database.commit(&batch)?;
            }
            Ok(())
        });
        if let Err(error) = saved.await {
            tracing::warn!(%error, "the position in the history is not saved");
        }
    }

    /// Reads the sealed messages of a page before it is shown.
    pub async fn read_page(&self, channel: &Id, messages: &[Message]) -> Result<()> {
        let (delivered, wait) = {
            let mut link = self.lock()?;
            let unread: Vec<Id> = messages
                .iter()
                .filter(|message| link.is_unread_envelope(message))
                .map(|message| message.id.clone())
                .collect();
            let mut delivered = Vec::new();
            for message in messages {
                delivered.extend(link.see(message.clone()));
            }
            let own: Vec<Id> = delivered.iter().map(|d| d.message.id.clone()).collect();
            let unread: Vec<Id> = unread.into_iter().filter(|id| !own.contains(id)).collect();
            let wait = (!unread.is_empty() && link.sealed.engine.is_some()).then(|| {
                let (done, wait) = tokio::sync::oneshot::channel();
                self.add_work(&mut link, channel, Work::Page(unread, done));
                wait
            });
            (delivered, wait)
        };
        for delivered in delivered {
            self.settle(delivered).await;
        }
        if let Some(wait) = wait {
            // An error means that the vault is locked: the caller finds out.
            let _ = wait.await;
        }
        Ok(())
    }

    async fn read_latest(&self, channel: &Id) -> Result<()> {
        let client = self.lock()?.client()?;
        let page = client.fetch_messages(channel, &MessageQuery::Latest).await;
        let mut messages = page.map_err(failed)?.messages;
        messages.sort_by(|a, b| a.id.cmp(&b.id));
        self.read_page(channel, &messages).await
    }

    /// Gives a sealed message to the engine. An error means that the message could
    /// not be fetched or saved: try again later.
    async fn read_envelope(&self, message: &Message) -> Result<()> {
        let (kind, client) = {
            let link = self.lock()?;
            if !link.is_unread_envelope(message) {
                return Ok(());
            }
            if link.sealed.engine.is_none() {
                // The keys are not ready yet.
                return Err(ErrorCode::EncryptionFailed.into());
            }
            let Some(kind) = link.kind(&message.channel) else {
                return Ok(());
            };
            (kind, link.client()?)
        };
        let unreadable = |reason| Some(Shown::Unreadable(reason));
        let envelope = match form(message) {
            None => return Ok(()),
            Some(Form::Invalid(WireError::UnsupportedVersion(_))) => {
                Err(UndecryptableReason::UnsupportedVersion)
            }
            Some(Form::Invalid(_)) => Err(UndecryptableReason::Damaged),
            Some(Form::Short(envelope)) => Ok(envelope),
            Some(Form::Long(file)) if file.size > MAX_ENVELOPE as u64 => {
                Err(UndecryptableReason::Damaged)
            }
            Some(Form::Long(file)) => {
                let limit = MAX_ENVELOPE as u64;
                match client.media().original(&file, limit).await {
                    Ok(media) => Ok(media.bytes.to_vec()),
                    Err(error) if error.delivery() == tss_stoat::Delivery::Rejected => {
                        Err(UndecryptableReason::Damaged)
                    }
                    Err(error) => return Err(failed(error)),
                }
            }
        };
        let envelope = match envelope {
            Ok(envelope) => envelope,
            Err(reason) => {
                self.lock()?.sealed.note(message, unreadable(reason));
                return Ok(());
            }
        };
        self.give_members(&message.channel).await?;

        let exchange = match Envelope::decode(&envelope) {
            Ok(Envelope::Offer(_)) => step(SealedKind::Offer, &message.author),
            Ok(Envelope::Acceptance { .. }) => step(SealedKind::Acceptance, &message.author),
            _ => None,
        };
        let (channel, author, id) = (
            message.channel.clone(),
            message.author.clone(),
            message.id.clone(),
        );
        let incoming = self
            .change(Scope::One(channel.clone()), move |secure| {
                secure.receive(&channel, &kind, &author, &id, &envelope, now())
            })
            .await?;

        let (keys_changed, readable) = self.file_incoming(message, incoming, exchange)?;
        if keys_changed {
            // The key belongs to the person, in all the conversations.
            self.change(Scope::All, |_| Ok::<_, SecureError>(()))
                .await?;
        }
        if readable {
            self.read_again();
        }
        Ok(())
    }

    /// Notes what a sealed message was. Tells whether a key changed, and whether
    /// other messages can be readable now.
    fn file_incoming(
        &self,
        message: &Message,
        incoming: Incoming,
        exchange: Option<Shown>,
    ) -> Result<(bool, bool)> {
        let is_exchange = exchange.is_some();
        // The page shows a step of the exchange as a notice. A message that was
        // read before, but has no line, is erased or changes another line.
        let known = exchange.or(Some(Shown::Hidden));
        let unreadable = |reason| Some(Shown::Unreadable(reason));
        let (mut keys_changed, mut readable) = (false, false);
        let mut link = self.lock()?;
        let me = link.state.me().clone();
        let channel = &message.channel;
        let shown = match incoming {
            Incoming::Message {
                message: line,
                other_members,
                ..
            } => {
                link.sealed.insert(channel, *line);
                if kind_is_group(&link, channel) {
                    link.sealed.set_differing(channel, other_members);
                    let event = link.channel_event(channel);
                    self.emit(&link, [event]);
                }
                None
            }
            Incoming::OwnMessage(Some(line)) => {
                link.sealed.deliver(channel, &me, line, &message.id);
                None
            }
            Incoming::Accepted { .. } | Incoming::OwnDevice | Incoming::GroupOffer { .. } => {
                readable = true;
                known
            }
            Incoming::Offer { .. } | Incoming::OwnMessage(None) | Incoming::AlreadyKnown => known,
            Incoming::KeyChanged { user } => {
                keys_changed = true;
                match is_exchange {
                    // The offer or the acceptance is not valid before the decision of
                    // the user, so the page says what happened instead.
                    true => Some(Shown::Notice(ipc::SystemNotice::KeyChanged {
                        user: views::id(&user),
                    })),
                    false => unreadable(UndecryptableReason::NoSession),
                }
            }
            Incoming::NotForThisDevice if is_exchange => known,
            Incoming::NotForThisDevice | Incoming::OwnKeyChanged => {
                unreadable(UndecryptableReason::NotForThisDevice)
            }
            Incoming::UpdateNeeded => unreadable(UndecryptableReason::UnsupportedVersion),
            Incoming::Unreadable(error) => unreadable(match error {
                CryptoError::Context(_) => UndecryptableReason::WrongContext,
                CryptoError::NoSession | CryptoError::UnknownContact => {
                    UndecryptableReason::NoSession
                }
                CryptoError::Wire(WireError::UnsupportedVersion(_)) => {
                    UndecryptableReason::UnsupportedVersion
                }
                _ => UndecryptableReason::Damaged,
            }),
        };
        // A line that is already in the book needs nothing more.
        let shown = shown.filter(|_| link.sealed.line_on(channel, &message.id).is_none());
        link.sealed.note(message, shown);
        Ok((keys_changed, readable))
    }

    /// Tries the unreadable messages again, after a change of the keys.
    fn read_again(&self) {
        let Ok(mut link) = self.lock() else { return };
        for message in link.sealed.forget_unreadable() {
            let channel = link.timeline.seen(&message).map(|m| m.channel.clone());
            if let Some(channel) = channel {
                self.add_work(&mut link, &channel, Work::Message(message));
            }
        }
    }

    // Sending.

    /// Seals a message of the user and puts it in the outbox (I8).
    pub async fn send_sealed(
        &self,
        request: RequestId,
        draft: crate::live::Draft,
    ) -> Result<Reply> {
        let (uploads, reply, limit) = {
            let link = self.lock()?;
            if draft.content.trim().is_empty() && draft.uploads.is_empty() {
                return Err(ErrorCode::BadRequest.into());
            }
            let limits = {
                let client = link.client()?;
                views::limits(
                    client.instance(),
                    link.state.me(),
                    std::time::SystemTime::now(),
                )
            };
            // The envelope can use one of the attachments of Stoat.
            if draft.content.len() > MAX_TEXT
                || draft.uploads.len() > (limits.attachments as usize).saturating_sub(1)
            {
                return Err(ErrorCode::TooLarge.into());
            }
            let uploads = self.open.uploads();
            let files: Vec<Upload> = draft
                .uploads
                .iter()
                .map(|name| uploads.get(name).ok_or(ErrorCode::NotFound))
                .collect::<Result<_, _>>()?;
            // The protocol has one reply for each message.
            let reply = match draft.replies.as_slice() {
                [] => None,
                [name] => Some(link.sealed_line(name)?.1.id),
                _ => return Err(ErrorCode::BadRequest.into()),
            };
            (files, reply, limits.attachment_bytes)
        };
        let sealed = tokio::task::spawn_blocking(move || {
            let sealed = uploads.into_iter().map(|file| seal_file(&file, limit));
            sealed.collect::<Result<Vec<_>, files::FileError>>()
        });
        let sealed = sealed.await.map_err(|_| ErrorCode::Internal)?;
        let sealed = sealed.map_err(|error| match error {
            files::FileError::TooLarge { .. } => ErrorCode::TooLarge,
            _ => ErrorCode::EncryptionFailed,
        })?;
        let (attachments, uploads) = sealed.into_iter().unzip();
        let mut body = Draft::new(Body::Text(draft.content));
        body.reply_to = reply;
        body.attachments = attachments;
        let name = self
            .seal(
                &draft.channel,
                ToSeal {
                    draft: body,
                    uploads,
                    replaces: None,
                    request: Some(request),
                },
            )
            .await?;
        for upload in &draft.uploads {
            self.open.uploads().remove(upload);
        }
        let link = self.lock()?;
        let view = link.named_view(&name).ok_or(ErrorCode::NotFound)?;
        Ok(Reply::Queued(Box::new(view)))
    }

    async fn seal(&self, channel: &Id, to_seal: ToSeal) -> Result<MessageId> {
        self.give_members(channel).await?;
        let (kind, after) = self.lock()?.place(channel)?;
        let ToSeal {
            draft,
            uploads,
            replaces,
            request,
        } = to_seal;
        let slots: Vec<FileSlot> = uploads
            .iter()
            .map(|file| FileSlot {
                name: file.name.clone(),
                size: file.bytes.len() as u64,
                kind: ipc::MediaKind::File,
                stoat: None,
            })
            .collect();
        let place = channel.clone();
        let sent = self
            .change(Scope::One(channel.clone()), move |secure| {
                let click = Click {
                    channel: &place,
                    kind: &kind,
                    after: after.as_ref(),
                    replaces: replaces.as_ref(),
                    action: &HumanAction::from_click(),
                    now: now(),
                };
                match &kind {
                    Kind::Private { .. } => {
                        secure.send_private(&click, Privacy::Encrypted, draft, slots)
                    }
                    Kind::Group => secure.send_group(&click, Privacy::Encrypted, draft, slots),
                }
            })
            .await
            .map_err(|error| match error.code {
                // Nothing was sent: the state is not the one that the user saw.
                ErrorCode::Conflict => ErrorCode::SendBlocked.into(),
                _ => error,
            })?;
        self.queue_line(channel, sent, uploads, request)
    }

    fn queue_line(
        &self,
        channel: &Id,
        sent: secure::Sent,
        files: Vec<Upload>,
        request: Option<RequestId>,
    ) -> Result<MessageId> {
        let mut link = self.lock()?;
        let kind = SealedKind::Message(sent.message.content.logical_id);
        link.sealed.insert(channel, sent.message);
        Ok(self.queue_sealed(&mut link, sent.item, kind, files, request))
    }

    fn queue_sealed(
        &self,
        link: &mut Link,
        item: Item,
        kind: SealedKind,
        files: Vec<Upload>,
        request: Option<RequestId>,
    ) -> MessageId {
        let channel = item.channel.clone();
        let name = link.timeline.queue(
            request,
            Outgoing {
                item,
                files,
                sealed: Some(kind),
                error: None,
                progress: None,
                sending: false,
                held: false,
            },
        );
        self.show_outgoing(link, &name);
        self.start_lane(link, &channel);
        name
    }

    pub async fn edit_sealed(&self, name: &MessageId, content: String) -> Result<Reply> {
        let (channel, line, replaces) = {
            let link = self.lock()?;
            let (channel, line) = link.sealed_line(name)?;
            // Stoat cannot remove `message.tss` from a message, and two forms are
            // not permitted: a long message gets a new one.
            let replaces = line.stoat_id.clone().filter(|stoat| {
                let message = link.timeline.seen(stoat);
                message.is_some_and(|m| matches!(form(m), Some(Form::Short(_))))
            });
            (channel, line, replaces)
        };
        if content.trim().is_empty() && line.attachments.is_empty() {
            return Err(ErrorCode::BadRequest.into());
        }
        let mut draft = Draft::new(Body::Edit {
            target: line.id,
            text: content,
        });
        draft.reply_to = line.reply_to;
        draft.attachments = line.attachments;
        let to_seal = ToSeal {
            draft,
            uploads: Vec::new(),
            replaces,
            request: None,
        };
        self.seal(&channel, to_seal).await?;
        Ok(Reply::Done)
    }

    pub async fn react_sealed(
        &self,
        name: &MessageId,
        emoji: &ReactionEmoji,
        on: bool,
    ) -> Result<Reply> {
        let (channel, line) = self.lock()?.sealed_line(name)?;
        let emoji = match emoji {
            ReactionEmoji::Unicode(emoji) => emoji.clone(),
            ReactionEmoji::Custom(emoji) => emoji.to_string(),
        };
        let target = line.id;
        let body = match on {
            true => Body::Reaction { target, emoji },
            false => Body::ReactionRemoval { target, emoji },
        };
        self.seal(&channel, ToSeal::new(body)).await?;
        Ok(Reply::Done)
    }

    /// The user gives up a sealed message that is not on Stoat.
    pub async fn discard_sealed(
        &self,
        channel: &Id,
        nonce: &Nonce,
        kind: SealedKind,
    ) -> Result<()> {
        let nonce = nonce.clone();
        self.change(Scope::One(channel.clone()), move |secure| {
            secure.give_up(&nonce, now())
        })
        .await?;
        if let SealedKind::Message(message) = kind {
            let mut link = self.lock()?;
            let me = link.state.me().clone();
            // The line can be another one, which gets its former text back.
            let line = link.sealed.line_of_own(channel, &me, message);
            link.sealed.withdraw(channel, &me, message);
            let line = line.filter(|line| line.id != message);
            let line = line.and_then(|line| link.sealed.line(channel, &line.author, line.id));
            let view = line.and_then(|line| link.line_view(channel, &line));
            self.emit(&link, view.map(|view| Event::Message(Box::new(view))));
        }
        Ok(())
    }

    /// Stoat has a message of the outbox. The history and the state follow.
    pub async fn settle(&self, delivered: Delivered) {
        let Delivered {
            nonce,
            message,
            sealed,
        } = delivered;
        if let Some(kind) = sealed {
            let (item, id, channel) = (nonce.clone(), message.id.clone(), message.channel.clone());
            let settled = self
                .change(Scope::One(channel), move |secure| {
                    secure.apply_deliveries(now())?;
                    secure.delivered(&item, &id, now())
                })
                .await;
            if settled.is_err() {
                // The item stays: the next start repairs it. Until then, a deletion of
                // its line is refused, because it could leave this message on Stoat.
                return;
            }
            let Ok(mut link) = self.lock() else { return };
            let me = link.state.me().clone();
            if let SealedKind::Message(line) = kind {
                link.sealed
                    .deliver(&message.channel, &me, line, &message.id);
                link.timeline.settled(line);
            }
            link.sealed.note(&message, step(kind, &me));
            let events = link.message_events(&message);
            self.emit(&link, events);
            let position = (message.channel.clone(), message.id.clone());
            self.spawn(Self::start_cursor, position);
        }
        if let Err(error) = outbox::forget(&self.open.database, &nonce).await {
            tracing::warn!(%error, "a delivered message stays in the outbox");
        }
    }

    // Orders of the user.

    pub async fn encryption(&self, command: Command) -> Result<Reply> {
        match command {
            Command::OfferEncryption { channel } | Command::RenewSession { channel } => {
                let channel = stoat(&channel)?;
                // An offer of the other person can wait in the history. If ours
                // crossed it, the older one would win.
                self.read_latest(&channel).await?;
                self.give_members(&channel).await?;
                self.publish(
                    &channel,
                    SealedKind::Offer,
                    move |secure, click| match click.kind {
                        Kind::Private { peer } => secure.offer_private(click, peer),
                        Kind::Group => secure.offer_group(click),
                    },
                )
                .await
            }
            Command::AcceptOffer { channel } => {
                let channel = stoat(&channel)?;
                let seen = self.lock()?.offer(&channel)?;
                let reply = self
                    .publish(&channel, SealedKind::Acceptance, move |secure, click| {
                        secure.accept_offer(click, &seen)
                    })
                    .await?;
                self.read_again();
                Ok(reply)
            }
            Command::DeclineOffer { channel } => self.decline_offer(&stoat(&channel)?).await,
            Command::CancelOffer { channel } => self.cancel_offer(&stoat(&channel)?).await,
            Command::AllowClear { channel } => {
                let channel = stoat(&channel)?;
                let place = channel.clone();
                let kind = {
                    let link = self.lock()?;
                    if link.block(&channel) != Some(SendBlock::EncryptedElsewhere) {
                        return Err(ErrorCode::Conflict.into());
                    }
                    link.kind(&channel).ok_or(ErrorCode::BadRequest)?
                };
                self.change(Scope::One(channel), move |secure| {
                    secure.allow_clear(&place, &kind)
                })
                .await?;
                Ok(Reply::Done)
            }
            Command::GetSafetyNumber { user } => {
                let user = stoat(&user)?;
                let (number, key, trust) = self.safety_number(&user).await?;
                Ok(Reply::SafetyNumber(ipc::SafetyNumberView {
                    user: views::id(&user),
                    key,
                    qr: qr::encode(&number.qr).ok_or(ErrorCode::Internal)?,
                    digits: number.digits,
                    trust,
                }))
            }
            Command::SetVerified {
                user,
                key,
                verified,
            } => {
                let user = stoat(&user)?;
                let (number, current, trust) = self.safety_number(&user).await?;
                // A new key has to be confirmed first (I5).
                if current != key || trust == ipc::Trust::KeyChanged {
                    return Err(ErrorCode::Conflict.into());
                }
                self.change(Scope::All, move |secure| match verified {
                    true => secure.mark_verified(&user, &number),
                    false => secure.forget_verified(&user),
                })
                .await?;
                Ok(Reply::Done)
            }
            Command::CompareQr { user, key, image } => {
                let (number, current, _) = self.safety_number(&stoat(&user)?).await?;
                if current != key {
                    return Err(ErrorCode::Conflict.into());
                }
                let file = self.open.uploads().get(&image).ok_or(ErrorCode::NotFound)?;
                self.open.uploads().remove(&image);
                let read = tokio::task::spawn_blocking(move || qr::decode(&file.bytes));
                let read = read.await.map_err(|_| ErrorCode::Internal)?;
                Ok(Reply::QrComparison(match read {
                    None => QrComparison::Unreadable,
                    Some(bytes) => match number.matches(&bytes) {
                        Ok(true) => QrComparison::Match,
                        Ok(false) => QrComparison::Mismatch,
                        Err(_) => QrComparison::Unreadable,
                    },
                }))
            }
            Command::ConfirmKeyChange { user, key, .. } => {
                let user = stoat(&user)?;
                let (number, current, trust) = self.safety_number(&user).await?;
                if current != key || trust != ipc::Trust::KeyChanged {
                    return Err(ErrorCode::Conflict.into());
                }
                self.change(Scope::All, move |secure| {
                    secure.confirm_key(&user, &number, now())
                })
                .await?;
                self.read_again();
                Ok(Reply::Done)
            }
            Command::RefuseKeyChange { user, key, .. } => {
                let user = stoat(&user)?;
                let (_, current, trust) = self.safety_number(&user).await?;
                if current != key || trust != ipc::Trust::KeyChanged {
                    return Err(ErrorCode::Conflict.into());
                }
                self.change(Scope::All, move |secure| secure.refuse_key(&user, now()))
                    .await?;
                Ok(Reply::Done)
            }
            Command::ConfirmMembers { channel, list } => {
                let channel = stoat(&channel)?;
                self.give_members(&channel).await?;
                let place = channel.clone();
                self.change(Scope::One(channel), move |secure| {
                    let status = secure.group_status(&place)?;
                    if members_ref(&status) != list {
                        return Err(SecureError::Outdated);
                    }
                    secure.confirm_members(&place, &status.members, now())
                })
                .await?;
                self.read_again();
                Ok(Reply::Done)
            }
            Command::EndEncryption { channel } => {
                let channel = stoat(&channel)?;
                let (kind, after) = self.lock()?.place(&channel)?;
                let place = channel.clone();
                let sent = self
                    .change(Scope::One(channel.clone()), move |secure| {
                        secure.end_encryption(&Click {
                            channel: &place,
                            kind: &kind,
                            after: after.as_ref(),
                            replaces: None,
                            action: &HumanAction::from_click(),
                            now: now(),
                        })
                    })
                    .await?;
                self.queue_line(&channel, sent, Vec::new(), None)?;
                Ok(Reply::Done)
            }
            Command::SetTimer { channel, seconds } => {
                let channel = stoat(&channel)?;
                let seconds = seconds.unwrap_or(0);
                if seconds > MAX_TIMER_S {
                    return Err(ErrorCode::BadRequest.into());
                }
                self.seal(&channel, ToSeal::new(Body::TimerChange(seconds)))
                    .await?;
                Ok(Reply::Done)
            }
            _ => Err(ErrorCode::Unsupported.into()),
        }
    }

    /// Publishes a step of the key exchange.
    async fn publish(
        &self,
        channel: &Id,
        kind: SealedKind,
        job: impl FnOnce(&mut Secure, &Click<'_>) -> secure::Result<Item> + Send + 'static,
    ) -> Result<Reply> {
        let (who, after) = self.lock()?.place(channel)?;
        let place = channel.clone();
        let item = self
            .change(Scope::One(channel.clone()), move |secure| {
                let click = Click {
                    channel: &place,
                    kind: &who,
                    after: after.as_ref(),
                    replaces: None,
                    action: &HumanAction::from_click(),
                    now: now(),
                };
                job(secure, &click)
            })
            .await?;
        let mut link = self.lock()?;
        self.queue_sealed(&mut link, item, kind, Vec::new(), None);
        Ok(Reply::Done)
    }

    async fn decline_offer(&self, channel: &Id) -> Result<Reply> {
        let seen = {
            let link = self.lock()?;
            let overview = link.sealed.overview(channel).ok_or(ErrorCode::NotFound)?;
            overview.offer.clone().ok_or(ErrorCode::NotFound)?
        };
        let place = channel.clone();
        self.change(Scope::One(channel.clone()), move |secure| {
            secure.decline_offer(&place, &seen)
        })
        .await?;
        Ok(Reply::Done)
    }

    async fn cancel_offer(&self, channel: &Id) -> Result<Reply> {
        let (own, waiting) = {
            let link = self.lock()?;
            let overview = link.sealed.overview(channel).ok_or(ErrorCode::NotFound)?;
            let waiting = link.timeline.waiting(channel).into_iter();
            let mut waiting = waiting.filter(|o| o.sealed == Some(SealedKind::Offer));
            // An offer that is leaving now can no longer be stopped here.
            if waiting.clone().any(|outgoing| outgoing.sending) {
                return Err(ErrorCode::Conflict.into());
            }
            let waiting = waiting.next().map(|o| name_of(&o.item.nonce));
            (overview.own_offer, waiting)
        };
        let place = channel.clone();
        self.change(Scope::One(channel.clone()), move |secure| match own {
            true => secure.cancel_offer(&place, now()),
            false => Err(SecureError::NoOffer),
        })
        .await?;
        let mut link = self.lock()?;
        let own_offer = link.sealed.overview(channel).is_some_and(|o| o.own_offer);
        if let Some(name) = waiting.filter(|_| !own_offer) {
            link.timeline.discard(&name);
            let removed = Event::MessageRemoved {
                channel: views::id(channel),
                message: name,
            };
            self.emit(&link, [removed]);
        }
        Ok(Reply::Done)
    }

    async fn safety_number(
        &self,
        user: &Id,
    ) -> Result<(tss_crypto::SafetyNumber, ipc::KeyRef, ipc::Trust)> {
        let user = user.clone();
        self.engine(move |secure| {
            let number = secure.shown_safety_number(&user, now())?;
            let key = secure.key_ref(&user)?.ok_or(CryptoError::UnknownContact)?;
            Ok::<_, SecureError>((number, key, secure.trust(&user)?))
        })
        .await
        .map_err(|error| match error.code {
            ErrorCode::EncryptionFailed => ErrorCode::NotFound.into(),
            _ => error,
        })
    }

    /// Trust in the key of a person, if there is one.
    pub async fn trust(&self, user: &Id) -> Option<ipc::Trust> {
        let user = user.clone();
        let known = self.engine(move |secure| match secure.key_ref(&user)? {
            Some(_) => secure.trust(&user).map(Some),
            None => Ok(None),
        });
        known.await.ok().flatten()
    }

    /// Decrypts a file of a sealed message.
    pub async fn sealed_file(
        &self,
        channel: &Id,
        author: &Id,
        line: LogicalId,
        sha256: &[u8; 32],
    ) -> Result<Bytes> {
        let (attachment, local, found, client) = {
            let link = self.lock()?;
            let attachment = link.sealed.attachment(channel, author, line, sha256);
            let attachment = attachment.ok_or(ErrorCode::NotFound)?;
            let mut waiting = link.timeline.waiting(channel).into_iter();
            let local = waiting
                .find_map(|o| {
                    o.files
                        .iter()
                        .find(|file| file.name == attachment.remote_name)
                })
                .map(|file| file.bytes.clone());
            // Another member can publish a file with the same name.
            let found: Vec<File> = link
                .timeline
                .all_seen()
                .filter(|message| message.channel == *channel && message.author == *author)
                .flat_map(|message| &message.attachments)
                .filter(|file| file.filename.as_str() == attachment.remote_name)
                .cloned()
                .collect();
            (attachment, local, found, link.client())
        };
        if let Some(bytes) = local {
            return open_file(&attachment, bytes).await;
        }
        let client = client?.media();
        let mut result = Err(ErrorCode::NotFound.into());
        for file in found {
            result = match client.original(&file, attachment.ciphertext_size).await {
                Ok(media) => open_file(&attachment, media.bytes).await,
                Err(error) => Err(failed(error)),
            };
            if result.is_ok() {
                break;
            }
        }
        result
    }
}

/// Checks the hash of a file, then decrypts it.
async fn open_file(attachment: &Attachment, bytes: Bytes) -> Result<Bytes> {
    let secret = files::FileSecret::from(attachment);
    let opened = tokio::task::spawn_blocking(move || {
        let mut clear = Vec::new();
        files::decrypt(std::io::Cursor::new(bytes), &secret, &mut clear)
            .map(|()| Bytes::from(clear))
    });
    let opened = opened.await.map_err(|_| ErrorCode::Internal)?;
    opened.map_err(|_| ErrorCode::EncryptionFailed.into())
}

/// A message of the outbox that Stoat has.
pub(crate) struct Delivered {
    pub nonce: Nonce,
    pub message: Message,
    pub sealed: Option<SealedKind>,
}

fn kind_is_group(link: &Link, channel: &Id) -> bool {
    link.kind(channel) == Some(Kind::Group)
}

fn seal_file(file: &Upload, limit: u64) -> Result<(Attachment, Upload), files::FileError> {
    let mut ciphertext = Vec::new();
    let secret = files::encrypt(
        file.bytes.as_ref(),
        file.bytes.len() as u64,
        &mut ciphertext,
        limit,
    )?;
    let remote_name = files::random_remote_name();
    let attachment = Attachment {
        remote_name: remote_name.clone(),
        name: file.name.clone(),
        media_type: sniff(&file.bytes).to_owned(),
        age_identity: secret.identity,
        ciphertext_sha256: secret.sha256,
        ciphertext_size: secret.ciphertext_size,
        plaintext_size: secret.plaintext_size,
    };
    let upload = Upload {
        name: remote_name,
        bytes: Bytes::from(ciphertext),
    };
    Ok((attachment, upload))
}

impl Link {
    /// Keeps a message of the instance. Says if it was in the outbox.
    pub fn see(&mut self, message: Message) -> Option<Delivered> {
        let me = self.state.me().clone();
        let (nonce, sealed) = self.timeline.see(message.clone(), &me)?;
        Some(Delivered {
            nonce,
            message,
            sealed,
        })
    }

    /// Who is in a private conversation now, and its last known message.
    fn place(&self, channel: &Id) -> Result<(Kind, Option<Id>)> {
        let kind = self.kind(channel).ok_or(ErrorCode::BadRequest)?;
        let last = self.state.channel(channel);
        let last = last.and_then(|channel| channel.last_message_id().cloned());
        Ok((kind, last))
    }

    /// The decrypted line behind a name of the page, on Stoat or not.
    fn sealed_line(&self, name: &MessageId) -> Result<(Id, secure::Line)> {
        if let Some(outgoing) = self.timeline.outgoing(name)
            && let Some(SealedKind::Message(message)) = outgoing.sealed
        {
            let channel = outgoing.item.channel.clone();
            let line = self
                .sealed
                .line_of_own(&channel, self.state.me(), message)
                .ok_or(ErrorCode::NotFound)?;
            return Ok((channel, line));
        }
        let stoat = self.timeline.stoat_id(name).ok_or(ErrorCode::NotFound)?;
        let message = self.timeline.seen(&stoat).ok_or(ErrorCode::NotFound)?;
        let line = self.sealed.line_on(&message.channel, &stoat);
        // The user sees a clear message in an encrypted conversation: a sealed
        // answer cannot name it.
        let line = line.ok_or(ErrorCode::PrivacyMismatch)?;
        Ok((message.channel.clone(), line))
    }

    fn offer(&self, channel: &Id) -> Result<Id> {
        let overview = self.sealed.overview(channel);
        overview
            .and_then(|overview| overview.offer.clone())
            .ok_or_else(|| ErrorCode::NotFound.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// If not, a message that the proxy did not bring would count as damaged.
    #[test]
    fn a_failure_of_the_proxy_is_passing_like_any_other_outage() {
        let code = |error| crate::views::error(&error).code;
        for error in [tss_stoat::Error::Connect, tss_stoat::Error::Proxy] {
            assert!(is_passing(code(error)));
        }
        assert!(!is_passing(ErrorCode::EncryptionFailed));
    }
}
