//! Work on the vault without the network and without the page: the backups of the
//! command line.

use secrecy::{ExposeSecret as _, SecretString};
use tss_crypto::passphrase;
use tss_ipc::Settings;
use tss_store::{Batch, Profile, StoreError};

use crate::outbox::{OutboxError, SharedDatabase};
use crate::sealed::now;
use crate::secure::devices::{DeviceError, Summary, inspect_backup};
use crate::secure::{Secure, SecureError};
use crate::session::{OWNER, Owner, are_permitted, host_of, put_settings, read, read_settings};

#[derive(Debug, thiserror::Error)]
pub enum OfflineError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Outbox(#[from] OutboxError),
    #[error(transparent)]
    Secure(#[from] SecureError),
    #[error(transparent)]
    Device(#[from] DeviceError),
    #[error("this profile has no account: start TSStoat and sign in first")]
    NoAccount,
}

type Result<T> = std::result::Result<T, OfflineError>;

/// An open vault, with the keys of its account.
pub struct Offline {
    database: SharedDatabase,
    secure: Secure,
}

impl Offline {
    /// The program must not run with the same profile: the profile has a lock.
    pub fn open(profile: &Profile, passphrase: &SecretString) -> Result<Self> {
        let database = SharedDatabase::new(profile.unlock(passphrase)?);
        let owner: Option<Owner> = database.run(|database| read(database, OWNER))?;
        let owner = owner.ok_or(OfflineError::NoAccount)?;
        if !Secure::exists(&database)? {
            return Err(OfflineError::NoAccount);
        }
        let secure = Secure::open(database.clone(), &host_of(&owner.instance), &owner.user)?;
        Ok(Self { database, secure })
    }

    /// Makes a backup, encrypted with its own passphrase.
    pub fn export(&self, passphrase: &SecretString) -> Result<Vec<u8>> {
        let settings = self.database.run(|database| read_settings(database))?;
        let settings =
            serde_json::to_vec(&settings.unwrap_or_default()).map_err(|_| SecureError::Damaged)?;
        let work = passphrase::calibrate().map_err(|error| DeviceError::Backup(error.into()))?;
        let file = self
            .secure
            .export_backup(passphrase, work, &settings, now())?;
        Ok(file)
    }

    /// Checks a backup. It changes nothing.
    pub fn inspect(&self, file: &[u8], passphrase: &SecretString) -> Result<Summary> {
        Ok(inspect_backup(file, passphrase, Some(&self.secure), now())?)
    }

    /// Replaces the new keys of this installation with the ones of a backup.
    pub fn import(
        mut self,
        file: &[u8],
        passphrase: &SecretString,
        keep_devices: bool,
    ) -> Result<()> {
        let settings = self
            .secure
            .import_backup(file, passphrase, keep_devices, now())?;
        // Only the settings of this version. If not, the user sets them again.
        if let Some(settings) = usable(&settings) {
            let mut batch = Batch::new();
            put_settings(&mut batch, &settings).map_err(|_| SecureError::Damaged)?;
            self.database.run(|database| Ok(database.commit(&batch)?))?;
        }
        Ok(())
    }
}

fn usable(settings: &[u8]) -> Option<Settings> {
    serde_json::from_slice(settings).ok().filter(are_permitted)
}

/// Compares two passphrases without a copy of them.
#[must_use]
pub fn same(one: &SecretString, other: &SecretString) -> bool {
    one.expose_secret() == other.expose_secret()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A backup could come from someone else: it cannot remove the automatic lock.
    #[test]
    fn a_backup_cannot_bring_settings_that_the_page_refuses() {
        let usable = |auto_lock_minutes| {
            let settings = Settings {
                auto_lock_minutes,
                ..Settings::default()
            };
            super::usable(&serde_json::to_vec(&settings).unwrap()).is_some()
        };
        assert!(usable(Settings::default().auto_lock_minutes));
        assert!(!usable(0));
        assert!(!usable(u32::MAX));
        assert!(super::usable(b"{}").is_none());
    }
}
