//! The whole program behind the interface.

use std::sync::Arc;

use bytes::Bytes;
use tokio::sync::broadcast;
use tss_ipc::{
    ApiError, AppStatus, Command, ErrorCode, Event, FileMetadata, MediaRef, Reply, UploadReceipt,
};
use tss_store::Profile;

use crate::media::sniff;
use crate::metadata::{Stripped, strip};
use crate::session::{Config, Sessions};
use crate::views::handle;

type Result<T> = std::result::Result<T, ApiError>;

/// Limit when the instance has not said its own.
const DEFAULT_LIMIT: u64 = 20_000_000;

/// A file that the user chose.
pub struct ChosenFile {
    pub name: String,
    /// The user asked to keep the place, the date and the camera of a picture.
    pub keep_metadata: bool,
    pub bytes: Bytes,
}

/// A file for the page, with the type of its first bytes.
#[derive(Debug)]
pub struct FoundFile {
    pub mime: &'static str,
    pub bytes: Bytes,
}

#[derive(Clone)]
pub struct Program(Arc<Sessions>);

impl Program {
    #[must_use]
    pub fn new(profile: Profile, config: Config) -> Self {
        Self(Sessions::new(profile, config))
    }

    #[must_use]
    pub fn sessions(&self) -> &Arc<Sessions> {
        &self.0
    }

    pub async fn dispatch(&self, command: Command) -> Result<Reply> {
        match self.0.dispatch(command).await? {
            Ok(reply) => Ok(reply),
            Err(command) => {
                let live = self.0.live()?;
                // The page can close in the middle: the order still runs to its end,
                // or a message could be in the outbox and not in the timeline.
                tokio::spawn(async move { live.dispatch(command).await })
                    .await
                    .map_err(|_| ErrorCode::Internal)?
            }
        }
    }

    #[must_use]
    pub fn is_unlocked(&self) -> bool {
        self.0.is_unlocked()
    }

    /// The status now, and the events that follow it.
    pub fn events(&self) -> Result<(AppStatus, broadcast::Receiver<Event>)> {
        // In this order, no change of phase is lost between the two.
        let events = self.0.subscribe();
        Ok((self.0.status()?, events))
    }

    #[must_use]
    pub fn upload_limit(&self) -> u64 {
        let live = self.0.live().ok();
        live.and_then(|live| live.attachment_limit())
            .unwrap_or(DEFAULT_LIMIT)
    }

    /// Keeps a file for the next message or the next change of picture.
    pub async fn upload(&self, file: ChosenFile) -> Result<UploadReceipt> {
        let open = self.0.open()?;
        let ChosenFile {
            name,
            keep_metadata,
            bytes,
        } = file;
        if bytes.is_empty() {
            return Err(ErrorCode::BadRequest.into());
        }
        if bytes.len() as u64 > self.upload_limit() {
            return Err(ErrorCode::TooLarge.into());
        }
        // A large picture takes some time.
        let (bytes, metadata) = tokio::task::spawn_blocking(move || match strip(&bytes) {
            Stripped::NotAnImage => (bytes, FileMetadata::NotApplicable),
            _ if keep_metadata => (bytes, FileMetadata::Kept),
            Stripped::Clean(clean) => (Bytes::from(clean), FileMetadata::Removed),
            Stripped::Unsupported => (bytes, FileMetadata::NotRemoved),
        })
        .await
        .map_err(|_| ErrorCode::Internal)?;
        let id: tss_ipc::UploadId = handle(crate::session::random_text()?);
        let upload = tss_stoat::media::Upload { name, bytes };
        open.uploads().add(id.clone(), upload);
        Ok(UploadReceipt { id, metadata })
    }

    pub async fn media(&self, media: MediaRef) -> Result<FoundFile> {
        let bytes = self.0.live()?.media(&media).await?;
        Ok(FoundFile {
            mime: sniff(&bytes),
            bytes,
        })
    }
}
