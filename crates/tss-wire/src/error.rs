use thiserror::Error;

pub type Result<T, E = WireError> = std::result::Result<T, E>;

/// Why a value was refused. No variant carries data from the message, so an
/// error is safe to log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum WireError {
    /// The interface must say "update TSStoat".
    #[error("unsupported format version {0}")]
    UnsupportedVersion(u8),
    #[error("not a TSStoat message")]
    NotTsstoat,
    #[error("the data is empty")]
    Empty,
    #[error("{0} is over its limit")]
    TooLarge(&'static str),
    #[error("malformed Protobuf data")]
    Malformed,
    #[error("the encoding is not canonical")]
    NotCanonical,
    #[error("invalid field: {0}")]
    Invalid(&'static str),
    #[error("missing field: {0}")]
    Missing(&'static str),
    #[error("invalid padding")]
    Padding,
}
