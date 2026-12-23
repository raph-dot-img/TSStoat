use std::time::Duration;

use serde_json::Value;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What is known about a write that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// The server did not run the request. A new try is safe.
    NotSent,
    /// The server refused the request.
    Rejected,
    /// The request may have run. Look for its effect before a new try.
    Unknown,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The address is not acceptable: HTTPS is required.
    #[error("address refused: {0}")]
    InvalidUrl(&'static str),
    #[error("connection failed")]
    Connect,
    /// The proxy does not answer, or it does not reach the instance. Nothing left directly.
    #[error("connection through the proxy failed")]
    Proxy,
    /// The connection broke, or the answer did not arrive, after the request left.
    #[error("connection lost")]
    ConnectionLost,
    #[error("timeout")]
    Timeout,
    #[error("rate limited, retry in {} ms", retry_after.as_millis())]
    RateLimited { retry_after: Duration },
    #[error("refused by the server ({status}): {kind:?}")]
    Api { status: u16, kind: ApiErrorKind },
    /// The answer breaks the protocol. The text never contains server data.
    #[error("invalid answer: {0}")]
    InvalidResponse(&'static str),
    #[error("answer larger than {limit} bytes")]
    ResponseTooLarge { limit: u64 },
    #[error("request refused before it was sent: {0}")]
    InvalidRequest(&'static str),
    #[error("file of {size} bytes, limit is {limit}")]
    FileTooLarge { size: u64, limit: u64 },
    #[error("this instance does not offer: {0}")]
    Unsupported(&'static str),
    #[error("TLS configuration failed")]
    Tls,
}

impl Error {
    /// What happened to a write that returned this error.
    pub fn delivery(&self) -> Delivery {
        match self {
            Self::InvalidUrl(_)
            | Self::Connect
            | Self::Proxy
            | Self::RateLimited { .. }
            | Self::InvalidRequest(_)
            | Self::FileTooLarge { .. }
            | Self::Unsupported(_)
            | Self::Tls => Delivery::NotSent,
            Self::Api {
                status: 400..=499, ..
            } => Delivery::Rejected,
            Self::Api { .. }
            | Self::ConnectionLost
            | Self::Timeout
            | Self::InvalidResponse(_)
            | Self::ResponseTooLarge { .. } => Delivery::Unknown,
        }
    }

    /// The session no longer exists: the user must sign in again.
    pub fn is_invalid_session(&self) -> bool {
        matches!(
            self,
            Self::Api {
                kind: ApiErrorKind::InvalidSession | ApiErrorKind::NotAuthenticated,
                ..
            }
        ) || matches!(
            self,
            Self::Api {
                status: 401,
                kind: ApiErrorKind::Other(_)
            }
        )
    }
}

/// Error names of the server. Only the ones that change what the user can do are listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiErrorKind {
    InvalidCredentials,
    InvalidSession,
    NotAuthenticated,
    InvalidToken,
    UnverifiedAccount,
    LockedOut,
    CompromisedPassword,
    ShortPassword,
    UsernameTaken,
    InvalidUsername,
    /// The provider of the address is not accepted.
    Blacklisted,
    EmailFailed,
    DiscriminatorChangeRatelimited,
    DisallowedMfaMethod,
    OnboardingNotFinished,
    NotFound,
    Blocked,
    BlockedByOther,
    NotFriends,
    AlreadyFriends,
    AlreadySentRequest,
    MissingPermission(String),
    PayloadTooLarge,
    TooManyAttachments,
    TooManyReplies,
    GroupTooLarge,
    /// The channel allows one message per interval. The delay is in seconds.
    InSlowmode {
        retry_after: Duration,
    },
    InvalidOperation,
    FailedValidation,
    Banned,
    FileTooLarge,
    FileTypeNotAllowed,
    /// Another name. The text holds ASCII letters and digits only, 64 at most.
    Other(String),
}

fn clean_name(value: &str) -> String {
    value
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(64)
        .collect()
}

impl ApiErrorKind {
    pub(crate) fn from_json(body: &Value) -> Self {
        let Some(name) = body.get("type").and_then(Value::as_str) else {
            return Self::Other(String::new());
        };
        match name {
            "InvalidCredentials" => Self::InvalidCredentials,
            "InvalidSession" => Self::InvalidSession,
            "NotAuthenticated" => Self::NotAuthenticated,
            "InvalidToken" => Self::InvalidToken,
            "UnverifiedAccount" => Self::UnverifiedAccount,
            "LockedOut" => Self::LockedOut,
            "CompromisedPassword" => Self::CompromisedPassword,
            "ShortPassword" => Self::ShortPassword,
            "UsernameTaken" => Self::UsernameTaken,
            "InvalidUsername" => Self::InvalidUsername,
            "Blacklisted" | "DisallowedContactSupport" => Self::Blacklisted,
            "EmailFailed" => Self::EmailFailed,
            "DiscriminatorChangeRatelimited" => Self::DiscriminatorChangeRatelimited,
            "DisallowedMFAMethod" => Self::DisallowedMfaMethod,
            "OnboardingNotFinished" => Self::OnboardingNotFinished,
            "NotFound" | "UnknownUser" | "UnknownChannel" | "UnknownServer" | "UnknownMessage" => {
                Self::NotFound
            }
            "Blocked" => Self::Blocked,
            "BlockedByOther" => Self::BlockedByOther,
            "NotFriends" => Self::NotFriends,
            "AlreadyFriends" => Self::AlreadyFriends,
            "AlreadySentRequest" => Self::AlreadySentRequest,
            "MissingPermission" | "MissingUserPermission" => Self::MissingPermission(clean_name(
                body.get("permission")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )),
            "PayloadTooLarge" => Self::PayloadTooLarge,
            "TooManyAttachments" => Self::TooManyAttachments,
            "TooManyReplies" => Self::TooManyReplies,
            "GroupTooLarge" => Self::GroupTooLarge,
            "InSlowmode" => Self::InSlowmode {
                retry_after: Duration::from_secs(
                    body.get("retry_after")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .min(21_600),
                ),
            },
            "InvalidOperation" => Self::InvalidOperation,
            "FailedValidation" => Self::FailedValidation,
            "Banned" => Self::Banned,
            "FileTooLarge" => Self::FileTooLarge,
            "FileTypeNotAllowed" => Self::FileTypeNotAllowed,
            other => Self::Other(clean_name(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn delivery_is_unknown_when_the_request_may_have_run() {
        for error in [
            Error::ConnectionLost,
            Error::Timeout,
            Error::InvalidResponse("x"),
            Error::Api {
                status: 500,
                kind: ApiErrorKind::Other(String::new()),
            },
        ] {
            assert_eq!(error.delivery(), Delivery::Unknown, "{error}");
        }
        assert_eq!(Error::Connect.delivery(), Delivery::NotSent);
        assert_eq!(Error::Proxy.delivery(), Delivery::NotSent);
        assert_eq!(
            Error::Api {
                status: 403,
                kind: ApiErrorKind::Banned
            }
            .delivery(),
            Delivery::Rejected
        );
    }

    #[test]
    fn a_refused_mail_provider_is_not_the_end_of_the_session() {
        // Name that the published server gives with 401, absent from the specification.
        let kind = ApiErrorKind::from_json(&json!({"type": "DisallowedContactSupport"}));
        assert_eq!(kind, ApiErrorKind::Blacklisted);
        assert!(!Error::Api { status: 401, kind }.is_invalid_session());
    }

    #[test]
    fn server_text_is_cleaned() {
        let kind = ApiErrorKind::from_json(&json!({"type": "<script>\u{202e}Evil</script>"}));
        assert_eq!(kind, ApiErrorKind::Other("scriptEvilscript".into()));
        let kind = ApiErrorKind::from_json(&json!({"type": "InSlowmode", "retry_after": 5}));
        assert_eq!(
            kind,
            ApiErrorKind::InSlowmode {
                retry_after: Duration::from_secs(5)
            }
        );
    }
}
