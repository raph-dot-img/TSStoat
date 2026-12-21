//! Encrypted vault and local database of TSStoat.
//!
//! The layout is described in `docs/STORAGE.md`. Every call blocks: use a
//! dedicated thread, not an asynchronous one.
#![forbid(unsafe_code)]

mod database;
mod error;
mod files;
pub mod passphrase;
mod profile;
mod record;

pub use database::{Batch, Database};
pub use error::{Result, StoreError};
pub use profile::Profile;
pub use record::{Entry, MAX_VALUE_LEN, Space};
