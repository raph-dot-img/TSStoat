//! What the instance says about the account: users, servers, channels, members and unread marks.
//!
//! The state changes only through [`StoatState::apply`] and [`StoatState::ready`]. It is a copy
//! of claims: the encryption layer decides alone who can read a message.

use std::collections::{BTreeSet, HashMap};

use crate::events::{Ready, ServerEvent};
use crate::ids::Id;
use crate::model::{
    Channel, ChannelUnread, Emoji, EmojiParent, Member, MemberKey, Message, PolicyChange, Role,
    Server, User,
};

/// Read position in a channel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unread {
    pub last_read: Option<Id>,
    /// Unread messages that mention the user.
    pub mentions: BTreeSet<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoatState {
    me: Id,
    users: HashMap<Id, User>,
    servers: HashMap<Id, Server>,
    channels: HashMap<Id, Channel>,
    /// Server, then user.
    members: HashMap<Id, HashMap<Id, Member>>,
    emojis: HashMap<Id, Emoji>,
    unreads: HashMap<Id, Unread>,
    policy_changes: Vec<PolicyChange>,
}

impl StoatState {
    pub fn new(me: Id) -> Self {
        Self {
            me,
            users: HashMap::new(),
            servers: HashMap::new(),
            channels: HashMap::new(),
            members: HashMap::new(),
            emojis: HashMap::new(),
            unreads: HashMap::new(),
            policy_changes: Vec::new(),
        }
    }

    pub fn me(&self) -> &Id {
        &self.me
    }

    pub fn user(&self, id: &Id) -> Option<&User> {
        self.users.get(id)
    }

    pub fn users(&self) -> impl Iterator<Item = &User> {
        self.users.values()
    }

    pub fn server(&self, id: &Id) -> Option<&Server> {
        self.servers.get(id)
    }

    pub fn servers(&self) -> impl Iterator<Item = &Server> {
        self.servers.values()
    }

    pub fn channel(&self, id: &Id) -> Option<&Channel> {
        self.channels.get(id)
    }

    pub fn channels(&self) -> impl Iterator<Item = &Channel> {
        self.channels.values()
    }

    pub fn member(&self, server: &Id, user: &Id) -> Option<&Member> {
        self.members.get(server)?.get(user)
    }

    /// Known members of a server. The list is complete only after `Client::fetch_members`.
    pub fn members(&self, server: &Id) -> impl Iterator<Item = &Member> {
        self.members
            .get(server)
            .into_iter()
            .flat_map(HashMap::values)
    }

    pub fn emoji(&self, id: &Id) -> Option<&Emoji> {
        self.emojis.get(id)
    }

    pub fn emojis(&self) -> impl Iterator<Item = &Emoji> {
        self.emojis.values()
    }

    /// New terms that the user has to read.
    pub fn policy_changes(&self) -> &[PolicyChange] {
        &self.policy_changes
    }

    /// The user accepted the new terms. No event says it.
    pub fn accept_policies(&mut self) {
        self.policy_changes.clear();
    }

    pub fn unread(&self, channel: &Id) -> Option<&Unread> {
        self.unreads.get(channel)
    }

    /// `true` when the channel has a message after the read position.
    pub fn is_unread(&self, channel: &Id) -> bool {
        let last = self
            .channels
            .get(channel)
            .and_then(Channel::last_message_id);
        let read = self
            .unreads
            .get(channel)
            .and_then(|unread| unread.last_read.as_ref());
        last.is_some() && last > read
    }

    /// Replaces the whole state at the start of a connection.
    pub fn ready(&mut self, ready: Ready) {
        let mut state = Self::new(self.me.clone());
        state.add_users(ready.users);
        state.servers = ready
            .servers
            .into_iter()
            .map(|server| (server.id.clone(), server))
            .collect();
        state.channels = ready
            .channels
            .into_iter()
            .map(|channel| (channel.id().clone(), channel))
            .collect();
        state.add_members(ready.members);
        state.emojis = ready
            .emojis
            .into_iter()
            .map(|emoji| (emoji.id.clone(), emoji))
            .collect();
        state.set_unreads(ready.channel_unreads);
        state.policy_changes = ready.policy_changes;
        *self = state;
    }

    /// Adds users from a REST answer.
    pub fn add_users(&mut self, users: impl IntoIterator<Item = User>) {
        self.users
            .extend(users.into_iter().map(|user| (user.id.clone(), user)));
    }

    /// Adds members from a REST answer.
    pub fn add_members(&mut self, members: impl IntoIterator<Item = Member>) {
        for member in members {
            // Members of a server that the user left would stay for ever.
            if self.servers.contains_key(&member.id.server) {
                self.members
                    .entry(member.id.server.clone())
                    .or_default()
                    .insert(member.id.user.clone(), member);
            }
        }
    }

    /// Adds a channel from a REST answer, for example a new direct message.
    pub fn add_channel(&mut self, channel: Channel) {
        if let Some(server) = channel.server() {
            let Some(server) = self.servers.get_mut(server) else {
                return;
            };
            if !server.channels.contains(channel.id()) {
                server.channels.push(channel.id().clone());
            }
        }
        self.channels.insert(channel.id().clone(), channel);
    }

    fn set_unreads(&mut self, unreads: Vec<ChannelUnread>) {
        self.unreads = unreads
            .into_iter()
            .filter(|unread| unread.id.user == self.me)
            .map(|unread| {
                let state = Unread {
                    last_read: unread.last_id,
                    mentions: unread.mentions.into_iter().collect(),
                };
                (unread.id.channel, state)
            })
            .collect();
    }

    fn remove_channel(&mut self, id: &Id) {
        let removed = self.channels.remove(id);
        self.unreads.remove(id);
        if let Some(server) = removed
            .as_ref()
            .and_then(Channel::server)
            .and_then(|id| self.servers.get_mut(id))
        {
            server.channels.retain(|channel| channel != id);
            for category in &mut server.categories {
                category.channels.retain(|channel| channel != id);
            }
        }
    }

    fn remove_server(&mut self, id: &Id) {
        self.servers.remove(id);
        self.members.remove(id);
        self.emojis.retain(
            |_, emoji| !matches!(&emoji.parent, EmojiParent::Server { id: parent } if parent == id),
        );
        let channels: Vec<Id> = self
            .channels
            .values()
            .filter(|c| c.server() == Some(id))
            .map(|c| c.id().clone())
            .collect();
        for channel in &channels {
            self.remove_channel(channel);
        }
    }

    fn message(&mut self, message: &Message) {
        if let Some(user) = message
            .user
            .as_ref()
            .filter(|user| user.id == message.author)
        {
            let mut user = user.clone();
            // The server sends the same copy to all the readers, so its relationship is not ours.
            if let Some(known) = self.users.get(&user.id) {
                user.relationship = known.relationship.clone();
            }
            self.users.insert(user.id.clone(), user);
        }
        let Some(channel) = self.channels.get_mut(&message.channel) else {
            return;
        };
        channel.saw_message(&message.id);
        if let Some(member) = &message.member
            && Some(&member.id.server) == channel.server()
            && member.id.user == message.author
        {
            self.add_members([member.clone()]);
        }
        if message.author != self.me && message.mentions.contains(&self.me) {
            let unread = self.unreads.entry(message.channel.clone()).or_default();
            if unread.last_read.as_ref() < Some(&message.id) {
                unread.mentions.insert(message.id.clone());
            }
        }
    }

    /// Applies one event. An event about an unknown object changes nothing.
    pub fn apply(&mut self, event: &ServerEvent) {
        match event {
            ServerEvent::Message(message) => self.message(message),
            ServerEvent::MessageDelete { id, channel } => {
                if let Some(unread) = self.unreads.get_mut(channel) {
                    unread.mentions.remove(id);
                }
            }
            ServerEvent::BulkMessageDelete { channel, ids } => {
                if let Some(unread) = self.unreads.get_mut(channel) {
                    for id in ids {
                        unread.mentions.remove(id);
                    }
                }
            }
            ServerEvent::ServerCreate {
                server,
                channels,
                emojis,
            } => {
                self.servers.insert(server.id.clone(), (**server).clone());
                for channel in channels
                    .iter()
                    .filter(|channel| channel.server() == Some(&server.id))
                {
                    self.channels.insert(channel.id().clone(), channel.clone());
                }
                self.emojis
                    .extend(emojis.iter().map(|emoji| (emoji.id.clone(), emoji.clone())));
            }
            ServerEvent::ServerUpdate { id, data, clear } => {
                if let Some(server) = self.servers.get_mut(id) {
                    server.update(data, clear);
                }
            }
            ServerEvent::ServerDelete { id } => self.remove_server(id),
            ServerEvent::ServerMemberUpdate {
                id: MemberKey { server, user },
                data,
                clear,
            } => {
                if let Some(member) = self
                    .members
                    .get_mut(server)
                    .and_then(|members| members.get_mut(user))
                {
                    member.update(data, clear);
                }
            }
            ServerEvent::ServerMemberJoin { id, member } => {
                if member.id.server == *id {
                    self.add_members([(**member).clone()]);
                }
            }
            ServerEvent::ServerMemberLeave { id, user } => {
                if *user == self.me {
                    self.remove_server(id);
                } else if let Some(members) = self.members.get_mut(id) {
                    members.remove(user);
                }
            }
            ServerEvent::ServerRoleUpdate {
                id,
                role_id,
                data,
                clear,
            } => {
                let Some(server) = self.servers.get_mut(id) else {
                    return;
                };
                if let Some(role) = server.roles.get_mut(role_id) {
                    role.update(data, clear);
                } else if let Some(role) = Role::from_partial(role_id.clone(), data) {
                    server.roles.insert(role_id.clone(), role);
                }
            }
            ServerEvent::ServerRoleDelete { id, role_id } => {
                if let Some(server) = self.servers.get_mut(id) {
                    server.roles.remove(role_id);
                }
                for member in self
                    .members
                    .get_mut(id)
                    .into_iter()
                    .flat_map(HashMap::values_mut)
                {
                    member.roles.retain(|role| role != role_id);
                }
                for channel in self.channels.values_mut() {
                    if let Channel::TextChannel(channel) = channel
                        && channel.server == *id
                    {
                        channel.role_permissions.remove(role_id);
                    }
                }
            }
            ServerEvent::ServerRoleRanksUpdate { id, ranks } => {
                if let Some(server) = self.servers.get_mut(id) {
                    for (rank, role) in (0i64..).zip(ranks) {
                        if let Some(role) = server.roles.get_mut(role) {
                            role.rank = rank;
                        }
                    }
                }
            }
            ServerEvent::UserUpdate { id, data, clear } => {
                if let Some(user) = self.users.get_mut(id) {
                    user.update(data, clear);
                }
            }
            ServerEvent::UserRelationship { user } => {
                self.users.insert(user.id.clone(), (**user).clone());
            }
            ServerEvent::UserPlatformWipe { user_id, flags } => self.wipe(user_id, *flags),
            ServerEvent::EmojiCreate(emoji) => {
                self.emojis.insert(emoji.id.clone(), emoji.clone());
            }
            ServerEvent::EmojiUpdate { id, data } => {
                if let (Some(emoji), Some(name)) = (self.emojis.get_mut(id), &data.name) {
                    emoji.name.clone_from(name);
                }
            }
            ServerEvent::EmojiDelete { id } => {
                self.emojis.remove(id);
            }
            ServerEvent::ChannelCreate(channel) => self.add_channel((**channel).clone()),
            ServerEvent::ChannelUpdate { id, data, clear } => {
                if let Some(channel) = self.channels.get_mut(id) {
                    channel.update(data, clear);
                }
            }
            ServerEvent::ChannelDelete { id } => self.remove_channel(id),
            ServerEvent::ChannelGroupJoin { id, user } => {
                if let Some(Channel::Group(group)) = self.channels.get_mut(id)
                    && !group.recipients.contains(user)
                {
                    group.recipients.push(user.clone());
                }
            }
            ServerEvent::ChannelGroupLeave { id, user } => {
                if *user == self.me {
                    self.remove_channel(id);
                } else if let Some(Channel::Group(group)) = self.channels.get_mut(id) {
                    group.recipients.retain(|recipient| recipient != user);
                }
            }
            ServerEvent::ChannelAck {
                id,
                user,
                message_id,
            } => {
                if *user == self.me {
                    let unread = self.unreads.entry(id.clone()).or_default();
                    unread.last_read = Some(message_id.clone());
                    unread.mentions.retain(|mention| mention > message_id);
                }
            }
            ServerEvent::MessageUpdate { .. }
            | ServerEvent::MessageAppend { .. }
            | ServerEvent::MessageReact { .. }
            | ServerEvent::MessageUnreact { .. }
            | ServerEvent::MessageRemoveReaction { .. }
            | ServerEvent::UserSettingsUpdate { .. }
            | ServerEvent::UserSlowmodes { .. }
            | ServerEvent::ChannelStartTyping { .. }
            | ServerEvent::ChannelStopTyping { .. }
            | ServerEvent::WebhookCreate(_)
            | ServerEvent::WebhookUpdate { .. }
            | ServerEvent::WebhookDelete { .. }
            | ServerEvent::Ignored => {}
        }
    }

    /// Reads a frame like the connection does. Only the fuzzing target uses it.
    #[cfg(feature = "fuzzing")]
    pub fn read_frame(&mut self, text: &str) {
        use crate::events::{Frame, parse};
        for frame in parse(text) {
            match frame {
                Frame::Ready(ready) => self.ready(*ready),
                Frame::Event(event) => self.apply(&event),
                Frame::Authenticated | Frame::Pong | Frame::Error(_) | Frame::Logout => {}
            }
        }
    }

    fn wipe(&mut self, user: &Id, flags: i32) {
        // The end of the own session arrives as a `Logout`.
        if *user == self.me {
            return;
        }
        if let Some(user) = self.users.get_mut(user) {
            user.flags = flags.cast_unsigned();
            user.relationship = crate::model::RelationshipStatus::None;
            user.online = false;
        }
        for members in self.members.values_mut() {
            members.remove(user);
        }
        let conversations: Vec<Id> = self
            .channels
            .values()
            .filter(|channel| matches!(channel, Channel::DirectMessage(dm) if dm.recipients.contains(user)))
            .map(|channel| channel.id().clone())
            .collect();
        for channel in &conversations {
            self.remove_channel(channel);
        }
        for channel in self.channels.values_mut() {
            if let Channel::Group(group) = channel {
                group.recipients.retain(|recipient| recipient != user);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::events::{Frame, parse};
    use crate::permissions::Permissions;

    fn id(number: u8) -> String {
        format!("01ARZ3NDEKTSV4RRFFQ69G5F{number:02}")
    }

    /// Any event about a few objects, so that the events meet each other.
    fn event() -> impl Strategy<Value = Value> {
        (0u8..16, 0u8..4, 0u8..4, 0u8..4).prop_map(|(kind, a, b, c)| {
            let (a, b, c) = (id(a), id(b), id(c));
            let user = json!({
                "_id": a, "username": "u", "discriminator": "0001", "relationship": "None", "online": true
            });
            let server = json!({
                "_id": a, "owner": b, "name": "s", "channels": [c], "default_permissions": -1,
                "roles": { &c: { "_id": c, "name": "r", "permissions": { "a": 1, "d": -1 }, "rank": -5 } }
            });
            let text = json!({ "channel_type": "TextChannel", "_id": a, "server": b, "name": "c" });
            let member = json!({
                "_id": { "server": a, "user": b }, "joined_at": "2026-01-01T00:00:00Z", "roles": [c]
            });
            let mut created = text.clone();
            created["type"] = "ChannelCreate".into();
            match kind {
                0 => json!({ "type": "Ready", "users": [user], "servers": [server], "channels": [text], "members": [member] }),
                1 => json!({ "type": "ServerCreate", "id": a, "server": server, "channels": [text], "emojis": [] }),
                2 => json!({ "type": "ServerDelete", "id": a }),
                3 => json!({ "type": "ServerMemberJoin", "id": a, "user": b, "member": member }),
                4 => json!({ "type": "ServerMemberLeave", "id": a, "user": b }),
                5 => json!({ "type": "ServerRoleDelete", "id": a, "role_id": c }),
                6 => json!({ "type": "ServerRoleRanksUpdate", "id": a, "ranks": [c] }),
                7 => created,
                8 => json!({
                    "type": "ChannelCreate", "channel_type": "Group", "_id": a, "name": "g", "owner": b, "recipients": [b, c]
                }),
                9 => json!({ "type": "ChannelDelete", "id": a }),
                10 => json!({ "type": "ChannelGroupJoin", "id": a, "user": b }),
                11 => json!({ "type": "ChannelGroupLeave", "id": a, "user": b }),
                12 => json!({ "type": "Message", "_id": a, "channel": b, "author": c, "mentions": [id(0)] }),
                13 => json!({ "type": "ChannelAck", "id": a, "user": id(0), "message_id": b }),
                14 => json!({ "type": "UserPlatformWipe", "user_id": a, "flags": -1 }),
                _ => json!({ "type": "UserRelationship", "id": b, "user": user }),
            }
        })
    }

    #[test]
    fn a_message_does_not_end_a_friendship() {
        let mut state = StoatState::new(Id::parse(id(0)).unwrap());
        let friend = Id::parse(id(1)).unwrap();
        let person = |relationship: &str| {
            json!({ "_id": id(1), "username": "u", "discriminator": "0001",
                    "relationship": relationship, "online": true })
        };
        for event in [
            json!({ "type": "UserRelationship", "id": id(0), "user": person("Friend") }),
            json!({ "type": "Message", "_id": id(2), "channel": id(3), "author": id(1), "user": person("None") }),
        ] {
            for frame in parse(&event.to_string()) {
                let Frame::Event(event) = frame else {
                    panic!("{frame:?}")
                };
                state.apply(&event);
            }
        }
        assert_eq!(
            state.user(&friend).unwrap().relationship,
            crate::model::RelationshipStatus::Friend
        );
    }

    proptest! {
        #[test]
        fn i6_any_order_of_events_keeps_the_state_consistent(events in prop::collection::vec(event(), 0..60)) {
            let mut state = StoatState::new(Id::parse(id(0)).unwrap());
            for event in events {
                for frame in parse(&event.to_string()) {
                    match frame {
                        Frame::Ready(ready) => state.ready(*ready),
                        Frame::Event(event) => state.apply(&event),
                        other => prop_assert!(false, "{other:?}"),
                    }
                }
                prop_assert!(state.members.keys().all(|server| state.servers.contains_key(server)));
                for channel in state.channels() {
                    let permissions = state.channel_permissions(channel.id(), SystemTime::now());
                    let outsider = match channel.server() {
                        Some(server) => state.server(server).is_none_or(|s| s.owner != *state.me())
                            && state.member(server, state.me()).is_none(),
                        None => !channel.recipients().contains(state.me()) && !matches!(channel, Channel::Group(g) if g.owner == *state.me()),
                    };
                    prop_assert!(!outsider || permissions == Permissions::NONE, "{channel:?}");
                }
            }
        }
    }
}
