//! Versioned Protobuf formats of TSStoat, with strict and bounded parsing.
//!
//! `docs/PROTOCOL.md` is the reference. This crate checks sizes, counts, formats
//! and canonical encoding. It does not check signatures: `tss-crypto` does.
#![forbid(unsafe_code)]

mod account;
mod archive;
mod codec;
mod content;
mod envelope;
mod error;
mod ids;
pub mod limits;
mod padding;
pub mod signing;
mod transport;

/// Generated Protobuf types. Outside this crate, use the checked types instead.
#[allow(clippy::all, missing_docs)]
mod proto {
    include!(concat!(env!("OUT_DIR"), "/tss.v1.rs"));
}

pub use account::{Device, IdentityDocument, SignedIdentity};
pub use archive::{AccountArchive, LinkInfo, SignedArchive};
pub use content::{Attachment, Body, Content, LogicalId};
pub use envelope::{
    DeviceCiphertext, Envelope, KyberPreKey, Offer, OfferId, ReservedPreKeys, Sealed, SignedOffer,
    SignedPreKey,
};
pub use error::{Result, WireError};
pub use ids::{AccountAddress, AccountId, DeviceId, Instance, StoatId};
pub use padding::padded_file_len;
pub use transport::{
    ATTACHMENT_MEDIA_TYPE, ATTACHMENT_NAME, NOTICE_MESSAGE, NOTICE_OFFER, decode_text, encode_text,
    max_short_envelope_len,
};
