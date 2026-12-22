//! A profile: one directory, one lock, one vault, one database, one account.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use secrecy::SecretString;
use tss_crypto::passphrase::{PassphraseError, WorkFactor, calibrate, open, seal};
use zeroize::Zeroizing;

use crate::passphrase::{normalize, require_strong};
use crate::record::MasterKey;
use crate::{Database, Result, StoreError, files};

const LOCK_FILE: &str = "lock";
const VAULT_FILE: &str = "vault.age";
const DATABASE_FILE: &str = "store.db";
const MAX_NAME_LEN: usize = 32;
const MAX_VAULT_LEN: usize = 64 * 1024;
/// Start of the content of `vault.age`. The 32 bytes of the key follow.
const VAULT_CONTEXT: &[u8] = b"TSStoat/v1/vault\0";

/// A locked or unlocked profile. No other instance can open it meanwhile.
#[derive(Debug)]
pub struct Profile {
    directory: PathBuf,
    lock: Arc<File>,
}

impl Profile {
    /// Opens the profile `name` under `base`, and creates its directory.
    ///
    /// A name has 1 to 32 characters among `a-z`, `0-9`, `-` and `_`.
    pub fn open(base: &Path, name: &str) -> Result<Self> {
        let valid = |byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_');
        if name.is_empty() || name.len() > MAX_NAME_LEN || !name.bytes().all(valid) {
            return Err(StoreError::InvalidProfileName);
        }
        // The prefix also avoids the reserved names of Windows, such as `con`.
        let directory = base.join(format!("profile-{name}"));
        files::create_private_dir(&directory)?;
        let lock = files::open_private(&directory.join(LOCK_FILE))?;
        match lock.try_lock() {
            Ok(()) => Ok(Self {
                directory,
                lock: Arc::new(lock),
            }),
            Err(TryLockError::WouldBlock) => Err(StoreError::AlreadyOpen),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn has_vault(&self) -> Result<bool> {
        Ok(self.vault_path().try_exists()?)
    }

    /// Creates the vault and an empty database.
    ///
    /// This takes about one second of processor time, and so do
    /// [`Profile::unlock`] and [`Profile::change_passphrase`]. Do not call them
    /// on an asynchronous thread.
    pub fn create(&self, passphrase: &SecretString) -> Result<Database> {
        self.create_with(passphrase, calibrate().map_err(vault_error)?)
    }

    fn create_with(&self, passphrase: &SecretString, work: WorkFactor) -> Result<Database> {
        if self.has_vault()? {
            return Err(StoreError::VaultExists);
        }
        if self.database_path().try_exists()? {
            return Err(StoreError::OrphanDatabase);
        }
        let master = MasterKey::generate()?;
        self.write_vault(&master, passphrase, work)?;
        self.open_database(&master)
    }

    /// Opens the vault, then the database.
    ///
    /// A missing database is created again: a crash can happen between the two
    /// files when the profile is created. [`Database::is_empty`] tells the
    /// caller about it.
    pub fn unlock(&self, passphrase: &SecretString) -> Result<Database> {
        self.open_database(&self.read_vault(passphrase)?)
    }

    /// Protects the same master key with a new passphrase.
    ///
    /// An old copy of `vault.age` still opens with the old passphrase.
    pub fn change_passphrase(&self, old: &SecretString, new: &SecretString) -> Result<()> {
        let master = self.read_vault(old)?;
        self.write_vault(&master, new, calibrate().map_err(vault_error)?)
    }

    fn vault_path(&self) -> PathBuf {
        self.directory.join(VAULT_FILE)
    }

    fn database_path(&self) -> PathBuf {
        self.directory.join(DATABASE_FILE)
    }

    fn open_database(&self, master: &MasterKey) -> Result<Database> {
        Database::open(&self.database_path(), master, Arc::clone(&self.lock))
    }

    fn write_vault(
        &self,
        master: &MasterKey,
        passphrase: &SecretString,
        work: WorkFactor,
    ) -> Result<()> {
        require_strong(passphrase).map_err(|_| StoreError::WeakPassphrase)?;
        let content = Zeroizing::new([VAULT_CONTEXT, master.expose()].concat());
        let sealed = seal(&content, &normalize(passphrase), work).map_err(vault_error)?;
        Ok(files::write_atomic(&self.vault_path(), &sealed)?)
    }

    fn read_vault(&self, passphrase: &SecretString) -> Result<MasterKey> {
        if !self.has_vault()? {
            return Err(StoreError::VaultMissing);
        }
        let file = files::read_bounded(&self.vault_path(), MAX_VAULT_LEN as u64)?
            .ok_or(StoreError::VaultDamaged)?;
        let content = open(&file, &normalize(passphrase), MAX_VAULT_LEN).map_err(vault_error)?;
        content
            .strip_prefix(VAULT_CONTEXT)
            .and_then(MasterKey::from_slice)
            .ok_or(StoreError::VaultDamaged)
    }
}

fn vault_error(error: PassphraseError) -> StoreError {
    match error {
        PassphraseError::WrongPassphrase => StoreError::WrongPassphrase,
        PassphraseError::Damaged | PassphraseError::ExcessiveWork | PassphraseError::TooLarge => {
            StoreError::VaultDamaged
        }
        PassphraseError::Encryption => StoreError::Encryption,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "velours-cactus-orbite-lundi";
    const OTHER: &str = "tambour-glacier-virgule-neuf";

    fn phrase(text: &str) -> SecretString {
        SecretString::from(text)
    }

    fn create(profile: &Profile) -> Result<Database> {
        profile.create_with(&phrase(GOOD), WorkFactor::MIN)
    }

    #[test]
    fn names_are_checked() {
        let base = tempfile::tempdir().unwrap();
        for name in ["", "..", "a/b", "A", "é", &"a".repeat(33)] {
            assert!(matches!(
                Profile::open(base.path(), name),
                Err(StoreError::InvalidProfileName)
            ));
        }
        assert!(Profile::open(base.path(), "con").is_ok());
    }

    #[test]
    fn one_instance_per_profile() {
        let base = tempfile::tempdir().unwrap();
        let profile = Profile::open(base.path(), "a").unwrap();
        let locked = || {
            matches!(
                Profile::open(base.path(), "a"),
                Err(StoreError::AlreadyOpen)
            )
        };
        assert!(locked());
        assert!(Profile::open(base.path(), "b").is_ok());
        // An open database keeps the lock.
        let database = create(&profile).unwrap();
        drop(profile);
        assert!(locked());
        drop(database);
        assert!(!locked());
    }

    #[test]
    fn create_unlock_and_change_passphrase() {
        let base = tempfile::tempdir().unwrap();
        let profile = Profile::open(base.path(), "a").unwrap();
        assert!(!profile.has_vault().unwrap());
        assert!(matches!(
            profile.unlock(&phrase(GOOD)),
            Err(StoreError::VaultMissing)
        ));
        assert!(matches!(
            profile.create_with(&phrase("short"), WorkFactor::MIN),
            Err(StoreError::WeakPassphrase)
        ));
        drop(create(&profile).unwrap());
        assert!(matches!(create(&profile), Err(StoreError::VaultExists)));
        assert!(matches!(
            profile.unlock(&phrase(OTHER)),
            Err(StoreError::WrongPassphrase)
        ));
        assert!(profile.unlock(&phrase(GOOD)).unwrap().is_empty().unwrap());

        profile
            .change_passphrase(&phrase(GOOD), &phrase(OTHER))
            .unwrap();
        assert!(matches!(
            profile.unlock(&phrase(GOOD)),
            Err(StoreError::WrongPassphrase)
        ));
        drop(profile.unlock(&phrase(OTHER)).unwrap());
    }

    #[test]
    fn a_damaged_vault_is_reported() {
        let base = tempfile::tempdir().unwrap();
        let profile = Profile::open(base.path(), "a").unwrap();
        drop(create(&profile).unwrap());
        let wrong_content = seal(b"other content", &phrase(GOOD), WorkFactor::MIN).unwrap();
        for content in [b"".to_vec(), vec![0; MAX_VAULT_LEN + 1], wrong_content] {
            std::fs::write(profile.vault_path(), content).unwrap();
            assert!(matches!(
                profile.unlock(&phrase(GOOD)),
                Err(StoreError::VaultDamaged)
            ));
        }
        std::fs::remove_file(profile.vault_path()).unwrap();
        assert!(matches!(create(&profile), Err(StoreError::OrphanDatabase)));
    }

    #[cfg(unix)]
    #[test]
    fn i7_every_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let profile = Profile::open(base.path(), "a").unwrap();
        let _database = create(&profile).unwrap();
        let mut names = Vec::new();
        for file in std::fs::read_dir(profile.directory()).unwrap() {
            let file = file.unwrap();
            let mode = file.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{:?}", file.file_name());
            names.push(file.file_name().into_string().unwrap());
        }
        names.sort();
        assert_eq!(names, ["lock", "store.db", "store.db-wal", "vault.age"]);
    }
}
