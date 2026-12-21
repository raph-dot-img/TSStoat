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
