//! Messages that the user asked to send, until Stoat has them.
//!
//! An item is on the disk before the first network call, and it never changes
//! what it sends: each try sends the same bytes (I8). A crash or a lost answer
//! leads to a search in the history, not to a second message.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use tss_stoat::media::Upload;
use tss_stoat::model::{FileTag, Message};
use tss_stoat::{
    ApiErrorKind, Client, Delivery, Error, FileId, HumanAction, Id, Nonce, OutgoingMessage, Reply,
};
use tss_store::{Batch, Database, Space, StoreError};
use tss_wire as transport;
use zeroize::Zeroizing;

use crate::conversation::{PlaintextOutbound, Privacy};

pub const SPACE: Space = Space::new("outbox");

/// The database, shared by the tasks of the program. [`SharedDatabase::close`]
/// erases its keys even if a task still holds a copy of this handle.
#[derive(Clone)]
pub struct SharedDatabase(Arc<Mutex<Option<Database>>>);

impl SharedDatabase {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self(Arc::new(Mutex::new(Some(database))))
    }

    /// Waits for the current job, then closes the database. Later jobs answer
    /// [`OutboxError::Closed`].
    pub fn close(&self) {
        // A panic cannot leave half a transaction: SQLite rolls it back.
        drop(self.0.lock().unwrap_or_else(PoisonError::into_inner).take());
    }

    /// Runs a short job on this thread. It blocks: in asynchronous code, use
    /// [`with_database`].
    pub fn run<T>(&self, job: impl FnOnce(&mut Database) -> Result<T>) -> Result<T> {
        let mut database = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        job(database.as_mut().ok_or(OutboxError::Closed)?)
    }
}

/// A file of a message, encrypted if the message is. Its bytes stay in memory until Stoat has them, so
/// a restart loses the ones that did not leave.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSlot {
    pub name: String,
    pub size: u64,
    pub kind: tss_ipc::MediaKind,
    /// The file on the file server, once it is there.
    pub stoat: Option<FileId>,
}

/// A request to send one message in one channel.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub nonce: Nonce,
    pub channel: Id,
    pub status: Status,
    /// Last message known before the first try: the search starts from there.
    after: Option<Id>,
    /// Time of the click, in milliseconds since 1970 (I9).
    requested_ms: u64,
    payload: Payload,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Payload {
    Clear {
        text: String,
        files: Vec<FileSlot>,
        /// Messages that this one answers, and whether to notify their authors.
        replies: Vec<(Id, bool)>,
    },
    Sealed {
        envelope: Vec<u8>,
        /// Text of the message when the envelope is an attachment.
        notice: String,
        /// The envelope on the file server, once it is there.
        file: Option<FileId>,
        attachments: Vec<FileSlot>,
        /// Stoat message that this edit replaces, if the short form fits.
        replaces: Option<Id>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// Not on Stoat. A try is safe.
    Waiting,
    /// A try started and its result is not known.
    Unknown,
    /// Stoat refused the message. The user can try again or give up.
    Refused,
}

impl std::fmt::Debug for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Item")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

/// Result of [`deliver`].
#[derive(Debug)]
pub enum Outcome {
    /// Stoat has the message. The item is gone from the outbox.
    Delivered(Box<Message>),
    /// The item stays in the outbox, with this status.
    Kept(Status, Error),
}

#[derive(Debug, thiserror::Error)]
pub enum OutboxError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Stoat(#[from] Error),
    #[error("the outbox has no such message")]
    Missing,
    #[error("a message of the outbox cannot be read")]
    Damaged,
    /// A file of the message is neither on Stoat nor in memory.
    #[error("a file of this message is no longer available")]
    FileLost,
    /// The conversation is no longer in clear text (I3).
    #[error("this clear message can no longer be sent: the conversation is not in clear text")]
    NoLongerClear,
    #[error("the vault is locked")]
    Closed,
    #[error("the background task stopped")]
    Stopped,
}

type Result<T> = std::result::Result<T, OutboxError>;

impl Item {
    pub fn clear(
        channel: Id,
        message: &PlaintextOutbound,
        files: Vec<FileSlot>,
        replies: Vec<(Id, bool)>,
        after: Option<Id>,
        action: &HumanAction,
    ) -> Result<Self> {
        let payload = Payload::Clear {
            text: message.text().to_owned(),
            files,
            replies,
        };
        Self::new(channel, payload, after, action)
    }

    /// `envelope` comes from `tss-crypto`. Put the item in the same batch as the
    /// new ratchet state. `notice` is the text for the users of other clients.
    pub fn sealed(
        channel: Id,
        envelope: Vec<u8>,
        notice: &str,
        attachments: Vec<FileSlot>,
        after: Option<Id>,
        action: &HumanAction,
    ) -> Result<Self> {
        let payload = Payload::Sealed {
            envelope,
            notice: notice.to_owned(),
            file: None,
            attachments,
            replaces: None,
        };
        Self::new(channel, payload, after, action)
    }

    /// Makes a sealed edit take the place of a Stoat message. If its text is too
    /// long for that, the item is a new message.
    #[must_use]
    pub fn replacing(mut self, message: Option<Id>) -> Self {
        if let Payload::Sealed { replaces, .. } = &mut self.payload {
            *replaces = message;
        }
        self
    }

    /// Replaces the sealed bytes of a message that is not on Stoat.
    #[must_use]
    pub fn sealed_again(mut self, new: Vec<u8>) -> Self {
        if let Payload::Sealed { envelope, file, .. } = &mut self.payload {
            *envelope = new;
            *file = None;
            self.status = Status::Waiting;
        }
        self
    }

    fn new(channel: Id, payload: Payload, after: Option<Id>, action: &HumanAction) -> Result<Self> {
        let since = action.requested_at().duration_since(UNIX_EPOCH);
        Ok(Self {
            nonce: Nonce::random()?,
            channel,
            status: Status::Waiting,
            after,
            requested_ms: since.map_or(0, |time| {
                u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
            }),
            payload,
        })
    }

    #[must_use]
    pub fn is_clear(&self) -> bool {
        matches!(self.payload, Payload::Clear { .. })
    }

    /// The sealed bytes, if the message is encrypted.
    #[must_use]
    pub fn envelope(&self) -> Option<&[u8]> {
        match &self.payload {
            Payload::Sealed { envelope, .. } => Some(envelope),
            Payload::Clear { .. } => None,
        }
    }

    /// Adds the item to a batch, with the changes that must be saved with it.
    pub fn save(&self, batch: &mut Batch) -> Result<()> {
        let value = serde_json::to_vec(self)
            .map(Zeroizing::new)
            .map_err(|_| OutboxError::Damaged)?;
        batch.put_in_group(
            SPACE,
            self.channel.as_str().as_bytes(),
            self.nonce.as_str().as_bytes(),
            &value,
        );
        Ok(())
    }

    /// Removes the item, delivered or given up.
    pub fn remove(&self, batch: &mut Batch) {
        batch.delete(SPACE, self.nonce.as_str().as_bytes());
    }

    /// Text of a clear message.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match &self.payload {
            Payload::Clear { text, .. } => Some(text),
            Payload::Sealed { .. } => None,
        }
    }

    #[must_use]
    pub fn files(&self) -> &[FileSlot] {
        match &self.payload {
            Payload::Clear { files, .. }
            | Payload::Sealed {
                attachments: files, ..
            } => files,
        }
    }

    pub(crate) fn set_file(&mut self, index: usize, file: FileId) {
        let (Payload::Clear { files, .. }
        | Payload::Sealed {
            attachments: files, ..
        }) = &mut self.payload;
        if let Some(slot) = files.get_mut(index) {
            slot.stoat = Some(file);
        }
    }

    /// Messages that a clear message answers.
    #[must_use]
    pub fn replies(&self) -> &[(Id, bool)] {
        match &self.payload {
            Payload::Clear { replies, .. } => replies,
            Payload::Sealed { .. } => &[],
        }
    }

    /// The message that this edit replaces, and its new text.
    fn replacement(&self, limit: usize) -> Option<(Id, String)> {
        let Payload::Sealed {
            envelope,
            replaces: Some(replaced),
            ..
        } = &self.payload
        else {
            return None;
        };
        Some((replaced.clone(), transport::encode_text(envelope, limit)?))
    }

    #[must_use]
    pub fn requested_ms(&self) -> u64 {
        self.requested_ms
    }

    pub(crate) fn action(&self) -> HumanAction {
        HumanAction::from_recorded_request(UNIX_EPOCH + Duration::from_millis(self.requested_ms))
    }
}

/// Reads one item.
pub fn load(database: &Database, nonce: &Nonce) -> Result<Item> {
    let value = database
        .get(SPACE, nonce.as_str().as_bytes())?
        .ok_or(OutboxError::Missing)?;
    serde_json::from_slice(&value).map_err(|_| OutboxError::Damaged)
}

/// Reads all items, oldest request first. Call it at the start of the program.
pub fn load_all(database: &Database) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    for entry in database.scan(SPACE)? {
        let entry = entry?;
        items.push(serde_json::from_slice::<Item>(&entry.value).map_err(|_| OutboxError::Damaged)?);
    }
    items.sort_by_key(|item| item.requested_ms);
    Ok(items)
}

/// Removes an item, delivered by another way or given up.
pub async fn forget(database: &SharedDatabase, nonce: &Nonce) -> Result<()> {
    let nonce = nonce.clone();
    with_database(database, move |database| {
        let mut batch = Batch::new();
        batch.delete(SPACE, nonce.as_str().as_bytes());
        Ok(database.commit(&batch)?)
    })
    .await
}

async fn change(
    database: &SharedDatabase,
    nonce: &Nonce,
    change: impl FnOnce(&mut Item) + Send + 'static,
) -> Result<()> {
    let nonce = nonce.clone();
    with_database(database, move |database| {
        let mut item = load(database, &nonce)?;
        change(&mut item);
        let mut batch = Batch::new();
        item.save(&mut batch)?;
        Ok(database.commit(&batch)?)
    })
    .await
}

/// The user asked for another try, or gave up.
pub async fn set_status(database: &SharedDatabase, nonce: &Nonce, status: Status) -> Result<()> {
    change(database, nonce, move |item| item.status = status).await
}

/// Records that a file is on the file server, so that a new try does not send
/// it again.
pub async fn set_file(
    database: &SharedDatabase,
    nonce: &Nonce,
    index: usize,
    file: FileId,
) -> Result<()> {
    change(database, nonce, move |item| item.set_file(index, file)).await
}

/// Tries to send one item once.
///
/// `privacy` gives the state of the conversation now. A clear item is refused if
/// the conversation changed since the request (I3). It never waits for a rate limit
/// here, because the state can change during the wait. `finish` adds changes to the
/// batch that removes the item, such as the new line of the history.
///
/// Run one delivery at a time for each channel, or the order changes.
pub async fn deliver(
    client: &Client,
    database: &SharedDatabase,
    nonce: &Nonce,
    privacy: impl Fn() -> Privacy,
    finish: impl FnOnce(&Message, &mut Batch) + Send + 'static,
) -> Result<Outcome> {
    let wanted = nonce.clone();
    let mut item = with_database(database, move |database| load(database, &wanted)).await?;

    let limit = client
        .instance()
        .limits
        .for_account(client.user_id(), SystemTime::now())
        .message_length;
    if let Some((replaced, text)) = item.replacement(limit) {
        return replace(client, database, item, &replaced, &text, finish).await;
    }

    // First of all: an earlier try may have worked. This does not send anything.
    if item.status == Status::Unknown {
        match find(client, &item).await {
            Ok(Some(message)) => return complete(database, item, message, finish).await,
            Ok(None) => {}
            Err(error) => return Ok(Outcome::Kept(Status::Unknown, error)),
        }
    }
    let is_clear = item.is_clear();
    let permitted = || !is_clear || privacy() == Privacy::Clear;
    if !permitted() {
        return Err(OutboxError::NoLongerClear);
    }
    let client = &match is_clear {
        true => client.without_waiting(),
        false => client.clone(),
    };

    let action = item.action();
    let message = match prepare(client, database, &mut item, limit, &action).await? {
        Ok(message) => message,
        // The file is not attached to a message, so nothing was published.
        Err(error) => {
            let status = match error.delivery() {
                Delivery::Rejected => Status::Refused,
                Delivery::NotSent | Delivery::Unknown => Status::Waiting,
            };
            return keep(database, item, status, error).await;
        }
    };

    // From here, a crash leaves `Unknown` on the disk.
    item.status = Status::Unknown;
    save(database, &item).await?;
    if !permitted() {
        item.status = Status::Waiting;
        save(database, &item).await?;
        return Err(OutboxError::NoLongerClear);
    }
    match client.send_message(&item.channel, &message, &action).await {
        Ok(sent) => complete(database, item, sent, finish).await,
        Err(error) => {
            let status = match error.delivery() {
                Delivery::NotSent => Status::Waiting,
                // Stoat also gives this error for a nonce that it already has.
                Delivery::Rejected if is_invalid_operation(&error) => Status::Unknown,
                Delivery::Rejected => Status::Refused,
                Delivery::Unknown => Status::Unknown,
            };
            keep(database, item, status, error).await
        }
    }
}

/// Looks for a message whose send has an unknown result. It sends nothing.
pub async fn find(client: &Client, item: &Item) -> std::result::Result<Option<Message>, Error> {
    client
        .find_by_nonce(&item.channel, &item.nonce, item.after.as_ref())
        .await
}

/// Writes a sealed edit over the Stoat message that it changes. A new try writes
/// the same text again, so an unknown result is not a problem.
async fn replace(
    client: &Client,
    database: &SharedDatabase,
    item: Item,
    message: &Id,
    text: &str,
    finish: impl FnOnce(&Message, &mut Batch) + Send + 'static,
) -> Result<Outcome> {
    let edited = client
        .edit_message(&item.channel, message, &text.into(), &item.action())
        .await;
    match edited {
        Ok(edited) => complete(database, item, edited, finish).await,
        Err(error) => {
            let status = match error.delivery() {
                Delivery::Rejected => Status::Refused,
                Delivery::NotSent | Delivery::Unknown => Status::Waiting,
            };
            keep(database, item, status, error).await
        }
    }
}

/// Builds the Stoat message. A long envelope is uploaded first.
async fn prepare(
    client: &Client,
    database: &SharedDatabase,
    item: &mut Item,
    limit: usize,
    action: &HumanAction,
) -> Result<std::result::Result<OutgoingMessage, Error>> {
    let stored = |files: &[FileSlot]| -> Result<Vec<FileId>> {
        let files = files.iter().map(|file| file.stoat.clone());
        files.collect::<Option<_>>().ok_or(OutboxError::FileLost)
    };
    let message = |content: &str, attachments: Vec<FileId>, replies: Vec<Reply>| OutgoingMessage {
        nonce: item.nonce.clone(),
        content: content.into(),
        attachments,
        replies,
    };
    let (envelope, notice, attachments) = match &item.payload {
        Payload::Clear {
            text,
            files,
            replies,
        } => {
            let files = stored(files)?;
            let replies = replies
                .iter()
                .map(|(id, mention)| Reply {
                    id: id.clone(),
                    mention: *mention,
                    fail_if_not_exists: false,
                })
                .collect();
            return Ok(Ok(message(text, files, replies)));
        }
        Payload::Sealed {
            file: Some(file),
            notice,
            attachments,
            ..
        } => {
            let files = [vec![file.clone()], stored(attachments)?].concat();
            return Ok(Ok(message(notice, files, Vec::new())));
        }
        Payload::Sealed {
            envelope,
            notice,
            attachments,
            ..
        } => (envelope, notice, stored(attachments)?),
    };

    // The short form has its own notice, so an offer always uses the long form.
    if notice == transport::NOTICE_MESSAGE
        && let Some(text) = transport::encode_text(envelope, limit)
    {
        return Ok(Ok(message(&text, attachments, Vec::new())));
    }

    let upload = Upload {
        name: transport::ATTACHMENT_NAME.to_owned(),
        bytes: Bytes::from(envelope.clone()),
    };
    let uploaded = match client
        .upload_file(&FileTag::Attachments, &upload, None, action)
        .await
    {
        Ok(uploaded) => uploaded,
        Err(error) => return Ok(Err(error)),
    };
    let files = [vec![uploaded.clone()], attachments].concat();
    let message = message(notice, files, Vec::new());
    if let Payload::Sealed { file, .. } = &mut item.payload {
        *file = Some(uploaded);
    }
    save(database, item).await?;
    Ok(Ok(message))
}

fn is_invalid_operation(error: &Error) -> bool {
    matches!(
        error,
        Error::Api {
            kind: ApiErrorKind::InvalidOperation,
            ..
        }
    )
}

async fn complete(
    database: &SharedDatabase,
    item: Item,
    message: Message,
    finish: impl FnOnce(&Message, &mut Batch) + Send + 'static,
) -> Result<Outcome> {
    let message = Box::new(message);
    with_database(database, move |database| {
        let mut batch = Batch::new();
        item.remove(&mut batch);
        finish(&message, &mut batch);
        database.commit(&batch)?;
        Ok(Outcome::Delivered(message))
    })
    .await
}

async fn keep(
    database: &SharedDatabase,
    mut item: Item,
    status: Status,
    error: Error,
) -> Result<Outcome> {
    item.status = status;
    save(database, &item).await?;
    Ok(Outcome::Kept(status, error))
}

async fn save(database: &SharedDatabase, item: &Item) -> Result<()> {
    let mut batch = Batch::new();
    item.save(&mut batch)?;
    with_database(database, move |database| Ok(database.commit(&batch)?)).await
}

/// Runs a short database job outside the asynchronous threads.
pub async fn with_database<T: Send + 'static>(
    database: &SharedDatabase,
    job: impl FnOnce(&mut Database) -> Result<T> + Send + 'static,
) -> Result<T> {
    let database = database.clone();
    tokio::task::spawn_blocking(move || database.run(job))
        .await
        .map_err(|_| OutboxError::Stopped)?
}
