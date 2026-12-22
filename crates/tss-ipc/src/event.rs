use crate::notifications::NotificationRules;
use crate::{id::*, view::*};
use serde::{Deserialize, Serialize};

/// Pushed by the program. Every event carries the whole new value of the
/// object, so that applying the same event twice changes nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// First event of each stream, and after each change of phase.
    Status(AppStatus),
    /// The page missed events. It must ask for a new snapshot.
    Resync,
    Connection(Connection),
    Settings(Settings),
    NotificationRules(NotificationRules),
    User(UserView),
    Server(Box<ServerView>),
    ServerRemoved(ServerId),
    Channel(Box<ChannelView>),
    ChannelRemoved(ChannelId),
    Emoji(EmojiView),
    EmojiRemoved(EmojiId),
    Member {
        server: ServerId,
        member: MemberView,
    },
    MemberRemoved {
        server: ServerId,
        user: UserId,
    },
    /// New or changed message, also for a message that waits in the outbox.
    Message(Box<MessageView>),
    MessageRemoved {
        channel: ChannelId,
        message: MessageId,
    },
    Typing {
        channel: ChannelId,
        user: UserId,
        active: bool,
    },
    RateLimited {
        retry_after_ms: u64,
    },
}
