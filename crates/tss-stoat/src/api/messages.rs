use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::{Client, check_length};
use crate::action::HumanAction;
use crate::error::{Error, Result};
use crate::http::{Call, ServerAction};
use crate::ids::{EmojiRef, FileId, Id};
use crate::model::{Member, Message, User, lossy_vec};
use crate::routes::Route;
use crate::text::Text;

/// Largest page that the server accepts.
const PAGE: u8 = 100;

/// Random value that identifies one send. Store it before the network call: after a failure, it
/// finds the message in the history. The server and every member can read it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Nonce(String);

impl Nonce {
    pub fn random() -> Result<Self> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| Error::InvalidRequest("random generator"))?;
        let mut text = String::with_capacity(32);
        for byte in bytes {
            let _ = write!(text, "{byte:02x}");
        }
        Ok(Self(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reply {
    pub id: Id,
    /// Notifies the author of the original message.
    pub mention: bool,
    /// `false` sends the message even when the original no longer exists.
    pub fail_if_not_exists: bool,
}

/// A message to publish, as Stoat will see it. This crate does not know if it is encrypted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutgoingMessage {
    pub nonce: Nonce,
    #[serde(skip_serializing_if = "Text::is_empty")]
    pub content: Text,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<FileId>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<Reply>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Sort {
    Relevance,
    Latest,
    Oldest,
}

impl Sort {
    fn as_str(self) -> &'static str {
        match self {
            Self::Relevance => "Relevance",
            Self::Latest => "Latest",
            Self::Oldest => "Oldest",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageQuery {
    /// The last messages, newest first.
    Latest,
    /// Messages before this one, newest first.
    Before(Id),
    /// Messages after this one, oldest first.
    After(Id),
    /// Messages around this one.
    Nearby(Id),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchQuery {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<Text>,
    /// Lists the pinned messages. The server refuses it together with `query`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<Id>,
    pub sort: Sort,
}

/// Messages with their authors. Every message belongs to the requested channel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessagePage {
    pub messages: Vec<Message>,
    pub users: Vec<User>,
    pub members: Vec<Member>,
    /// Messages dropped because the instance sent them for another channel or range.
    pub rejected: usize,
    /// Number of messages in the answer, dropped ones included.
    received: usize,
}

/// Messages missed during a disconnection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatchUp {
    /// Oldest first, without duplicates.
    pub messages: Vec<Message>,
    pub users: Vec<User>,
    pub members: Vec<Member>,
    pub rejected: usize,
    /// More messages exist: call again, starting from the last one.
    pub more: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BulkResponse {
    WithUsers {
        #[serde(deserialize_with = "lossy_vec")]
        messages: Vec<Message>,
        #[serde(deserialize_with = "lossy_vec")]
        users: Vec<User>,
        #[serde(default, deserialize_with = "lossy_vec")]
        members: Vec<Member>,
    },
    Messages(#[serde(deserialize_with = "lossy_vec")] Vec<Message>),
}

impl BulkResponse {
    fn into_page(self, valid: impl Fn(&Message) -> bool) -> MessagePage {
        let (mut messages, users, members) = match self {
            Self::WithUsers {
                messages,
                users,
                members,
            } => (messages, users, members),
            Self::Messages(messages) => (messages, Vec::new(), Vec::new()),
        };
        let received = messages.len();
        messages.retain(valid);
        MessagePage {
            rejected: received - messages.len(),
            received,
            messages,
            users,
            members,
        }
    }
}

impl Client {
    /// Publishes a message. After an error with `Delivery::Unknown`, call `find_by_nonce`
    /// before a new try.
    pub async fn send_message(
        &self,
        channel: &Id,
        message: &OutgoingMessage,
        action: &HumanAction,
    ) -> Result<Message> {
        let limits = &self.instance().limits;
        let account = limits.for_account(self.user_id(), SystemTime::now());
        if message.content.is_empty() && message.attachments.is_empty() {
            return Err(Error::InvalidRequest("empty message"));
        }
        if message.content.as_str().len() > account.message_length {
            return Err(Error::InvalidRequest("message too long"));
        }
        if message.attachments.len() > account.message_attachments {
            return Err(Error::InvalidRequest("too many attachments"));
        }
        if message.replies.len() > limits.message_replies {
            return Err(Error::InvalidRequest("too many replies"));
        }
        let sent: Message = self
            .get(Call::write(Route::SendMessage, &[channel.as_str()], action).json(message)?)
            .await?;
        if sent.channel != *channel
            || sent.author != *self.user_id()
            || sent.nonce.as_deref() != Some(message.nonce.as_str())
        {
            return Err(Error::InvalidResponse("another message"));
        }
        Ok(sent)
    }

    /// Looks for a message that may have arrived before a failure. `after` is the last message
    /// known before the send; without it, only the last 100 messages are read.
    pub async fn find_by_nonce(
        &self,
        channel: &Id,
        nonce: &Nonce,
        after: Option<&Id>,
    ) -> Result<Option<Message>> {
        let found = |messages: Vec<Message>| {
            messages.into_iter().find(|message| {
                message.author == *self.user_id()
                    && message.nonce.as_deref() == Some(nonce.as_str())
            })
        };
        let Some(after) = after else {
            return Ok(found(
                self.fetch_messages(channel, &MessageQuery::Latest)
                    .await?
                    .messages,
            ));
        };
        let mut after = after.clone();
        loop {
            let missed = self.catch_up(channel, &after, 1_000).await?;
            let last = missed.messages.last().map(|message| message.id.clone());
            if let Some(message) = found(missed.messages) {
                return Ok(Some(message));
            }
            match last {
                Some(last) if missed.more => after = last,
                _ => return Ok(None),
            }
        }
    }

    pub async fn fetch_messages(&self, channel: &Id, query: &MessageQuery) -> Result<MessagePage> {
        let params = [channel.as_str()];
        let call = Call::read(Route::FetchMessages, &params)?;
        let call = match query {
            MessageQuery::Latest => call.query("sort", Some(Sort::Latest.as_str())),
            MessageQuery::Before(id) => call
                .query("before", Some(id))
                .query("sort", Some(Sort::Latest.as_str())),
            MessageQuery::After(id) => call
                .query("after", Some(id))
                .query("sort", Some(Sort::Oldest.as_str())),
            MessageQuery::Nearby(id) => call.query("nearby", Some(id)),
        };
        let response: BulkResponse = self
            .get(
                call.query("limit", Some(PAGE))
                    .query("include_users", Some(true)),
            )
            .await?;
        Ok(response.into_page(|message| {
            message.channel == *channel
                && match query {
                    MessageQuery::Before(id) => message.id < *id,
                    MessageQuery::After(id) => message.id > *id,
                    MessageQuery::Latest | MessageQuery::Nearby(_) => true,
                }
        }))
    }

    /// Reads the messages published after `after`, `max` at most.
    pub async fn catch_up(&self, channel: &Id, after: &Id, max: usize) -> Result<CatchUp> {
        let mut messages = BTreeMap::new();
        let mut result = CatchUp::default();
        let mut cursor = after.clone();
        loop {
            let page = self
                .fetch_messages(channel, &MessageQuery::After(cursor.clone()))
                .await?;
            result.rejected += page.rejected;
            result.users.extend(page.users);
            result.members.extend(page.members);
            let full = page.received >= usize::from(PAGE);
            // The page only holds messages after the cursor, so the cursor always advances.
            let Some(last) = page
                .messages
                .iter()
                .map(|message| &message.id)
                .max()
                .cloned()
            else {
                break;
            };
            cursor = last;
            messages.extend(
                page.messages
                    .into_iter()
                    .map(|message| (message.id.clone(), message)),
            );
            if !full {
                break;
            }
            if messages.len() >= max {
                result.more = true;
                break;
            }
        }
        result.messages = messages.into_values().collect();
        Ok(result)
    }

    pub async fn fetch_message(&self, channel: &Id, message: &Id) -> Result<Message> {
        let found: Message = self
            .get(Call::read(
                Route::FetchMessage,
                &[channel.as_str(), message.as_str()],
            )?)
            .await?;
        if found.id != *message || found.channel != *channel {
            return Err(Error::InvalidResponse("another message"));
        }
        Ok(found)
    }

    /// Searches on the server. The server reads the text of the query, and it only knows the
    /// clear text: never use this call for an encrypted conversation.
    pub async fn search_messages(&self, channel: &Id, query: &SearchQuery) -> Result<MessagePage> {
        #[derive(Serialize)]
        struct Body<'a> {
            #[serde(flatten)]
            query: &'a SearchQuery,
            limit: u8,
            include_users: bool,
        }
        if let Some(text) = &query.query {
            check_length(text.as_str(), 1, 64, "search text length")?;
        }
        let body = Body {
            query,
            limit: PAGE,
            include_users: true,
        };
        let response: BulkResponse = self
            .get(Call::read(Route::SearchMessages, &[channel.as_str()])?.json(&body)?)
            .await?;
        Ok(response.into_page(|message| message.channel == *channel))
    }

    /// Replaces the text of a message. The server cannot replace its attachments.
    pub async fn edit_message(
        &self,
        channel: &Id,
        message: &Id,
        content: &Text,
        action: &HumanAction,
    ) -> Result<Message> {
        #[derive(Serialize)]
        struct Body<'a> {
            content: &'a Text,
        }
        let limit = self
            .instance()
            .limits
            .for_account(self.user_id(), SystemTime::now())
            .message_length;
        if content.is_empty() {
            return Err(Error::InvalidRequest("empty message"));
        }
        if content.as_str().len() > limit {
            return Err(Error::InvalidRequest("message too long"));
        }
        let edited: Message = self
            .get(
                Call::write(
                    Route::EditMessage,
                    &[channel.as_str(), message.as_str()],
                    action,
                )
                .json(&Body { content })?,
            )
            .await?;
        if edited.id != *message || edited.channel != *channel {
            return Err(Error::InvalidResponse("another message"));
        }
        Ok(edited)
    }

    pub async fn delete_message<'a>(
        &self,
        channel: &Id,
        message: &Id,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(
            Call::write(
                Route::DeleteMessage,
                &[channel.as_str(), message.as_str()],
                action,
            )
            .reason(reason),
        )
        .await
    }

    /// Deletes up to 100 messages of the last 7 days.
    pub async fn bulk_delete_messages<'a>(
        &self,
        channel: &Id,
        messages: &[Id],
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            ids: &'a [Id],
        }
        if !(1..=100).contains(&messages.len()) {
            return Err(Error::InvalidRequest("from 1 to 100 messages"));
        }
        let ServerAction { action, reason } = action.into();
        self.run(
            Call::write(Route::BulkDeleteMessages, &[channel.as_str()], action)
                .json(&Body { ids: messages })?
                .reason(reason),
        )
        .await
    }

    pub async fn pin_message<'a>(
        &self,
        channel: &Id,
        message: &Id,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(
            Call::write(
                Route::PinMessage,
                &[channel.as_str(), message.as_str()],
                action,
            )
            .reason(reason),
        )
        .await
    }

    pub async fn unpin_message<'a>(
        &self,
        channel: &Id,
        message: &Id,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(
            Call::write(
                Route::UnpinMessage,
                &[channel.as_str(), message.as_str()],
                action,
            )
            .reason(reason),
        )
        .await
    }

    pub async fn add_reaction(
        &self,
        channel: &Id,
        message: &Id,
        emoji: &EmojiRef,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(Call::write(
            Route::AddReaction,
            &[channel.as_str(), message.as_str(), emoji.as_str()],
            action,
        ))
        .await
    }

    /// Removes the own reaction.
    pub async fn remove_reaction(
        &self,
        channel: &Id,
        message: &Id,
        emoji: &EmojiRef,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(Call::write(
            Route::RemoveReaction,
            &[channel.as_str(), message.as_str(), emoji.as_str()],
            action,
        ))
        .await
    }

    /// Removes every reaction of a message.
    pub async fn clear_reactions(
        &self,
        channel: &Id,
        message: &Id,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(Call::write(
            Route::ClearReactions,
            &[channel.as_str(), message.as_str()],
            action,
        ))
        .await
    }

    /// Tells the server that the user has read the channel up to this message.
    pub async fn ack_message(
        &self,
        channel: &Id,
        message: &Id,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(Call::write(
            Route::AckMessage,
            &[channel.as_str(), message.as_str()],
            action,
        ))
        .await
    }
}
