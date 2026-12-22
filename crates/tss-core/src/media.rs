//! Handles of the files that the interface may ask for.
//!
//! The page never gives an address: it gives back a [`MediaRef`] that this book created.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tss_ipc::MediaRef;
use tss_stoat::FileId;
use tss_stoat::model::{File, FileTag};

/// What a handle points to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MediaSource {
    /// Avatar, icon or emoji. The instance gives a small version.
    Image { tag: FileTag, id: FileId },
    /// Attachment of a clear message, as it was published.
    File(File),
    /// File of a message that is still in the outbox.
    Outgoing {
        message: tss_ipc::MessageId,
        index: usize,
    },
    /// Backup or link package that the program made, by its number.
    Made(u64),
    /// File of a sealed message, on Stoat or not. The keys stay in the message.
    Sealed {
        channel: tss_stoat::Id,
        author: tss_stoat::Id,
        line: tss_crypto::wire::LogicalId,
        /// SHA-256 of the encrypted file. Its name is not enough: another member can
        /// copy it.
        sha256: [u8; 32],
    },
}

#[derive(Debug, Default)]
struct Book {
    by_source: HashMap<MediaSource, MediaRef>,
    by_handle: HashMap<MediaRef, MediaSource>,
}

/// Gives the same handle for the same file until the program closes the account.
#[derive(Debug, Default)]
pub struct MediaBook(Mutex<Book>);

impl MediaBook {
    fn lock(&self) -> MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn handle(&self, source: MediaSource) -> MediaRef {
        let mut book = self.lock();
        if let Some(handle) = book.by_source.get(&source) {
            return handle.clone();
        }
        let handle: MediaRef = crate::views::handle(format!("m{}", book.by_handle.len()));
        book.by_source.insert(source.clone(), handle.clone());
        book.by_handle.insert(handle.clone(), source);
        handle
    }

    pub fn source(&self, handle: &MediaRef) -> Option<MediaSource> {
        self.lock().by_handle.get(handle).cloned()
    }

    /// Forgets every handle, for example at the lock.
    pub fn clear(&self) {
        *self.lock() = Book::default();
    }
}

/// Type of a file, from its first bytes. The type that the instance announces
/// is only a claim.
#[must_use]
pub fn sniff(bytes: &[u8]) -> &'static str {
    let at = |start: usize, mark: &[u8]| {
        bytes
            .get(start..)
            .is_some_and(|rest| rest.starts_with(mark))
    };
    if at(0, b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if at(0, b"\xff\xd8\xff") {
        "image/jpeg"
    } else if at(0, b"GIF87a") || at(0, b"GIF89a") {
        "image/gif"
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        "image/webp"
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        "audio/wav"
    } else if at(4, b"ftypavif") || at(4, b"ftypavis") {
        "image/avif"
    } else if at(4, b"ftypM4A ") {
        "audio/mp4"
    } else if at(4, b"ftyp") {
        "video/mp4"
    } else if at(0, b"\x1a\x45\xdf\xa3") {
        "video/webm"
    } else if at(0, b"OggS") {
        "audio/ogg"
    } else if at(0, b"fLaC") {
        "audio/flac"
    } else if at(0, b"ID3") || at(0, b"\xff\xfb") || at(0, b"\xff\xf3") {
        "audio/mpeg"
    } else {
        "application/octet-stream"
    }
}
