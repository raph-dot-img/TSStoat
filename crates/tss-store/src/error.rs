use std::io;

pub type Result<T> = std::result::Result<T, StoreError>;

/// Errors never contain a key, a passphrase, a record or an identifier (I7).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("file access failed: {0}")]
    Io(#[from] io::Error),
    #[error("the database refused an operation: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("the profile name is not valid")]
    InvalidProfileName,
    #[error("another TSStoat instance uses this profile")]
    AlreadyOpen,
    #[error("a vault already exists in this profile")]
    VaultExists,
    #[error("this profile has no vault")]
    VaultMissing,
    #[error("a database exists without its vault, so nothing can open it")]
    OrphanDatabase,
    #[error("the passphrase is wrong")]
    WrongPassphrase,
    #[error("the vault file is damaged")]
    VaultDamaged,
    #[error("the passphrase is too weak")]
    WeakPassphrase,
    #[error("the database does not belong to this vault")]
    ForeignDatabase,
    #[error("the database comes from a newer version of TSStoat (schema {found})")]
    NewerSchema { found: i64 },
    #[error("a record of `{space}` is damaged or was moved")]
    DamagedRecord { space: &'static str },
    #[error("a record is too large")]
    RecordTooLarge,
    #[error("the system random generator failed")]
    Random,
    #[error("encryption failed")]
    Encryption,
}

impl From<getrandom::Error> for StoreError {
    fn from(_: getrandom::Error) -> Self {
        Self::Random
    }
}
