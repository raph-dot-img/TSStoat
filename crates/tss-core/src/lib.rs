//! Business logic of TSStoat: state machines, outbox and synchronisation.
//!
//! This is the only crate that links Stoat, the cryptography and the store.
#![forbid(unsafe_code)]

pub mod conversation;
mod error;
pub mod outbox;
pub mod session;

pub use error::api_error;
