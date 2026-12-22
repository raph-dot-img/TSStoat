//! Messages that the program has in memory, and the names that the page uses.
//!
//! A message that the user sends has one name from the click until the vault is
//! locked. The name is the nonce of the outbox: Stoat gives its own identifier
//! only later.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use tss_ipc::{self as ipc, Delivery, ErrorCode, MessageId, Protection, RequestId};
use tss_stoat::media::Upload;
use tss_stoat::model::Message;
use tss_stoat::{Id, Nonce};

use crate::media::MediaSource;
use crate::outbox::{Item, Status};
use crate::secure::SealedKind;
use crate::views::{Views, handle, id};
use tss_crypto::wire::LogicalId;

/// Messages kept in memory. Older ones are read from the instance again.
const MAX_SEEN: usize = 10_000;

/// A message of the outbox, with what does not need to survive a restart.
pub(crate) struct Outgoing {
    pub item: Item,
    /// Same order as the files of the item. Empty after a restart: files stay
    /// only in memory (I7).
    pub files: Vec<Upload>,
    /// What a sealed item is. `None` for a clear message.
    pub sealed: Option<SealedKind>,
    pub error: Option<ErrorCode>,
    /// Bytes of the files that left, for the message in progress.
    pub progress: Option<u64>,
    /// A try is in progress.
    pub sending: bool,
    /// Waits for the user: nothing leaves by itself after a restart (I9).
    pub held: bool,
}

impl Outgoing {
    /// A file is neither on Stoat nor in memory.
    pub fn lost_a_file(&self) -> bool {
        self.files.is_empty() && self.item.files().iter().any(|file| file.stoat.is_none())
    }

    pub fn delivery(&self) -> Delivery {
        if self.held || self.item.status == Status::Refused {
            let lost = self.lost_a_file();
            return Delivery::Failed {
                error: match self.error {
                    Some(error) => error,
                    None if lost => ErrorCode::NotFound,
                    None if self.item.status == Status::Refused => ErrorCode::InstanceRejected,
                    None => ErrorCode::Offline,
                },
                can_retry: !lost && self.error != Some(ErrorCode::PrivacyMismatch),
            };
        }
        match self.progress {
            Some(sent_bytes) => Delivery::Sending {
                sent_bytes,
                total_bytes: self.item.files().iter().map(|file| file.size).sum(),
            },
            None => Delivery::Queued,
        }
    }
}

#[derive(Default)]
pub(crate) struct Timeline {
    /// Names of the messages sent since the vault is open, by Stoat identifier.
    names: HashMap<Id, MessageId>,
    sent: HashMap<MessageId, Id>,
    seen: HashMap<Id, Message>,
    /// Order of arrival in `seen`, to forget the oldest first.
    arrivals: VecDeque<Id>,
    outgoing: HashMap<MessageId, Outgoing>,
    /// Our sealed messages that left the outbox, with their Stoat identifiers, until
    /// the history knows that Stoat has them.
    settling: Vec<(LogicalId, Id)>,
    requests: HashMap<RequestId, MessageId>,
    /// Channels where a task sends the messages, one at a time.
    pub lanes: HashSet<Id>,
}

pub(crate) fn name_of(nonce: &Nonce) -> MessageId {
    handle(nonce.as_str().to_owned())
}

fn millis(time: Duration) -> ipc::TimestampMs {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

impl Timeline {
    /// Takes the messages that the outbox still has at the opening of the vault.
    pub fn restore(&mut self, items: Vec<(Item, Option<SealedKind>)>) {
        for (item, sealed) in items {
            let outgoing = Outgoing {
                item,
                files: Vec::new(),
                sealed,
                error: None,
                progress: None,
                sending: false,
                held: true,
            };
            self.outgoing
                .insert(name_of(&outgoing.item.nonce), outgoing);
        }
    }

    pub fn name(&self, message: &Id) -> MessageId {
        self.names
            .get(message)
            .cloned()
            .unwrap_or_else(|| id(message))
    }

    /// Stoat identifier behind a name, if the message is on Stoat.
    pub fn stoat_id(&self, name: &MessageId) -> Option<Id> {
        match self.sent.get(name) {
            Some(id) => Some(id.clone()),
            None => Id::parse(name.as_str()).ok(),
        }
    }

    pub fn seen(&self, message: &Id) -> Option<&Message> {
        self.seen.get(message)
    }

    pub fn seen_mut(&mut self, message: &Id) -> Option<&mut Message> {
        self.seen.get_mut(message)
    }

    pub fn all_seen(&self) -> impl Iterator<Item = &Message> {
        self.seen.values()
    }

    /// Keeps a message of the instance. If it is one that the user sent, gives
    /// its nonce: it is delivered, whatever the result of the send says.
    pub fn see(&mut self, message: Message, me: &Id) -> Option<(Nonce, Option<SealedKind>)> {
        let delivered = message
            .nonce
            .as_ref()
            .filter(|_| message.author == *me)
            .and_then(|nonce| MessageId::new(nonce.as_str()))
            .and_then(|name| Some((self.outgoing.remove(&name)?, name)));
        let nonce = delivered.map(|(outgoing, name)| {
            self.arrived(&outgoing, &message.id);
            self.names.insert(message.id.clone(), name.clone());
            self.sent.insert(name, message.id.clone());
            (outgoing.item.nonce, outgoing.sealed)
        });
        if self
            .seen
            .insert(message.id.clone(), message.clone())
            .is_none()
        {
            self.arrivals.push_back(message.id);
            while self.arrivals.len() > MAX_SEEN {
                if let Some(old) = self.arrivals.pop_front() {
                    self.seen.remove(&old);
                }
            }
        }
        nonce
    }

    pub fn forget(&mut self, message: &Id) {
        if self.seen.remove(message).is_some() {
            self.arrivals.retain(|id| id != message);
        }
    }

    pub fn known_request(&self, request: &RequestId) -> Option<&MessageId> {
        self.requests.get(request)
    }

    pub fn queue(&mut self, request: Option<RequestId>, outgoing: Outgoing) -> MessageId {
        let name = name_of(&outgoing.item.nonce);
        if let Some(request) = request {
            self.requests.insert(request, name.clone());
        }
        self.outgoing.insert(name.clone(), outgoing);
        name
    }

    pub fn outgoing(&self, name: &MessageId) -> Option<&Outgoing> {
        self.outgoing.get(name)
    }

    pub fn outgoing_mut(&mut self, name: &MessageId) -> Option<&mut Outgoing> {
        self.outgoing.get_mut(name)
    }

    /// The item that carries one of our sealed messages.
    pub fn carrier(&self, channel: &Id, message: LogicalId) -> Option<&Outgoing> {
        self.outgoing.values().find(|outgoing| {
            outgoing.sealed == Some(SealedKind::Message(message))
                && outgoing.item.channel == *channel
        })
    }

    pub fn discard(&mut self, name: &MessageId) {
        self.outgoing.remove(name);
    }

    /// Stoat has this item, but the history does not know it yet.
    fn arrived(&mut self, outgoing: &Outgoing, stoat: &Id) {
        if let Some(SealedKind::Message(message)) = outgoing.sealed {
            self.settling.push((message, stoat.clone()));
        }
    }

    /// A sealed edit took the place of a Stoat message.
    pub fn replaced(&mut self, name: &MessageId, stoat: &Id) {
        if let Some(outgoing) = self.outgoing.remove(name) {
            self.arrived(&outgoing, stoat);
        }
    }

    /// The history knows that Stoat has this message.
    pub fn settled(&mut self, message: LogicalId) {
        self.settling.retain(|(settling, _)| *settling != message);
    }

    /// Tells whether the history still has to learn that Stoat has this message, or
    /// one of these changes.
    pub fn is_settling(&self, stoat: &Id, changes: &[LogicalId]) -> bool {
        let mut settling = self.settling.iter();
        settling.any(|(message, id)| id == stoat || changes.contains(message))
    }

    /// Messages of a channel that are not on Stoat, oldest first.
    pub fn waiting(&self, channel: &Id) -> Vec<&Outgoing> {
        let mut list: Vec<&Outgoing> = self
            .outgoing
            .values()
            .filter(|outgoing| outgoing.item.channel == *channel)
            .collect();
        list.sort_by_key(|outgoing| (outgoing.item.requested_ms(), outgoing.item.nonce.as_str()));
        list
    }

    /// The next message to send in a channel.
    pub fn next(&self, channel: &Id) -> Option<Nonce> {
        self.waiting(channel)
            .into_iter()
            .find(|outgoing| !outgoing.held && outgoing.item.status != Status::Refused)
            .map(|outgoing| outgoing.item.nonce.clone())
    }

    /// Channels with something to send.
    pub fn busy_channels(&self) -> HashSet<Id> {
        self.outgoing
            .values()
            .filter(|outgoing| !outgoing.held && outgoing.item.status != Status::Refused)
            .map(|outgoing| outgoing.item.channel.clone())
            .collect()
    }

    /// A message of the instance, for the page.
    pub fn view(
        &self,
        views: &Views<'_>,
        message: &Message,
        protection: Protection,
    ) -> ipc::MessageView {
        views.message(message, protection, |id| self.name(id))
    }

    /// A message of the outbox, for the page.
    pub fn outgoing_view(&self, views: &Views<'_>, outgoing: &Outgoing) -> ipc::MessageView {
        let item = &outgoing.item;
        let name = name_of(&item.nonce);
        let attachment = |(index, file): (usize, &crate::outbox::FileSlot)| ipc::AttachmentView {
            media: views.media.handle(MediaSource::Outgoing {
                message: name.clone(),
                index,
            }),
            name: file.name.clone(),
            size: file.size,
            kind: file.kind,
            width: None,
            height: None,
            encrypted: false,
        };
        ipc::MessageView {
            id: name.clone(),
            channel: id(&item.channel),
            author: id(views.state.me()),
            masquerade_name: None,
            content: item.text().unwrap_or_default().to_owned(),
            system: None,
            created_at: millis(Duration::from_millis(item.requested_ms())),
            edited_at: None,
            replies: item.replies().iter().map(|(id, _)| self.name(id)).collect(),
            mentions: Vec::new(),
            attachments: item.files().iter().enumerate().map(attachment).collect(),
            embeds: Vec::new(),
            reactions: Vec::new(),
            pinned: false,
            protection: if item.is_clear() {
                Protection::Clear
            } else {
                Protection::Encrypted
            },
            delivery: outgoing.delivery(),
            expires_at: None,
        }
    }
}
