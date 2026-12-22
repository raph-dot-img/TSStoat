use libsignal_protocol::{FingerprintError, SignalProtocolError};
use thiserror::Error;
use tss_wire::{DeviceId, SignedIdentity, StoatId, WireError};

pub type Result<T, E = CryptoError> = std::result::Result<T, E>;

/// Why an operation failed. The text never contains a key or a plaintext.
#[derive(Debug, Error)]
pub enum CryptoError {
    /// Call `commit` or `rollback` first.
    #[error("the previous changes are neither committed nor rolled back")]
    Pending,
    #[error("the stored records are damaged: {0}")]
    Corrupt(&'static str),
    #[error(transparent)]
    Wire(#[from] WireError),
    #[error("invalid signature: {0}")]
    Signature(&'static str),
    /// The message is genuine but belongs to another place (SPEC 7.3).
    #[error("the message does not match its context: {0}")]
    Context(&'static str),
    /// The user must confirm the new key: `Engine::approve_key`.
    #[error("the identity key of the contact changed")]
    KeyChanged(Box<SignedIdentity>),
    #[error("the identity document is older than the known one, or contradicts it")]
    StaleIdentity,
    /// The user has a newer identity document than the one that we have. Perhaps
    /// a device was removed, so nothing is encrypted for this user. Their next
    /// messages or offers contain the new document.
    #[error("the identity document of {0} is outdated")]
    OutdatedIdentity(StoatId),
    #[error("no key is known for this contact")]
    UnknownContact,
    #[error("the device is not in the identity document")]
    UnknownDevice,
    /// The user must renew the session.
    #[error("no usable session")]
    NoSession,
    #[error("the session does not use PQXDH and the post-quantum ratchet")]
    NotPostQuantum,
    #[error("this message was already decrypted")]
    Duplicate,
    #[error("the message cannot be decrypted")]
    Undecryptable,
    #[error("the message is not for this device")]
    NotForThisDevice,
    #[error("this device sent the message")]
    OwnMessage,
    #[error("the offer is unknown or already used")]
    UnknownOffer,
    /// This device used the offer before. A replay must not replace the session.
    #[error("this device already used the offer")]
    OfferUsed,
    #[error("the offer has expired")]
    OfferExpired,
    #[error("the offer has no key for this device")]
    NoReservedKey,
    #[error("member {0} has no usable device")]
    MissingMember(StoatId),
    #[error("device {device:?} of member {user} is not confirmed")]
    UnconfirmedDevice { user: StoatId, device: DeviceId },
    #[error("the account already has the maximum number of devices")]
    TooManyDevices,
    #[error("invalid recipient for a device link")]
    LinkRecipient,
    #[error("cryptographic operation failed: {0}")]
    Library(&'static str),
}

impl CryptoError {
    /// An error of libsignal while it reads what a contact sent. A contact can choose
    /// values that libsignal reports as a damaged session, for example the last
    /// position of a Sender Key chain. That is an unreadable message, not a problem of
    /// this device. Errors of our store keep their meaning.
    pub(crate) fn from_received(error: SignalProtocolError) -> Self {
        use SignalProtocolError as E;
        match error {
            E::InvalidState(..)
            | E::InvalidSessionStructure(_)
            | E::InvalidSenderKeySession { .. } => Self::Undecryptable,
            other => other.into(),
        }
    }
}

impl From<SignalProtocolError> for CryptoError {
    fn from(error: SignalProtocolError) -> Self {
        use SignalProtocolError as E;
        // The source error can hold addresses, so it is not kept.
        match error {
            E::DuplicatedMessage(..) => Self::Duplicate,
            E::SessionNotFound(_) | E::NoSenderKeyState { .. } => Self::NoSession,
            E::InvalidPreKeyId | E::InvalidSignedPreKeyId | E::InvalidKyberPreKeyId => {
                Self::UnknownOffer
            }
            E::SignatureValidationFailed => Self::Signature("libsignal"),
            E::InvalidState(..)
            | E::InvalidSessionStructure(_)
            | E::InvalidSenderKeySession { .. } => Self::Corrupt("session"),
            E::ApplicationCallbackError(..) => Self::Corrupt("store"),
            _ => Self::Undecryptable,
        }
    }
}

impl From<FingerprintError> for CryptoError {
    fn from(_: FingerprintError) -> Self {
        Self::Library("fingerprint")
    }
}
