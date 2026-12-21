//! Business logic of TSStoat: state machines, outbox and synchronisation.
//!
//! This is the only crate that links Stoat, the cryptography and the store.
#![forbid(unsafe_code)]

pub mod clear;
pub mod conversation;
mod error;
mod live;
pub mod media;
pub mod metadata;
pub mod outbox;
pub mod program;
pub mod reports;
pub mod session;
mod timeline;
mod uploads;
pub mod views;
