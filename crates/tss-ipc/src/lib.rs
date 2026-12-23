//! Types shared by `tss-web` and `tss-ui`.
//!
//! Rule I2: no type of this crate can hold a private key, a session state or
//! the Stoat token that the program uses. The only secrets are those that the
//! user types, and they travel from the page to the program in [`SecretInput`].
#![forbid(unsafe_code)]

mod command;
mod event;
mod id;
mod notifications;
mod secret;
mod view;

pub use command::*;
pub use event::*;
pub use id::*;
pub use notifications::*;
pub use secret::SecretInput;
pub use view::*;

use serde::{Deserialize, Serialize};

/// Full product name. The only place where it is written in code.
pub const APP_NAME: &str = "Truly Safe Stoat";
pub const APP_SHORT_NAME: &str = "TSStoat";
pub const SOURCE_URL: &str = "https://github.com/raph-dot-img/TSStoat";

/// Paths of the local API. All of them are relative to the origin.
pub mod paths {
    /// `POST` [`crate::SessionRequest`], answers [`crate::SessionGrant`].
    pub const SESSION: &str = "/api/session";
    /// `POST` [`crate::Command`], answers [`crate::Reply`] or [`crate::ApiError`].
    pub const COMMAND: &str = "/api/command";
    /// `POST` raw bytes, answers [`crate::UploadReceipt`]. See the header names below.
    pub const UPLOAD: &str = "/api/upload";
    /// `POST` [`crate::MediaRef`], answers raw bytes.
    pub const MEDIA: &str = "/api/media";
    /// WebSocket. The page sends [`crate::StreamHello`], the program answers
    /// [`crate::StreamWelcome`], then one [`crate::Event`] per frame.
    pub const EVENTS: &str = "/api/events";
    /// Percent-encoded UTF-8 file name of an upload.
    pub const UPLOAD_NAME_HEADER: &str = "x-tss-file-name";
    /// `keep` keeps the metadata of an image. Any other value removes it.
    pub const UPLOAD_METADATA_HEADER: &str = "x-tss-metadata";
}

/// Exchanges the one-time token of the launch file for a session token.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionRequest {
    pub bootstrap: SecretInput,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionGrant {
    /// Access to the local interface only. It is not the Stoat token.
    pub session: SecretInput,
    /// Only the program that gave the session knows it. See [`StreamWelcome`].
    pub proof: SecretInput,
}

/// First frame that the page sends on the event stream.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamHello {
    pub session: SecretInput,
}

/// First frame that the program sends on the event stream. After a stop of the
/// program, another local process can take the port: without the proof, the page
/// gives it nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamWelcome {
    pub proof: SecretInput,
}

/// Close codes of the event stream.
pub mod close_codes {
    /// The session token is refused. The page stops trying again.
    pub const UNAUTHORIZED: u16 = 4401;
    /// The program stops. The page empties itself at once.
    pub const STOPPED: u16 = 4410;
}

/// Stable error code. The interface translates it, so no internal text leaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The local session token is absent or wrong.
    Unauthorized,
    /// The request does not have the expected shape or breaks a limit.
    BadRequest,
    Locked,
    WrongPassphrase,
    WeakPassphrase,
    VaultExists,
    NotLoggedIn,
    InvalidCredentials,
    MfaRequired,
    /// The Stoat account has no user name yet. The official client finishes it.
    AccountUnfinished,
    InvalidMfaCode,
    /// Stoat refuses the new password of the account: too short, or known from a leak.
    WeakPassword,
    UsernameTaken,
    InvalidUsername,
    /// Stoat refuses the new address, or cannot write to it.
    EmailRefused,
    InvalidInstance,
    PermissionDenied,
    NotFound,
    /// The state changed since the page read it. The page must refresh.
    Conflict,
    /// The user saw another privacy state than the real one. Nothing was sent.
    PrivacyMismatch,
    /// The conversation is encrypted and cannot send now. Nothing was sent.
    SendBlocked,
    EncryptionFailed,
    TooLarge,
    UnsupportedFile,
    RateLimited,
    Offline,
    /// The proxy does not answer, or it does not reach the instance. Nothing left directly.
    ProxyFailed,
    /// No answer came. The change may be done: look before a new try.
    AnswerLost,
    /// The instance refused the request.
    InstanceRejected,
    /// This build does not have the function.
    Unsupported,
    Internal,
}

impl ErrorCode {
    /// The instance could not be reached, directly or through the proxy. The same call can work
    /// later, without any change.
    #[must_use]
    pub const fn is_offline(self) -> bool {
        matches!(self, Self::Offline | Self::ProxyFailed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    /// How long to wait before a new try, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

impl ApiError {
    pub const fn new(code: ErrorCode) -> Self {
        Self {
            code,
            retry_after_ms: None,
        }
    }

    pub const fn retry_after(code: ErrorCode, ms: u64) -> Self {
        Self {
            code,
            retry_after_ms: Some(ms),
        }
    }
}

impl From<ErrorCode> for ApiError {
    fn from(code: ErrorCode) -> Self {
        Self::new(code)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.code)
    }
}

impl std::error::Error for ApiError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i2_secret_input_is_absent_from_debug_output() {
        let command = Command::Unlock {
            passphrase: SecretInput::from("correct horse battery".to_owned()),
        };
        assert!(!format!("{command:?}").contains("horse"));
    }

    #[test]
    fn settings_of_an_older_version_have_the_glass() {
        let mut old = serde_json::to_value(Settings::default()).unwrap();
        old.as_object_mut().unwrap().remove("glass");
        assert_eq!(
            serde_json::from_value::<Settings>(old).unwrap(),
            Settings::default()
        );
    }

    #[test]
    fn unknown_command_is_rejected() {
        assert!(serde_json::from_str::<Command>(r#"{"run_shell":{"x":1}}"#).is_err());
        assert!(
            serde_json::from_str::<Command>(r#"{"unlock":{"passphrase":"a","extra":1}}"#).is_err()
        );
    }

    #[test]
    fn a_change_keeps_its_meaning_through_json() {
        for change in [Change::Keep, Change::Clear, Change::Set("x".to_owned())] {
            let json = serde_json::to_string(&change).unwrap();
            assert_eq!(
                serde_json::from_str::<Change<String>>(&json).unwrap(),
                change
            );
        }
    }

    #[test]
    fn badge_never_says_encrypted_for_a_clear_state() {
        use EncryptionState::*;
        for state in [Plain, OfferSent, OfferReceived] {
            for trust in [Trust::Unverified, Trust::Verified, Trust::KeyChanged] {
                assert_eq!(Badge::of(state, trust), Badge::Clear);
            }
        }
        for state in [Encrypted, KeyChanged, NeedsRekey] {
            assert_ne!(Badge::of(state, Trust::Verified), Badge::Clear);
        }
        assert_eq!(
            Badge::of(KeyChanged, Trust::Verified),
            Badge::EncryptedUnverified
        );
    }
}
