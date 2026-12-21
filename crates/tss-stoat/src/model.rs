//! Data types of the Stoat API.
//!
//! The types accept values that this version does not know: an enumeration has an `Unknown`
//! case, and a list skips an element that it cannot read. One strange object must not hide the
//! rest of the account.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::ids::{EmojiRef, FileId, Id, InviteCode};
use crate::text::Text;

/// Reads a list and skips each element that is not valid.
pub(crate) fn lossy_vec<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    let values = Option::<Vec<Value>>::deserialize(deserializer)?.unwrap_or_default();
    let total = values.len();
    let kept: Vec<T> = values
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect();
    if kept.len() < total {
        tracing::warn!(
            skipped = total - kept.len(),
            "skipped malformed elements from the instance"
        );
    }
    Ok(kept)
}

pub(crate) fn lossy_opt_vec<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> Result<Option<Vec<T>>, D::Error> {
    lossy_vec(deserializer).map(Some)
}

/// Reads a map and skips each entry that is not valid.
fn lossy_map<'de, D, K, V>(deserializer: D) -> Result<HashMap<K, V>, D::Error>
where
    D: Deserializer<'de>,
    K: std::str::FromStr + std::hash::Hash + Eq,
    V: DeserializeOwned,
{
    let values = Option::<HashMap<String, Value>>::deserialize(deserializer)?.unwrap_or_default();
    Ok(values
        .into_iter()
        .filter_map(|(key, value)| Some((key.parse().ok()?, serde_json::from_value(value).ok()?)))
        .collect())
}

fn lossy_opt_map<'de, D, K, V>(deserializer: D) -> Result<Option<HashMap<K, V>>, D::Error>
where
    D: Deserializer<'de>,
    K: std::str::FromStr + std::hash::Hash + Eq,
    V: DeserializeOwned,
{
    lossy_map(deserializer).map(Some)
}

macro_rules! open_enum {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant,)+
            /// A value that this version does not know.
            Unknown(String),
        }

        impl $name {
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $text,)+
                    Self::Unknown(value) => value,
                }
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = String::deserialize(deserializer)?;
                Ok(match value.as_str() {
                    $($text => Self::$variant,)+
                    _ => Self::Unknown(value.chars().take(64).collect()),
                })
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }
    };
}

/// An RFC 3339 date.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(OffsetDateTime);

impl Timestamp {
    pub fn get(self) -> OffsetDateTime {
        self.0
    }
}

impl From<OffsetDateTime> for Timestamp {
    fn from(value: OffsetDateTime) -> Self {
        Self(value)
    }
}

impl fmt::Debug for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Timestamp({})", self.0.unix_timestamp())
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        OffsetDateTime::parse(&String::deserialize(deserializer)?, &Rfc3339)
            .map(Self)
            .map_err(|_| serde::de::Error::custom("malformed date"))
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.format(&Rfc3339).map_err(serde::ser::Error::custom)?)
    }
}

// ---------------------------------------------------------------------------------------------
// Files

open_enum!(
    /// Category of a file on the file server.
    FileTag {
        Attachments = "attachments",
        Avatars = "avatars",
        Backgrounds = "backgrounds",
        Icons = "icons",
        Banners = "banners",
        Emojis = "emojis",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type")]
pub enum FileMetadata {
    File,
    Text,
    Image {
        width: u32,
        height: u32,
        #[serde(default)]
        animated: Option<bool>,
    },
    Video {
        width: u32,
        height: u32,
    },
    Audio,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct File {
    #[serde(rename = "_id")]
    pub id: FileId,
    pub tag: FileTag,
    pub filename: Text,
    pub metadata: FileMetadata,
    /// Type that the server found. It is a claim, not a proof.
    pub content_type: String,
    pub size: u64,
}

// ---------------------------------------------------------------------------------------------
// Users

open_enum!(RelationshipStatus {
    None = "None",
    User = "User",
    Friend = "Friend",
    Outgoing = "Outgoing",
    Incoming = "Incoming",
    Blocked = "Blocked",
    BlockedOther = "BlockedOther",
});

open_enum!(Presence {
    Online = "Online",
    Idle = "Idle",
    Focus = "Focus",
    Busy = "Busy",
    Invisible = "Invisible",
});

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<Presence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Relationship {
    #[serde(rename = "_id")]
    pub user_id: Id,
    pub status: RelationshipStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BotInformation {
    pub owner: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct User {
    #[serde(rename = "_id")]
    pub id: Id,
    pub username: String,
    pub discriminator: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub pronouns: Option<String>,
    #[serde(default)]
    pub avatar: Option<File>,
    #[serde(default, deserialize_with = "lossy_vec")]
    pub relations: Vec<Relationship>,
    #[serde(default)]
    pub badges: u32,
    #[serde(default)]
    pub status: Option<UserStatus>,
    #[serde(default)]
    pub flags: u32,
    #[serde(default)]
    pub privileged: bool,
    #[serde(default)]
    pub bot: Option<BotInformation>,
    pub relationship: RelationshipStatus,
    pub online: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PartialUser {
    pub username: Option<String>,
    pub discriminator: Option<String>,
    pub display_name: Option<String>,
    pub pronouns: Option<String>,
    pub avatar: Option<File>,
    pub badges: Option<u32>,
    pub status: Option<UserStatus>,
    pub flags: Option<u32>,
    pub online: Option<bool>,
}

open_enum!(FieldsUser {
    Avatar = "Avatar",
    StatusText = "StatusText",
    StatusPresence = "StatusPresence",
    ProfileContent = "ProfileContent",
    ProfileBackground = "ProfileBackground",
    DisplayName = "DisplayName",
    Pronouns = "Pronouns",
});

impl User {
    /// Flag of a suspended, deleted or banned account.
    pub fn is_disabled(&self) -> bool {
        self.flags & 0b111 != 0
    }

    pub(crate) fn update(&mut self, data: &PartialUser, clear: &[FieldsUser]) {
        set(&mut self.username, &data.username);
        set(&mut self.discriminator, &data.discriminator);
        set_opt(&mut self.display_name, &data.display_name);
        set_opt(&mut self.pronouns, &data.pronouns);
        set_opt(&mut self.avatar, &data.avatar);
        set(&mut self.badges, &data.badges);
        set_opt(&mut self.status, &data.status);
        set(&mut self.flags, &data.flags);
        set(&mut self.online, &data.online);
        for field in clear {
            match field {
                FieldsUser::Avatar => self.avatar = None,
                FieldsUser::DisplayName => self.display_name = None,
                FieldsUser::Pronouns => self.pronouns = None,
                FieldsUser::StatusText => {
                    if let Some(status) = &mut self.status {
                        status.text = None;
                    }
                }
                FieldsUser::StatusPresence => {
                    if let Some(status) = &mut self.status {
                        status.presence = None;
                    }
                }
                FieldsUser::ProfileContent
                | FieldsUser::ProfileBackground
                | FieldsUser::Unknown(_) => {}
            }
        }
    }
}

fn set<T: Clone>(target: &mut T, value: &Option<T>) {
    if let Some(value) = value {
        *target = value.clone();
    }
}

fn set_opt<T: Clone>(target: &mut Option<T>, value: &Option<T>) {
    if value.is_some() {
        target.clone_from(value);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct UserProfile {
    #[serde(default)]
    pub content: Option<Text>,
    #[serde(default)]
    pub background: Option<File>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Mutuals {
    #[serde(deserialize_with = "lossy_vec")]
    pub users: Vec<Id>,
    #[serde(deserialize_with = "lossy_vec")]
    pub servers: Vec<Id>,
    #[serde(default, deserialize_with = "lossy_vec")]
    pub channels: Vec<Id>,
}

// ---------------------------------------------------------------------------------------------
// Permissions, as they appear on objects

/// Stored permission override: allowed bits and denied bits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverrideField {
    pub a: i64,
    pub d: i64,
}

/// Permission override in a request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override {
    pub allow: u64,
    pub deny: u64,
}

// ---------------------------------------------------------------------------------------------
// Channels

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceInformation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_users: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "channel_type")]
pub enum Channel {
    SavedMessages {
        #[serde(rename = "_id")]
        id: Id,
        user: Id,
    },
    DirectMessage(DirectMessage),
    Group(Group),
    TextChannel(TextChannel),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DirectMessage {
    #[serde(rename = "_id")]
    pub id: Id,
    /// `false` when the user closed the conversation.
    pub active: bool,
    pub recipients: Vec<Id>,
    #[serde(default)]
    pub last_message_id: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Group {
    #[serde(rename = "_id")]
    pub id: Id,
    pub name: String,
    pub owner: Id,
    #[serde(default)]
    pub description: Option<Text>,
    /// Strict on purpose: a skipped member would hide a person who reads the group.
    pub recipients: Vec<Id>,
    #[serde(default)]
    pub icon: Option<File>,
    #[serde(default)]
    pub last_message_id: Option<Id>,
    #[serde(default)]
    pub permissions: Option<i64>,
    #[serde(default)]
    pub nsfw: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TextChannel {
    #[serde(rename = "_id")]
    pub id: Id,
    pub server: Id,
    pub name: String,
    #[serde(default)]
    pub description: Option<Text>,
    #[serde(default)]
    pub icon: Option<File>,
    #[serde(default)]
    pub last_message_id: Option<Id>,
    #[serde(default)]
    pub default_permissions: Option<OverrideField>,
    #[serde(default, deserialize_with = "lossy_map")]
    pub role_permissions: HashMap<Id, OverrideField>,
    #[serde(default)]
    pub nsfw: bool,
    #[serde(default)]
    pub voice: Option<VoiceInformation>,
    /// Seconds between two messages of one person.
    #[serde(default)]
    pub slowmode: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PartialChannel {
    pub name: Option<String>,
    pub owner: Option<Id>,
    pub description: Option<Text>,
    pub icon: Option<File>,
    pub nsfw: Option<bool>,
    pub active: Option<bool>,
    pub permissions: Option<i64>,
    #[serde(deserialize_with = "lossy_opt_map")]
    pub role_permissions: Option<HashMap<Id, OverrideField>>,
    pub default_permissions: Option<OverrideField>,
    pub last_message_id: Option<Id>,
    pub voice: Option<VoiceInformation>,
    pub slowmode: Option<u64>,
}

open_enum!(FieldsChannel {
    Description = "Description",
    Icon = "Icon",
    DefaultPermissions = "DefaultPermissions",
    Voice = "Voice",
    Slowmode = "Slowmode",
});

impl Channel {
    pub fn id(&self) -> &Id {
        match self {
            Self::SavedMessages { id, .. } => id,
            Self::DirectMessage(channel) => &channel.id,
            Self::Group(channel) => &channel.id,
            Self::TextChannel(channel) => &channel.id,
        }
    }

    pub fn server(&self) -> Option<&Id> {
        match self {
            Self::TextChannel(channel) => Some(&channel.server),
            _ => None,
        }
    }

    /// Members of a direct message or a group, as the instance claims them.
    pub fn recipients(&self) -> &[Id] {
        match self {
            Self::DirectMessage(channel) => &channel.recipients,
            Self::Group(channel) => &channel.recipients,
            Self::SavedMessages { user, .. } => std::slice::from_ref(user),
            Self::TextChannel(_) => &[],
        }
    }

    pub fn last_message_id(&self) -> Option<&Id> {
        match self {
            Self::SavedMessages { .. } => None,
            Self::DirectMessage(channel) => channel.last_message_id.as_ref(),
            Self::Group(channel) => channel.last_message_id.as_ref(),
            Self::TextChannel(channel) => channel.last_message_id.as_ref(),
        }
    }

    pub(crate) fn saw_message(&mut self, message: &Id) {
        let last = match self {
            Self::SavedMessages { .. } => return,
            Self::DirectMessage(channel) => &mut channel.last_message_id,
            Self::Group(channel) => &mut channel.last_message_id,
            Self::TextChannel(channel) => &mut channel.last_message_id,
        };
        if last.as_ref().is_none_or(|last| last < message) {
            *last = Some(message.clone());
        }
    }

    pub(crate) fn update(&mut self, data: &PartialChannel, clear: &[FieldsChannel]) {
        match self {
            Self::SavedMessages { .. } => {}
            Self::DirectMessage(channel) => {
                set(&mut channel.active, &data.active);
                set_opt(&mut channel.last_message_id, &data.last_message_id);
            }
            Self::Group(channel) => {
                set(&mut channel.name, &data.name);
                set(&mut channel.owner, &data.owner);
                set_opt(&mut channel.description, &data.description);
                set_opt(&mut channel.icon, &data.icon);
                set(&mut channel.nsfw, &data.nsfw);
                set_opt(&mut channel.permissions, &data.permissions);
                set_opt(&mut channel.last_message_id, &data.last_message_id);
                for field in clear {
                    match field {
                        FieldsChannel::Description => channel.description = None,
                        FieldsChannel::Icon => channel.icon = None,
                        _ => {}
                    }
                }
            }
            Self::TextChannel(channel) => {
                set(&mut channel.name, &data.name);
                set_opt(&mut channel.description, &data.description);
                set_opt(&mut channel.icon, &data.icon);
                set(&mut channel.nsfw, &data.nsfw);
                set(&mut channel.role_permissions, &data.role_permissions);
                set_opt(&mut channel.default_permissions, &data.default_permissions);
                set_opt(&mut channel.last_message_id, &data.last_message_id);
                set_opt(&mut channel.voice, &data.voice);
                set_opt(&mut channel.slowmode, &data.slowmode);
                for field in clear {
                    match field {
                        FieldsChannel::Description => channel.description = None,
                        FieldsChannel::Icon => channel.icon = None,
                        FieldsChannel::DefaultPermissions => channel.default_permissions = None,
                        FieldsChannel::Voice => channel.voice = None,
                        FieldsChannel::Slowmode => channel.slowmode = None,
                        FieldsChannel::Unknown(_) => {}
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct ChannelUnreadKey {
    pub channel: Id,
    pub user: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChannelUnread {
    #[serde(rename = "_id")]
    pub id: ChannelUnreadKey,
    /// Last message that the user has read.
    #[serde(default)]
    pub last_id: Option<Id>,
    /// Unread messages that mention the user.
    #[serde(default, deserialize_with = "lossy_vec")]
    pub mentions: Vec<Id>,
}

open_enum!(NotificationPreference {
    AllMessages = "AllMessages",
    Mentions = "Mentions",
    None = "None",
});

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NotificationSetting {
    #[serde(default)]
    pub channel: Option<Id>,
    #[serde(default)]
    pub server: Option<Id>,
    pub preference: NotificationPreference,
}

// ---------------------------------------------------------------------------------------------
// Servers

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub title: String,
    pub channels: Vec<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemMessageChannels {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_joined: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_left: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_kicked: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_banned: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Role {
    #[serde(rename = "_id")]
    pub id: Id,
    pub name: String,
    pub permissions: OverrideField,
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub hoist: bool,
    /// The smallest rank is the highest role.
    #[serde(default)]
    pub rank: i64,
    #[serde(default)]
    pub icon: Option<File>,
    /// Bot that owns this managed role.
    #[serde(default)]
    pub owner: Option<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PartialRole {
    pub name: Option<String>,
    pub permissions: Option<OverrideField>,
    pub colour: Option<String>,
    pub hoist: Option<bool>,
    pub rank: Option<i64>,
    pub icon: Option<File>,
    pub owner: Option<Id>,
}

open_enum!(FieldsRole {
    Colour = "Colour",
    Icon = "Icon",
});

impl Role {
    /// Builds a role from a creation event. The event must carry the required fields.
    pub(crate) fn from_partial(id: Id, data: &PartialRole) -> Option<Self> {
        Some(Self {
            id,
            name: data.name.clone()?,
            permissions: data.permissions.unwrap_or_default(),
            colour: data.colour.clone(),
            hoist: data.hoist.unwrap_or_default(),
            rank: data.rank.unwrap_or_default(),
            icon: data.icon.clone(),
            owner: data.owner.clone(),
        })
    }

    pub(crate) fn update(&mut self, data: &PartialRole, clear: &[FieldsRole]) {
        set(&mut self.name, &data.name);
        set(&mut self.permissions, &data.permissions);
        set_opt(&mut self.colour, &data.colour);
        set(&mut self.hoist, &data.hoist);
        set(&mut self.rank, &data.rank);
        set_opt(&mut self.icon, &data.icon);
        for field in clear {
            match field {
                FieldsRole::Colour => self.colour = None,
                FieldsRole::Icon => self.icon = None,
                FieldsRole::Unknown(_) => {}
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Server {
    #[serde(rename = "_id")]
    pub id: Id,
    pub owner: Id,
    pub name: String,
    #[serde(default)]
    pub description: Option<Text>,
    #[serde(deserialize_with = "lossy_vec")]
    pub channels: Vec<Id>,
    #[serde(default, deserialize_with = "lossy_vec")]
    pub categories: Vec<Category>,
    #[serde(default)]
    pub system_messages: Option<SystemMessageChannels>,
    #[serde(default, deserialize_with = "lossy_map")]
    pub roles: HashMap<Id, Role>,
    pub default_permissions: i64,
    #[serde(default)]
    pub icon: Option<File>,
    #[serde(default)]
    pub banner: Option<File>,
    #[serde(default)]
    pub flags: u32,
    #[serde(default)]
    pub nsfw: bool,
    #[serde(default)]
    pub discoverable: bool,
    #[serde(default)]
    pub approximate_member_count: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PartialServer {
    pub owner: Option<Id>,
    pub name: Option<String>,
    pub description: Option<Text>,
    #[serde(deserialize_with = "lossy_opt_vec")]
    pub channels: Option<Vec<Id>>,
    #[serde(deserialize_with = "lossy_opt_vec")]
    pub categories: Option<Vec<Category>>,
    pub system_messages: Option<SystemMessageChannels>,
    pub default_permissions: Option<i64>,
    pub icon: Option<File>,
    pub banner: Option<File>,
    pub flags: Option<u32>,
    pub nsfw: Option<bool>,
    pub discoverable: Option<bool>,
}

open_enum!(FieldsServer {
    Description = "Description",
    Categories = "Categories",
    SystemMessages = "SystemMessages",
    Icon = "Icon",
    Banner = "Banner",
});

impl Server {
    pub(crate) fn update(&mut self, data: &PartialServer, clear: &[FieldsServer]) {
        set(&mut self.owner, &data.owner);
        set(&mut self.name, &data.name);
        set_opt(&mut self.description, &data.description);
        set(&mut self.channels, &data.channels);
        set(&mut self.categories, &data.categories);
        set_opt(&mut self.system_messages, &data.system_messages);
        set(&mut self.default_permissions, &data.default_permissions);
        set_opt(&mut self.icon, &data.icon);
        set_opt(&mut self.banner, &data.banner);
        set(&mut self.flags, &data.flags);
        set(&mut self.nsfw, &data.nsfw);
        set(&mut self.discoverable, &data.discoverable);
        for field in clear {
            match field {
                FieldsServer::Description => self.description = None,
                FieldsServer::Categories => self.categories.clear(),
                FieldsServer::SystemMessages => self.system_messages = None,
                FieldsServer::Icon => self.icon = None,
                FieldsServer::Banner => self.banner = None,
                FieldsServer::Unknown(_) => {}
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct MemberKey {
    pub server: Id,
    pub user: Id,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Member {
    #[serde(rename = "_id")]
    pub id: MemberKey,
    pub joined_at: Timestamp,
    #[serde(default)]
    pub nickname: Option<String>,
    #[serde(default)]
    pub pronouns: Option<String>,
    #[serde(default)]
    pub avatar: Option<File>,
    #[serde(default, deserialize_with = "lossy_vec")]
    pub roles: Vec<Id>,
    #[serde(default)]
    pub timeout: Option<Timestamp>,
    #[serde(default = "yes")]
    pub can_publish: bool,
    #[serde(default = "yes")]
    pub can_receive: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PartialMember {
    pub nickname: Option<String>,
    pub pronouns: Option<String>,
    pub avatar: Option<File>,
    #[serde(deserialize_with = "lossy_opt_vec")]
    pub roles: Option<Vec<Id>>,
    pub timeout: Option<Timestamp>,
    pub can_publish: Option<bool>,
    pub can_receive: Option<bool>,
}

open_enum!(FieldsMember {
    Nickname = "Nickname",
    Pronouns = "Pronouns",
    Avatar = "Avatar",
    Roles = "Roles",
    Timeout = "Timeout",
    CanReceive = "CanReceive",
    CanPublish = "CanPublish",
});

impl Member {
    pub(crate) fn update(&mut self, data: &PartialMember, clear: &[FieldsMember]) {
        set_opt(&mut self.nickname, &data.nickname);
        set_opt(&mut self.pronouns, &data.pronouns);
        set_opt(&mut self.avatar, &data.avatar);
        set(&mut self.roles, &data.roles);
        set_opt(&mut self.timeout, &data.timeout);
        set(&mut self.can_publish, &data.can_publish);
        set(&mut self.can_receive, &data.can_receive);
        for field in clear {
            match field {
                FieldsMember::Nickname => self.nickname = None,
                FieldsMember::Pronouns => self.pronouns = None,
                FieldsMember::Avatar => self.avatar = None,
                FieldsMember::Roles => self.roles.clear(),
                FieldsMember::Timeout => self.timeout = None,
                FieldsMember::CanReceive => self.can_receive = true,
                FieldsMember::CanPublish => self.can_publish = true,
                FieldsMember::Unknown(_) => {}
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Members {
    #[serde(deserialize_with = "lossy_vec")]
    pub members: Vec<Member>,
    #[serde(deserialize_with = "lossy_vec")]
    pub users: Vec<User>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServerBan {
    #[serde(rename = "_id")]
    pub id: MemberKey,
    #[serde(default)]
    pub reason: Option<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BannedUser {
    #[serde(rename = "_id")]
    pub id: Id,
    pub username: String,
    pub discriminator: String,
    #[serde(default)]
    pub avatar: Option<File>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BanList {
    #[serde(deserialize_with = "lossy_vec")]
    pub users: Vec<BannedUser>,
    #[serde(deserialize_with = "lossy_vec")]
    pub bans: Vec<ServerBan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AuditLogEntry {
    #[serde(rename = "_id")]
    pub id: Id,
    pub server: Id,
    #[serde(default)]
    pub reason: Option<Text>,
    pub user: Id,
    #[serde(default)]
    pub target: Option<Id>,
    pub action: AuditLogAction,
}

/// Action of an audit log entry. `details` keeps the fields as the server sent them.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct AuditLogAction {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(flatten)]
    pub details: BTreeMap<String, Value>,
}

impl fmt::Debug for AuditLogAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuditLogAction")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AuditLog {
    #[serde(deserialize_with = "lossy_vec")]
    pub audit_logs: Vec<AuditLogEntry>,
    #[serde(deserialize_with = "lossy_vec")]
    pub users: Vec<User>,
    #[serde(deserialize_with = "lossy_vec")]
    pub members: Vec<Member>,
}

// ---------------------------------------------------------------------------------------------
// Emojis, invites, webhooks

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum EmojiParent {
    Server { id: Id },
    Detached,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Emoji {
    #[serde(rename = "_id")]
    pub id: Id,
    pub parent: EmojiParent,
    pub creator_id: Id,
    pub name: String,
    #[serde(default)]
    pub animated: bool,
    #[serde(default)]
    pub nsfw: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type")]
pub enum Invite {
    Server {
        #[serde(rename = "_id")]
        code: InviteCode,
        server: Id,
        creator: Id,
        channel: Id,
        #[serde(default)]
        max_uses: Option<u64>,
        #[serde(default)]
        uses: u64,
        #[serde(default)]
        expires: Option<Timestamp>,
    },
    Group {
        #[serde(rename = "_id")]
        code: InviteCode,
        creator: Id,
        channel: Id,
        #[serde(default)]
        max_uses: Option<u64>,
        #[serde(default)]
        uses: u64,
        #[serde(default)]
        expires: Option<Timestamp>,
    },
}

#[expect(
    clippy::large_enum_variant,
    reason = "one value at a time, never in a list"
)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type")]
pub enum InvitePreview {
    Server {
        code: InviteCode,
        server_id: Id,
        server_name: String,
        #[serde(default)]
        server_icon: Option<File>,
        #[serde(default)]
        server_banner: Option<File>,
        channel_id: Id,
        channel_name: String,
        #[serde(default)]
        channel_description: Option<Text>,
        user_name: String,
        #[serde(default)]
        user_avatar: Option<File>,
        member_count: i64,
    },
    Group {
        code: InviteCode,
        channel_id: Id,
        channel_name: String,
        #[serde(default)]
        channel_description: Option<Text>,
        user_name: String,
        #[serde(default)]
        user_avatar: Option<File>,
    },
}

#[expect(
    clippy::large_enum_variant,
    reason = "one value at a time, never in a list"
)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type")]
pub enum JoinedInvite {
    Server {
        #[serde(deserialize_with = "lossy_vec")]
        channels: Vec<Channel>,
        server: Server,
    },
    Group {
        channel: Channel,
        #[serde(deserialize_with = "lossy_vec")]
        users: Vec<User>,
    },
}

/// A webhook. The secret token of the answer is dropped on purpose.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Webhook {
    pub id: Id,
    pub name: String,
    #[serde(default, deserialize_with = "webhook_avatar")]
    pub avatar: Option<FileId>,
    pub channel_id: Id,
    #[serde(default)]
    pub permissions: u64,
}

/// One route sends a file object, another one sends the identifier only.
fn webhook_avatar<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<FileId>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let id = value.get("_id").unwrap_or(&value).as_str();
    Ok(id.and_then(|id| FileId::parse(id).ok()))
}

// ---------------------------------------------------------------------------------------------
// Messages

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SystemMessage {
    Text {
        content: Text,
    },
    UserAdded {
        id: Id,
        by: Id,
    },
    UserRemove {
        id: Id,
        by: Id,
    },
    UserJoined {
        id: Id,
    },
    UserLeft {
        id: Id,
    },
    UserKicked {
        id: Id,
    },
    UserBanned {
        id: Id,
    },
    ChannelRenamed {
        name: Text,
        by: Id,
    },
    ChannelDescriptionChanged {
        by: Id,
    },
    ChannelIconChanged {
        by: Id,
    },
    ChannelOwnershipChanged {
        from: Id,
        to: Id,
    },
    MessagePinned {
        id: Id,
        by: Id,
    },
    MessageUnpinned {
        id: Id,
        by: Id,
    },
    CallStarted {
        by: Id,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Masquerade {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub colour: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MessageWebhook {
    pub name: String,
    #[serde(default)]
    pub avatar: Option<FileId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Interactions {
    #[serde(default, deserialize_with = "lossy_opt_vec")]
    pub reactions: Option<Vec<EmojiRef>>,
    #[serde(default)]
    pub restrict_reactions: bool,
}

/// An image or a video of a link preview. The address is not trusted: only the proxy of the
/// instance may load it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EmbedMedia {
    pub url: Text,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type")]
pub enum Embed {
    Website {
        #[serde(default)]
        url: Option<Text>,
        #[serde(default)]
        title: Option<Text>,
        #[serde(default)]
        description: Option<Text>,
        #[serde(default)]
        site_name: Option<Text>,
        #[serde(default)]
        icon_url: Option<Text>,
        #[serde(default)]
        colour: Option<String>,
        #[serde(default)]
        image: Option<EmbedMedia>,
        #[serde(default)]
        video: Option<EmbedMedia>,
    },
    Image(EmbedMedia),
    Video(EmbedMedia),
    Text {
        #[serde(default)]
        icon_url: Option<Text>,
        #[serde(default)]
        url: Option<Text>,
        #[serde(default)]
        title: Option<Text>,
        #[serde(default)]
        description: Option<Text>,
        #[serde(default)]
        media: Option<File>,
        #[serde(default)]
        colour: Option<String>,
    },
    #[serde(other)]
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Message {
    #[serde(rename = "_id")]
    pub id: Id,
    /// Value chosen by the sender. The server and every member can read it.
    #[serde(default)]
    pub nonce: Option<String>,
    pub channel: Id,
    pub author: Id,
    #[serde(default)]
    pub user: Option<User>,
    #[serde(default)]
    pub member: Option<Member>,
    #[serde(default)]
    pub webhook: Option<MessageWebhook>,
    #[serde(default)]
    pub content: Option<Text>,
    #[serde(default)]
    pub system: Option<SystemMessage>,
    #[serde(default, deserialize_with = "lossy_vec")]
    pub attachments: Vec<File>,
    #[serde(default)]
    pub edited: Option<Timestamp>,
    #[serde(default, deserialize_with = "lossy_vec")]
    pub embeds: Vec<Embed>,
    #[serde(default, deserialize_with = "lossy_vec")]
    pub mentions: Vec<Id>,
    #[serde(default, deserialize_with = "lossy_vec")]
    pub role_mentions: Vec<Id>,
    #[serde(default, deserialize_with = "lossy_vec")]
    pub replies: Vec<Id>,
    #[serde(default, deserialize_with = "lossy_map")]
    pub reactions: HashMap<EmojiRef, Vec<Id>>,
    #[serde(default)]
    pub interactions: Interactions,
    #[serde(default)]
    pub masquerade: Option<Masquerade>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub flags: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PartialMessage {
    pub content: Option<Text>,
    pub edited: Option<Timestamp>,
    #[serde(deserialize_with = "lossy_opt_vec")]
    pub embeds: Option<Vec<Embed>>,
    #[serde(deserialize_with = "lossy_opt_vec")]
    pub mentions: Option<Vec<Id>>,
    #[serde(deserialize_with = "lossy_opt_map")]
    pub reactions: Option<HashMap<EmojiRef, Vec<Id>>>,
    pub pinned: Option<bool>,
}

open_enum!(FieldsMessage { Pinned = "Pinned" });

impl Message {
    /// Applies an update event. The author, the channel and the attachments never change.
    pub fn update(&mut self, data: &PartialMessage, clear: &[FieldsMessage]) {
        set_opt(&mut self.content, &data.content);
        set_opt(&mut self.edited, &data.edited);
        set(&mut self.embeds, &data.embeds);
        set(&mut self.mentions, &data.mentions);
        set(&mut self.reactions, &data.reactions);
        set_opt(&mut self.pinned, &data.pinned);
        if clear.contains(&FieldsMessage::Pinned) {
            self.pinned = None;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Account

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SessionInfo {
    #[serde(rename = "_id")]
    pub id: Id,
    pub name: Text,
}

open_enum!(MfaMethod {
    Password = "Password",
    Recovery = "Recovery",
    Totp = "Totp",
});

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct MfaStatus {
    pub totp_mfa: bool,
    pub recovery_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AccountInfo {
    #[serde(rename = "_id")]
    pub id: Id,
    /// The server hides a part of the address.
    pub email: Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PolicyChange {
    pub created_time: Timestamp,
    pub effective_time: Timestamp,
    pub description: Text,
    pub url: Text,
}

/// Settings that the account shares between its clients: key, then date in ms and JSON text.
pub type UserSettings = HashMap<String, (i64, Text)>;

// ---------------------------------------------------------------------------------------------
// Reports

open_enum!(ContentReportReason {
    NoneSpecified = "NoneSpecified",
    Illegal = "Illegal",
    IllegalGoods = "IllegalGoods",
    IllegalExtortion = "IllegalExtortion",
    IllegalPornography = "IllegalPornography",
    IllegalHacking = "IllegalHacking",
    ExtremeViolence = "ExtremeViolence",
    PromotesHarm = "PromotesHarm",
    UnsolicitedSpam = "UnsolicitedSpam",
    Raid = "Raid",
    SpamAbuse = "SpamAbuse",
    ScamsFraud = "ScamsFraud",
    Malware = "Malware",
    Harassment = "Harassment",
});

open_enum!(UserReportReason {
    NoneSpecified = "NoneSpecified",
    UnsolicitedSpam = "UnsolicitedSpam",
    SpamAbuse = "SpamAbuse",
    InappropriateProfile = "InappropriateProfile",
    Impersonation = "Impersonation",
    BanEvasion = "BanEvasion",
    Underage = "Underage",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type")]
pub enum ReportedContent {
    Message {
        id: Id,
        report_reason: ContentReportReason,
    },
    Server {
        id: Id,
        report_reason: ContentReportReason,
    },
    User {
        id: Id,
        report_reason: UserReportReason,
        #[serde(skip_serializing_if = "Option::is_none")]
        message_id: Option<Id>,
    },
}
