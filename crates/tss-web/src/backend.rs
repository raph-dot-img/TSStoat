use bytes::Bytes;
use std::pin::Pin;
use tokio_stream::Stream;
use tss_ipc::{ApiError, Command, Event, MediaRef, Reply, UploadReceipt};

/// A file that the user chose. It stays in memory, never in a clear temporary
/// file (I7).
pub struct Upload {
    /// Name on the disk of the user. Hostile text for whoever receives it.
    pub name: String,
    /// The user asked to keep the metadata of the image.
    pub keep_metadata: bool,
    pub bytes: Bytes,
}

pub struct MediaBody {
    /// Type found in the first bytes, not the one announced by the instance.
    /// The server sends any type outside its own list as a plain download.
    pub mime: String,
    pub bytes: Bytes,
}

pub type EventStream = Pin<Box<dyn Stream<Item = Event> + Send>>;

/// The program behind the interface. `tss-web` knows neither the network nor
/// the cryptography: it checks access, then calls this trait.
pub trait Backend: Send + Sync + 'static {
    /// Runs one order. It must check again all that concerns privacy: the page
    /// is not trusted for it. The server lets it finish even if the page leaves.
    fn dispatch(&self, command: Command) -> impl Future<Output = Result<Reply, ApiError>> + Send;

    /// `true` while the vault is open. The server refuses media, uploads and
    /// most commands otherwise.
    fn is_unlocked(&self) -> bool;

    /// The first event must be [`Event::Status`]. Every change of an object that a
    /// [`Reply`] can hold must also give an event: the page keeps the event when a
    /// reply and an event cross.
    fn events(&self) -> EventStream;

    /// Largest file that the user can give now, in bytes.
    fn upload_limit(&self) -> usize;

    fn upload(
        &self,
        upload: Upload,
    ) -> impl Future<Output = Result<UploadReceipt, ApiError>> + Send;

    /// Reads a media. A [`MediaRef`] is a handle that the program created, so
    /// the page cannot ask for an address of its choice.
    fn media(&self, media: MediaRef) -> impl Future<Output = Result<MediaBody, ApiError>> + Send;
}
