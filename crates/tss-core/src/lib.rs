//! Business logic of TSStoat: state machines, outbox and synchronisation.
//!
//! This is the only crate that links Stoat, the cryptography and the store.
#![forbid(unsafe_code)]

mod administration;
pub mod clear;
pub mod conversation;
mod devices;
mod error;
mod exchange;
mod live;
pub mod media;
pub mod metadata;
pub mod notifications;
pub mod offline;
pub mod outbox;
pub mod program;
pub mod qr;
pub mod reports;
mod sealed;
pub mod secure;
pub mod session;
mod timeline;
mod uploads;
pub mod views;
