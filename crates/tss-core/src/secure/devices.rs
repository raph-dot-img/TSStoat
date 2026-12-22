//! Devices of the account, link packages and backups (SPEC 7.8 and 7.9).
//!
//! A backup and a link package hold the same data: the account keys, the contacts,
//! the conversations, the decrypted history and the settings. They hold no session,
//! prekey or Sender Key, because a copy of them would use a message key twice (I8).

use prost::Message as _;
use secrecy::SecretString;
use tss_crypto::passphrase::WorkFactor;
use tss_crypto::wire::IdentityDocument;
use tss_crypto::{BackupError, BackupTrust, KnownContact, LinkRequest, OpenedArchive, open_backup};

use super::*;

const FORMAT: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error(transparent)]
    Secure(#[from] SecureError),
    #[error(transparent)]
    Backup(#[from] BackupError),
    /// Keys that others know are never replaced by an import.
    #[error("this installation already used its keys")]
    InUse,
    #[error("the file belongs to another account")]
    AnotherAccount,
    /// The account changed its key after this backup, or the file is a forgery.
    #[error("the file is signed by another key than the one of this account")]
    AnotherKey,
    #[error("the fingerprint is not the one that the user compared")]
    Fingerprint,
    #[error("a newer version of TSStoat made this file")]
    NewerFormat,
    #[error("the content of the file is not valid")]
    Invalid,
}

type Result<T> = std::result::Result<T, DeviceError>;

impl From<CryptoError> for DeviceError {
    fn from(error: CryptoError) -> Self {
        Self::Secure(error.into())
    }
}

/// A device of this account. The protocol has no device names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnDevice {
    pub id: DeviceId,
    pub current: bool,
    pub added_ms: u64,
}

/// Why the user removes a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    /// The user still has the device, or erased it.
    Retired,
    /// Somebody else can have its keys. The account gets a new identity key, all its
    /// other devices must be linked again, and the contacts see a key change.
    Stolen,
}

/// What a verified file holds, to show before the import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub account: AccountId,
    pub created_ms: u64,
    pub messages: usize,
    /// If this is `SelfConsistentOnly`, the interface must say that nothing proves
    /// who made the file.
    pub trust: BackupTrust,
    /// 30 digits. For a link, the user compares them on the two devices.
    pub fingerprint: String,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Data {
    #[prost(uint32, tag = "1")]
    format: u32,
    #[prost(message, repeated, tag = "2")]
    contacts: Vec<ContactData>,
    #[prost(message, repeated, tag = "3")]
    conversations: Vec<ConversationData>,
    #[prost(message, repeated, tag = "4")]
    messages: Vec<MessageData>,
    #[prost(bytes = "vec", tag = "5")]
    settings: Vec<u8>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct ContactData {
    /// Encoded `SignedIdentity`.
    #[prost(bytes = "vec", tag = "1")]
    identity: Vec<u8>,
    #[prost(uint64, tag = "2")]
    announced: u64,
    /// The user compared the safety number of this key.
    #[prost(bool, tag = "3")]
    verified: bool,
    /// Encoded `SignedIdentity` of a new key that waits for a decision.
    #[prost(bytes = "vec", tag = "4")]
    proposed: Vec<u8>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct ConversationData {
    #[prost(string, tag = "1")]
    channel: String,
    /// A `StoredConversation` in JSON.
    #[prost(bytes = "vec", tag = "2")]
    conversation: Vec<u8>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct MessageData {
    #[prost(string, tag = "1")]
    stoat_id: String,
    /// Encoded and padded `Content`.
    #[prost(bytes = "vec", tag = "2")]
    content: Vec<u8>,
}

/// The data of a file after all its checks.
struct Checked {
    contacts: Vec<KnownContact>,
    verified: Vec<(Id, [u8; 33])>,
    proposed: Vec<(Id, SignedIdentity)>,
    conversations: Vec<(Id, StoredConversation)>,
    /// Channel, record key, message.
    messages: Vec<(Id, Vec<u8>, StoredMessage)>,
    settings: Zeroizing<Vec<u8>>,
}

/// Reads the data inside a file whose signature is valid. The number is the count of
/// its messages.
pub fn check_data(bytes: &[u8]) -> Result<usize> {
    Ok(check(bytes)?.messages.len())
}

fn check(bytes: &[u8]) -> Result<Checked> {
    let invalid = |_| DeviceError::Invalid;
    let data = Data::decode(bytes).map_err(|_| DeviceError::Invalid)?;
    match data.format {
        FORMAT => {}
        0 => return Err(DeviceError::Invalid),
        _ => return Err(DeviceError::NewerFormat),
    }
    let id = |text: &str| Id::parse(text).map_err(|_| DeviceError::Invalid);
    let mut checked = Checked {
        contacts: Vec::new(),
        verified: Vec::new(),
        proposed: Vec::new(),
        conversations: Vec::new(),
        messages: Vec::new(),
        settings: Zeroizing::new(data.settings),
    };
    for contact in data.contacts {
        let identity = SignedIdentity::decode(&contact.identity).map_err(invalid)?;
        let document = IdentityDocument::decode(&identity.document).map_err(invalid)?;
        let user = id(document.account.user.as_str())?;
        if contact.verified {
            checked
                .verified
                .push((user.clone(), document.signal_identity));
        }
        if !contact.proposed.is_empty() {
            let proposed = SignedIdentity::decode(&contact.proposed).map_err(invalid)?;
            checked.proposed.push((user, proposed));
        }
        checked.contacts.push(KnownContact {
            identity,
            announced: contact.announced,
        });
    }
    for data in data.conversations {
        let mut conversation: StoredConversation =
            from_json(&data.conversation).map_err(|_| DeviceError::Invalid)?;
        conversation.move_to_new_device();
        checked
            .conversations
            .push((id(&data.channel)?, conversation));
    }
    for message in data.messages {
        let content = Content::decode_padded(&message.content).map_err(invalid)?;
        let (channel, author) = (
            id(content.channel.as_str())?,
            id(content.sender.user.as_str())?,
        );
        let key = message_key(&channel, &author, content.logical_id);
        let stored = StoredMessage {
            stoat_id: Some(id(&message.stoat_id)?),
            content: Zeroizing::new(message.content),
        };
        checked.messages.push((channel, key, stored));
    }
    Ok(checked)
}

impl Checked {
    fn save(&self, batch: &mut Batch) -> std::result::Result<(), SecureError> {
        for (user, key) in &self.verified {
            batch.put(VERIFIED_KEYS, user.as_str().as_bytes(), key);
        }
        for (user, proposed) in &self.proposed {
            batch.put(PROPOSED_KEYS, user.as_str().as_bytes(), &proposed.encode());
        }
        put_conversations(batch, &self.conversations)?;
        for (channel, key, message) in &self.messages {
            put_message(batch, channel, key, message)?;
        }
        Ok(())
    }
}

impl StoredConversation {
    /// The new device has no session and no offer. An encrypted conversation stays
    /// encrypted: it waits for a new key exchange (I3).
    fn move_to_new_device(&mut self) {
        self.own_offer = None;
        match self.state {
            State::Encrypted { .. } => self.notice(Event::NoUsableSession),
            State::OfferSent { .. } | State::OfferReceived { .. } => {
                self.notice(Event::OfferDropped);
            }
            State::Plain | State::KeyChanged | State::NeedsRekey => {}
        }
        if self.state == State::Plain {
            // The group starts again when each member sent an offer to this device.
            self.group.activated.clear();
        }
    }
}

impl Secure {
    pub fn devices(&self) -> Result<Vec<OwnDevice>> {
        let own = self.device_id()?;
        let devices = self.engine.own_identity()?.devices;
        Ok(devices
            .iter()
            .map(|device| OwnDevice {
                id: device.id,
                current: device.id == own,
                added_ms: device.added_ms,
            })
            .collect())
    }

    /// Removes another device of the account. The contacts learn it with the next
    /// message. Nothing is sent now.
    pub fn revoke_device(&mut self, device: DeviceId, why: Removal, now: u64) -> Result<()> {
        let is_other = |d: &OwnDevice| d.id == device && !d.current;
        if !self.devices()?.iter().any(is_other) {
            return Err(CryptoError::UnknownDevice.into());
        }
        match why {
            Removal::Retired => self.remove_device(device, now)?,
            Removal::Stolen => self.reset_identity(now)?,
        }
        Ok(())
    }

    /// On the old device: adds a device and makes the file that the user carries to
    /// it. `recipient` is the text that the new device shows. Also gives the
    /// fingerprint to compare.
    pub fn create_link_package(
        &mut self,
        recipient: &str,
        settings: &[u8],
        now: u64,
    ) -> Result<(Vec<u8>, String)> {
        let data = self.export_data(settings)?;
        let package = self.link_device(recipient, &data, now)?;
        Ok((package, self.engine.account_fingerprint()?))
    }

    /// Makes a backup file. A weak passphrase is refused.
    pub fn export_backup(
        &self,
        passphrase: &SecretString,
        work: WorkFactor,
        settings: &[u8],
        now: u64,
    ) -> Result<Vec<u8>> {
        let data = self.export_data(settings)?;
        Ok(self.engine.export_backup(&data, passphrase, work, now)?)
    }

    /// True while this device never published an offer, an acceptance or a message, so
    /// nobody knows its keys. An import can then replace them.
    pub fn is_unused(&self) -> Result<bool> {
        let used = self.engine.has_made_offers()?
            // Another device made these keys.
            || self.devices()?.len() > 1
            // An acceptance always changes the state, and it never becomes the same
            // state again.
            || self.load_all()?.iter().any(|(_, stored)| {
                let clear = matches!(stored.state, State::Plain | State::OfferReceived { .. });
                !clear || stored.ended || !stored.periods.is_empty()
            })
            || !self
                .database
                .run(|db| Ok(db.scan(MESSAGES)?))
                .map_err(SecureError::from)?
                .is_empty();
        Ok(!used)
    }

    /// Replaces the keys of a new installation with a backup. It gets a new device ID,
    /// and every encrypted conversation needs a new key exchange. The old devices are
    /// removed from the account, unless the user says that they still exist. Gives
    /// back the settings.
    pub fn import_backup(
        &mut self,
        file: &[u8],
        passphrase: &SecretString,
        keep_devices: bool,
        now: u64,
    ) -> Result<Zeroizing<Vec<u8>>> {
        let opened = open_backup(file, passphrase, None, now)?;
        self.install(opened, now, |opened| opened.restore(keep_devices, now))
    }

    /// On the new device, after the user compared `fingerprint` with the old device.
    /// Gives back the settings.
    pub fn finish_device_link(
        &mut self,
        request: &LinkRequest,
        file: &[u8],
        fingerprint: &str,
        now: u64,
    ) -> Result<Zeroizing<Vec<u8>>> {
        let opened = request.open(file, now)?;
        if opened.fingerprint()? != fingerprint {
            return Err(DeviceError::Fingerprint);
        }
        self.install(opened, now, |opened| opened.link(now))
    }

    /// Replaces everything in one batch, or nothing. The old engine goes away with
    /// `self`, so it cannot write its records later.
    fn install(
        &mut self,
        opened: OpenedArchive,
        now: u64,
        open: impl FnOnce(OpenedArchive) -> tss_crypto::Result<(Engine, Vec<Change>)>,
    ) -> Result<Zeroizing<Vec<u8>>> {
        if opened.account() != &self.engine.own_identity()?.account {
            return Err(DeviceError::AnotherAccount);
        }
        if !self.is_unused()? {
            return Err(DeviceError::InUse);
        }
        let data = check(opened.app_data())?;
        let (mut engine, first) = open(opened)?;
        // The changes are in the batch below. An error drops this engine.
        engine.commit();
        engine
            .transact(
                |engine| engine.import_contacts(&data.contacts, now),
                |(), contacts| {
                    let mut batch = Batch::new();
                    // Before the new records: they can have the same keys.
                    self.erase(&mut batch)?;
                    add_changes(&mut batch, &first);
                    add_changes(&mut batch, contacts);
                    data.save(&mut batch)?;
                    Ok(self.database.run(|db| Ok(db.commit(&batch)?))?)
                },
            )
            .map_err(|error| match error {
                TransactError::Crypto(error) => SecureError::from(error),
                TransactError::Storage(error) => error,
            })?;
        self.engine = engine;
        Ok(data.settings)
    }

    fn erase(&self, batch: &mut Batch) -> std::result::Result<(), SecureError> {
        let own = [
            CONVERSATIONS,
            MESSAGES,
            READ,
            OFFERS,
            PROPOSED_KEYS,
            VERIFIED_KEYS,
            OUTGOING,
        ];
        for space in Engine::SPACES.map(Space::new).into_iter().chain(own) {
            for entry in self.database.run(|db| Ok(db.scan(space)?))? {
                batch.delete(space, &entry?.key);
            }
        }
        Ok(())
    }

    /// A message that still waits in the outbox is not in the data: only this
    /// installation can send it.
    fn export_data(&self, settings: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let mut data = Data {
            format: FORMAT,
            contacts: Vec::new(),
            conversations: Vec::new(),
            messages: Vec::new(),
            settings: settings.to_vec(),
        };
        for contact in self.engine.contacts()? {
            let document = IdentityDocument::decode(&contact.identity.document)
                .map_err(|_| SecureError::Damaged)?;
            let user = local_id(&document.account.user)?;
            let verified = self
                .database
                .run(|db| Ok(db.get(VERIFIED_KEYS, user.as_str().as_bytes())?));
            let verified = verified.map_err(SecureError::from)?;
            data.contacts.push(ContactData {
                identity: contact.identity.encode(),
                announced: contact.announced,
                verified: verified.is_some_and(|key| key[..] == document.signal_identity),
                proposed: self
                    .proposed_key(&user)?
                    .map(|proposed| proposed.encode())
                    .unwrap_or_default(),
            });
        }
        for (channel, stored) in self.load_all()? {
            data.conversations.push(ConversationData {
                channel: channel.as_str().to_owned(),
                conversation: to_json(&stored)?.to_vec(),
            });
        }
        let messages = self.database.run(|db| Ok(db.scan(MESSAGES)?));
        for entry in messages.map_err(SecureError::from)? {
            let stored: StoredMessage = from_json(&entry.map_err(SecureError::from)?.value)?;
            if let Some(stoat_id) = &stored.stoat_id {
                data.messages.push(MessageData {
                    stoat_id: stoat_id.as_str().to_owned(),
                    content: stored.content.to_vec(),
                });
            }
        }
        Ok(Zeroizing::new(data.encode_to_vec()))
    }
}

fn summary(opened: &OpenedArchive) -> Result<Summary> {
    Ok(Summary {
        account: opened.account().clone(),
        created_ms: opened.created_ms(),
        messages: check_data(opened.app_data())?,
        trust: opened.trust,
        fingerprint: opened.fingerprint()?,
    })
}

/// Opens a backup and checks it. Changes nothing. `known` is this installation. If its
/// keys are new, they say nothing about the key of the account.
pub fn inspect_backup(
    file: &[u8],
    passphrase: &SecretString,
    known: Option<&Secure>,
    now: u64,
) -> Result<Summary> {
    let mut opened = open_backup(file, passphrase, None, now)?;
    if let Some(known) = known {
        let own = known.engine.own_identity()?;
        if &own.account != opened.account() {
            return Err(DeviceError::AnotherAccount);
        }
        if own.minisign_key == opened.minisign_key() {
            opened.trust = BackupTrust::KnownKey;
        } else if !known.is_unused()? {
            return Err(DeviceError::AnotherKey);
        }
    }
    summary(&opened)
}

/// On the new device: opens a link package and checks it. Changes nothing.
pub fn inspect_link_package(request: &LinkRequest, file: &[u8], now: u64) -> Result<Summary> {
    summary(&request.open(file, now)?)
}
