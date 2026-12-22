//! Backups and device links (PROTOCOL.md, section 9).

use std::fmt;
use std::io::{Read as _, Write as _};
use std::iter;

use age::{Decryptor, Encryptor, pq};
use secrecy::SecretString;
use tss_wire::limits::{MAX_ARCHIVE, MAX_DEVICES};
use tss_wire::{
    AccountArchive, AccountId, IdentityDocument, LinkInfo, SignedArchive, SignedOffer, StoatId,
    signing,
};
use zeroize::Zeroizing;

use crate::engine::{Engine, LINK_CHANNEL, Staged, make_offer};
use crate::error::{CryptoError, Result};
use crate::identity::{self, Account, AccountKeys};
use crate::minisign::{self, PublicKeyBytes};
use crate::passphrase::{self, PassphraseError, WeakPassphrase, WorkFactor};
use crate::records::{Change, Tx};

/// What the signature of an archive proves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupTrust {
    /// Signed by the key that the caller already knew for this account.
    KnownKey,
    /// Signed by the key inside the file. This proves only that the file is
    /// consistent, and the interface must say so (SPEC 7.8).
    SelfConsistentOnly,
}

/// A verified archive. It holds the private keys of the account.
pub struct OpenedArchive {
    archive: AccountArchive,
    document: IdentityDocument,
    keys: AccountKeys,
    pub trust: BackupTrust,
}

impl fmt::Debug for OpenedArchive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedArchive")
            .field("trust", &self.trust)
            .finish_non_exhaustive()
    }
}

fn seal_archive(
    tx: &Tx<'_>,
    context: &str,
    app_data: &[u8],
    link: Option<LinkInfo>,
    now: u64,
) -> Result<Zeroizing<Vec<u8>>> {
    let account = Account::load(tx)?;
    let keys = account.keys()?;
    let payload = AccountArchive {
        created_ms: now,
        signal_identity_pair: keys.identity_bytes(),
        minisign_secret: keys.minisign.to_bytes(),
        identity: account.identity()?.0,
        app_data: Zeroizing::new(app_data.to_vec()),
        link,
    }
    .encode()?;
    Ok(SignedArchive {
        signature: keys.minisign.sign(context, &payload)?,
        minisign_key: keys.minisign.public()?,
        payload,
    }
    .encode()?)
}

/// Verifies everything in an archive.
fn verify_archive(
    bytes: &[u8],
    context: &'static str,
    known_key: Option<&PublicKeyBytes>,
    now: u64,
) -> Result<OpenedArchive> {
    let signed = SignedArchive::decode(bytes)?;
    if known_key.is_some_and(|known| known != &signed.minisign_key) {
        return Err(CryptoError::Signature(
            "the archive has another account key",
        ));
    }
    minisign::verify(
        &signed.minisign_key,
        context,
        &signed.payload,
        &signed.signature,
    )?;
    let archive = AccountArchive::decode(&signed.payload)?;
    let owner = IdentityDocument::decode(&archive.identity.document)?.account;
    let document = identity::verify(&archive.identity, &owner, now)?;
    let keys = AccountKeys::from_bytes(&archive.signal_identity_pair, &archive.minisign_secret)?;
    let same_keys = keys.identity.identity_key().serialize()[..] == document.signal_identity
        && keys.minisign.public()? == document.minisign_key
        && document.minisign_key == signed.minisign_key;
    if !same_keys {
        return Err(CryptoError::Signature("the archive keys do not match"));
    }
    Ok(OpenedArchive {
        trust: match known_key {
            Some(_) => BackupTrust::KnownKey,
            None => BackupTrust::SelfConsistentOnly,
        },
        archive,
        document,
        keys,
    })
}

/// Opens a backup. `known_key` is the minisign key of the account, if the caller
/// knows it from another source.
pub fn open_backup(
    file: &[u8],
    passphrase: &SecretString,
    known_key: Option<&PublicKeyBytes>,
    now: u64,
) -> Result<OpenedArchive, BackupError> {
    let bytes = passphrase::open(
        file,
        &passphrase::normalize(passphrase),
        MAX_ARCHIVE + (1 << 20),
    )?;
    Ok(verify_archive(&bytes, signing::BACKUP, known_key, now)?)
}

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error(transparent)]
    Weak(#[from] WeakPassphrase),
    #[error(transparent)]
    Passphrase(#[from] PassphraseError),
    #[error(transparent)]
    Content(#[from] CryptoError),
}

impl OpenedArchive {
    /// The caller must check that this is the account that is logged in.
    pub fn account(&self) -> &AccountId {
        &self.document.account
    }

    /// The public key that signed the archive.
    pub fn minisign_key(&self) -> PublicKeyBytes {
        self.document.minisign_key
    }

    pub fn created_ms(&self) -> u64 {
        self.archive.created_ms
    }

    /// The data that the caller gave when it made the archive.
    pub fn app_data(&self) -> &[u8] {
        &self.archive.app_data
    }

    /// 30 digits to compare with [`Engine::account_fingerprint`] on the other device.
    pub fn fingerprint(&self) -> Result<String> {
        identity::account_fingerprint(&self.document)
    }

    /// Makes an engine from a backup, with a new device ID and no session. The
    /// devices of the backup are removed, unless `keep_devices` is set.
    pub fn restore(self, keep_devices: bool, now: u64) -> Result<(Engine, Vec<Change>)> {
        if self.archive.link.is_some() {
            return Err(CryptoError::Context("archive type"));
        }
        let old = &self.document.devices;
        if keep_devices && old.len() >= MAX_DEVICES {
            return Err(CryptoError::TooManyDevices);
        }
        let device = identity::new_device(old, now);
        let mut devices = if keep_devices {
            old.clone()
        } else {
            Vec::new()
        };
        devices.push(device);
        let signed = self
            .keys
            .document(self.account(), devices, self.document.counter, now)?;
        Engine::empty(|tx| {
            Account::new(&self.keys, &signed, &device, 0).save(tx);
            Ok(())
        })
    }

    /// Makes the engine of a linked device, with a session to the old device.
    /// The user must have compared [`Self::fingerprint`] first.
    pub fn link(self, now: u64) -> Result<(Engine, Vec<Change>)> {
        let link = self
            .archive
            .link
            .as_ref()
            .ok_or(CryptoError::Context("archive type"))?;
        let device = *self
            .document
            .device(link.new_device)
            .ok_or(CryptoError::UnknownDevice)?;
        let offer = SignedOffer::decode(&link.offer)?;
        let (mut engine, _) = Engine::empty(|tx| {
            Account::new(&self.keys, &self.archive.identity, &device, 0).save(tx);
            Ok(())
        })?;
        // The session belongs to the same first save.
        engine.commit();
        let channel: StoatId = LINK_CHANNEL.parse()?;
        engine
            .use_offer(&self.document.account.user, &channel, &offer, now)
            .map(drop)?;
        engine.commit();
        engine.into_first_save()
    }
}

/// The temporary age key of a device that waits for a link package. It exists only
/// in memory: if the application stops, start again.
pub struct LinkRequest(pq::Identity);

impl LinkRequest {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(pq::Identity::generate())
    }

    /// The text to show on the new device and to give to the old one.
    pub fn recipient(&self) -> String {
        self.0.to_public().to_string()
    }

    pub fn open(&self, file: &[u8], now: u64) -> Result<OpenedArchive> {
        let undecryptable = |_| CryptoError::Undecryptable;
        if file.len() > MAX_ARCHIVE {
            return Err(CryptoError::Undecryptable);
        }
        let mut reader = Decryptor::new_buffered(file)
            .and_then(|d| d.decrypt(iter::once(&self.0 as &dyn age::Identity)))
            .map_err(undecryptable)?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(file.len()));
        reader
            .read_to_end(&mut bytes)
            .map_err(|_| CryptoError::Undecryptable)?;
        let opened = verify_archive(&bytes, signing::DEVICE_LINK, None, now)?;
        if opened.archive.link.is_none() {
            return Err(CryptoError::Context("archive type"));
        }
        Ok(opened)
    }
}

impl Engine {
    /// Makes a backup file. A weak passphrase is an error. The file has the account keys
    /// and `app_data`, but no session, prekey or Sender Key.
    pub fn export_backup(
        &self,
        app_data: &[u8],
        passphrase: &SecretString,
        work: WorkFactor,
        now: u64,
    ) -> Result<Vec<u8>, BackupError> {
        passphrase::require_strong(passphrase)?;
        let bytes = self.view(|tx| seal_archive(tx, signing::BACKUP, app_data, None, now))?;
        Ok(passphrase::seal(
            &bytes,
            &passphrase::normalize(passphrase),
            work,
        )?)
    }

    /// Adds a device to the account and makes its link package. `recipient` comes
    /// from [`LinkRequest::recipient`] on the new device.
    pub fn link_device(
        &mut self,
        recipient: &str,
        app_data: &[u8],
        now: u64,
    ) -> Result<Staged<Vec<u8>>> {
        let recipient: pq::Recipient = recipient
            .trim()
            .parse()
            .map_err(|_| CryptoError::LinkRecipient)?;
        self.stage(|tx| {
            let account = Account::load(tx)?;
            let (_, document) = account.identity()?;
            if document.devices.len() >= MAX_DEVICES {
                return Err(CryptoError::TooManyDevices);
            }
            let device = identity::new_device(&document.devices, now);
            let mut devices = document.devices.clone();
            devices.push(device);
            let signed =
                account
                    .keys()?
                    .document(&document.account, devices, document.counter, now)?;
            identity::learn(tx, &signed, &IdentityDocument::decode(&signed.document)?)?;

            let me = document.account.user.clone();
            let targets = [(me.clone(), Some(device.id))];
            let offer = make_offer(tx, Some(me), &targets, &LINK_CHANNEL.parse()?, now)?;
            let link = LinkInfo {
                new_device: device.id,
                offer: offer.encode(),
            };
            let bytes = seal_archive(tx, signing::DEVICE_LINK, app_data, Some(link), now)?;

            let failed = |_| CryptoError::Library("age encryption");
            let mut out = Vec::with_capacity(bytes.len() + 4_096);
            let mut writer =
                Encryptor::with_recipients(iter::once(&recipient as &dyn age::Recipient))
                    .map_err(|_| CryptoError::Library("age encryption"))?
                    .wrap_output(&mut out)
                    .map_err(failed)?;
            writer
                .write_all(&bytes)
                .and_then(|()| writer.finish())
                .map_err(failed)?;
            Ok(out)
        })
    }
}
