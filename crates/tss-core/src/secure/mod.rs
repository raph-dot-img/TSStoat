//! Encrypted conversations: joins the cryptography engine, the database and the
//! conversation states.
//!
//! There is no network call here. An operation of the user gives an outbox
//! [`Item`], which is saved in the same batch as the new keys (I8). Every call
//! blocks, some for a second, so give the [`Secure`] to a
//! [`CryptoHandle`](tss_crypto::CryptoHandle).

use std::collections::{BTreeMap, BTreeSet};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tss_crypto::wire::{
    AccountId, Body, Content, DeviceId, LogicalId, OfferId, SignedIdentity, SignedOffer, StoatId,
    WireError,
};
use tss_crypto::{Change, CryptoError, Engine, Record, SafetyNumber, Staged, TransactError};
use tss_stoat::{HumanAction, Id, Nonce};
use tss_store::{Batch, Space, StoreError};
use zeroize::Zeroizing;

use crate::conversation::{Event, NotAllowed, Privacy, Side, State};
use crate::outbox::{self, FileSlot, Item, OutboxError, SharedDatabase};

pub mod devices;
mod group;
mod history;
mod overview;
mod private;
mod receive;

pub use group::{GroupStatus, Member};
pub use history::{Line, LineBody, Period, lines, note_delivery};
pub(crate) use history::{parts, sort};
pub use overview::{Overview, SealedKind, members_ref};
pub use private::Sent;
pub use receive::Incoming;

const CONVERSATIONS: Space = Space::new("conversation");
const MESSAGES: Space = Space::new("secure_message");
/// Hash of each envelope that was read, with its place. The keys of an old message do not stay, so
/// without this a second reading would take it for a damaged one.
const READ: Space = Space::new("read_envelope");
/// Offers of other devices that the user can accept.
const OFFERS: Space = Space::new("received_offer");
/// New identity keys that wait for a decision of the user.
const PROPOSED_KEYS: Space = Space::new("proposed_key");
const VERIFIED_KEYS: Space = Space::new("verified_key");
/// What each sealed item of the outbox is, until Stoat has it.
const OUTGOING: Space = Space::new("sealed_outgoing");

#[derive(Debug, thiserror::Error)]
pub enum SecureError {
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Outbox(#[from] OutboxError),
    #[error(transparent)]
    NotAllowed(#[from] NotAllowed),
    #[error("a record of a conversation cannot be read")]
    Damaged,
    #[error("Stoat gave an invalid identifier")]
    InvalidId,
    /// The server now shows another person, or another type of channel.
    #[error("this channel belongs to another conversation")]
    AnotherConversation,
    #[error("there is no such offer")]
    NoOffer,
    /// What the user saw is no longer true: show it again.
    #[error("the keys or the members changed since the user saw them")]
    Outdated,
    #[error("only a text message of this account can be edited")]
    NotEditable,
}

pub type Result<T> = std::result::Result<T, SecureError>;

impl From<WireError> for SecureError {
    fn from(error: WireError) -> Self {
        Self::Crypto(error.into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Private { peer: Id },
    Group,
}

/// A click of the user in a channel.
#[derive(Clone, Copy, Debug)]
pub struct Click<'a> {
    pub channel: &'a Id,
    /// The person, or the group, that the user sees in this channel. The server can
    /// change it, and then nothing is encrypted for somebody else (I6).
    pub kind: &'a Kind,
    /// Last known message of the channel: see [`Item::sealed`].
    pub after: Option<&'a Id>,
    /// For an edit: the Stoat message to replace. `None` makes a new message.
    pub replaces: Option<&'a Id>,
    pub action: &'a HumanAction,
    /// Milliseconds since 1970.
    pub now: u64,
}

/// What the interface shows about a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation {
    pub kind: Kind,
    pub state: State,
    /// What the next message will be (I4). In a group, this can be `Blocked` when
    /// the state is `Encrypted`: a member waits for a confirmation.
    pub privacy: Privacy,
    /// Another device of this account seems to use encryption here, so clear text is
    /// blocked. The user can offer encryption, or call [`Secure::allow_clear`].
    pub encrypted_elsewhere: bool,
    /// Our offer waits for an answer, or for its publication.
    pub own_offer: bool,
    /// Stoat message with an offer that the user can accept.
    pub offer: Option<Id>,
    /// Timer of the disappearing messages, in seconds. 0 means no timer.
    pub timer_s: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactTrust {
    Unverified,
    Verified,
    KeyChanged,
}

/// A decrypted message of the history. `Debug` shows no text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecureMessage {
    /// `None` while the message is in the outbox.
    pub stoat_id: Option<Id>,
    pub content: Content,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredMessage {
    stoat_id: Option<Id>,
    /// As encrypted: versioned and padded.
    content: Zeroizing<Vec<u8>>,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredConversation {
    kind: Kind,
    state: State,
    /// The clear state before a key change, if the conversation was not encrypted.
    /// It comes back after the decision of the user.
    before: Option<State>,
    /// Both sides ended the encryption. Late encrypted messages do not start it.
    ended: bool,
    timer_s: u32,
    /// When the author of the last timer change made it.
    timer_ms: u64,
    own_offer: Option<OwnOffer>,
    elsewhere: Option<Elsewhere>,
    periods: Vec<Period>,
    /// Newest TSStoat message of this channel.
    latest: Option<Id>,
    /// Newest Stoat message with an offer of the peer. An older one is a replay.
    last_offer: Option<Id>,
    group: Group,
}

/// An encrypted message for other devices arrived while this device writes in clear
/// text. Nothing proves that it is genuine, so the state does not change. But clear
/// text waits for a click, because the conversation is maybe encrypted (I3).
#[derive(Clone, Serialize, Deserialize)]
struct Elsewhere {
    message: Id,
    /// The user chose clear text after this message.
    allowed: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Group {
    /// The list of the server.
    members: BTreeSet<Id>,
    /// Members who published a valid offer.
    activated: BTreeSet<Id>,
    /// Members and devices that the user confirmed.
    confirmed: BTreeMap<Id, BTreeSet<u8>>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OwnOffer {
    id: OfferId,
    nonce: Nonce,
    published: bool,
    expires_ms: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredOffer {
    message: Id,
    author: Id,
    device: u8,
    expires_ms: u64,
    offer: Vec<u8>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Outgoing {
    nonce: Nonce,
    channel: Id,
    what: Sealed,
    /// SHA-256 of the envelope, to know it in the history after a crash.
    hash: [u8; 32],
}

#[derive(Clone, Serialize, Deserialize)]
enum Sealed {
    Offer,
    Acceptance,
    Message { key: Vec<u8> },
}

impl StoredConversation {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            state: State::Plain,
            before: None,
            ended: false,
            timer_s: 0,
            timer_ms: 0,
            own_offer: None,
            elsewhere: None,
            periods: Vec::new(),
            latest: None,
            last_offer: None,
            group: Group::default(),
        }
    }

    /// Applies an event that must be possible.
    fn apply(&mut self, event: Event) -> Result<()> {
        self.state = self.state.next(event)?;
        Ok(())
    }

    /// Applies an event that comes from outside. If it is not possible in this
    /// state, nothing changes.
    fn notice(&mut self, event: Event) {
        let Ok(next) = self.state.next(event) else {
            return;
        };
        if next == State::KeyChanged && self.state.privacy() == Privacy::Clear {
            self.before = Some(std::mem::replace(&mut self.state, next));
            return;
        }
        self.state = next;
    }

    /// The user decided about the last changed key. A conversation that was in clear
    /// text returns there, because nothing says that the other side uses encryption:
    /// if not, one forged offer would block it for ever. `offer` is the offer of the
    /// peer that the user can still accept.
    fn key_decided(&mut self, event: Event, offer: Option<Id>) {
        if self.state != State::KeyChanged {
            return;
        }
        self.notice(event);
        self.state = match self.before.take() {
            None => return,
            Some(sent @ State::OfferSent { .. }) if self.own_offer.is_some() => sent,
            Some(_) => offer.map_or(State::Plain, |offer| State::OfferReceived { offer }),
        };
    }

    /// Notes a message of TSStoat that Stoat has, and where the encryption starts or
    /// ends. Call it after the change of the state.
    fn track(&mut self, message: &Id, now: u64) {
        let message = &position(message, now);
        if self.latest.as_ref().is_none_or(|latest| latest < message) {
            self.latest = Some(message.clone());
        }
        if self.state == State::Plain
            && let Some(period) = self.periods.last_mut()
        {
            period.end.get_or_insert_with(|| message.clone());
        }
        self.start_period();
    }

    /// The encryption starts at the newest message that made it possible.
    fn start_period(&mut self) {
        let open = self.periods.last().is_some_and(|p| p.end.is_none());
        let encrypted = matches!(self.state, State::Encrypted { .. } | State::NeedsRekey);
        if encrypted
            && !open
            && let Some(start) = self.latest.clone()
        {
            self.periods.push(Period { start, end: None });
        }
    }

    /// Our request to end the encryption, or our confirmation, never left. It does not
    /// count any more (I3).
    fn end_withdrawn(&mut self) {
        match &self.state {
            State::Encrypted {
                end: Some(Side::Local),
            } => self.state = State::Encrypted { end: None },
            State::Plain if self.ended => {
                self.state = State::Encrypted {
                    end: Some(Side::Peer),
                };
                self.ended = false;
            }
            _ => {}
        }
    }

    /// Both sides chose clear text.
    fn set_ended(&mut self) {
        self.ended = true;
        if let Some(elsewhere) = &mut self.elsewhere {
            elsewhere.allowed = true;
        }
    }

    fn encrypted_elsewhere(&self) -> bool {
        self.state.privacy() == Privacy::Clear
            && self.elsewhere.as_ref().is_some_and(|e| !e.allowed)
    }

    fn peer(&self) -> Result<&Id> {
        match &self.kind {
            Kind::Private { peer } => Ok(peer),
            Kind::Group => Err(SecureError::AnotherConversation),
        }
    }

    fn require_group(&self) -> Result<()> {
        match self.kind {
            Kind::Group => Ok(()),
            Kind::Private { .. } => Err(SecureError::AnotherConversation),
        }
    }

    fn involves(&self, user: &Id) -> bool {
        match &self.kind {
            Kind::Private { peer } => peer == user,
            Kind::Group => {
                self.group.members.contains(user) || self.group.confirmed.contains_key(user)
            }
        }
    }

    /// The server can put another person behind the same channel (I6).
    fn require_kind(&self, kind: &Kind) -> Result<()> {
        match &self.kind == kind {
            true => Ok(()),
            false => Err(SecureError::AnotherConversation),
        }
    }
}

/// The encryption of one account on this device.
pub struct Secure {
    engine: Engine,
    database: SharedDatabase,
    me: Id,
}

impl Secure {
    /// Tells whether [`Secure::open`] can work, or [`Secure::create`] is necessary.
    pub fn exists(database: &SharedDatabase) -> Result<bool> {
        Ok(!load_engine_records(database)?.is_empty())
    }

    /// Makes the keys of the account that is logged in, and saves them. It refuses
    /// to replace existing keys.
    pub fn create(database: SharedDatabase, instance: &str, user: &Id, now: u64) -> Result<Self> {
        let account = AccountId {
            instance: instance.parse()?,
            user: stoat_id(user)?,
        };
        if Self::exists(&database)? {
            return Err(SecureError::AnotherConversation);
        }
        let (engine, changes) = Engine::create(&account, now)?;
        Self::adopt(database, engine, &changes)
    }

    /// Saves a new engine, from [`Engine::create`], a backup or a device link.
    pub fn adopt(database: SharedDatabase, mut engine: Engine, changes: &[Change]) -> Result<Self> {
        let mut batch = Batch::new();
        add_changes(&mut batch, changes);
        database.run(|db| Ok(db.commit(&batch)?))?;
        engine.commit();
        Self::with_engine(database, engine)
    }

    /// Loads the keys of the account that is logged in. Another account is an error.
    pub fn open(database: SharedDatabase, instance: &str, user: &Id) -> Result<Self> {
        let records = load_engine_records(&database)?;
        let secure = Self::with_engine(database, Engine::open(records)?)?;
        let account = secure.engine.own_identity()?.account;
        if account.instance.as_str() != instance || &secure.me != user {
            return Err(SecureError::AnotherConversation);
        }
        Ok(secure)
    }

    fn with_engine(database: SharedDatabase, engine: Engine) -> Result<Self> {
        let me = local_id(&engine.own_identity()?.account.user)?;
        Ok(Self {
            engine,
            database,
            me,
        })
    }

    /// For the operations that need no conversation: backups, fingerprint.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// `None` if there was never any encryption in this channel.
    pub fn conversation(&self, channel: &Id) -> Result<Option<Conversation>> {
        let Some(stored) = self.load(channel)? else {
            return Ok(None);
        };
        let offer = match stored.kind {
            Kind::Private { .. } => self.offer_of_peer(channel)?.map(|offer| offer.message),
            Kind::Group => None,
        };
        Ok(Some(Conversation {
            privacy: self.privacy_of(&stored)?,
            encrypted_elsewhere: stored.encrypted_elsewhere(),
            own_offer: stored.own_offer.is_some(),
            offer,
            timer_s: stored.timer_s,
            kind: stored.kind,
            state: stored.state,
        }))
    }

    /// What the next message of this channel will be. Use it for each delivery of
    /// a clear message, and to warn about each clear message that arrives: if this
    /// is not `Clear`, the message can be a forgery of the server.
    pub fn privacy(&self, channel: &Id) -> Result<Privacy> {
        match self.load(channel)? {
            Some(stored) => self.privacy_of(&stored),
            None => Ok(Privacy::Clear),
        }
    }

    fn privacy_of(&self, stored: &StoredConversation) -> Result<Privacy> {
        let privacy = stored.state.privacy();
        if stored.encrypted_elsewhere() {
            return Ok(Privacy::Blocked);
        }
        if privacy == Privacy::Encrypted
            && stored.kind == Kind::Group
            && !self.unconfirmed(stored)?.is_empty()
        {
            return Ok(Privacy::Blocked);
        }
        Ok(privacy)
    }

    /// The user chooses clear text, although there are encrypted messages for other
    /// devices, or an encrypted conversation in another channel. A newer message blocks
    /// again.
    pub fn allow_clear(&mut self, channel: &Id, kind: &Kind) -> Result<()> {
        let mut stored = self.load_or_new(channel, kind)?;
        if stored.state.privacy() != Privacy::Clear {
            return Err(NotAllowed.into());
        }
        match &mut stored.elsewhere {
            Some(elsewhere) => elsewhere.allowed = true,
            None => {
                stored.elsewhere = Some(Elsewhere {
                    message: channel.clone(),
                    allowed: true,
                });
            }
        }
        self.commit(|batch| put_conversation(batch, channel, &stored))
    }

    /// Stoat has a message of the outbox. [`Secure::apply_deliveries`] calls it. If a
    /// crash prevents it, [`Secure::receive`] does the same when the message comes back
    /// in the history. Gives the line of the history that was in the item, if any.
    pub fn delivered(
        &mut self,
        nonce: &Nonce,
        message: &Id,
        now: u64,
    ) -> Result<Option<LogicalId>> {
        let key = nonce.as_str().as_bytes();
        let Some(outgoing) = self.read::<Outgoing>(OUTGOING, key)? else {
            return Ok(None);
        };
        self.finish_delivery(nonce, message, &outgoing, now)?;
        Ok(match outgoing.what.kind() {
            SealedKind::Message(id) => Some(id),
            SealedKind::Offer | SealedKind::Acceptance => None,
        })
    }

    fn finish_delivery(
        &mut self,
        nonce: &Nonce,
        message: &Id,
        outgoing: &Outgoing,
        now: u64,
    ) -> Result<()> {
        let key = nonce.as_str().as_bytes();
        match &outgoing.what {
            Sealed::Acceptance => {
                let mut stored = self.load(&outgoing.channel)?.ok_or(SecureError::Damaged)?;
                stored.track(message, now);
                self.commit(|batch| {
                    batch.delete(OUTGOING, key);
                    put_conversation(batch, &outgoing.channel, &stored)
                })
            }
            Sealed::Message { key: message_key } => {
                let stored = self.read::<StoredMessage>(MESSAGES, message_key)?;
                let mut conversation = self.load(&outgoing.channel)?.ok_or(SecureError::Damaged)?;
                conversation.track(message, now);
                self.commit(|batch| {
                    batch.delete(OUTGOING, key);
                    put_conversation(batch, &outgoing.channel, &conversation)?;
                    if let Some(mut stored) = stored {
                        stored.stoat_id = Some(message.clone());
                        put_message(batch, &outgoing.channel, message_key, &stored)?;
                    }
                    Ok(())
                })
            }
            Sealed::Offer => {
                let mut stored = self.load(&outgoing.channel)?.ok_or(SecureError::Damaged)?;
                if let Some(offer) = stored.own_offer.as_mut().filter(|o| &o.nonce == nonce) {
                    offer.published = true;
                    stored.notice(Event::OfferPublished(message.clone()));
                }
                stored.track(message, now);
                self.settle(&outgoing.channel, stored, now, |batch| {
                    batch.delete(OUTGOING, key);
                    Ok(())
                })
            }
        }
    }

    /// The user gives up a message that Stoat did not get. An item whose status is
    /// `Unknown` can be on Stoat, so it is refused.
    pub fn give_up(&mut self, nonce: &Nonce, now: u64) -> Result<()> {
        let item = self.database.run(|db| outbox::load(db, nonce))?;
        if item.status == outbox::Status::Unknown {
            return Err(NotAllowed.into());
        }
        let key = nonce.as_str().as_bytes();
        let outgoing = self.read::<Outgoing>(OUTGOING, key)?;
        let forget = |batch: &mut Batch| {
            item.remove(batch);
            batch.delete(OUTGOING, key);
            if let Some(Outgoing {
                what: Sealed::Message { key },
                ..
            }) = &outgoing
            {
                batch.delete(MESSAGES, key);
            }
            Ok(())
        };
        let Some(mut stored) = self.load(&item.channel)? else {
            return self.commit(forget);
        };
        let mut cancelled = None;
        match outgoing.as_ref().map(|o| &o.what) {
            Some(Sealed::Offer) => {
                cancelled = stored.own_offer.take_if(|o| &o.nonce == nonce);
            }
            // The peer never gets our session.
            Some(Sealed::Acceptance) => stored.notice(Event::NoUsableSession),
            Some(Sealed::Message { key }) => {
                let message = self.read::<StoredMessage>(MESSAGES, key)?;
                let body = match &message {
                    Some(message) => Some(open_message(message)?.content.body),
                    None => None,
                };
                if let Some(Body::EndEncryption { .. }) = body {
                    stored.end_withdrawn();
                }
            }
            None => {}
        }
        self.save_and_cancel(&item.channel, &stored, cancelled.as_ref(), forget)?;
        self.refresh(&item.channel, now)
    }

    /// Ends the offers that are too old. Call it at the start and every hour.
    pub fn expire(&mut self, now: u64) -> Result<()> {
        for (channel, mut stored) in self.load_all()? {
            let mut changed = false;
            if stored
                .own_offer
                .as_ref()
                .is_some_and(|o| o.expires_ms <= now)
            {
                stored.own_offer = None;
                if matches!(stored.state, State::OfferSent { .. }) {
                    stored.notice(Event::OfferExpired);
                }
                changed = true;
            }
            let mut expired = Vec::new();
            for (key, offer) in self.offers(&channel)? {
                if offer.expires_ms <= now {
                    if matches!(stored.state, State::OfferReceived { .. }) {
                        stored.notice(Event::OfferExpired);
                    }
                    expired.push(key);
                }
            }
            if changed || !expired.is_empty() {
                self.commit(|batch| {
                    for key in &expired {
                        batch.delete(OFFERS, key);
                    }
                    put_conversation(batch, &channel, &stored)
                })?;
            }
        }
        transact(
            &mut self.engine,
            &self.database,
            |engine| engine.purge(now),
            |(), _| Ok(()),
        )
    }

    pub fn contact_trust(&self, user: &Id) -> Result<ContactTrust> {
        if self.proposed_key(user)?.is_some() {
            return Ok(ContactTrust::KeyChanged);
        }
        let verified = self
            .database
            .run(|db| Ok(db.get(VERIFIED_KEYS, user.as_str().as_bytes())?))?;
        let known = self.engine.contact(&stoat_id(user)?)?;
        Ok(match (verified, known) {
            (Some(verified), Some(known)) if verified[..] == known.signal_identity => {
                ContactTrust::Verified
            }
            _ => ContactTrust::Unverified,
        })
    }

    pub fn safety_number(&self, user: &Id) -> Result<SafetyNumber> {
        Ok(self.engine.safety_number(&stoat_id(user)?)?)
    }

    /// The user compared the safety number `seen` with the contact.
    pub fn mark_verified(&mut self, user: &Id, seen: &SafetyNumber) -> Result<()> {
        if &self.safety_number(user)? != seen {
            return Err(SecureError::Outdated);
        }
        let contact = self
            .engine
            .contact(&stoat_id(user)?)?
            .ok_or(CryptoError::UnknownContact)?;
        self.commit(|batch| {
            let key = user.as_str().as_bytes();
            batch.put(VERIFIED_KEYS, key, &contact.signal_identity);
            Ok(())
        })
    }

    /// The user takes back the verification of a contact.
    pub fn forget_verified(&mut self, user: &Id) -> Result<()> {
        self.commit(|batch| {
            batch.delete(VERIFIED_KEYS, user.as_str().as_bytes());
            Ok(())
        })
    }

    /// The safety number with the new key of a contact, if its key changed.
    pub fn proposed_safety_number(&self, user: &Id, now: u64) -> Result<Option<SafetyNumber>> {
        let Some(proposed) = self.proposed_key(user)? else {
            return Ok(None);
        };
        let number = self
            .engine
            .proposed_safety_number(&stoat_id(user)?, &proposed, now)?;
        Ok(Some(number))
    }

    /// The user confirms the new key of a contact. `seen` is the safety number that
    /// the interface showed. The conversations then need a new key exchange (I5).
    pub fn confirm_key(&mut self, user: &Id, seen: &SafetyNumber, now: u64) -> Result<()> {
        if self.proposed_safety_number(user, now)?.as_ref() != Some(seen) {
            return Err(SecureError::Outdated);
        }
        let proposed = self.proposed_key(user)?.ok_or(SecureError::Outdated)?;
        let conversations = self.decide_key(user, &Event::NewKeyConfirmed, &[])?;
        let contact = stoat_id(user)?;
        transact(
            &mut self.engine,
            &self.database,
            |engine| engine.approve_key(&contact, &proposed, now),
            |(), batch| {
                batch.delete(PROPOSED_KEYS, user.as_str().as_bytes());
                put_conversations(batch, &conversations)
            },
        )
    }

    /// The user refuses the new key of a contact, for example because the server
    /// forged it. The old key stays.
    pub fn refuse_key(&mut self, user: &Id, now: u64) -> Result<()> {
        if self.proposed_key(user)?.is_none() {
            return Err(SecureError::Outdated);
        }
        let known = self.engine.contact(&stoat_id(user)?)?;
        let mut forged = Vec::new();
        for (channel, _) in self.load_all()? {
            for (key, offer) in self.offers(&channel)? {
                let identity = document_of(&offer)?.signal_identity;
                if &offer.author == user
                    && known.as_ref().map(|k| k.signal_identity) != Some(identity)
                {
                    forged.push(key);
                }
            }
        }
        let conversations = self.decide_key(user, &Event::NewKeyRefused, &forged)?;
        self.commit(|batch| {
            batch.delete(PROPOSED_KEYS, user.as_str().as_bytes());
            for key in &forged {
                batch.delete(OFFERS, key);
            }
            put_conversations(batch, &conversations)
        })?;
        for (channel, _) in conversations {
            self.refresh(&channel, now)?;
        }
        Ok(())
    }

    /// The conversations with `user` after the decision about its new key. One
    /// that has another changed key stays blocked. `forged` are the records of the
    /// offers that the user refused.
    fn decide_key(
        &self,
        user: &Id,
        event: &Event,
        forged: &[Vec<u8>],
    ) -> Result<Vec<(Id, StoredConversation)>> {
        let mut conversations = Vec::new();
        for (channel, mut stored) in self.load_all()? {
            if !stored.involves(user) {
                continue;
            }
            stored.group.confirmed.remove(user);
            if !self.has_changed_key(&stored, Some(user))? {
                let offer = match stored.kind {
                    Kind::Private { .. } if !forged.contains(&private_offer_key(&channel)) => {
                        self.offer_of_peer(&channel)?.map(|offer| offer.message)
                    }
                    _ => None,
                };
                stored.key_decided(event.clone(), offer);
            }
            conversations.push((channel, stored));
        }
        Ok(conversations)
    }

    /// Tells whether the key of a member waits for a decision.
    fn has_changed_key(&self, stored: &StoredConversation, except: Option<&Id>) -> Result<bool> {
        for member in &stored.group.members {
            if Some(member) != except && self.proposed_key(member)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Replaces the keys of this account, after the theft of a device. The contacts
    /// see a key change, and every conversation needs a new key exchange.
    pub fn reset_identity(&mut self, now: u64) -> Result<()> {
        let mut conversations = self.load_all()?;
        for (_, stored) in &mut conversations {
            stored.own_offer = None;
            match stored.state {
                State::OfferSent { .. } => stored.notice(Event::OfferDropped),
                State::Encrypted { .. } => stored.notice(Event::NoUsableSession),
                _ => {}
            }
        }
        let verified = self.database.run(|db| Ok(db.scan(VERIFIED_KEYS)?))?;
        transact(
            &mut self.engine,
            &self.database,
            |engine| engine.reset_identity(now),
            |(), batch| {
                // The safety numbers changed.
                for entry in verified {
                    batch.delete(VERIFIED_KEYS, &entry?.key);
                }
                put_conversations(batch, &conversations)
            },
        )
    }

    /// Adds a device to this account. The result is the encrypted package that the
    /// user carries to the new device (PROTOCOL.md, section 9).
    pub fn link_device(&mut self, recipient: &str, app_data: &[u8], now: u64) -> Result<Vec<u8>> {
        transact(
            &mut self.engine,
            &self.database,
            |engine| engine.link_device(recipient, app_data, now),
            |_, _| Ok(()),
        )
    }

    /// Removes a device that is lost, but not stolen. After a theft, use
    /// [`Secure::reset_identity`].
    pub fn remove_device(&mut self, device: DeviceId, now: u64) -> Result<()> {
        transact(
            &mut self.engine,
            &self.database,
            |engine| engine.remove_device(device, now),
            |(), _| Ok(()),
        )
    }

    /// The key of a contact is not the stored one: every conversation with this
    /// contact stops until the user decides (I5).
    fn key_changed(
        &mut self,
        user: &Id,
        proposed: &SignedIdentity,
        more: impl FnOnce(&mut Batch) -> Result<()>,
    ) -> Result<()> {
        let mut conversations = self.load_all()?;
        conversations.retain(|(_, stored)| stored.involves(user));
        for (_, stored) in &mut conversations {
            stored.notice(Event::IdentityChanged);
        }
        self.commit(|batch| {
            put_conversations(batch, &conversations)?;
            batch.put(PROPOSED_KEYS, user.as_str().as_bytes(), &proposed.encode());
            more(batch)
        })
    }

    fn proposed_key(&self, user: &Id) -> Result<Option<SignedIdentity>> {
        self.database
            .run(|db| Ok(db.get(PROPOSED_KEYS, user.as_str().as_bytes())?))?
            .map(|bytes| SignedIdentity::decode(&bytes).map_err(|_| SecureError::Damaged))
            .transpose()
    }

    fn load(&self, channel: &Id) -> Result<Option<StoredConversation>> {
        self.read(CONVERSATIONS, channel.as_str().as_bytes())
    }

    /// The conversation of a channel, which must be of this kind if it exists.
    fn load_or_new(&self, channel: &Id, kind: &Kind) -> Result<StoredConversation> {
        match self.load(channel)? {
            Some(stored) if &stored.kind == kind => Ok(stored),
            Some(_) => Err(SecureError::AnotherConversation),
            None => Ok(StoredConversation::new(kind.clone())),
        }
    }

    fn load_all(&self) -> Result<Vec<(Id, StoredConversation)>> {
        self.database
            .run(|db| Ok(db.scan(CONVERSATIONS)?))?
            .into_iter()
            .map(|entry| {
                let entry = entry?;
                Ok((id_of(&entry.key)?, from_json(&entry.value)?))
            })
            .collect()
    }

    fn read<T: DeserializeOwned>(&self, space: Space, key: &[u8]) -> Result<Option<T>> {
        let value = self.database.run(|db| Ok(db.get(space, key)?))?;
        value.map(|value| from_json(&value)).transpose()
    }

    /// The stored offers of a channel, with their record keys.
    fn offers(&self, channel: &Id) -> Result<Vec<(Vec<u8>, StoredOffer)>> {
        self.group_of(OFFERS, channel)?
            .into_iter()
            .map(|entry| {
                let entry = entry?;
                Ok((entry.key.to_vec(), from_json(&entry.value)?))
            })
            .collect()
    }

    /// The records of a channel in a space.
    fn group_of(
        &self,
        space: Space,
        channel: &Id,
    ) -> Result<Vec<tss_store::Result<tss_store::Entry>>> {
        let group = channel.as_str().as_bytes();
        Ok(self.database.run(|db| Ok(db.group(space, group)?))?)
    }

    fn commit(&self, fill: impl FnOnce(&mut Batch) -> Result<()>) -> Result<()> {
        let mut batch = Batch::new();
        fill(&mut batch)?;
        Ok(self.database.run(|db| Ok(db.commit(&batch)?))?)
    }

    /// Saves a conversation, and deletes the keys of an offer that it dropped.
    fn save_and_cancel(
        &mut self,
        channel: &Id,
        stored: &StoredConversation,
        cancelled: Option<&OwnOffer>,
        more: impl Fn(&mut Batch) -> Result<()>,
    ) -> Result<()> {
        let fill = |batch: &mut Batch| {
            more(batch)?;
            put_conversation(batch, channel, stored)
        };
        if let Some(offer) = cancelled {
            let result = transact(
                &mut self.engine,
                &self.database,
                |engine| engine.cancel_offer(&offer.id),
                |(), batch| fill(batch),
            );
            // The keys can be gone already, after their expiry or a reset.
            if !matches!(result, Err(SecureError::Crypto(CryptoError::UnknownOffer))) {
                return result;
            }
        }
        self.commit(fill)
    }

    /// Saves a conversation after an event about an offer. When two private offers
    /// crossed, the one that lost is deleted.
    fn settle(
        &mut self,
        channel: &Id,
        mut stored: StoredConversation,
        now: u64,
        more: impl Fn(&mut Batch) -> Result<()>,
    ) -> Result<()> {
        let private = stored.kind != Kind::Group;
        let ours_lost = private && matches!(stored.state, State::OfferReceived { .. });
        let theirs_lost = private && matches!(stored.state, State::OfferSent { .. });
        let cancelled = match ours_lost {
            true => stored.own_offer.take_if(|offer| offer.published),
            false => None,
        };
        self.save_and_cancel(channel, &stored, cancelled.as_ref(), |batch| {
            // `more` can save the offer that arrived, so the deletion comes after it.
            more(batch)?;
            if theirs_lost {
                batch.delete(OFFERS, &private_offer_key(channel));
            }
            Ok(())
        })?;
        self.refresh(channel, now)
    }

    fn device_id(&self) -> Result<DeviceId> {
        Ok(self.engine.device_id()?)
    }
}

/// Runs an operation of the engine, and saves its changes in the same batch as the
/// changes that `finish` adds. If anything fails, nothing changed.
fn transact<T>(
    engine: &mut Engine,
    database: &SharedDatabase,
    operation: impl FnOnce(&mut Engine) -> std::result::Result<Staged<T>, CryptoError>,
    finish: impl FnOnce(&T, &mut Batch) -> Result<()>,
) -> Result<T> {
    engine
        .transact(operation, |value, changes| {
            let mut batch = Batch::new();
            add_changes(&mut batch, changes);
            finish(value, &mut batch)?;
            Ok(database.run(|db| Ok(db.commit(&batch)?))?)
        })
        .map_err(|error| match error {
            TransactError::Crypto(error) => error.into(),
            TransactError::Storage(error) => error,
        })
}

fn load_engine_records(database: &SharedDatabase) -> Result<Vec<Record>> {
    let mut records = Vec::new();
    for name in Engine::SPACES {
        for entry in database.run(|db| Ok(db.scan(Space::new(name))?))? {
            let entry = entry?;
            records.push(Record {
                space: name.to_owned(),
                key: entry.key.to_vec(),
                value: entry.value,
            });
        }
    }
    Ok(records)
}

fn add_changes(batch: &mut Batch, changes: &[Change]) {
    for change in changes {
        let space = Space::new(change.space);
        match &change.value {
            Some(value) => batch.put(space, &change.key, value),
            None => batch.delete(space, &change.key),
        };
    }
}

fn put_conversation(batch: &mut Batch, channel: &Id, stored: &StoredConversation) -> Result<()> {
    batch.put(
        CONVERSATIONS,
        channel.as_str().as_bytes(),
        &to_json(stored)?,
    );
    Ok(())
}

fn put_conversations(batch: &mut Batch, all: &[(Id, StoredConversation)]) -> Result<()> {
    all.iter()
        .try_for_each(|(channel, stored)| put_conversation(batch, channel, stored))
}

fn put_message(batch: &mut Batch, channel: &Id, key: &[u8], message: &StoredMessage) -> Result<()> {
    let group = channel.as_str().as_bytes();
    batch.put_in_group(MESSAGES, group, key, &to_json(message)?);
    Ok(())
}

fn put_offer(batch: &mut Batch, channel: &Id, key: &[u8], offer: &StoredOffer) -> Result<()> {
    batch.put_in_group(OFFERS, channel.as_str().as_bytes(), key, &to_json(offer)?);
    Ok(())
}

fn put_outgoing(batch: &mut Batch, item: &Item, envelope: &[u8], what: Sealed) -> Result<()> {
    let outgoing = Outgoing {
        nonce: item.nonce.clone(),
        channel: item.channel.clone(),
        what,
        hash: Sha256::digest(envelope).into(),
    };
    item.save(batch)?;
    let key = item.nonce.as_str().as_bytes();
    batch.put(OUTGOING, key, &to_json(&outgoing)?);
    Ok(())
}

/// How much later than our clock the date of a message can be.
const MAX_AHEAD_MS: u64 = 600_000;

/// A Stoat message ID, to compare with later ones. The server chooses the IDs, and one
/// from the future would hide everything that follows: the time now replaces it (I6).
pub(crate) fn position(message: &Id, now: u64) -> Id {
    match created_ms(message) > now.saturating_add(MAX_AHEAD_MS) {
        true => Id::first_at(now),
        false => message.clone(),
    }
}

fn created_ms(message: &Id) -> u64 {
    let time = message.created_at().duration_since(std::time::UNIX_EPOCH);
    u64::try_from(time.unwrap_or_default().as_millis()).unwrap_or(u64::MAX)
}

/// A logical ID is unique only for its author and its channel.
fn message_key(channel: &Id, author: &Id, id: LogicalId) -> Vec<u8> {
    [
        channel.as_str().as_bytes(),
        b"/",
        author.as_str().as_bytes(),
        b"/",
        &id.0,
    ]
    .concat()
}

fn private_offer_key(channel: &Id) -> Vec<u8> {
    channel.as_str().as_bytes().to_vec()
}

fn group_offer_key(channel: &Id, author: &Id, device: u8) -> Vec<u8> {
    let (channel, author) = (channel.as_str().as_bytes(), author.as_str().as_bytes());
    [channel, b"/", author, b"/", &[device]].concat()
}

fn open_message(stored: &StoredMessage) -> Result<SecureMessage> {
    Ok(SecureMessage {
        stoat_id: stored.stoat_id.clone(),
        content: Content::decode_padded(&stored.content).map_err(|_| SecureError::Damaged)?,
    })
}

fn decode_offer(offer: &StoredOffer) -> Result<SignedOffer> {
    SignedOffer::decode(&offer.offer).map_err(|_| SecureError::Damaged)
}

/// The identity document in an offer. It was verified before it was stored.
fn document_of(offer: &StoredOffer) -> Result<tss_crypto::wire::IdentityDocument> {
    tss_crypto::wire::IdentityDocument::decode(&decode_offer(offer)?.identity.document)
        .map_err(|_| SecureError::Damaged)
}

fn to_json<T: Serialize>(value: &T) -> Result<Zeroizing<Vec<u8>>> {
    serde_json::to_vec(value)
        .map(Zeroizing::new)
        .map_err(|_| SecureError::Damaged)
}

fn from_json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|_| SecureError::Damaged)
}

fn stoat_id(id: &Id) -> Result<StoatId> {
    id.as_str().parse().map_err(|_| SecureError::InvalidId)
}

fn local_id(id: &StoatId) -> Result<Id> {
    Id::parse(id.as_str()).map_err(|_| SecureError::InvalidId)
}

fn id_of(bytes: &[u8]) -> Result<Id> {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| Id::parse(text).ok())
        .ok_or(SecureError::Damaged)
}
