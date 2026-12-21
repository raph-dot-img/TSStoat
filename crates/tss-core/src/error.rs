use tss_ipc::{ApiError, ErrorCode};
use tss_store::StoreError;

use crate::outbox::OutboxError;
use crate::views;

/// Code that the page shows for an error of the store. No text passes.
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
        OutboxError::Stoat(error) => views::error(error),
        OutboxError::Missing | OutboxError::FileLost => ErrorCode::NotFound.into(),
        OutboxError::NoLongerClear => ErrorCode::PrivacyMismatch.into(),
        OutboxError::Closed => ErrorCode::Locked.into(),
        OutboxError::Damaged | OutboxError::Stopped => ErrorCode::Internal.into(),
    }
}
