use std::collections::BTreeMap;

use libsignal_protocol::{Fingerprint, IdentityKey, IdentityKeyPair, ScannableFingerprint};
use rand::{Rng as _, TryRngCore as _, rngs::OsRng};
use tss_wire::limits::MAX_CLOCK_SKEW_MS;
use tss_wire::signing;
use tss_wire::{AccountAddress, AccountId, Device, DeviceId, IdentityDocument, SignedIdentity};
use zeroize::{Zeroize as _, Zeroizing};

use crate::engine::IdentityStatus;
use crate::error::{CryptoError, Result};
use crate::minisign::{self, AccountKey};
use crate::records::{Tx, space};
use crate::stores::Address;

const FINGERPRINT_VERSION: u32 = 2;
const FINGERPRINT_ITERATIONS: u32 = 5_200;

/// The account of this device. There is one record of this type.
#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct Account {
    #[prost(bytes = "vec", tag = "1")]
    identity_pair: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    minisign_secret: Vec<u8>,
    /// Encoded `SignedIdentity`.
    #[prost(bytes = "vec", tag = "3")]
    pub signed_identity: Vec<u8>,
    #[prost(uint32, tag = "4")]
    device_id: u32,
    #[prost(uint32, tag = "5")]
    pub registration_id: u32,
    #[prost(uint32, tag = "6")]
    pub last_prekey_id: u32,
}

impl Drop for Account {
    fn drop(&mut self) {
        self.identity_pair.zeroize();
        self.minisign_secret.zeroize();
    }
}

/// A contact, or our own account for the `told` list.
#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct Peer {
    /// Encoded `SignedIdentity`. Empty for our own account.
    #[prost(bytes = "vec", tag = "1")]
    pub signed_identity: Vec<u8>,
    /// For each device, the counter of our newest document that it proved to have.
    #[prost(btree_map = "uint32, uint64", tag = "2")]
    pub told: BTreeMap<u32, u64>,
    /// Highest counter that this account announced in a message.
    #[prost(uint64, tag = "3")]
    pub announced: u64,
}

/// The private keys of an account, and the device that uses them.
pub(crate) struct AccountKeys {
    pub identity: IdentityKeyPair,
    pub minisign: AccountKey,
}

impl AccountKeys {
    pub(crate) fn generate() -> Result<Self> {
        Ok(Self {
            identity: IdentityKeyPair::generate(&mut OsRng.unwrap_err()),
            minisign: AccountKey::generate()?,
        })
    }

    pub(crate) fn from_bytes(identity: &[u8], minisign: &[u8]) -> Result<Self> {
        Ok(Self {
            identity: IdentityKeyPair::try_from(identity)
                .map_err(|_| CryptoError::Corrupt("identity key pair"))?,
            minisign: AccountKey::from_bytes(minisign)?,
        })
    }

    pub(crate) fn identity_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.identity.serialize().into_vec())
    }

    /// Signs a new document. `previous` is the last counter that was used.
    pub(crate) fn document(
        &self,
        account: &AccountId,
        devices: Vec<Device>,
        previous: u64,
        now: u64,
    ) -> Result<SignedIdentity> {
        let minisign_key = self.minisign.public()?;
        let vouch = self
            .identity
            .private_key()
            .calculate_signature(
                &signing::minisign_key_message(account, &minisign_key),
                &mut OsRng.unwrap_err(),
            )
            .map_err(|_| CryptoError::Library("identity signature"))?;
        let document = IdentityDocument {
            account: account.clone(),
            signal_identity: fixed(&self.identity.identity_key().serialize(), "identity key")?,
            minisign_key,
            minisign_key_signature: fixed(&vouch, "minisign key signature")?,
            devices,
            // Stays increasing after the restoration of an old backup.
            counter: previous.saturating_add(1).max(now),
            created_ms: now,
        }
        .encode();
        Ok(SignedIdentity {
            signature: self.minisign.sign(signing::IDENTITY, &document)?,
            minisign_key,
            document,
        })
    }
}

impl Account {
    pub(crate) fn new(
        keys: &AccountKeys,
        identity: &SignedIdentity,
        device: &Device,
        last_prekey_id: u32,
    ) -> Self {
        Self {
            identity_pair: keys.identity_bytes().to_vec(),
            minisign_secret: keys.minisign.to_bytes().to_vec(),
            signed_identity: identity.encode(),
            device_id: device.id.into(),
            registration_id: device.registration_id,
            last_prekey_id,
        }
    }

    pub(crate) fn load(tx: &Tx<'_>) -> Result<Self> {
        tx.get_message(space::ACCOUNT, b"")?
            .ok_or(CryptoError::Corrupt("account"))
    }

    pub(crate) fn save(&self, tx: &Tx<'_>) {
        tx.put_message(space::ACCOUNT, b"", self);
    }

    pub(crate) fn identity_pair(&self) -> Result<IdentityKeyPair> {
        IdentityKeyPair::try_from(self.identity_pair.as_slice())
            .map_err(|_| CryptoError::Corrupt("identity key pair"))
    }

    pub(crate) fn keys(&self) -> Result<AccountKeys> {
        AccountKeys::from_bytes(&self.identity_pair, &self.minisign_secret)
    }

    pub(crate) fn identity(&self) -> Result<(SignedIdentity, IdentityDocument)> {
        stored_identity(&self.signed_identity)
    }

    pub(crate) fn device(&self) -> Result<DeviceId> {
        self.device_id
            .try_into()
            .map_err(|_| CryptoError::Corrupt("device ID"))
    }

    /// 1 to 2^24 - 1, as in other libsignal clients.
    pub(crate) fn next_prekey_id(&mut self) -> u32 {
        self.last_prekey_id = self.last_prekey_id % 0xff_ffff + 1;
        self.last_prekey_id
    }
}

/// A random device that is not in `taken`.
pub(crate) fn new_device(taken: &[Device], now: u64) -> Device {
    let mut rng = OsRng.unwrap_err();
    loop {
        if let Ok(id) = DeviceId::try_from(rng.random_range(1..=127u32))
            && taken.iter().all(|d| d.id != id)
        {
            return Device {
                id,
                registration_id: rng.random_range(1..=16_380),
                added_ms: now,
            };
        }
    }
}

fn stored_identity(bytes: &[u8]) -> Result<(SignedIdentity, IdentityDocument)> {
    let corrupt = |_| CryptoError::Corrupt("identity document");
    let signed = SignedIdentity::decode(bytes).map_err(corrupt)?;
    let document = IdentityDocument::decode(&signed.document).map_err(corrupt)?;
    Ok((signed, document))
}

/// The stored identity of an account, ours included.
pub(crate) fn pinned(
    tx: &Tx<'_>,
    account: AccountAddress,
) -> Result<Option<(SignedIdentity, IdentityDocument)>> {
    let own = Account::load(tx)?.identity()?;
    if own.1.account.address() == account {
        return Ok(Some(own));
    }
    match tx.get_message::<Peer>(space::PEER, &account.0)? {
        Some(peer) if !peer.signed_identity.is_empty() => {
            stored_identity(&peer.signed_identity).map(Some)
        }
        _ => Ok(None),
    }
}

/// Steps 1 to 6 of PROTOCOL.md, section 2.
pub(crate) fn verify(
    signed: &SignedIdentity,
    owner: &AccountId,
    now: u64,
) -> Result<IdentityDocument> {
    minisign::verify(
        &signed.minisign_key,
        signing::IDENTITY,
        &signed.document,
        &signed.signature,
    )?;
    let document = IdentityDocument::decode(&signed.document)?;
    if document.minisign_key != signed.minisign_key {
        return Err(CryptoError::Signature("minisign key"));
    }
    let vouched = IdentityKey::decode(&document.signal_identity)
        .map_err(|_| CryptoError::Signature("identity key"))?
        .public_key()
        .verify_signature(
            &signing::minisign_key_message(&document.account, &document.minisign_key),
            &document.minisign_key_signature,
        );
    if !vouched {
        return Err(CryptoError::Signature(signing::MINISIGN_KEY));
    }
    if &document.account != owner {
        return Err(CryptoError::Context("identity owner"));
    }
    if document.counter > now.saturating_add(MAX_CLOCK_SKEW_MS) {
        return Err(CryptoError::Context("identity date"));
    }
    Ok(document)
}

/// Step 7 of PROTOCOL.md, section 2: compares a verified document with the
/// stored one.
pub(crate) fn compare(tx: &Tx<'_>, document: &IdentityDocument) -> Result<IdentityStatus> {
    let Some((_, known)) = pinned(tx, document.account.address())? else {
        return Ok(IdentityStatus::New);
    };
    if known.signal_identity != document.signal_identity
        || known.minisign_key != document.minisign_key
    {
        return Ok(IdentityStatus::KeyChanged);
    }
    // Compare the documents, not the signatures: signing is randomised.
    if known == *document {
        return Ok(IdentityStatus::Unchanged);
    }
    if document.counter <= known.counter {
        return Err(CryptoError::StaleIdentity);
    }
    let missing = |from: &IdentityDocument, other: &IdentityDocument| {
        from.devices
            .iter()
            .filter(|d| other.device(d.id).map(|o| o.registration_id) != Some(d.registration_id))
            .map(|d| d.id)
            .collect()
    };
    Ok(IdentityStatus::Updated {
        added: missing(document, &known),
        removed: missing(&known, document),
    })
}

/// Compares, then stores a new or updated document. A key change is an error.
pub(crate) fn learn(
    tx: &Tx<'_>,
    signed: &SignedIdentity,
    document: &IdentityDocument,
) -> Result<IdentityStatus> {
    let status = compare(tx, document)?;
    match &status {
        IdentityStatus::Unchanged => {}
        IdentityStatus::KeyChanged => {
            return Err(CryptoError::KeyChanged(Box::new(signed.clone())));
        }
        IdentityStatus::New => store(tx, signed, document)?,
        IdentityStatus::Updated { removed, .. } => {
            let account = document.account.address();
            for &device in removed {
                forget_device(tx, Address { account, device })?;
            }
            store(tx, signed, document)?;
        }
    }
    Ok(status)
}

/// Stores a document without any comparison.
pub(crate) fn store(
    tx: &Tx<'_>,
    signed: &SignedIdentity,
    document: &IdentityDocument,
) -> Result<()> {
    let address = document.account.address();
    let mut account = Account::load(tx)?;
    if account.identity()?.1.account == document.account {
        if document.device(account.device()?).is_none() {
            // Another device of the account removed this one.
            return Err(CryptoError::UnknownDevice);
        }
        account.signed_identity = signed.encode();
        account.save(tx);
        return Ok(());
    }
    let mut peer: Peer = tx.get_message(space::PEER, &address.0)?.unwrap_or_default();
    peer.signed_identity = signed.encode();
    tx.put_message(space::PEER, &address.0, &peer);
    Ok(())
}

/// Deletes the sessions, the Sender Keys and the `told` entry of a device.
pub(crate) fn forget_device(tx: &Tx<'_>, address: Address) -> Result<()> {
    let key = address.key();
    tx.delete(space::SESSION, &key);
    tx.delete_prefix(space::SENDER_KEY, &key);
    tx.delete_prefix(space::SENDER_KEY_INFO, &key);
    if let Some(mut peer) = tx.get_message::<Peer>(space::PEER, &address.account.0)? {
        peer.told.remove(&address.device.into());
        tx.put_message(space::PEER, &address.account.0, &peer);
    }
    Ok(())
}

pub(crate) fn told(tx: &Tx<'_>, address: Address) -> Result<u64> {
    let peer = tx.get_message::<Peer>(space::PEER, &address.account.0)?;
    Ok(peer
        .and_then(|p| p.told.get(&address.device.into()).copied())
        .unwrap_or(0))
}

/// Records the counters in a message from `sender`: which document of ours it
/// has, and which document of its own account is current.
pub(crate) fn note_counters(
    tx: &Tx<'_>,
    sender: Address,
    known: u64,
    announced: u64,
    now: u64,
) -> Result<()> {
    if announced > now.saturating_add(MAX_CLOCK_SKEW_MS) {
        return Err(CryptoError::Context("identity date"));
    }
    let own = Account::load(tx)?.identity()?.1.counter;
    let old: Peer = tx
        .get_message(space::PEER, &sender.account.0)?
        .unwrap_or_default();
    let mut peer = old.clone();
    let told = peer.told.entry(sender.device.into()).or_default();
    *told = known.min(own).max(*told);
    peer.announced = peer.announced.max(announced);
    if peer != old {
        tx.put_message(space::PEER, &sender.account.0, &peer);
    }
    Ok(())
}

/// Refuses to encrypt with a document that its owner has replaced.
pub(crate) fn require_current(tx: &Tx<'_>, document: &IdentityDocument) -> Result<()> {
    let peer: Option<Peer> = tx.get_message(space::PEER, &document.account.address().0)?;
    if peer.is_some_and(|p| p.announced > document.counter) {
        return Err(CryptoError::OutdatedIdentity(document.account.user.clone()));
    }
    Ok(())
}

/// What two people compare to check that no one is between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafetyNumber {
    /// 60 digits, the same on both sides.
    pub digits: String,
    /// Bytes for the QR code.
    pub qr: Vec<u8>,
}

impl SafetyNumber {
    pub(crate) fn new(local: &IdentityDocument, remote: &IdentityDocument) -> Result<Self> {
        let key = |d: &IdentityDocument| {
            IdentityKey::decode(&d.signal_identity).map_err(|_| CryptoError::Corrupt("identity"))
        };
        let id = |a: &AccountId| format!("{}/{}", a.instance, a.user);
        let fingerprint = Fingerprint::new(
            FINGERPRINT_VERSION,
            FINGERPRINT_ITERATIONS,
            id(&local.account).as_bytes(),
            &key(local)?,
            id(&remote.account).as_bytes(),
            &key(remote)?,
        )?;
        Ok(Self {
            digits: fingerprint.display_string()?,
            qr: fingerprint.scannable.serialize()?,
        })
    }

    /// Compares with the bytes read from the QR code of the other person.
    /// An error means that these bytes are not a safety number.
    pub fn matches(&self, scanned: &[u8]) -> Result<bool> {
        Ok(ScannableFingerprint::deserialize(&self.qr)?.compare(scanned)?)
    }
}

/// 30 digits that identify one account, to compare two of its devices.
pub(crate) fn account_fingerprint(document: &IdentityDocument) -> Result<String> {
    let mut digits = SafetyNumber::new(document, document)?.digits;
    digits.truncate(30);
    Ok(digits)
}

fn fixed<const N: usize>(bytes: &[u8], what: &'static str) -> Result<[u8; N]> {
    bytes.try_into().map_err(|_| CryptoError::Library(what))
}
