//! The only TSStoat crate that depends on libsignal, age and minisign.
//!
//! `docs/PROTOCOL.md` is the reference. The [`Engine`] holds the keys and the
//! sessions of one device. It does no input or output: each operation returns
//! the records to save, and the caller then calls [`Engine::commit`] or
//! [`Engine::rollback`] (ADR 0012).
#![forbid(unsafe_code)]

mod actor;
mod archive;
mod engine;
mod error;
pub mod files;
mod identity;
pub mod minisign;
pub mod passphrase;
mod records;
mod stores;

pub use actor::{CryptoHandle, EngineStopped};
pub use archive::{BackupError, BackupTrust, LinkRequest, OpenedArchive, open_backup};
pub use engine::{
    DirectReceived, Draft, Engine, GroupMember, GroupReceived, IdentityStatus, KnownContact,
    OfferInfo, OfferScope, Received, SealedOffer, SealedOutbound, Staged, TransactError,
};
pub use error::{CryptoError, Result};
pub use identity::SafetyNumber;
pub use records::{Change, Record};
pub use tss_wire as wire;
