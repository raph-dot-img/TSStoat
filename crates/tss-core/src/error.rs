use tss_ipc::{ApiError, ErrorCode};
use tss_stoat::{ApiErrorKind, Error};
use tss_store::StoreError;

use crate::outbox::OutboxError;

/// Changes an error of the Stoat client into the stable code that the page
/// shows. No text of the server passes.
#[must_use]
pub fn api_error(error: &Error) -> ApiError {
    let millis = |time: &std::time::Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
    if error.is_invalid_session() {
        return ErrorCode::NotLoggedIn.into();
    }
    match error {
        Error::RateLimited { retry_after }
        | Error::Api {
            kind: ApiErrorKind::InSlowmode { retry_after },
            ..
        } => ApiError::retry_after(ErrorCode::RateLimited, millis(retry_after)),
        Error::InvalidUrl(_) => ErrorCode::InvalidInstance.into(),
        Error::Connect | Error::ConnectionLost | Error::Timeout => ErrorCode::Offline.into(),
        Error::InvalidRequest(_) => ErrorCode::BadRequest.into(),
        Error::FileTooLarge { .. } => ErrorCode::TooLarge.into(),
        Error::Unsupported(_) => ErrorCode::Unsupported.into(),
        Error::Tls => ErrorCode::Internal.into(),
        Error::InvalidResponse(_) | Error::ResponseTooLarge { .. } => {
            ErrorCode::InstanceRejected.into()
        }
        Error::Api { kind, .. } => match kind {
            ApiErrorKind::InvalidCredentials => ErrorCode::InvalidCredentials,
            ApiErrorKind::InvalidToken => ErrorCode::InvalidMfaCode,
            ApiErrorKind::NotFound => ErrorCode::NotFound,
            ApiErrorKind::MissingPermission(_)
            | ApiErrorKind::Blocked
            | ApiErrorKind::BlockedByOther
            | ApiErrorKind::NotFriends
            | ApiErrorKind::Banned => ErrorCode::PermissionDenied,
            ApiErrorKind::PayloadTooLarge | ApiErrorKind::FileTooLarge => ErrorCode::TooLarge,
            ApiErrorKind::FileTypeNotAllowed => ErrorCode::UnsupportedFile,
            _ => ErrorCode::InstanceRejected,
        }
        .into(),
    }
}

/// The same for the store.
pub(crate) fn store_error(error: &StoreError) -> ApiError {
    match error {
        StoreError::WrongPassphrase => ErrorCode::WrongPassphrase,
        StoreError::WeakPassphrase => ErrorCode::WeakPassphrase,
        StoreError::VaultExists => ErrorCode::VaultExists,
        StoreError::VaultMissing => ErrorCode::NotFound,
        StoreError::RecordTooLarge => ErrorCode::TooLarge,
        other => {
            // The errors of the store never contain a secret or an identifier.
            tracing::error!(error = %other, "store");
            ErrorCode::Internal
        }
    }
    .into()
}

pub(crate) fn outbox_error(error: &OutboxError) -> ApiError {
    match error {
        OutboxError::Store(error) => store_error(error),
        OutboxError::Stoat(error) => api_error(error),
        OutboxError::Missing => ErrorCode::NotFound.into(),
        OutboxError::NoLongerClear => ErrorCode::PrivacyMismatch.into(),
        OutboxError::Closed => ErrorCode::Locked.into(),
        OutboxError::Damaged | OutboxError::Stopped => ErrorCode::Internal.into(),
    }
}
