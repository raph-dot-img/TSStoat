//! Events of the WebSocket connection.

use serde::Deserialize;
use serde_json::Value;

use crate::error::ApiErrorKind;
use crate::ids::{EmojiRef, Id};
use crate::model::{
    Channel, ChannelUnread, Emoji, FieldsChannel, FieldsMember, FieldsMessage, FieldsRole,
    FieldsServer, FieldsUser, Member, MemberKey, Message, NotificationSetting, PartialChannel,
    PartialMember, PartialMessage, PartialRole, PartialServer, PartialUser, PolicyChange, Server,
    User, UserSettings, Webhook, lossy_vec,
};

/// State of the account when the connection opens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Ready {
    #[serde(deserialize_with = "lossy_vec")]
    pub users: Vec<User>,
    #[serde(deserialize_with = "lossy_vec")]
    pub servers: Vec<Server>,
    #[serde(deserialize_with = "lossy_vec")]
    pub channels: Vec<Channel>,
    /// Memberships of the user, and of a part of the other members.
    #[serde(deserialize_with = "lossy_vec")]
    pub members: Vec<Member>,
    #[serde(deserialize_with = "lossy_vec")]
    pub emojis: Vec<Emoji>,
    #[serde(deserialize_with = "lossy_vec")]
    pub channel_unreads: Vec<ChannelUnread>,
    #[serde(deserialize_with = "lossy_vec")]
    pub policy_changes: Vec<PolicyChange>,
    #[serde(deserialize_with = "lossy_vec")]
    pub notification_settings: Vec<NotificationSetting>,
}

/// Slow mode of the user in a channel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ActiveSlowmode {
    pub channel_id: Id,
    /// Seconds.
    pub duration: u64,
    /// Seconds before the next message.
    pub retry_after: u64,
}

/// Fields added to a message after its publication, for example link previews.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct AppendMessage {
    #[serde(default, deserialize_with = "lossy_vec")]
    pub embeds: Vec<crate::model::Embed>,
}

/// An event of the instance. Nothing in it is proven: the instance could forge every field.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type")]
pub enum ServerEvent {
    Message(Box<Message>),
    MessageUpdate {
        id: Id,
        channel: Id,
        data: Box<PartialMessage>,
        #[serde(default, deserialize_with = "lossy_vec")]
        clear: Vec<FieldsMessage>,
    },
    MessageAppend {
        id: Id,
        channel: Id,
        append: AppendMessage,
    },
    MessageDelete {
        id: Id,
        channel: Id,
    },
    BulkMessageDelete {
        channel: Id,
        #[serde(deserialize_with = "lossy_vec")]
        ids: Vec<Id>,
    },
    MessageReact {
        id: Id,
        channel_id: Id,
        user_id: Id,
        emoji_id: EmojiRef,
    },
    MessageUnreact {
        id: Id,
        channel_id: Id,
        user_id: Id,
        emoji_id: EmojiRef,
    },
    MessageRemoveReaction {
        id: Id,
        channel_id: Id,
        emoji_id: EmojiRef,
    },
    ServerCreate {
        server: Box<Server>,
        #[serde(deserialize_with = "lossy_vec")]
        channels: Vec<Channel>,
        #[serde(default, deserialize_with = "lossy_vec")]
        emojis: Vec<Emoji>,
    },
    ServerUpdate {
        id: Id,
        data: Box<PartialServer>,
        #[serde(default, deserialize_with = "lossy_vec")]
        clear: Vec<FieldsServer>,
    },
    ServerDelete {
        id: Id,
    },
    ServerMemberUpdate {
        id: MemberKey,
        data: Box<PartialMember>,
        #[serde(default, deserialize_with = "lossy_vec")]
        clear: Vec<FieldsMember>,
    },
    ServerMemberJoin {
        id: Id,
        member: Box<Member>,
    },
    ServerMemberLeave {
        id: Id,
        user: Id,
    },
    ServerRoleUpdate {
        id: Id,
        role_id: Id,
        data: Box<PartialRole>,
        #[serde(default, deserialize_with = "lossy_vec")]
        clear: Vec<FieldsRole>,
    },
    ServerRoleDelete {
        id: Id,
        role_id: Id,
    },
    ServerRoleRanksUpdate {
        id: Id,
        ranks: Vec<Id>,
    },
    UserUpdate {
        id: Id,
        data: Box<PartialUser>,
        #[serde(default, deserialize_with = "lossy_vec")]
        clear: Vec<FieldsUser>,
    },
    UserRelationship {
        user: Box<User>,
    },
    UserSettingsUpdate {
        update: UserSettings,
    },
    /// An account was deleted or banned from the instance.
    UserPlatformWipe {
        user_id: Id,
        flags: i32,
    },
    UserSlowmodes {
        #[serde(deserialize_with = "lossy_vec")]
        slowmodes: Vec<ActiveSlowmode>,
    },
    EmojiCreate(Emoji),
    EmojiUpdate {
        id: Id,
        data: EmojiUpdate,
    },
    EmojiDelete {
        id: Id,
    },
    ChannelCreate(Box<Channel>),
    ChannelUpdate {
        id: Id,
        data: Box<PartialChannel>,
        #[serde(default, deserialize_with = "lossy_vec")]
        clear: Vec<FieldsChannel>,
    },
    ChannelDelete {
        id: Id,
    },
    ChannelGroupJoin {
        id: Id,
        user: Id,
    },
    ChannelGroupLeave {
        id: Id,
        user: Id,
    },
    ChannelStartTyping {
        id: Id,
        user: Id,
    },
    ChannelStopTyping {
        id: Id,
        user: Id,
    },
    ChannelAck {
        id: Id,
        user: Id,
        message_id: Id,
    },
    WebhookCreate(Webhook),
    WebhookUpdate {
        id: Id,
        channel_id: Id,
    },
    WebhookDelete {
        id: Id,
        channel_id: Id,
    },
    /// An event that this version does not use, or that it cannot read.
    #[serde(other)]
    Ignored,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct EmojiUpdate {
    #[serde(default)]
    pub name: Option<String>,
}

/// One frame of the connection.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Frame {
    Authenticated,
    Ready(Box<Ready>),
    Pong,
    Error(ApiErrorKind),
    Logout,
    Event(ServerEvent),
}

/// A frame holds this number of events at most. The server groups about 10 of them.
const MAX_EVENTS: usize = 10_000;
/// The server never puts a group into a group. One level more is accepted.
const MAX_DEPTH: usize = 2;

/// Reads the text of a frame. A malformed event is skipped, and the others are kept.
pub(crate) fn parse(text: &str) -> Vec<Frame> {
    let mut frames = Vec::new();
    match serde_json::from_str(text) {
        Ok(value) => read(value, 0, &mut frames),
        Err(_) => tracing::warn!("skipped a frame that is not JSON"),
    }
    frames
}

fn read(mut value: Value, depth: usize, frames: &mut Vec<Frame>) {
    if frames.len() >= MAX_EVENTS {
        return;
    }
    let frame = match value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "Bulk" => {
            if let (true, Some(Value::Array(events))) =
                (depth < MAX_DEPTH, value.get_mut("v").map(Value::take))
            {
                for event in events {
                    read(event, depth + 1, frames);
                }
            }
            return;
        }
        "Authenticated" => Frame::Authenticated,
        "Pong" => Frame::Pong,
        "Logout" => Frame::Logout,
        // The code sends `data` as an object. The documentation shows `error` as a name.
        "Error" => Frame::Error(match (value.get("data"), value.get("error")) {
            (Some(data), _) => ApiErrorKind::from_json(data),
            (None, Some(name)) => ApiErrorKind::from_json(&serde_json::json!({ "type": name })),
            (None, None) => ApiErrorKind::Other(String::new()),
        }),
        "Ready" => match serde_json::from_value(value) {
            Ok(ready) => Frame::Ready(Box::new(ready)),
            Err(_) => return tracing::warn!("skipped a malformed Ready event"),
        },
        _ => match serde_json::from_value(value) {
            Ok(ServerEvent::Ignored) => return,
            Ok(event) => Frame::Event(event),
            // The text of the error could quote the content, so it is not logged (I7).
            Err(_) => return tracing::warn!("skipped a malformed event"),
        },
    };
    frames.push(frame);
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const A: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
    const B: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAW";

    #[test]
    fn a_bad_event_does_not_hide_the_others() {
        let frames = parse(&format!(
            r#"{{"type":"Bulk","v":[
                {{"type":"MessageDelete","id":"{A}","channel":"{B}"}},
                {{"type":"MessageDelete","id":"../x","channel":"{B}"}},
                {{"type":"Bees"}},
                {{"type":"SomethingNew","x":1}},
                42,
                {{"type":"ChannelDelete","id":"{A}"}}
            ]}}"#
        ));
        let id = |text| Id::parse(text).unwrap();
        assert_eq!(
            frames,
            [
                Frame::Event(ServerEvent::MessageDelete {
                    id: id(A),
                    channel: id(B)
                }),
                Frame::Event(ServerEvent::ChannelDelete { id: id(A) }),
            ]
        );
    }

    #[test]
    fn both_forms_of_error_are_read() {
        for text in [
            r#"{"type":"Error","data":{"type":"InvalidSession","location":"x"}}"#,
            r#"{"type":"Error","error":"InvalidSession"}"#,
        ] {
            assert_eq!(parse(text), [Frame::Error(ApiErrorKind::InvalidSession)]);
        }
    }

    #[test]
    fn i6_nested_groups_are_bounded() {
        let mut text = r#"{"type":"Logout"}"#.to_owned();
        for _ in 0..50 {
            text = format!(r#"{{"type":"Bulk","v":[{text}]}}"#);
        }
        assert!(parse(&text).is_empty());
        let many = vec![r#"{"type":"Pong"}"#; MAX_EVENTS + 10].join(",");
        assert_eq!(
            parse(&format!(r#"{{"type":"Bulk","v":[{many}]}}"#)).len(),
            MAX_EVENTS
        );
    }

    proptest! {
        #[test]
        fn i6_no_text_makes_the_parser_panic(text in ".*") {
            parse(&text);
            parse(&format!(r#"{{"type":"Message","content":{text:?}}}"#));
        }
    }
}
