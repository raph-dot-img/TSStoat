//! Business logic of TSStoat: state machines, outbox and synchronisation.
//!
//! This is the only crate that links Stoat, the cryptography and the store.
#![forbid(unsafe_code)]

pub mod clear;
pub mod conversation;
mod error;
pub mod media;
pub mod metadata;
pub mod outbox;
pub mod session;
pub mod views;
