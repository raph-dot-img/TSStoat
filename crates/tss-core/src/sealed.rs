//! What the program knows about the encrypted conversations while the vault is
//! open: their state, the decrypted messages, and what each sealed message of
//! Stoat became. The page sees encrypted messages only through this module.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use bytes::Bytes;
use sha2::{Digest as _, Sha256};
use tokio::sync::oneshot;
use tss_crypto::wire::{Attachment, Body, LogicalId, WireError};
use tss_crypto::{CryptoHandle, LinkRequest};
use tss_ipc::{
    self as ipc, Delivery, Event, MessageId, Protection, ReactionEmoji, RequestId, SendBlock,
    SystemNotice, UndecryptableReason,
};
use tss_stoat::Id;
use tss_stoat::model::{Channel, File, Message};
use tss_wire as transport;

use crate::conversation::{Privacy, State};
use crate::live::Link;
use crate::media::MediaSource;
use crate::secure::{self, Kind, Line, LineBody, Overview, SealedKind, Secure, SecureMessage};
use crate::timeline::{Outgoing, name_of};
use crate::views::{id, media_kind};

/// What a sealed message of Stoat is, when it is not a line of the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    Notice(SystemNotice),
    /// It changed another line, or its line is erased.
    Hidden,
    Unreadable(UndecryptableReason),
}

/// Work for the task that reads the sealed messages of a channel, in order.
pub(crate) enum Work {
    /// A message that arrived, already in the timeline.
    Message(Id),
    /// Messages of a page. The answer says that they are read.
    Page(Vec<Id>, oneshot::Sender<()>),
    /// Everything since the last connection.
    CatchUp,
    /// The members of the group changed.
    Members,
}

/// The decrypted messages of a channel.
#[derive(Default)]
struct Chat {
    /// By the line that they make or change, in the order of [`secure::sort`].
    lines: HashMap<LogicalId, Vec<SecureMessage>>,
    /// Line that a Stoat message makes or changes.
    on_stoat: HashMap<Id, LogicalId>,
}

impl Chat {
    fn insert(&mut self, message: SecureMessage) {
        let line = message.line();
        if let Some(stoat) = &message.stoat_id {
            self.on_stoat.insert(stoat.clone(), line);
        }
        let messages = self.lines.entry(line).or_default();
        messages.push(message);
        secure::sort(messages);
    }

    fn of(&self, line: LogicalId) -> Vec<Line> {
        self.lines
            .get(&line)
            .and_then(|messages| secure::lines(messages).ok())
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub(crate) struct Book {
    /// Absent while the keys of a new account are made.
    pub engine: Option<CryptoHandle<Secure>>,
    /// Wakes the orders that wait for these keys.
    pub ready: Arc<tokio::sync::Notify>,
    /// The stored conversations cannot be read, or an import replaces them. Nothing
    /// leaves in clear text in a private conversation, because it could be an
    /// encrypted one (I3).
    pub broken: bool,
    overviews: HashMap<Id, Overview>,
    /// Turn of the engine that gave each overview: a late answer changes nothing.
    turns: HashMap<Id, u64>,
    chats: HashMap<Id, Chat>,
    shown: HashMap<Id, Shown>,
    /// Hash of the sealed messages that are read, by Stoat identifier.
    done: HashMap<Id, [u8; 32]>,
    /// Clear messages that arrived while clear text was not permitted.
    suspect: HashSet<Id>,
    /// Groups where somebody sees other members than we do.
    differing: HashSet<Id>,
    /// Last members given to the engine.
    pub members: HashMap<Id, BTreeSet<Id>>,
    inbox: HashMap<Id, VecDeque<Work>>,
    busy: HashSet<Id>,
    /// Channels where a message could not be fetched. The position in the history
    /// waits for the next connection.
    pub gaps: HashSet<Id>,
    /// Key of the package that links this installation to another device.
    pub link_request: Option<Arc<LinkRequest>>,
    /// The last encrypted file for the user to save, and its number.
    pub made: Option<Bytes>,
    pub made_count: u64,
    /// Sends that are not in the outbox yet.
    pub preparing: HashSet<RequestId>,
}

fn fingerprint(message: &Message) -> [u8; 32] {
    let mut hash = Sha256::new();
    if let Some(content) = &message.content {
        hash.update(content.as_str());
    }
    for file in &message.attachments {
        hash.update([0]);
        hash.update(file.id.as_str());
    }
    hash.finalize().into()
}

/// The envelope of a message, before its fetch.
pub(crate) enum Form {
    Short(Vec<u8>),
    /// The envelope is this attachment.
    Long(File),
    Invalid(WireError),
}

/// `None` for an ordinary message.
pub(crate) fn form(message: &Message) -> Option<Form> {
    let text = message.content.as_ref().map_or("", |text| text.as_str());
    let file = message
        .attachments
        .iter()
        .find(|file| file.filename.as_str() == transport::ATTACHMENT_NAME);
    match (transport::decode_text(text), file) {
        (Err(WireError::NotTsstoat), None) => None,
        (Err(WireError::NotTsstoat), Some(file)) => Some(Form::Long(file.clone())),
        // Two forms: nobody can say which one the author wanted.
        (Ok(_), Some(_)) => Some(Form::Invalid(WireError::Malformed)),
        (Ok(envelope), None) => Some(Form::Short(envelope)),
        (Err(error), _) => Some(Form::Invalid(error)),
    }
}

impl Book {
    /// The engine has other keys and another history: nothing known before is true.
    /// The work in progress stays, and the answers of the engine keep their order.
    /// `channels` are the conversations that exist now: their state is up to date.
    pub fn renew(&mut self, channels: &BTreeSet<Id>) {
        let mut old = std::mem::take(self);
        old.overviews
            .retain(|channel, _| channels.contains(channel));
        *self = Self {
            engine: old.engine,
            ready: old.ready,
            overviews: old.overviews,
            turns: old.turns,
            inbox: old.inbox,
            busy: old.busy,
            gaps: old.gaps,
            preparing: old.preparing,
            ..Self::default()
        };
    }

    pub fn overview(&self, channel: &Id) -> Option<&Overview> {
        self.overviews.get(channel)
    }

    pub fn channels(&self) -> Vec<Id> {
        let known = self.overviews.keys().chain(&self.gaps).cloned();
        known.collect::<HashSet<_>>().into_iter().collect()
    }

    /// Takes the state of some conversations, unless a newer one is known.
    pub fn update(&mut self, turn: u64, overviews: impl IntoIterator<Item = (Id, Overview)>) {
        for (channel, overview) in overviews {
            let last = self.turns.entry(channel.clone()).or_default();
            if turn >= *last {
                *last = turn;
                self.overviews.insert(channel, overview);
            }
        }
    }

    pub fn set_differing(&mut self, channel: &Id, differing: bool) {
        if differing {
            self.differing.insert(channel.clone());
        } else {
            self.differing.remove(channel);
        }
    }

    /// Tells whether a conversation with the same person is encrypted. The instance
    /// can replace its channel by a new one, which would start in clear text (I3).
    fn is_encrypted_with(&self, kind: &Kind) -> bool {
        self.overviews
            .values()
            .any(|o| o.kind == *kind && o.state.privacy() != Privacy::Clear)
    }

    // Decrypted messages.

    pub fn load(&mut self, all: BTreeMap<Id, Vec<SecureMessage>>) {
        for (channel, messages) in all {
            let chat = self.chats.entry(channel).or_default();
            // A message can have arrived while the history was read.
            let known: HashSet<(LogicalId, String)> = chat
                .lines
                .values()
                .flatten()
                .map(|m| (m.content.logical_id, m.content.sender.user.to_string()))
                .collect();
            for message in messages {
                let key = (
                    message.content.logical_id,
                    message.content.sender.user.to_string(),
                );
                if !known.contains(&key) {
                    chat.insert(message);
                }
            }
        }
    }

    pub fn insert(&mut self, channel: &Id, message: SecureMessage) {
        self.chats
            .entry(channel.clone())
            .or_default()
            .insert(message);
    }

    /// Stoat has a message of this device.
    pub fn deliver(&mut self, channel: &Id, me: &Id, message: LogicalId, stoat: &Id) {
        let Some(chat) = self.chats.get_mut(channel) else {
            return;
        };
        for messages in chat.lines.values_mut() {
            let found = messages.iter_mut().find(|m| {
                m.content.logical_id == message && m.content.sender.user.as_str() == me.as_str()
            });
            if let Some(found) = found {
                found.stoat_id = Some(stoat.clone());
                chat.on_stoat.insert(stoat.clone(), found.line());
                secure::sort(messages);
                return;
            }
        }
    }

    /// Forgets one message that is not on Stoat.
    pub fn withdraw(&mut self, channel: &Id, me: &Id, message: LogicalId) {
        if let Some(chat) = self.chats.get_mut(channel) {
            for messages in chat.lines.values_mut() {
                messages.retain(|m| {
                    m.content.logical_id != message || m.content.sender.user.as_str() != me.as_str()
                });
            }
            chat.lines.retain(|_, messages| !messages.is_empty());
        }
    }

    /// Forgets a line and its changes.
    pub fn erase(&mut self, channel: &Id, line: &Line) {
        let Some(chat) = self.chats.get_mut(channel) else {
            return;
        };
        if let Some(messages) = chat.lines.get_mut(&line.id) {
            let gone: Vec<SecureMessage> = secure::parts(messages, &line.author).cloned().collect();
            messages.retain(|message| !gone.contains(message));
            if messages.is_empty() {
                chat.lines.remove(&line.id);
            }
            for stoat in gone.into_iter().filter_map(|message| message.stoat_id) {
                chat.on_stoat.remove(&stoat);
                // The ciphertext stays on Stoat, but nobody can read it any more.
                self.shown.insert(stoat, Shown::Hidden);
            }
        }
    }

    pub fn line(&self, channel: &Id, author: &Id, line: LogicalId) -> Option<Line> {
        let lines = self.chats.get(channel)?.of(line);
        lines.into_iter().find(|line| &line.author == author)
    }

    /// The line that a Stoat message makes.
    pub fn line_on(&self, channel: &Id, stoat: &Id) -> Option<Line> {
        let chat = self.chats.get(channel)?;
        let lines = chat.of(*chat.on_stoat.get(stoat)?);
        lines
            .into_iter()
            .find(|line| line.stoat_id.as_ref() == Some(stoat))
    }

    /// The lines that a Stoat message makes or changes.
    fn lines_by(&self, channel: &Id, stoat: &Id) -> Vec<Line> {
        let Some(chat) = self.chats.get(channel) else {
            return Vec::new();
        };
        let line = chat.on_stoat.get(stoat);
        line.map(|line| chat.of(*line)).unwrap_or_default()
    }

    /// The first line with this identifier: a reply names no author.
    fn any_line(&self, channel: &Id, line: LogicalId) -> Option<Line> {
        self.chats.get(channel)?.of(line).into_iter().next()
    }

    /// The line that one of our messages makes or changes.
    pub fn line_of_own(&self, channel: &Id, me: &Id, message: LogicalId) -> Option<Line> {
        let chat = self.chats.get(channel)?;
        let line = chat.lines.iter().find_map(|(line, messages)| {
            messages
                .iter()
                .any(|m| {
                    m.content.logical_id == message && m.content.sender.user.as_str() == me.as_str()
                })
                .then_some(*line)
        })?;
        let lines = chat.of(line);
        let own = lines.iter().find(|l| l.author == *me).cloned();
        own.or_else(|| lines.into_iter().next())
    }

    /// Our messages that change this line and that Stoat does not have.
    fn pending_changes(&self, channel: &Id, line: &Line) -> Vec<LogicalId> {
        let chat = self.chats.get(channel);
        chat.and_then(|chat| chat.lines.get(&line.id))
            .into_iter()
            .flatten()
            .filter(|m| m.stoat_id.is_none() && m.content.logical_id != line.id)
            .map(|m| m.content.logical_id)
            .collect()
    }

    pub fn attachment(
        &self,
        channel: &Id,
        author: &Id,
        line: LogicalId,
        sha256: &[u8; 32],
    ) -> Option<Attachment> {
        let attachments = self.line(channel, author, line)?.attachments;
        attachments
            .into_iter()
            .find(|attachment| attachment.ciphertext_sha256 == *sha256)
    }

    /// The Stoat messages of a line: the message, and the edits that have their own.
    /// The message is last.
    pub fn messages_of(&self, channel: &Id, line: &Line) -> Vec<Id> {
        let chat = self.chats.get(channel);
        let messages = chat.and_then(|chat| chat.lines.get(&line.id));
        let mut ids: Vec<Id> = messages
            .into_iter()
            .flatten()
            .filter(|m| m.content.sender.user.as_str() == line.author.as_str())
            .filter(|m| {
                !matches!(
                    m.content.body,
                    Body::Reaction { .. } | Body::ReactionRemoval { .. }
                )
            })
            .filter_map(|message| message.stoat_id.clone())
            .filter(|stoat| Some(stoat) != line.stoat_id.as_ref())
            .collect();
        ids.dedup();
        ids.extend(line.stoat_id.clone());
        ids
    }

    pub fn lines_in(&self, channel: Option<&Id>) -> Vec<(Id, Line)> {
        self.chats
            .iter()
            .filter(|(id, _)| channel.is_none_or(|channel| channel == *id))
            .flat_map(|(id, chat)| {
                let lines = chat.lines.keys().flat_map(|line| chat.of(*line));
                lines.map(|line| (id.clone(), line)).collect::<Vec<_>>()
            })
            .collect()
    }

    /// The lines whose timer has ended.
    pub fn expired(&self, now: u64) -> Vec<(Id, Line)> {
        let mut expired = Vec::new();
        for (channel, chat) in &self.chats {
            for (line, messages) in &chat.lines {
                if messages.iter().any(|message| message.content.timer_s > 0) {
                    let lines = chat.of(*line).into_iter();
                    let over = lines.filter(|line| expiry(line).is_some_and(|at| at <= now));
                    expired.extend(over.map(|line| (channel.clone(), line)));
                }
            }
        }
        expired
    }

    // Sealed messages of Stoat.

    /// Tells whether the engine has to read this message.
    pub fn is_new(&self, message: &Message) -> bool {
        if form(message).is_none() {
            return false;
        }
        match self.done.get(&message.id) {
            Some(done) => *done != fingerprint(message),
            None => {
                let known = self
                    .chats
                    .get(&message.channel)
                    .is_some_and(|chat| chat.on_stoat.contains_key(&message.id));
                // An edit takes the place of the message that it changes.
                !known || message.edited.is_some()
            }
        }
    }

    pub fn note(&mut self, message: &Message, shown: Option<Shown>) {
        self.done.insert(message.id.clone(), fingerprint(message));
        match shown {
            Some(shown) => self.shown.insert(message.id.clone(), shown),
            None => self.shown.remove(&message.id),
        };
    }

    pub fn suspect(&mut self, message: &Id) {
        self.suspect.insert(message.clone());
    }

    /// Unreadable messages can be readable after a decision of the user.
    pub fn forget_unreadable(&mut self) -> Vec<Id> {
        let unreadable: Vec<Id> = self
            .shown
            .iter()
            .filter(|(_, shown)| matches!(shown, Shown::Unreadable(_)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &unreadable {
            self.done.remove(id);
        }
        unreadable
    }

    // Inbox.

    /// Every known channel waits for a new reading of its history.
    pub fn disconnected(&mut self) {
        self.gaps.extend(self.overviews.keys().cloned());
    }

    /// Adds work, and tells whether a task has to start for this channel.
    #[must_use]
    pub fn add_work(&mut self, channel: &Id, work: Work) -> bool {
        self.inbox
            .entry(channel.clone())
            .or_default()
            .push_back(work);
        self.busy.insert(channel.clone())
    }

    /// The next work of a channel. Without any, the task of the channel ends.
    pub fn next_work(&mut self, channel: &Id) -> Option<Work> {
        let work = self.inbox.get_mut(channel).and_then(VecDeque::pop_front);
        if work.is_none() {
            self.inbox.remove(channel);
            self.busy.remove(channel);
        }
        work
    }
}

/// When a line disappears, in milliseconds since 1970.
fn expiry(line: &Line) -> Option<u64> {
    let timer = u64::from(line.timer_s).saturating_mul(1000);
    (line.timer_s > 0 && matches!(line.body, LineBody::Text(_)))
        .then(|| line.sent_ms.saturating_add(timer))
}

fn millis(ms: u64) -> ipc::TimestampMs {
    ipc::TimestampMs::try_from(ms).unwrap_or(ipc::TimestampMs::MAX)
}

/// The users that a text names, as `<@id>`.
fn mentions(text: &str) -> Vec<ipc::UserId> {
    let mut users = Vec::new();
    for part in text.split("<@").skip(1) {
        let user = part
            .split_once('>')
            .and_then(|(user, _)| Id::parse(user).ok());
        if let Some(user) = user.map(|user| id(&user)).filter(|u| !users.contains(u)) {
            users.push(user);
        }
    }
    users
}

fn reactions(line: &Line) -> Vec<ipc::ReactionView> {
    // The map is sorted, so the reactions do not move at each event.
    line.reactions
        .iter()
        .map(|(emoji, users)| ipc::ReactionView {
            emoji: match Id::parse(emoji.as_str()) {
                Ok(custom) => ReactionEmoji::Custom(id(&custom)),
                Err(_) => ReactionEmoji::Unicode(emoji.clone()),
            },
            users: users.iter().map(id).collect(),
        })
        .collect()
}

impl Link {
    /// The type of private conversation, or `None` where there is no encryption.
    pub fn kind(&self, channel: &Id) -> Option<Kind> {
        match self.state.channel(channel)? {
            Channel::DirectMessage(direct) => {
                let me = self.state.me();
                let peer = direct.recipients.iter().find(|user| *user != me)?;
                Some(Kind::Private { peer: peer.clone() })
            }
            Channel::Group(_) => Some(Kind::Group),
            _ => None,
        }
    }

    pub fn members(&self, channel: &Id) -> BTreeSet<Id> {
        self.state
            .channel(channel)
            .map(|channel| channel.recipients().iter().cloned().collect())
            .unwrap_or_default()
    }

    /// State of the encryption of a conversation.
    pub fn conversation(&self, channel: &Id) -> State {
        self.sealed
            .overview(channel)
            .map(|overview| overview.state.clone())
            .unwrap_or_default()
    }

    /// What the next message of a channel will be (I4).
    pub fn privacy(&self, channel: &Id) -> Privacy {
        if self.block(channel).is_some() {
            return Privacy::Blocked;
        }
        self.sealed
            .overview(channel)
            .map_or(Privacy::Clear, |overview| overview.privacy)
    }

    /// Why nothing can be sent in a channel.
    pub fn block(&self, channel: &Id) -> Option<SendBlock> {
        let (overview, kind) = (self.sealed.overview(channel), self.kind(channel));
        if let (Some(overview), Some(kind)) = (overview, &kind)
            && overview.kind != *kind
        {
            return Some(SendBlock::PersonChanged);
        }
        if let Some(overview) = overview
            && overview.privacy != Privacy::Clear
        {
            return overview.security.block.clone();
        }
        let is_public = self.state.channel(channel).is_some() && kind.is_none();
        if self.closed || (self.sealed.broken && !is_public) {
            return Some(SendBlock::Unavailable);
        }
        let chosen = overview.is_some_and(|overview| overview.clear_chosen);
        let elsewhere = kind.filter(|kind| !chosen && *kind != Kind::Group);
        elsewhere
            .is_some_and(|kind| self.sealed.is_encrypted_with(&kind))
            .then_some(SendBlock::EncryptedElsewhere)
    }

    /// State of the encryption of a conversation, for the page.
    pub fn security(&self, channel: &Id) -> ipc::ConversationSecurity {
        let mut security = match self.sealed.overview(channel) {
            Some(overview) => overview.security.clone(),
            None => ipc::ConversationSecurity::default(),
        };
        security.members_differ = self.sealed.differing.contains(channel);
        security.block = self.block(channel);
        if security.block == Some(SendBlock::PersonChanged) {
            security.trust = ipc::Trust::Unverified;
        }
        security
    }

    pub fn securities(&self) -> HashMap<Id, ipc::ConversationSecurity> {
        let private = self.state.channels().map(Channel::id).cloned();
        private
            .filter(|channel| self.kind(channel).is_some())
            .map(|channel| (channel.clone(), self.security(&channel)))
            .collect()
    }

    /// A sealed message that the engine has to read.
    pub fn is_unread_envelope(&self, message: &Message) -> bool {
        self.kind(&message.channel).is_some() && self.sealed.is_new(message)
    }

    /// The ones that the program has in memory, oldest first.
    pub fn unread_envelopes(&self) -> Vec<(Id, Id)> {
        let mut unread: Vec<(Id, Id)> = self
            .timeline
            .all_seen()
            .filter(|message| self.is_unread_envelope(message))
            .map(|message| (message.channel.clone(), message.id.clone()))
            .collect();
        unread.sort_by(|a, b| a.1.cmp(&b.1));
        unread
    }

    /// How a message in clear text is shown in its conversation.
    fn clear_protection(&self, message: &Message) -> Protection {
        let suspect = message.system.is_none()
            && (self.sealed.suspect.contains(&message.id)
                || self.sealed.overview(&message.channel).is_some_and(|o| {
                    o.periods.iter().any(|period| {
                        period.start < message.id
                            && period.end.as_ref().is_none_or(|end| message.id < *end)
                    })
                }));
        if suspect {
            Protection::ClearInEncrypted
        } else {
            Protection::Clear
        }
    }

    /// A message of Stoat, for the page. `None` for a message that only changes
    /// another one, or that is erased.
    pub fn message_view(&self, message: &Message) -> Option<ipc::MessageView> {
        // The line first: the instance can put any text in the message.
        if let Some(line) = self.sealed.line_on(&message.channel, &message.id) {
            return self.line_view(&message.channel, &line);
        }
        let chat = self.sealed.chats.get(&message.channel);
        if chat.is_some_and(|chat| chat.on_stoat.contains_key(&message.id)) {
            return None;
        }
        if form(message).is_none() {
            let protection = self.clear_protection(message);
            return Some(self.views(|views| self.timeline.view(views, message, protection)));
        }
        let view = |protection| self.views(|views| self.timeline.view(views, message, protection));
        let reason = match self.sealed.shown.get(&message.id) {
            Some(Shown::Hidden) => return None,
            Some(Shown::Notice(notice)) => {
                let mut view = view(Protection::Encrypted);
                view.system = Some(notice.clone());
                view.reactions.clear();
                return Some(view);
            }
            Some(Shown::Unreadable(reason)) => *reason,
            // There is no encryption in this type of channel.
            None if self.kind(&message.channel).is_none() => UndecryptableReason::WrongContext,
            None => UndecryptableReason::NoSession,
        };
        Some(view(Protection::Undecryptable(reason)))
    }

    /// The events after a change of a Stoat message: the message, or the line that
    /// it changed.
    pub fn message_events(&self, message: &Message) -> Vec<Event> {
        let lines = self.sealed.lines_by(&message.channel, &message.id);
        let views: Vec<ipc::MessageView> = if lines.is_empty() {
            self.message_view(message).into_iter().collect()
        } else {
            lines
                .iter()
                .filter_map(|line| self.line_view(&message.channel, line))
                .collect()
        };
        views
            .into_iter()
            .map(|view| Event::Message(Box::new(view)))
            .collect()
    }

    /// Name of a line on the page.
    pub fn line_name(&self, channel: &Id, line: &Line) -> Option<MessageId> {
        match &line.stoat_id {
            Some(stoat) => Some(self.timeline.name(stoat)),
            None => Some(name_of(
                &self.timeline.carrier(channel, line.id)?.item.nonce,
            )),
        }
    }

    pub fn line_view(&self, channel: &Id, line: &Line) -> Option<ipc::MessageView> {
        let (content, system) = match &line.body {
            LineBody::Text(text) => (text.clone(), None),
            LineBody::TimerChange(timer) => {
                let notice = SystemNotice::TimerChanged {
                    by: id(&line.author),
                    seconds: Some(*timer).filter(|timer| *timer > 0),
                };
                (String::new(), Some(notice))
            }
            LineBody::EndEncryption { confirm: true } => {
                (String::new(), Some(SystemNotice::EncryptionEnded))
            }
            // The state of the conversation shows the request.
            LineBody::EndEncryption { confirm: false } => return None,
        };
        let created = line.stoat_id.as_ref().and_then(|stoat| {
            let time = stoat.created_at().duration_since(UNIX_EPOCH).ok()?;
            u64::try_from(time.as_millis()).ok()
        });
        let reply = line.reply_to.and_then(|reply| {
            let quoted = self.sealed.any_line(channel, reply)?;
            self.line_name(channel, &quoted)
        });
        Some(ipc::MessageView {
            id: self.line_name(channel, line)?,
            channel: id(channel),
            author: id(&line.author),
            masquerade_name: None,
            mentions: mentions(&content),
            content,
            system,
            created_at: millis(created.unwrap_or(line.sent_ms)),
            // The time of an edit is not kept: the time of the message is enough
            // to say that there was one.
            edited_at: line.edited.then(|| millis(line.sent_ms)),
            replies: reply.into_iter().collect(),
            attachments: line
                .attachments
                .iter()
                .map(|attachment| ipc::AttachmentView {
                    media: self.media.handle(MediaSource::Sealed {
                        channel: channel.clone(),
                        author: line.author.clone(),
                        line: line.id,
                        sha256: attachment.ciphertext_sha256,
                    }),
                    name: attachment.name.clone(),
                    size: attachment.plaintext_size,
                    kind: media_kind(&attachment.media_type),
                    width: None,
                    height: None,
                    encrypted: true,
                })
                .collect(),
            embeds: Vec::new(),
            reactions: reactions(line),
            pinned: line
                .stoat_id
                .as_ref()
                .and_then(|stoat| self.timeline.seen(stoat))
                .is_some_and(|message| message.pinned == Some(true)),
            protection: Protection::Encrypted,
            delivery: self.line_delivery(channel, line),
            expires_at: expiry(line).map(millis),
        })
    }

    fn line_delivery(&self, channel: &Id, line: &Line) -> Delivery {
        if line.stoat_id.is_none()
            && let Some(outgoing) = self.timeline.carrier(channel, line.id)
        {
            return outgoing.delivery();
        }
        // An edit or a reaction that failed shows on the line that it changes.
        match self.failed_change(channel, line) {
            Some(outgoing) => outgoing.delivery(),
            None => Delivery::Sent,
        }
    }

    /// The changes of the line that `stoat` makes, in the outbox, and whether each one
    /// is leaving now.
    pub fn waiting_changes(&self, channel: &Id, stoat: &Id) -> Vec<(MessageId, bool)> {
        let Some(line) = self.sealed.line_on(channel, stoat) else {
            return Vec::new();
        };
        let changes = self.sealed.pending_changes(channel, &line).into_iter();
        changes
            .filter_map(|change| self.timeline.carrier(channel, change))
            .map(|outgoing| (name_of(&outgoing.item.nonce), outgoing.sending))
            .collect()
    }

    /// Tells whether Stoat has this message, or a change of its line, and the history
    /// does not know it yet.
    pub fn is_settling(&self, channel: &Id, stoat: &Id) -> bool {
        let line = self.sealed.line_on(channel, stoat);
        let changes = line.map(|line| self.sealed.pending_changes(channel, &line));
        self.timeline
            .is_settling(stoat, &changes.unwrap_or_default())
    }

    fn failed_change(&self, channel: &Id, line: &Line) -> Option<&Outgoing> {
        let changes = self.sealed.pending_changes(channel, line);
        changes
            .into_iter()
            .filter_map(|change| self.timeline.carrier(channel, change))
            .find(|outgoing| matches!(outgoing.delivery(), Delivery::Failed { .. }))
    }

    /// The name in the outbox of what the user sees under `name`: the message
    /// itself, or a change of it that failed.
    pub fn in_outbox(&self, name: &MessageId) -> Option<MessageId> {
        if self.timeline.outgoing(name).is_some() {
            return Some(name.clone());
        }
        let stoat = self.timeline.stoat_id(name)?;
        let channel = &self.timeline.seen(&stoat)?.channel;
        let line = self.sealed.line_on(channel, &stoat)?;
        Some(name_of(&self.failed_change(channel, &line)?.item.nonce))
    }

    /// A line that a sealed answer quotes.
    pub fn quoted_line(&self, channel: &Id, name: &MessageId) -> Option<ipc::MessageView> {
        let line = self
            .sealed
            .line_on(channel, &self.timeline.stoat_id(name)?)?;
        self.line_view(channel, &line)
    }

    /// The lines that contain a text in lower case.
    pub fn search_lines(&self, channel: Option<&Id>, query: &str) -> Vec<ipc::MessageView> {
        let lines = self.sealed.lines_in(channel).into_iter();
        lines
            .filter(|(_, line)| {
                matches!(&line.body, LineBody::Text(text) if text.to_lowercase().contains(query))
            })
            .filter_map(|(channel, line)| self.line_view(&channel, &line))
            .collect()
    }

    /// A message of the outbox, for the page.
    pub fn queued_view(&self, outgoing: &Outgoing) -> Option<ipc::MessageView> {
        let me = self.state.me();
        let notice = match outgoing.sealed {
            None => {
                return Some(self.views(|views| self.timeline.outgoing_view(views, outgoing)));
            }
            Some(SealedKind::Message(message)) => {
                let channel = &outgoing.item.channel;
                let line = self.sealed.line_of_own(channel, me, message)?;
                return self.line_view(channel, &line);
            }
            Some(SealedKind::Offer) => SystemNotice::EncryptionOffered { by: id(me) },
            Some(SealedKind::Acceptance) => SystemNotice::EncryptionStarted,
        };
        let mut view = self.views(|views| self.timeline.outgoing_view(views, outgoing));
        view.system = Some(notice);
        Some(view)
    }
}

/// What the page says for a sealed message that is a step of the key exchange.
pub(crate) fn step(kind: SealedKind, author: &Id) -> Option<Shown> {
    match kind {
        SealedKind::Offer => Some(Shown::Notice(SystemNotice::EncryptionOffered {
            by: id(author),
        })),
        SealedKind::Acceptance => Some(Shown::Notice(SystemNotice::EncryptionStarted)),
        SealedKind::Message(_) => None,
    }
}

/// Time now, in milliseconds since 1970.
pub(crate) fn now() -> u64 {
    let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH);
    u64::try_from(now.unwrap_or(Duration::ZERO).as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use tss_crypto::wire::{AccountId, Content, DeviceId};

    use super::*;

    fn at(number: u64) -> Id {
        Id::first_at(number)
    }

    fn content(author: &Id, id: u8, body: Body) -> Content {
        Content {
            logical_id: LogicalId([id; 16]),
            sender: AccountId {
                instance: "stoat.test".parse().unwrap(),
                user: author.as_str().parse().unwrap(),
            },
            sender_device: DeviceId::try_from(1).unwrap(),
            channel: at(1).as_str().parse().unwrap(),
            sent_ms: 0,
            reply_to: None,
            timer_s: 0,
            attachments: Vec::new(),
            identity_update: None,
            identity_counter: 0,
            known_counter: 0,
            roster_hash: None,
            body,
        }
    }

    fn message(stoat: u64, content: Content) -> SecureMessage {
        SecureMessage {
            stoat_id: Some(at(stoat)),
            content,
        }
    }

    fn file(sha256: u8) -> Attachment {
        Attachment {
            remote_name: "same".into(),
            name: "plan.txt".into(),
            media_type: "text/plain".into(),
            age_identity: String::new().into(),
            ciphertext_sha256: [sha256; 32],
            ciphertext_size: 1,
            plaintext_size: 1,
        }
    }

    #[test]
    fn i6_a_copied_logical_id_erases_only_its_own_line() {
        let (alice, mallory, channel) = (at(10), at(11), at(1));
        let text = |text: &str| Body::Text(text.into());
        let target = LogicalId([7; 16]);
        let edit = Body::Edit {
            target,
            text: "corrected".into(),
        };
        let reaction = Body::Reaction {
            target,
            emoji: "🦦".into(),
        };
        let mut book = Book::default();
        for message in [
            message(20, content(&alice, 7, text("original"))),
            message(21, content(&alice, 8, edit)),
            message(22, content(&mallory, 9, reaction)),
            message(23, content(&mallory, 7, text("copy"))),
        ] {
            book.insert(&channel, message);
        }
        let copy = book.line(&channel, &mallory, target).unwrap();
        book.erase(&channel, &copy);
        assert!(book.line(&channel, &mallory, target).is_none());
        let line = book.line(&channel, &alice, target).unwrap();
        assert_eq!(line.body, LineBody::Text("corrected".into()));
        assert_eq!(line.reactions.len(), 1);
        assert_eq!(book.messages_of(&channel, &line), [at(21), at(20)]);
        book.erase(&channel, &line);
        assert!(book.lines_in(None).is_empty());
    }

    #[test]
    fn i6_a_copied_file_name_does_not_replace_the_file() {
        let (alice, mallory, channel) = (at(10), at(11), at(1));
        let mut book = Book::default();
        for (number, author, hash) in [(7, &mallory, 2), (8, &alice, 1)] {
            let mut content = content(author, number, Body::Text(String::new()));
            content.attachments.push(file(hash));
            book.insert(&channel, message(u64::from(number), content));
        }
        let find = |author, line, hash: u8| {
            let line = LogicalId([line; 16]);
            book.attachment(&channel, author, line, &[hash; 32])
        };
        assert_eq!(find(&alice, 8, 1).unwrap().ciphertext_sha256, [1; 32]);
        assert!(find(&alice, 8, 2).is_none());
        assert!(find(&mallory, 8, 1).is_none());
    }

    /// During an import, or when the vault cannot be read.
    #[test]
    fn i3_an_unknown_state_never_permits_clear_text() {
        let mut link = Link::new(at(10));
        assert_eq!(link.privacy(&at(1)), Privacy::Clear);
        link.sealed.broken = true;
        assert_eq!(link.privacy(&at(1)), Privacy::Blocked);
        assert_eq!(link.block(&at(1)), Some(SendBlock::Unavailable));
        link.sealed.renew(&BTreeSet::new());
        assert_eq!(link.privacy(&at(1)), Privacy::Clear);
        // The vault is locked while a message waits.
        link.close();
        assert_eq!(link.privacy(&at(1)), Privacy::Blocked);
    }
}
