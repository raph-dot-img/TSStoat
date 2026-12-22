use std::time::{Duration, SystemTime};

use futures_executor::block_on;
use libsignal_protocol::{
    CiphertextMessage, PreKeySignalMessage, SessionStore as _, SessionUsabilityRequirements,
    SignalMessage, message_decrypt, message_encrypt,
};
use rand::{TryRngCore as _, rngs::OsRng};
use thiserror::Error;
use tss_wire::{AccountId, DeviceCiphertext, DeviceId, IdentityDocument, SignedIdentity, StoatId};
use zeroize::Zeroizing;

use crate::error::{CryptoError, Result};
use crate::identity::{self, Account, AccountKeys, SafetyNumber};
use crate::records::{Change, Changes, Record, Records, Tx, space};
use crate::stores::{Address, Stores, Trust};

mod groups;
mod messages;
mod offers;

pub use groups::GroupMember;
pub use messages::{DirectReceived, Draft, GroupReceived, Received, SealedOutbound};
pub(crate) use offers::{LINK_CHANNEL, make_offer};
pub use offers::{OfferInfo, OfferScope, SealedOffer};

/// How a verified identity document compares with the stored one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityStatus {
    /// First contact: trust on first use.
    New,
    Unchanged,
    Updated {
        added: Vec<DeviceId>,
        removed: Vec<DeviceId>,
    },
    KeyChanged,
}

/// The result of an operation, with the records to save before the commit.
#[derive(Debug)]
#[must_use = "save the changes, then call `commit` or `rollback`"]
pub struct Staged<T> {
    pub value: T,
    pub changes: Vec<Change>,
}

#[derive(Debug, Error)]
pub enum TransactError<E> {
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    /// The records were not saved, and the engine is back in its old state.
    #[error("the records were not saved")]
    Storage(E),
}

/// Keys, sessions, prekeys and Sender Keys of one device.
pub struct Engine {
    records: Records,
    pending: Option<Changes>,
}

/// The stored key of a contact.
#[derive(Clone, Debug)]
pub struct KnownContact {
    pub identity: SignedIdentity,
    /// Highest counter that the contact announced. It can be newer than `identity`.
    pub announced: u64,
}

impl Engine {
    /// Names of the record groups in [`Change::space`] and [`Record::space`].
    pub const SPACES: [&'static str; space::ALL.len()] = space::ALL;

    /// Makes the keys of an account that never used TSStoat. This takes a few
    /// hundred milliseconds.
    pub fn create(account: &AccountId, now: u64) -> Result<(Self, Vec<Change>)> {
        let keys = AccountKeys::generate()?;
        let device = identity::new_device(&[], now);
        let signed = keys.document(account, vec![device], 0, now)?;
        Self::empty(|tx| {
            Account::new(&keys, &signed, &device, 0).save(tx);
            Ok(())
        })
    }

    /// An engine with no record except those that `fill` writes. They are pending.
    pub(crate) fn empty(fill: impl FnOnce(&Tx<'_>) -> Result<()>) -> Result<(Self, Vec<Change>)> {
        let mut engine = Self {
            records: Records::default(),
            pending: None,
        };
        let staged = engine.stage(fill)?;
        Ok((engine, staged.changes))
    }

    /// Loads the records that earlier operations returned.
    pub fn open(records: impl IntoIterator<Item = Record>) -> Result<Self> {
        let engine = Self {
            records: Records::load(records)?,
            pending: None,
        };
        engine.own_identity()?;
        Ok(engine)
    }

    /// Makes all the records pending again, as the first save of a new engine.
    pub(crate) fn into_first_save(self) -> Result<(Self, Vec<Change>)> {
        let records = self.records.into_changes();
        Self::empty(|tx| {
            for ((space, key), value) in records {
                if let Some(value) = value {
                    tx.put(space, &key, value.to_vec());
                }
            }
            Ok(())
        })
    }

    pub(crate) fn view<T>(&self, read: impl FnOnce(&Tx<'_>) -> Result<T>) -> Result<T> {
        read(&Tx::new(&self.records))
    }

    /// Runs an operation. If it fails, nothing changes.
    pub(crate) fn stage<T>(
        &mut self,
        operation: impl FnOnce(&Tx<'_>) -> Result<T>,
    ) -> Result<Staged<T>> {
        if self.pending.is_some() {
            return Err(CryptoError::Pending);
        }
        let tx = Tx::new(&self.records);
        let value = operation(&tx)?;
        let pending = tx.into_changes();
        let changes = pending
            .iter()
            .map(|((space, key), value)| Change {
                space,
                key: key.clone(),
                value: value.clone(),
            })
            .collect::<Vec<_>>();
        if !changes.is_empty() {
            self.pending = Some(pending);
        }
        Ok(Staged { value, changes })
    }

    /// Call this once the changes are saved.
    pub fn commit(&mut self) {
        if let Some(changes) = self.pending.take() {
            self.records.apply(changes);
        }
    }

    /// Call this if the changes were not saved. The result of the operation must
    /// not leave the process: the next operation would use the same keys.
    pub fn rollback(&mut self) {
        self.pending = None;
    }

    /// Runs an operation, saves its changes with `save`, then commits. If `save`
    /// fails, rolls back and gives no result.
    pub fn transact<T, E>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<Staged<T>>,
        save: impl FnOnce(&T, &[Change]) -> std::result::Result<(), E>,
    ) -> std::result::Result<T, TransactError<E>> {
        if self.pending.is_some() {
            return Err(CryptoError::Pending.into());
        }
        let staged = match operation(self) {
            Ok(staged) => staged,
            Err(error) => {
                // `operation` can stage something, then fail.
                self.rollback();
                return Err(error.into());
            }
        };
        match save(&staged.value, &staged.changes) {
            Ok(()) => {
                self.commit();
                Ok(staged.value)
            }
            Err(error) => {
                self.rollback();
                Err(TransactError::Storage(error))
            }
        }
    }

    pub fn own_identity(&self) -> Result<IdentityDocument> {
        self.view(|tx| Ok(Account::load(tx)?.identity()?.1))
    }

    pub fn device_id(&self) -> Result<DeviceId> {
        self.view(|tx| Account::load(tx)?.device())
    }

    /// 30 digits to compare two devices of the account after a link.
    pub fn account_fingerprint(&self) -> Result<String> {
        identity::account_fingerprint(&self.own_identity()?)
    }

    /// The stored identity document of a contact.
    pub fn contact(&self, user: &StoatId) -> Result<Option<IdentityDocument>> {
        self.view(|tx| Ok(identity::pinned(tx, peer_id(tx, user)?.address())?.map(|p| p.1)))
    }

    /// Whether this device ever made an offer or a link package. This stays true after
    /// their expiry.
    pub fn has_made_offers(&self) -> Result<bool> {
        self.view(|tx| Ok(Account::load(tx)?.last_prekey_id != 0))
    }

    /// The keys of all the contacts, for a backup or a new device.
    pub fn contacts(&self) -> Result<Vec<KnownContact>> {
        self.view(|tx| {
            let mut contacts = Vec::new();
            for key in tx.keys(space::PEER, b"") {
                let peer = tx.get_message::<identity::Peer>(space::PEER, &key)?;
                if let Some(peer) = peer.filter(|p| !p.signed_identity.is_empty()) {
                    contacts.push(KnownContact {
                        identity: SignedIdentity::decode(&peer.signed_identity)
                            .map_err(|_| CryptoError::Corrupt("contact"))?,
                        announced: peer.announced,
                    });
                }
            }
            Ok(contacts)
        })
    }

    /// Stores the contacts of a backup, so that a key change is still visible after
    /// a restoration (I5). There is no session with them.
    pub fn import_contacts(&mut self, contacts: &[KnownContact], now: u64) -> Result<Staged<()>> {
        self.stage(|tx| {
            let me = own_id(tx)?;
            for contact in contacts {
                let owner = IdentityDocument::decode(&contact.identity.document)?.account;
                if owner == me || owner.instance != me.instance {
                    return Err(CryptoError::Context("contact"));
                }
                let document = identity::verify(&contact.identity, &owner, now)?;
                identity::learn(tx, &contact.identity, &document)?;
                let address = owner.address().0;
                let mut peer: identity::Peer =
                    tx.get_message(space::PEER, &address)?.unwrap_or_default();
                peer.announced = peer.announced.max(contact.announced);
                tx.put_message(space::PEER, &address, &peer);
            }
            Ok(())
        })
    }

    /// The devices of a contact that can receive an encrypted message now.
    pub fn ready_devices(&self, user: &StoatId, now: u64) -> Result<Vec<DeviceId>> {
        let Some(document) = self.contact(user)? else {
            return Ok(Vec::new());
        };
        self.view(|tx| {
            let (ready, _) = messages::split_devices(tx, &document, now)?;
            Ok(ready.into_iter().map(|address| address.device).collect())
        })
    }

    pub fn safety_number(&self, user: &StoatId) -> Result<SafetyNumber> {
        let contact = self.contact(user)?.ok_or(CryptoError::UnknownContact)?;
        SafetyNumber::new(&self.own_identity()?, &contact)
    }

    /// The safety number for a key that is not confirmed yet, to show it before
    /// [`Engine::approve_key`].
    pub fn proposed_safety_number(
        &self,
        user: &StoatId,
        proposed: &SignedIdentity,
        now: u64,
    ) -> Result<SafetyNumber> {
        let owner = self.view(|tx| peer_id(tx, user))?;
        let document = identity::verify(proposed, &owner, now)?;
        SafetyNumber::new(&self.own_identity()?, &document)
    }

    /// The user confirmed the new key of a contact. Deletes the old sessions.
    pub fn approve_key(
        &mut self,
        user: &StoatId,
        proposed: &SignedIdentity,
        now: u64,
    ) -> Result<Staged<()>> {
        self.stage(|tx| {
            let owner = peer_id(tx, user)?;
            let document = identity::verify(proposed, &owner, now)?;
            let address = owner.address();
            if owner == own_id(tx)? {
                return Err(CryptoError::Context("own account"));
            }
            // The document can be old: only a different key is a key change.
            if identity::compare(tx, &document)? != IdentityStatus::KeyChanged {
                return identity::learn(tx, proposed, &document).map(drop);
            }
            tx.delete(space::PEER, &address.0);
            tx.delete_prefix(space::SESSION, &address.0);
            tx.delete_prefix(space::SENDER_KEY, &address.0);
            tx.delete_prefix(space::SENDER_KEY_INFO, &address.0);
            identity::store(tx, proposed, &document)
        })
    }

    /// Removes another device of this account that is lost, but not stolen. A
    /// thief knows the identity key: in that case, call [`Engine::reset_identity`].
    pub fn remove_device(&mut self, device: DeviceId, now: u64) -> Result<Staged<()>> {
        self.stage(|tx| {
            let account = Account::load(tx)?;
            let (_, document) = account.identity()?;
            if device == account.device()? || document.device(device).is_none() {
                return Err(CryptoError::UnknownDevice);
            }
            let mut devices = document.devices.clone();
            devices.retain(|d| d.id != device);
            let signed =
                account
                    .keys()?
                    .document(&document.account, devices, document.counter, now)?;
            identity::learn(tx, &signed, &IdentityDocument::decode(&signed.document)?)?;
            Ok(())
        })
    }

    /// Replaces the keys of the account and forgets the other devices. The stored
    /// contacts stay, but every session must be made again, and the contacts see
    /// a key change. This also repairs an account that was made while the clock was
    /// far ahead: the contacts refuse its identity document.
    pub fn reset_identity(&mut self, now: u64) -> Result<Staged<()>> {
        self.stage(|tx| {
            let old = Account::load(tx)?;
            let (_, document) = old.identity()?;
            let keys = AccountKeys::generate()?;
            let device = identity::new_device(&document.devices, now);
            // A new key starts a new sequence of counters.
            let signed = keys.document(&document.account, vec![device], 0, now)?;
            for group in space::ALL {
                if group != space::PEER && group != space::USED_OFFER {
                    tx.delete_prefix(group, b"");
                }
            }
            tx.delete(space::PEER, &document.account.address().0);
            for key in tx.keys(space::PEER, b"") {
                if let Some(mut peer) = tx.get_message::<identity::Peer>(space::PEER, &key)? {
                    peer.told.clear();
                    tx.put_message(space::PEER, &key, &peer);
                }
            }
            Account::new(&keys, &signed, &device, old.last_prekey_id).save(tx);
            Ok(())
        })
    }
}

fn own_id(tx: &Tx<'_>) -> Result<AccountId> {
    Ok(Account::load(tx)?.identity()?.1.account)
}

/// A user on the same instance as this account.
fn peer_id(tx: &Tx<'_>, user: &StoatId) -> Result<AccountId> {
    Ok(AccountId {
        instance: own_id(tx)?.instance,
        user: user.clone(),
    })
}

fn own_address(tx: &Tx<'_>) -> Result<Address> {
    let account = Account::load(tx)?;
    Ok(Address {
        account: account.identity()?.1.account.address(),
        device: account.device()?,
    })
}

pub(crate) fn time(ms: u64) -> SystemTime {
    // Far enough in the future for any date, and safe to add to the epoch.
    SystemTime::UNIX_EPOCH + Duration::from_millis(ms.min(1 << 53))
}

/// Whether this device can encrypt for `address` now.
fn has_session(tx: &Tx<'_>, address: Address, now: u64) -> Result<bool> {
    session_meets(tx, address, now, SessionUsabilityRequirements::NotStale)
}

fn session_meets(
    tx: &Tx<'_>,
    address: Address,
    now: u64,
    needs: SessionUsabilityRequirements,
) -> Result<bool> {
    let stores = Stores::new(tx);
    match block_on(stores.load_session(&address.to_signal()?))? {
        Some(record) => Ok(record.has_usable_sender_chain(time(now), needs)?),
        None => Ok(false),
    }
}

/// Refuses a session without PQXDH or without the post-quantum ratchet.
fn require_post_quantum(tx: &Tx<'_>, address: Address, now: u64) -> Result<()> {
    let needs =
        SessionUsabilityRequirements::EstablishedWithPqxdh | SessionUsabilityRequirements::Spqr;
    if session_meets(tx, address, now, needs)? {
        Ok(())
    } else {
        Err(CryptoError::NotPostQuantum)
    }
}

fn encrypt_for(tx: &Tx<'_>, to: Address, content: &[u8], now: u64) -> Result<DeviceCiphertext> {
    require_post_quantum(tx, to, now)?;
    let stores = Stores::new(tx);
    let message = block_on(message_encrypt(
        content,
        &to.to_signal()?,
        &own_address(tx)?.to_signal()?,
        &mut { stores },
        &mut { stores },
        time(now),
        &mut OsRng.unwrap_err(),
    ))?;
    let prekey = match &message {
        CiphertextMessage::PreKeySignalMessage(_) => true,
        CiphertextMessage::SignalMessage(_) => false,
        _ => return Err(CryptoError::Library("unexpected ciphertext type")),
    };
    Ok(DeviceCiphertext {
        account: to.account,
        device: to.device,
        prekey,
        ciphertext: message.serialize().to_vec(),
    })
}

fn decrypt_from(
    tx: &Tx<'_>,
    from: Address,
    message: &DeviceCiphertext,
    trust: Trust,
    now: u64,
) -> Result<Zeroizing<Vec<u8>>> {
    let bytes = message.ciphertext.as_slice();
    let parsed = if message.prekey {
        PreKeySignalMessage::try_from(bytes).map(CiphertextMessage::PreKeySignalMessage)
    } else {
        SignalMessage::try_from(bytes).map(CiphertextMessage::SignalMessage)
    }
    .map_err(|_| CryptoError::Undecryptable)?;
    let base_key = active_base_key(tx, from)?;
    let stores = Stores {
        tx,
        trust,
        sender: Some(from),
    };
    let content = block_on(message_decrypt(
        &parsed,
        &from.to_signal()?,
        &own_address(tx)?.to_signal()?,
        &mut { stores },
        &mut { stores },
        &mut { stores },
        &stores,
        &mut { stores },
        &mut OsRng.unwrap_err(),
    ))
    .map(Zeroizing::new)
    .map_err(CryptoError::from_received)?;
    // libsignal can have archived the active session, to end a disagreement about
    // which session is active. Then there is nothing to check.
    if session_meets(tx, from, now, SessionUsabilityRequirements::empty())? {
        require_post_quantum(tx, from, now)?;
    }
    if active_base_key(tx, from)? != base_key {
        groups::resend_key_to(tx, from)?;
    }
    Ok(content)
}

/// Stops the use of the active session with a device, if it is one of `sessions`. Late
/// messages of that session are still readable.
fn archive_session(tx: &Tx<'_>, address: Address, sessions: &[Vec<u8>]) -> Result<()> {
    if active_base_key(tx, address)?.is_none_or(|key| !sessions.contains(&key)) {
        return Ok(());
    }
    let address = address.to_signal()?;
    let mut stores = Stores::new(tx);
    if let Some(mut record) = block_on(stores.load_session(&address))? {
        record.archive_current_state()?;
        block_on(stores.store_session(&address, &record))?;
    }
    Ok(())
}

/// Identifies the active session with a device.
fn active_base_key(tx: &Tx<'_>, address: Address) -> Result<Option<Vec<u8>>> {
    let record = block_on(Stores::new(tx).load_session(&address.to_signal()?))?;
    Ok(record.and_then(|r| r.alice_base_key().ok().map(<[u8]>::to_vec)))
}
