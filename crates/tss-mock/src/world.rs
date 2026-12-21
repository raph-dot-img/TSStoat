//! State of the simulated instance. The objects are JSON documents, as the API sends them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::mpsc;

use crate::id::Ids;
use crate::spec::SPEC;

pub(crate) type Fail = (u16, Value);
pub(crate) type Outcome<T> = Result<T, Fail>;

/// Error answer, with the status that the real server uses.
pub(crate) fn fail<T>(kind: &str) -> Outcome<T> {
    let status = match kind {
        "InvalidCredentials" | "InvalidSession" | "NotAuthenticated" | "InvalidToken" => 401,
        "UnverifiedAccount"
        | "LockedOut"
        | "NotFriends"
        | "BlockedByOther"
        | "GroupTooLarge"
        | "NotOwner"
        | "Banned"
        | "NotElevated"
        | "CannotEditMessage"
        | "CannotDeleteMessage" => 403,
        "NotFound" | "UnknownUser" | "UnknownChannel" | "UnknownServer" | "UnknownMessage"
        | "InvalidRole" | "NotInGroup" => 404,
        "AlreadyFriends" | "AlreadySentRequest" | "Blocked" | "AlreadyInGroup"
        | "AlreadyInServer" | "UsernameTaken" => 409,
        "PayloadTooLarge" | "EmptyMessage" | "FileTooLarge" | "FileTooSmall" => 422,
        "InternalError" => 500,
        _ => 400,
    };
    Err((status, json!({ "type": kind, "location": "tss-mock" })))
}

pub(crate) fn missing(permission: &str) -> Fail {
    (
        403,
        json!({ "type": "MissingPermission", "permission": permission, "location": "tss-mock" }),
    )
}

pub(crate) fn date(moment: OffsetDateTime) -> String {
    moment.format(&Rfc3339).unwrap_or_default()
}

pub(crate) fn now() -> String {
    date(OffsetDateTime::now_utc())
}

pub(crate) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub(crate) fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn has(value: &Value, item: &str) -> bool {
    list(value).iter().any(|value| value == item)
}

pub(crate) fn remove_item(value: &mut Value, item: &str) {
    if let Some(values) = value.as_array_mut() {
        values.retain(|value| value != item);
    }
}

pub(crate) struct Account {
    pub(crate) email: String,
    pub(crate) password: String,
    /// Secret and `true` when it is active.
    pub(crate) totp: Option<(String, bool)>,
    pub(crate) recovery: Vec<String>,
    pub(crate) settings: Map<String, Value>,
    pub(crate) policy_accepted: bool,
}

pub(crate) struct Session {
    pub(crate) id: String,
    pub(crate) user: String,
    pub(crate) token: String,
    pub(crate) name: String,
}

pub(crate) struct Ticket {
    pub(crate) user: String,
    /// `true` for a confirmation of identity, `false` for a sign-in that waits for a code.
    pub(crate) validated: bool,
    pub(crate) failures: u32,
}

pub(crate) struct Stored {
    pub(crate) object: Value,
    pub(crate) bytes: Vec<u8>,
    pub(crate) uploader: String,
    pub(crate) used: bool,
}

pub(crate) enum Outgoing {
    Text(String),
    /// Ends the connection without a goodbye.
    Cut,
}

pub(crate) struct Connection {
    pub(crate) id: u64,
    pub(crate) user: String,
    pub(crate) session: String,
    pub(crate) sender: mpsc::UnboundedSender<Outgoing>,
    /// Message event kept back by `Hostility::reorder`.
    pub(crate) held: Option<Value>,
}

/// What the simulated server does wrong on purpose. The real server is trusted with nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hostility {
    /// Sends each message event twice.
    pub replay: bool,
    /// Keeps a message event until the next one, and sends the newest first.
    pub reorder: bool,
    /// Never sends the message events. The history still has the messages.
    pub drop: bool,
    /// Author that replaces the real one in every message.
    pub forge_author: Option<String>,
    /// Channel that replaces the real one in every message.
    pub forge_channel: Option<String>,
    /// Person added to the members of every group.
    pub ghost_member: Option<String>,
    /// Replaces each answer of the API with this number of bytes, without a length header.
    pub giant_answers: Option<usize>,
    /// Never answers on the event connections.
    pub silent: bool,
}

/// A failure for the next calls of one operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fault {
    /// Error answer. The call has no effect.
    Status(u16),
    /// The connection breaks before the call has an effect.
    LostRequest,
    /// The call has its effect, then the connection breaks.
    LostAnswer,
    /// Redirect to this address. The call has no effect.
    Redirect(String),
    /// Success answer with this body. The call has no effect.
    Body(String),
    /// Correct answer after this number of milliseconds.
    Delay(u64),
}

/// Something that a client sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Record {
    /// Operation of the specification, `UPLOAD /{tag}`, `DOWNLOAD`, `PROXY` or `WEBSOCKET`.
    pub operation: String,
    pub path: String,
    /// Account of the session token, empty without a token.
    pub user: String,
    pub body: Vec<u8>,
}

pub(crate) struct World {
    pub(crate) ids: Ids,
    pub(crate) base: String,
    pub(crate) rate_limits: bool,
    pub(crate) windows: HashMap<String, (Instant, u32)>,
    pub(crate) accounts: BTreeMap<String, Account>,
    pub(crate) sessions: Vec<Session>,
    pub(crate) tickets: HashMap<String, Ticket>,
    pub(crate) users: BTreeMap<String, Value>,
    pub(crate) profiles: HashMap<String, Value>,
    /// Relationship of the first person with the second one.
    pub(crate) relations: BTreeMap<(String, String), &'static str>,
    pub(crate) channels: BTreeMap<String, Value>,
    pub(crate) servers: BTreeMap<String, Value>,
    /// Server, then person.
    pub(crate) members: BTreeMap<(String, String), Value>,
    /// Channel, then message.
    pub(crate) messages: HashMap<String, BTreeMap<String, Value>>,
    pub(crate) nonces: HashSet<String>,
    pub(crate) emojis: BTreeMap<String, Value>,
    pub(crate) invites: BTreeMap<String, Value>,
    pub(crate) bans: BTreeMap<(String, String), Option<String>>,
    pub(crate) webhooks: BTreeMap<String, Value>,
    pub(crate) audit: Vec<Value>,
    pub(crate) reports: Vec<Value>,
    pub(crate) files: HashMap<String, Stored>,
    /// Channel and person.
    pub(crate) unreads: BTreeMap<(String, String), Value>,
    /// Person and channel or server.
    pub(crate) notifications: BTreeMap<(String, String), Value>,
    pub(crate) connections: Vec<Connection>,
    pub(crate) hostility: Hostility,
    pub(crate) faults: Vec<(String, Fault)>,
    pub(crate) records: Vec<Record>,
    pub(crate) violations: Vec<String>,
}

const VIEW: u64 = 1 << 20 | 1 << 21;
pub(crate) const ALL: u64 = 0x000F_FFFF_FFFF_FFFF;
const DIRECT_MESSAGE: u64 = VIEW
    | 1 << 22
    | 1 << 25
    | 1 << 26
    | 1 << 27
    | 1 << 30
    | 1 << 31
    | 1 << 36
    | 1 << 32
    | 1
    | 1 << 29
    | 1 << 28;
pub(crate) const SERVER_DEFAULT: u64 = VIEW
    | 1 << 22
    | 1 << 25
    | 1 << 26
    | 1 << 27
    | 1 << 30
    | 1 << 31
    | 1 << 36
    | 1 << 32
    | 1 << 29
    | 1 << 10
    | 1 << 12
    | 1 << 41;

fn apply(permissions: u64, change: &Value) -> u64 {
    (permissions | change["a"].as_u64().unwrap_or(0)) & !change["d"].as_u64().unwrap_or(0)
}

impl World {
    pub(crate) fn new(base: String, rate_limits: bool) -> Self {
        Self {
            ids: Ids::default(),
            base,
            rate_limits,
            windows: HashMap::new(),
            accounts: BTreeMap::new(),
            sessions: Vec::new(),
            tickets: HashMap::new(),
            users: BTreeMap::new(),
            profiles: HashMap::new(),
            relations: BTreeMap::new(),
            channels: BTreeMap::new(),
            servers: BTreeMap::new(),
            members: BTreeMap::new(),
            messages: HashMap::new(),
            nonces: HashSet::new(),
            emojis: BTreeMap::new(),
            invites: BTreeMap::new(),
            bans: BTreeMap::new(),
            webhooks: BTreeMap::new(),
            audit: Vec::new(),
            reports: Vec::new(),
            files: HashMap::new(),
            unreads: BTreeMap::new(),
            notifications: BTreeMap::new(),
            connections: Vec::new(),
            hostility: Hostility::default(),
            faults: Vec::new(),
            records: Vec::new(),
            violations: Vec::new(),
        }
    }

    pub(crate) fn create_user(&mut self, username: &str, email: &str, password: &str) -> String {
        let id = self.ids.old();
        self.accounts.insert(
            id.clone(),
            Account {
                email: email.into(),
                password: password.into(),
                totp: None,
                recovery: Vec::new(),
                settings: Map::new(),
                policy_accepted: true,
            },
        );
        self.users.insert(
            id.clone(),
            json!({ "_id": id, "username": username, "discriminator": "0001" }),
        );
        let saved = self.ids.next();
        self.channels.insert(
            saved.clone(),
            json!({ "channel_type": "SavedMessages", "_id": saved, "user": id }),
        );
        id
    }

    pub(crate) fn session(&mut self, user: &str, name: &str) -> (String, String) {
        let (id, token) = (self.ids.next(), crate::id::token());
        self.sessions.push(Session {
            id: id.clone(),
            user: user.into(),
            token: token.clone(),
            name: name.into(),
        });
        (id, token)
    }

    pub(crate) fn relation(&self, a: &str, b: &str) -> &'static str {
        if a == b {
            return "User";
        }
        self.relations
            .get(&(a.to_owned(), b.to_owned()))
            .copied()
            .unwrap_or("None")
    }

    pub(crate) fn relate(&mut self, a: &str, b: &str, status: (&'static str, &'static str)) {
        self.relations.insert((a.into(), b.into()), status.0);
        self.relations.insert((b.into(), a.into()), status.1);
        for (viewer, other) in [(a, b), (b, a)] {
            let event = json!({ "type": "UserRelationship", "id": viewer, "user": self.view(other, viewer) });
            self.publish(&[viewer.to_owned()], &event);
        }
    }

    /// A user as another one sees them.
    pub(crate) fn view(&self, user: &str, viewer: &str) -> Value {
        let mut object = self.users.get(user).cloned().unwrap_or_else(
            || json!({ "_id": user, "username": "Unknown", "discriminator": "0000" }),
        );
        let invisible = object["status"]["presence"] == "Invisible";
        object["relationship"] = self.relation(viewer, user).into();
        object["online"] = (self.connections.iter().any(|c| c.user == user)
            && (!invisible || user == viewer))
            .into();
        if user == viewer {
            object["relations"] = self
                .relations
                .iter()
                .filter(|((from, _), _)| from == user)
                .map(|((_, to), status)| json!({ "_id": to, "status": status }))
                .collect();
        }
        object
    }

    pub(crate) fn views<'a>(
        &self,
        users: impl IntoIterator<Item = &'a str>,
        viewer: &str,
    ) -> Value {
        let unique: std::collections::BTreeSet<&str> = users.into_iter().collect();
        unique
            .into_iter()
            .map(|user| self.view(user, viewer))
            .collect()
    }

    fn roles_of(&self, server: &Value, user: &str) -> Vec<(i64, String)> {
        let member = &self.members[&(text(&server["_id"]).to_owned(), user.to_owned())];
        let mut roles: Vec<_> = list(&member["roles"])
            .iter()
            .filter_map(|id| {
                Some((
                    server["roles"].get(text(id))?["rank"].as_i64()?,
                    text(id).to_owned(),
                ))
            })
            .collect();
        roles.sort_by(|a, b| b.cmp(a));
        roles
    }

    fn timed_out(&self, server: &str, user: &str) -> bool {
        self.members[&(server.to_owned(), user.to_owned())]["timeout"]
            .as_str()
            .and_then(|date| OffsetDateTime::parse(date, &Rfc3339).ok())
            .is_some_and(|end| end > OffsetDateTime::now_utc())
    }

    pub(crate) fn is_member(&self, server: &str, user: &str) -> bool {
        self.members
            .contains_key(&(server.to_owned(), user.to_owned()))
    }

    pub(crate) fn server_permissions(&self, server: &str, user: &str) -> u64 {
        let Some(object) = self.servers.get(server) else {
            return 0;
        };
        if object["owner"] == user {
            return ALL;
        }
        if !self.is_member(server, user) {
            return 0;
        }
        let start = object["default_permissions"].as_u64().unwrap_or(0);
        let all = self
            .roles_of(object, user)
            .iter()
            .fold(start, |all, (_, role)| {
                apply(all, &object["roles"][role]["permissions"])
            });
        if self.timed_out(server, user) {
            all & VIEW
        } else {
            all
        }
    }

    pub(crate) fn permissions(&self, channel: &str, user: &str) -> u64 {
        let Some(channel) = self.channels.get(channel) else {
            return 0;
        };
        match text(&channel["channel_type"]) {
            "SavedMessages" if channel["user"] == user => ALL,
            "DirectMessage" if has(&channel["recipients"], user) => {
                let friends = list(&channel["recipients"])
                    .iter()
                    .any(|other| self.relation(user, text(other)) == "Friend");
                if friends { DIRECT_MESSAGE } else { VIEW }
            }
            "Group" if channel["owner"] == user => ALL,
            "Group" if has(&channel["recipients"], user) => {
                VIEW | channel["permissions"].as_u64().unwrap_or(DIRECT_MESSAGE)
            }
            "TextChannel" => {
                let server = text(&channel["server"]);
                let Some(object) = self.servers.get(server) else {
                    return 0;
                };
                if object["owner"] == user {
                    return ALL;
                }
                if !self.is_member(server, user) {
                    return 0;
                }
                let roles = self.roles_of(object, user);
                let mut all = apply(
                    object["default_permissions"].as_u64().unwrap_or(0),
                    &channel["default_permissions"],
                );
                for (_, role) in &roles {
                    all = apply(all, &object["roles"][role]["permissions"]);
                }
                for (_, role) in &roles {
                    all = apply(all, &channel["role_permissions"][role]);
                }
                if self.timed_out(server, user) {
                    all &= VIEW;
                }
                if all & (1 << 20) == 0 { 0 } else { all }
            }
            _ => 0,
        }
    }

    /// Everyone who can see a channel.
    pub(crate) fn audience(&self, channel: &str) -> Vec<String> {
        self.accounts
            .keys()
            .filter(|user| self.permissions(channel, user) & (1 << 20) != 0)
            .cloned()
            .collect()
    }

    pub(crate) fn server_audience(&self, server: &str) -> Vec<String> {
        self.members
            .keys()
            .filter(|(id, _)| id == server)
            .map(|(_, user)| user.clone())
            .collect()
    }

    /// Sends an event to every connection of these people.
    pub(crate) fn publish(&mut self, users: &[String], event: &Value) {
        let checked = match text(&event["type"]) {
            "Message" => SPEC.check_object("Message", event),
            "ChannelCreate" => SPEC.check_object("Channel", event),
            "UserRelationship" => SPEC.check_object("User", &event["user"]),
            "ServerCreate" => SPEC.check_object("Server", &event["server"]),
            "ServerMemberJoin" => SPEC.check_object("Member", &event["member"]),
            _ => Ok(()),
        };
        if let Err(violation) = checked {
            self.violations.push(format!("event: {violation}"));
        }
        let mut event = event.clone();
        self.hostility.corrupt(&mut event);
        let is_message = event["type"] == "Message";
        let (drop, reorder, replay) = match is_message {
            true => (
                self.hostility.drop,
                self.hostility.reorder,
                self.hostility.replay,
            ),
            false => (false, false, false),
        };
        if drop {
            return;
        }
        for connection in self
            .connections
            .iter_mut()
            .filter(|connection| users.contains(&connection.user))
        {
            if reorder && connection.held.is_none() {
                connection.held = Some(event.clone());
                continue;
            }
            for event in [
                Some(event.clone()),
                connection.held.take(),
                replay.then(|| event.clone()),
            ]
            .into_iter()
            .flatten()
            {
                let _ = connection.sender.send(Outgoing::Text(event.to_string()));
            }
        }
    }

    pub(crate) fn publish_channel(&mut self, channel: &str, event: &Value) {
        self.publish(&self.audience(channel), event);
    }

    pub(crate) fn publish_server(&mut self, server: &str, event: &Value) {
        self.publish(&self.server_audience(server), event);
    }

    /// First event of a connection.
    pub(crate) fn ready(&self, user: &str, fields: &[String]) -> Value {
        let servers: Vec<&Value> = self
            .servers
            .values()
            .filter(|server| self.is_member(text(&server["_id"]), user))
            .collect();
        let mine = |id: &Value| servers.iter().any(|server| server["_id"] == *id);
        let channels: Vec<&Value> = self
            .channels
            .values()
            .filter(|channel| self.permissions(text(&channel["_id"]), user) & (1 << 20) != 0)
            .collect();
        let known = channels
            .iter()
            .flat_map(|channel| list(&channel["recipients"]))
            .map(text)
            .chain(
                self.relations
                    .keys()
                    .filter(|(from, _)| from == user)
                    .map(|(_, to)| to.as_str()),
            )
            .chain([user]);
        let mut event = Map::from_iter([("type".to_owned(), json!("Ready"))]);
        for field in fields {
            let value = match field.as_str() {
                "users" => self.views(known.clone(), user),
                "servers" => json!(servers),
                "channels" => json!(channels),
                "members" => self
                    .members
                    .iter()
                    .filter(|((_, id), _)| id == user)
                    .map(|(_, member)| member.clone())
                    .collect(),
                "emojis" => self
                    .emojis
                    .values()
                    .filter(|emoji| mine(&emoji["parent"]["id"]))
                    .cloned()
                    .collect(),
                "channel_unreads" => self.unreads_of(user),
                "policy_changes" => self.policy_changes(user),
                "notification_settings" => self
                    .notifications
                    .iter()
                    .filter(|((id, _), _)| id == user)
                    .map(|((_, target), preference)| {
                        let kind = if self.servers.contains_key(target) {
                            "server"
                        } else {
                            "channel"
                        };
                        json!({ kind: target, "preference": preference })
                    })
                    .collect(),
                _ => continue,
            };
            event.insert(field.clone(), value);
        }
        let mut event = Value::Object(event);
        self.hostility.corrupt(&mut event);
        event
    }

    pub(crate) fn unreads_of(&self, user: &str) -> Value {
        self.unreads
            .iter()
            .filter(|((_, id), _)| id == user)
            .map(|(_, unread)| unread.clone())
            .collect()
    }

    fn policy_changes(&self, user: &str) -> Value {
        if self
            .accounts
            .get(user)
            .is_none_or(|account| account.policy_accepted)
        {
            return json!([]);
        }
        json!([{ "created_time": now(), "effective_time": now(), "description": "New terms", "url": "https://example.org/terms" }])
    }

    /// Unread entry of a person in a channel, created when it does not exist.
    pub(crate) fn unread(&mut self, channel: &str, user: &str) -> &mut Value {
        self.unreads
            .entry((channel.to_owned(), user.to_owned()))
            .or_insert_with(
                || json!({ "_id": { "channel": channel, "user": user }, "mentions": [] }),
            )
    }

    /// Writes a system message into a channel.
    pub(crate) fn system_message(&mut self, channel: &str, system: Value) {
        let id = self.ids.next();
        let message =
            json!({ "_id": id, "channel": channel, "author": "0".repeat(26), "system": system });
        self.store_message(channel, message);
    }

    pub(crate) fn store_message(&mut self, channel: &str, message: Value) {
        let id = text(&message["_id"]).to_owned();
        if let Some(object) = self.channels.get_mut(channel) {
            if object["channel_type"] != "SavedMessages" {
                object["last_message_id"] = id.clone().into();
            }
            if object["channel_type"] == "DirectMessage" {
                object["active"] = true.into();
            }
        }
        let mut event = message.clone();
        event["type"] = "Message".into();
        self.messages
            .entry(channel.to_owned())
            .or_default()
            .insert(id, message);
        self.publish_channel(channel, &event);
    }

    pub(crate) fn audit(
        &mut self,
        server: &str,
        user: &str,
        reason: Option<&str>,
        target: Option<&str>,
        action: Value,
    ) {
        let id = self.ids.next();
        self.audit.push(json!({
            "_id": id, "server": server, "user": user, "reason": reason, "target": target, "action": action
        }));
    }

    /// Takes one call from a bucket of 10 seconds. Returns the limit, the rest, the time before
    /// the reset, and `true` when the call is refused.
    pub(crate) fn take(&mut self, bucket: &str, limit: u32) -> (u32, u32, Duration, bool) {
        const WINDOW: Duration = Duration::from_secs(10);
        let (start, used) = self
            .windows
            .entry(bucket.to_owned())
            .or_insert_with(|| (Instant::now(), 0));
        if start.elapsed() >= WINDOW {
            (*start, *used) = (Instant::now(), 0);
        }
        let refused = *used >= limit;
        *used = (*used + 1).min(limit);
        (
            limit,
            limit - *used,
            WINDOW.saturating_sub(start.elapsed()),
            refused,
        )
    }

    pub(crate) fn fault(&mut self, operation: &str) -> Option<Fault> {
        let index = self.faults.iter().position(|(name, _)| name == operation)?;
        Some(self.faults.remove(index).1)
    }

    /// Ends connections: all, or the ones of a session.
    pub(crate) fn disconnect(&mut self, session: Option<&str>, last_event: Option<&Value>) {
        for connection in self
            .connections
            .iter()
            .filter(|c| session.is_none_or(|session| c.session == session))
        {
            if let Some(event) = last_event {
                let _ = connection.sender.send(Outgoing::Text(event.to_string()));
            }
            let _ = connection.sender.send(Outgoing::Cut);
        }
    }
}

impl Hostility {
    /// Changes every message and every group inside a value.
    pub(crate) fn corrupt(&self, value: &mut Value) {
        if self.forge_author.is_none()
            && self.forge_channel.is_none()
            && self.ghost_member.is_none()
        {
            return;
        }
        match value {
            Value::Array(values) => values.iter_mut().for_each(|value| self.corrupt(value)),
            Value::Object(object) => {
                if object.contains_key("author")
                    && object.contains_key("channel")
                    && object.contains_key("_id")
                {
                    for (field, forged) in [
                        ("author", &self.forge_author),
                        ("channel", &self.forge_channel),
                    ] {
                        if let Some(forged) = forged {
                            object.insert(field.into(), forged.clone().into());
                        }
                    }
                }
                if let (Some(ghost), Some(true)) = (
                    &self.ghost_member,
                    object.get("channel_type").map(|kind| kind == "Group"),
                ) && let Some(Value::Array(recipients)) = object.get_mut("recipients")
                {
                    recipients.push(ghost.clone().into());
                }
                object.values_mut().for_each(|value| self.corrupt(value));
            }
            _ => {}
        }
    }
}
