//! Effect of each operation of the API.

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use time::{Duration, OffsetDateTime};

use crate::totp;
use crate::world::{
    Fail, Outcome, SERVER_DEFAULT, Ticket, World, date, fail, has, list, missing, now, remove_item,
    text,
};

pub(crate) struct Request<'a> {
    pub(crate) operation: &'a str,
    pub(crate) params: &'a [String],
    pub(crate) query: &'a HashMap<String, String>,
    pub(crate) body: &'a Value,
    /// Signed-in account, empty without a session.
    pub(crate) user: &'a str,
    pub(crate) session: &'a str,
    pub(crate) mfa_ticket: Option<&'a str>,
    pub(crate) reason: Option<&'a str>,
}

/// Operations that need no session.
const PUBLIC: &[&str] = &[
    "GET /",
    "POST /auth/session/login",
    "GET /invites/{target}",
    "GET /users/{target}/default_avatar",
];

const MANAGE_CHANNEL: (u64, &str) = (1, "ManageChannel");
const MANAGE_SERVER: (u64, &str) = (1 << 1, "ManageServer");
const MANAGE_PERMISSIONS: (u64, &str) = (1 << 2, "ManagePermissions");
const MANAGE_ROLE: (u64, &str) = (1 << 3, "ManageRole");
const MANAGE_CUSTOMISATION: (u64, &str) = (1 << 4, "ManageCustomisation");
const KICK: (u64, &str) = (1 << 6, "KickMembers");
const BAN: (u64, &str) = (1 << 7, "BanMembers");
const TIMEOUT: (u64, &str) = (1 << 8, "TimeoutMembers");
const ASSIGN_ROLES: (u64, &str) = (1 << 9, "AssignRoles");
const NICKNAMES: (u64, &str) = (1 << 11, "ManageNicknames");
const VIEW: (u64, &str) = (1 << 20, "ViewChannel");
const HISTORY: (u64, &str) = (1 << 21, "ReadMessageHistory");
const SEND: (u64, &str) = (1 << 22, "SendMessage");
const MANAGE_MESSAGES: (u64, &str) = (1 << 23, "ManageMessages");
const MANAGE_WEBHOOKS: (u64, &str) = (1 << 24, "ManageWebhooks");
const INVITE: (u64, &str) = (1 << 25, "InviteOthers");
const UPLOAD: (u64, &str) = (1 << 27, "UploadFiles");
const REACT: (u64, &str) = (1 << 29, "React");
const AUDIT: (u64, &str) = (1 << 40, "ViewAuditLogs");

fn need(held: u64, permission: (u64, &str)) -> Outcome<()> {
    if held & permission.0 == 0 {
        Err(missing(permission.1))
    } else {
        Ok(())
    }
}

fn found<T>(value: Option<T>, error: &str) -> Outcome<T> {
    match value {
        Some(value) => Ok(value),
        None => fail(error),
    }
}

/// Copies the fields of a request into an object, then empties the fields named in `remove`.
/// Returns the two parts of the update event.
fn edit(
    object: &mut Value,
    body: &Value,
    fields: &[&str],
    names: &[(&str, &str)],
) -> (Value, Value) {
    let mut data = Map::new();
    for field in fields {
        if let Some(value) = body.get(*field).filter(|value| !value.is_null()) {
            object[*field] = value.clone();
            data.insert((*field).into(), value.clone());
        }
    }
    for name in list(&body["remove"]) {
        if let Some((_, field)) = names.iter().find(|(removed, _)| name == removed)
            && let Some(object) = object.as_object_mut()
        {
            object.remove(*field);
        }
    }
    (
        data.into(),
        body.get("remove").cloned().unwrap_or(json!([])),
    )
}

fn mentions(content: &str) -> Vec<String> {
    content
        .split("<@")
        .skip(1)
        .filter_map(|part| {
            part.get(..26)
                .filter(|_| part.as_bytes().get(26) == Some(&b'>'))
        })
        .map(str::to_owned)
        .collect()
}

impl World {
    /// Uses an uploaded file once.
    fn use_file(&mut self, id: &str, tag: &str, user: &str) -> Outcome<Value> {
        let file = found(self.files.get_mut(id), "NotFound")?;
        if file.used || file.uploader != user || file.object["tag"] != tag {
            return fail("NotFound");
        }
        file.used = true;
        Ok(file.object.clone())
    }

    /// Replaces the file identifiers of a request with file objects.
    fn with_files(&mut self, body: &Value, files: &[(&str, &str)], user: &str) -> Outcome<Value> {
        let mut body = body.clone();
        for (field, tag) in files {
            if let Some(id) = body[*field].as_str().map(str::to_owned) {
                body[*field] = self.use_file(&id, tag, user)?;
            }
        }
        Ok(body)
    }

    fn take_ticket(&mut self, request: &Request) -> Outcome<()> {
        let ticket = found(request.mfa_ticket, "InvalidToken")?;
        match self.tickets.remove(ticket) {
            Some(Ticket {
                user,
                validated: true,
                ..
            }) if user == request.user => Ok(()),
            _ => fail("InvalidToken"),
        }
    }

    /// Ticket that is necessary only when a second factor is active.
    fn take_ticket_with_mfa(&mut self, request: &Request) -> Outcome<()> {
        let active = self.accounts[request.user]
            .totp
            .as_ref()
            .is_some_and(|(_, active)| *active);
        if active || request.mfa_ticket.is_some() {
            self.take_ticket(request)
        } else {
            Ok(())
        }
    }

    fn answer_is_valid(&mut self, user: &str, answer: &Value) -> Outcome<()> {
        let account = found(self.accounts.get_mut(user), "InvalidSession")?;
        let active = account.totp.as_ref().is_some_and(|(_, active)| *active);
        if let Some(password) = answer["password"].as_str() {
            return match (active, password == account.password) {
                (true, _) => fail("DisallowedMFAMethod"),
                (false, true) => Ok(()),
                (false, false) => fail("InvalidCredentials"),
            };
        }
        if let Some(code) = answer["totp_code"].as_str() {
            let valid = active
                && account
                    .totp
                    .as_ref()
                    .is_some_and(|(secret, _)| totp::check(secret, code));
            return if valid { Ok(()) } else { fail("InvalidToken") };
        }
        let code = text(&answer["recovery_code"]);
        let index = found(
            account.recovery.iter().position(|known| known == code),
            "InvalidToken",
        )?;
        account.recovery.remove(index);
        Ok(())
    }

    fn login(&mut self, body: &Value) -> Outcome<Value> {
        let user = if let Some(ticket) = body["mfa_ticket"].as_str() {
            let user = match self.tickets.get(ticket) {
                Some(ticket) if !ticket.validated => ticket.user.clone(),
                _ => return fail("InvalidToken"),
            };
            if let Err(error) = self.answer_is_valid(&user, &body["mfa_response"]) {
                if let Some(entry) = self.tickets.get_mut(ticket) {
                    entry.failures += 1;
                    if entry.failures >= 3 {
                        self.tickets.remove(ticket);
                    }
                }
                return Err(error);
            }
            self.tickets.remove(ticket);
            user
        } else {
            let account = self
                .accounts
                .iter()
                .find(|(_, account)| body["email"] == account.email);
            let (user, account) = found(account, "InvalidCredentials")?;
            if body["password"] != account.password {
                return fail("InvalidCredentials");
            }
            let user = user.clone();
            if self.users[&user]["flags"].as_u64().unwrap_or(0) & 1 != 0 {
                return Ok(json!({ "result": "Disabled", "user_id": user }));
            }
            if account.totp.as_ref().is_some_and(|(_, active)| *active) {
                let ticket = crate::id::token();
                self.tickets.insert(
                    ticket.clone(),
                    Ticket {
                        user,
                        validated: false,
                        failures: 0,
                    },
                );
                return Ok(
                    json!({ "result": "MFA", "ticket": ticket, "allowed_methods": ["Totp", "Recovery"] }),
                );
            }
            user
        };
        let name = body["friendly_name"]
            .as_str()
            .unwrap_or("Unknown")
            .to_owned();
        let (id, token) = self.session(&user, &name);
        Ok(
            json!({ "result": "Success", "_id": id, "user_id": user, "token": token, "name": name, "last_seen": now() }),
        )
    }

    fn end_sessions(&mut self, ended: impl Fn(&crate::world::Session) -> bool) {
        let ids: Vec<String> = self
            .sessions
            .iter()
            .filter(|session| ended(session))
            .map(|session| session.id.clone())
            .collect();
        for id in ids {
            self.sessions.retain(|session| session.id != id);
            self.disconnect(Some(&id), Some(&json!({ "type": "Logout" })));
        }
    }

    fn new_channel(&mut self, server: &str, body: &Value) -> Value {
        let id = self.ids.next();
        let mut channel = json!({ "channel_type": "TextChannel", "_id": id, "server": server, "name": body["name"] });
        edit(&mut channel, body, &["description", "nsfw", "voice"], &[]);
        if body["type"] == "Voice" && channel["voice"].is_null() {
            channel["voice"] = json!({});
        }
        self.channels.insert(id.clone(), channel.clone());
        if let Some(channels) = self
            .servers
            .get_mut(server)
            .and_then(|server| server["channels"].as_array_mut())
        {
            channels.push(id.into());
        }
        channel
    }

    fn visible_channels(&self, server: &str, user: &str) -> Vec<Value> {
        self.channels
            .iter()
            .filter(|(id, channel)| {
                channel["server"] == server && self.permissions(id, user) & VIEW.0 != 0
            })
            .map(|(_, channel)| channel.clone())
            .collect()
    }

    pub(crate) fn join_server(&mut self, server: &str, user: &str) -> Outcome<Value> {
        if self.is_member(server, user) {
            return fail("AlreadyInServer");
        }
        if self
            .bans
            .contains_key(&(server.to_owned(), user.to_owned()))
        {
            return fail("Banned");
        }
        let member =
            json!({ "_id": { "server": server, "user": user }, "joined_at": now(), "roles": [] });
        self.publish_server(
            server,
            &json!({ "type": "ServerMemberJoin", "id": server, "user": user, "member": member }),
        );
        self.members.insert((server.into(), user.into()), member);
        let object = found(self.servers.get_mut(server), "UnknownServer")?;
        object["approximate_member_count"] =
            (object["approximate_member_count"].as_u64().unwrap_or(0) + 1).into();
        let object = object.clone();
        let channels = self.visible_channels(server, user);
        let emojis: Vec<&Value> = self
            .emojis
            .values()
            .filter(|emoji| emoji["parent"]["id"] == server)
            .collect();
        let event = json!({
            "type": "ServerCreate", "id": server, "server": object, "channels": channels, "emojis": emojis, "voice_states": []
        });
        self.publish(&[user.to_owned()], &event);
        if let Some(channel) = object["system_messages"]["user_joined"].as_str() {
            self.system_message(channel, json!({ "type": "user_joined", "id": user }));
        }
        Ok(json!({ "type": "Server", "server": object, "channels": channels }))
    }

    fn leave_server(&mut self, server: &str, user: &str, reason: &str) {
        self.publish_server(
            server,
            &json!({ "type": "ServerMemberLeave", "id": server, "user": user, "reason": reason }),
        );
        self.members.remove(&(server.to_owned(), user.to_owned()));
    }

    fn drop_channel(&mut self, channel: &str) {
        self.publish_channel(channel, &json!({ "type": "ChannelDelete", "id": channel }));
        if let Some(object) = self.channels.remove(channel)
            && let Some(server) = self.servers.get_mut(text(&object["server"]))
        {
            remove_item(&mut server["channels"], channel);
        }
        self.messages.remove(channel);
        self.unreads.retain(|(id, _), _| id != channel);
        self.invites
            .retain(|_, invite| invite["channel"] != channel);
    }

    pub(crate) fn add_to_group(&mut self, group: &str, user: &str, by: &str) -> Outcome<()> {
        let object = found(self.channels.get_mut(group), "UnknownChannel")?;
        if has(&object["recipients"], user) {
            return fail("AlreadyInGroup");
        }
        if list(&object["recipients"]).len() >= 100 {
            return fail("GroupTooLarge");
        }
        if let Some(recipients) = object["recipients"].as_array_mut() {
            recipients.push(user.into());
        }
        let mut created = object.clone();
        created["type"] = "ChannelCreate".into();
        let audience: Vec<String> = self
            .audience(group)
            .into_iter()
            .filter(|id| id != user)
            .collect();
        self.publish(
            &audience,
            &json!({ "type": "ChannelGroupJoin", "id": group, "user": user }),
        );
        self.publish(&[user.to_owned()], &created);
        self.system_message(group, json!({ "type": "user_added", "id": user, "by": by }));
        Ok(())
    }

    fn remove_from_group(
        &mut self,
        group: &str,
        user: &str,
        by: &str,
        silent: bool,
    ) -> Outcome<()> {
        self.publish_channel(
            group,
            &json!({ "type": "ChannelGroupLeave", "id": group, "user": user }),
        );
        let object = found(self.channels.get_mut(group), "UnknownChannel")?;
        remove_item(&mut object["recipients"], user);
        let Some(heir) = object["recipients"][0].as_str().map(str::to_owned) else {
            self.drop_channel(group);
            return Ok(());
        };
        if object["owner"] == user {
            object["owner"] = heir.clone().into();
            self.publish_channel(group, &json!({ "type": "ChannelUpdate", "id": group, "data": { "owner": heir }, "clear": [] }));
            self.system_message(
                group,
                json!({ "type": "channel_ownership_changed", "from": user, "to": heir }),
            );
        }
        if user != by {
            self.system_message(
                group,
                json!({ "type": "user_remove", "id": user, "by": by }),
            );
        } else if !silent {
            self.system_message(group, json!({ "type": "user_left", "id": user }));
        }
        Ok(())
    }

    fn rank(&self, server: &str, user: &str) -> i64 {
        if self.servers[server]["owner"] == user {
            return i64::MIN;
        }
        let member = &self.members[&(server.to_owned(), user.to_owned())];
        list(&member["roles"])
            .iter()
            .filter_map(|role| self.servers[server]["roles"][text(role)]["rank"].as_i64())
            .min()
            .unwrap_or(i64::MAX)
    }

    /// Moderation needs a higher rank than the target.
    fn outrank(&self, server: &str, user: &str, target: &str) -> Outcome<()> {
        if !self.is_member(server, target) {
            return fail("NotFound");
        }
        if self.rank(server, user) < self.rank(server, target) {
            Ok(())
        } else {
            fail("NotElevated")
        }
    }

    fn message(&self, channel: &str, id: &str) -> Outcome<Value> {
        found(
            self.messages
                .get(channel)
                .and_then(|messages| messages.get(id))
                .cloned(),
            "NotFound",
        )
    }

    fn send(&mut self, request: &Request, channel: &str) -> Outcome<Value> {
        let (user, body) = (request.user, request.body);
        let held = self.permissions(channel, user);
        need(held, SEND)?;
        let content = text(&body["content"]);
        let attachments = list(&body["attachments"]);
        if content.is_empty() && attachments.is_empty() && list(&body["embeds"]).is_empty() {
            return fail("EmptyMessage");
        }
        if content.len() > 2000 {
            return fail("PayloadTooLarge");
        }
        if attachments.len() > 5 {
            return Err((
                400,
                json!({ "type": "TooManyAttachments", "max": 5, "location": "tss-mock" }),
            ));
        }
        if list(&body["replies"]).len() > 5 {
            return Err((
                400,
                json!({ "type": "TooManyReplies", "max": 5, "location": "tss-mock" }),
            ));
        }
        if !attachments.is_empty() {
            need(held, UPLOAD)?;
        }
        if let Some(nonce) = body["nonce"].as_str()
            && !self.nonces.insert(nonce.to_owned())
        {
            return fail("InvalidOperation");
        }
        let mut mentioned = mentions(content);
        let mut replies = Vec::new();
        for reply in list(&body["replies"]) {
            match self.message(channel, text(&reply["id"])) {
                Ok(original) => {
                    if reply["mention"] == true {
                        mentioned.push(text(&original["author"]).to_owned());
                    }
                    replies.push(reply["id"].clone());
                }
                Err(error) if reply["fail_if_not_exists"] != false => return Err(error),
                Err(_) => {}
            }
        }
        mentioned.sort();
        mentioned.dedup();
        let files = attachments
            .iter()
            .map(|id| self.use_file(text(id), "attachments", user))
            .collect::<Outcome<Vec<Value>>>()?;
        let id = self.ids.next();
        let mut message = json!({ "_id": id, "channel": channel, "author": user });
        for (field, value) in [
            ("nonce", body["nonce"].clone()),
            ("content", body["content"].clone()),
            ("attachments", files.into()),
            ("mentions", mentioned.clone().into()),
            ("replies", replies.into()),
        ] {
            if !value.is_null() && value != json!([]) {
                message[field] = value;
            }
        }
        let mut seen = message.clone();
        seen["user"] = self.view(user, "");
        if let Some(server) = self.channels[channel]["server"].as_str()
            && let Some(member) = self.members.get(&(server.to_owned(), user.to_owned()))
        {
            seen["member"] = member.clone();
        }
        let mut event = seen.clone();
        event["type"] = "Message".into();
        self.store_message_with_event(channel, message, &event);
        for reader in mentioned
            .iter()
            .filter(|reader| *reader != user && self.accounts.contains_key(*reader))
            .cloned()
            .collect::<Vec<_>>()
        {
            if self.permissions(channel, &reader) & VIEW.0 != 0
                && let Some(mentions) = self.unread(channel, &reader)["mentions"].as_array_mut()
            {
                mentions.push(id.clone().into());
            }
        }
        Ok(seen)
    }

    fn store_message_with_event(&mut self, channel: &str, message: Value, event: &Value) {
        let id = text(&message["_id"]).to_owned();
        if let Some(object) = self.channels.get_mut(channel) {
            if object["channel_type"] != "SavedMessages" {
                object["last_message_id"] = id.clone().into();
            }
            if object["channel_type"] == "DirectMessage" && object["active"] == false {
                object["active"] = true.into();
                let update = json!({ "type": "ChannelUpdate", "id": channel, "data": { "active": true }, "clear": [] });
                self.publish_channel(channel, &update);
            }
        }
        self.messages
            .entry(channel.to_owned())
            .or_default()
            .insert(id, message);
        self.publish_channel(channel, event);
    }

    /// Messages of a channel, by the rules of the query.
    fn history(&self, request: &Request, channel: &str) -> Outcome<Value> {
        let held = self.permissions(channel, request.user);
        need(held, VIEW)?;
        need(held, HISTORY)?;
        let option = |name: &str| match request.body.get(name) {
            Some(Value::Null) | None => request.query.get(name).cloned(),
            Some(Value::String(text)) => Some(text.clone()),
            Some(other) => Some(other.to_string()),
        };
        let empty = Default::default();
        let messages = self.messages.get(channel).unwrap_or(&empty);
        let limit: usize = option("limit")
            .and_then(|limit| limit.parse().ok())
            .unwrap_or(50);
        let (before, after, query) = (option("before"), option("after"), option("query"));
        if let Some(nearby) = option("nearby") {
            let half = limit / 2 + 1;
            let older = messages.range(..nearby.clone()).rev().take(half);
            let newer = messages.range(nearby..).take(half);
            return Ok(self.bulk(
                older
                    .chain(newer)
                    .map(|(_, message)| message.clone())
                    .collect(),
                request,
                &option,
            ));
        }
        let mut selected: Vec<Value> = messages
            .iter()
            .filter(|(id, _)| before.as_ref().is_none_or(|before| *id < before))
            .filter(|(id, _)| after.as_ref().is_none_or(|after| *id > after))
            .filter(|(_, message)| {
                option("pinned")
                    .is_none_or(|pinned| (message["pinned"] == true) == (pinned == "true"))
            })
            .filter(|(_, message)| {
                query.as_ref().is_none_or(|query| {
                    text(&message["content"])
                        .to_lowercase()
                        .contains(&query.to_lowercase())
                })
            })
            .map(|(_, message)| message.clone())
            .collect();
        if option("sort").as_deref() != Some("Oldest") {
            selected.reverse();
        }
        selected.truncate(limit);
        Ok(self.bulk(selected, request, &option))
    }

    fn bulk(
        &self,
        messages: Vec<Value>,
        request: &Request,
        option: &dyn Fn(&str) -> Option<String>,
    ) -> Value {
        if option("include_users").as_deref() != Some("true") {
            return messages.into();
        }
        let authors = messages
            .iter()
            .map(|message| text(&message["author"]))
            .filter(|id| self.users.contains_key(*id));
        let users = self.views(authors.clone(), request.user);
        let server = messages
            .first()
            .map(|message| text(&self.channels[text(&message["channel"])]["server"]))
            .unwrap_or_default();
        let members: Vec<&Value> = self
            .members
            .iter()
            .filter(|((id, user), _)| id == server && authors.clone().any(|author| author == user))
            .map(|(_, m)| m)
            .collect();
        json!({ "messages": messages, "users": users, "members": members })
    }

    fn change_message(
        &mut self,
        channel: &str,
        id: &str,
        data: Value,
        clear: Value,
    ) -> Outcome<Value> {
        let message = found(
            self.messages
                .get_mut(channel)
                .and_then(|messages| messages.get_mut(id)),
            "NotFound",
        )?;
        for (field, value) in data.as_object().into_iter().flatten() {
            message[field] = value.clone();
        }
        if has(&clear, "Pinned")
            && let Some(message) = message.as_object_mut()
        {
            message.remove("pinned");
        }
        let message = message.clone();
        self.publish_channel(channel, &json!({ "type": "MessageUpdate", "id": id, "channel": channel, "data": data, "clear": clear }));
        Ok(message)
    }

    fn react(&mut self, request: &Request, event: &str) -> Outcome<()> {
        let [channel, id, emoji] = request.params else {
            return fail("NotFound");
        };
        need(
            self.permissions(channel, request.user),
            if event == "MessageReact" { REACT } else { VIEW },
        )?;
        let message = found(
            self.messages
                .get_mut(channel)
                .and_then(|messages| messages.get_mut(id)),
            "NotFound",
        )?;
        if message["reactions"].is_null() {
            message["reactions"] = json!({});
        }
        let users = &mut message["reactions"][emoji];
        if event == "MessageReact" {
            match users.as_array_mut() {
                Some(users) if users.iter().any(|user| user == request.user) => {
                    return fail("InvalidOperation");
                }
                Some(users) => users.push(request.user.into()),
                None => *users = json!([request.user]),
            }
        } else {
            if !has(users, request.user) {
                return fail("NotFound");
            }
            remove_item(users, request.user);
            if list(users).is_empty()
                && let Some(reactions) = message["reactions"].as_object_mut()
            {
                reactions.remove(emoji);
            }
        }
        let event = json!({ "type": event, "id": id, "channel_id": channel, "user_id": request.user, "emoji_id": emoji });
        self.publish_channel(channel, &event);
        Ok(())
    }

    fn update_channel(&mut self, channel: &str, data: &Value, clear: &Value) -> Outcome<Value> {
        self.publish_channel(
            channel,
            &json!({ "type": "ChannelUpdate", "id": channel, "data": data, "clear": clear }),
        );
        found(self.channels.get(channel).cloned(), "UnknownChannel")
    }

    fn update_server(&mut self, server: &str, data: &Value, clear: &Value) -> Outcome<Value> {
        self.publish_server(
            server,
            &json!({ "type": "ServerUpdate", "id": server, "data": data, "clear": clear }),
        );
        found(self.servers.get(server).cloned(), "UnknownServer")
    }

    /// Runs one operation. `Null` stands for an answer without a body.
    pub(crate) fn handle(&mut self, request: &Request) -> Outcome<Value> {
        let user = request.user;
        if user.is_empty() && !PUBLIC.contains(&request.operation) {
            return fail("InvalidSession");
        }
        let param = |index: usize| request.params.get(index).map_or("", String::as_str);
        let target = if param(0) == "@me" { user } else { param(0) };
        let group = request
            .operation
            .split(['/', ' '])
            .nth(2)
            .unwrap_or_default();
        if !matches!(group, "auth" | "onboard")
            && self
                .accounts
                .get(user)
                .is_some_and(|account| !account.named)
        {
            return fail("InvalidSession");
        }
        match group {
            "channels" if !target.is_empty() => {
                if !self.channels.contains_key(target) {
                    return fail("NotFound");
                }
                need(self.permissions(target, user), VIEW)?;
            }
            "servers" if !target.is_empty() && !self.is_member(target, user) => {
                return fail("NotFound");
            }
            _ => {}
        }
        match group {
            "auth" => self.auth(request, target),
            "users" => self.people(request, target),
            "channels" => self.conversations(request, target),
            "servers" => self.communities(request, target),
            _ => self.others(request, target),
        }
    }

    fn auth(&mut self, request: &Request, target: &str) -> Outcome<Value> {
        let (user, body) = (request.user, request.body);
        if request.operation == "POST /auth/session/login" {
            return self.login(body);
        }
        let wrong_password = body["current_password"].is_string()
            && body["current_password"] != self.accounts[user].password;
        Ok(match request.operation {
            "GET /auth/account/" => {
                let email = &self.accounts[user].email;
                let (name, host) = email.split_once('@').unwrap_or((email, ""));
                json!({ "_id": user, "email": format!("{}***@{host}", name.get(..1).unwrap_or_default()) })
            }
            "PATCH /auth/account/change/password" => {
                if wrong_password {
                    return fail("InvalidCredentials");
                }
                self.take_ticket_with_mfa(request)?;
                if text(&body["password"]).len() < 8 {
                    return fail("ShortPassword");
                }
                if body["password"] == "password1" {
                    return fail("CompromisedPassword");
                }
                self.account(user)?.password = text(&body["password"]).into();
                Value::Null
            }
            "PATCH /auth/account/change/email" => {
                if wrong_password {
                    return fail("InvalidCredentials");
                }
                self.take_ticket_with_mfa(request)?;
                let email = text(&body["email"]);
                if email.ends_with("@blocked.example") {
                    return fail("Blacklisted");
                }
                if email.ends_with("@unreachable.example") {
                    return fail("EmailFailed");
                }
                self.account(user)?.email = text(&body["email"]).into();
                Value::Null
            }
            "POST /auth/session/logout" => {
                self.end_sessions(|session| session.id == request.session);
                Value::Null
            }
            "GET /auth/session/all" => self
                .sessions
                .iter()
                .filter(|session| session.user == user)
                .map(|session| json!({ "_id": session.id, "name": session.name }))
                .collect(),
            "DELETE /auth/session/all" => {
                self.take_ticket(request)?;
                let own = request
                    .query
                    .get("revoke_self")
                    .is_some_and(|value| value == "true");
                self.end_sessions(|session| {
                    session.user == user && (own || session.id != request.session)
                });
                Value::Null
            }
            "DELETE /auth/session/{id}" => {
                self.take_ticket(request)?;
                if !self
                    .sessions
                    .iter()
                    .any(|session| session.id == target && session.user == user)
                {
                    return fail("NotFound");
                }
                self.end_sessions(|session| session.id == target);
                Value::Null
            }
            "PATCH /auth/session/{id}" => {
                let session = self
                    .sessions
                    .iter_mut()
                    .find(|session| session.id == target && session.user == user);
                let session = found(session, "NotFound")?;
                session.name = text(&body["friendly_name"]).into();
                json!({ "_id": session.id, "name": session.name })
            }
            "PUT /auth/mfa/ticket" => {
                self.answer_is_valid(user, body)?;
                let (id, token) = (self.ids.next(), crate::id::token());
                self.tickets.insert(
                    token.clone(),
                    Ticket {
                        user: user.into(),
                        validated: true,
                        failures: 0,
                    },
                );
                json!({ "_id": id, "account_id": user, "token": token, "validated": true, "authorised": true })
            }
            "GET /auth/mfa/" => {
                let account = self.account(user)?;
                let totp = account.totp.as_ref().is_some_and(|(_, active)| *active);
                json!({ "totp_mfa": totp, "recovery_active": !account.recovery.is_empty() })
            }
            "GET /auth/mfa/methods" => {
                let account = self.account(user)?;
                match account.totp.as_ref().is_some_and(|(_, active)| *active) {
                    true if account.recovery.is_empty() => json!(["Totp"]),
                    true => json!(["Totp", "Recovery"]),
                    false => json!(["Password"]),
                }
            }
            "POST /auth/mfa/recovery" => {
                self.take_ticket(request)?;
                json!(self.accounts[user].recovery)
            }
            "PATCH /auth/mfa/recovery" => {
                self.take_ticket(request)?;
                let codes: Vec<String> = (0..10)
                    .map(|_| crate::id::token()[42..].to_lowercase())
                    .collect();
                self.account(user)?.recovery = codes.clone();
                json!(codes)
            }
            "POST /auth/mfa/totp" => {
                self.take_ticket(request)?;
                let secret = totp::secret(crate::id::random());
                let account = self.account(user)?;
                if account.totp.as_ref().is_some_and(|(_, active)| *active) {
                    return fail("TotpAlreadyEnabled");
                }
                account.totp = Some((secret.clone(), false));
                json!({ "secret": secret })
            }
            "PUT /auth/mfa/totp" => match &mut self.account(user)?.totp {
                Some((secret, active)) if totp::check(secret, text(&body["totp_code"])) => {
                    *active = true;
                    Value::Null
                }
                _ => return fail("InvalidToken"),
            },
            "DELETE /auth/mfa/totp" => {
                self.take_ticket(request)?;
                self.account(user)?.totp = None;
                Value::Null
            }
            _ => return fail("FeatureDisabled"),
        })
    }

    fn account(&mut self, user: &str) -> Outcome<&mut crate::world::Account> {
        found(self.accounts.get_mut(user), "InvalidSession")
    }

    fn people(&mut self, request: &Request, target: &str) -> Outcome<Value> {
        let (user, body) = (request.user, request.body);
        if !target.is_empty() && !self.users.contains_key(target) {
            return fail("NotFound");
        }
        if request.operation.ends_with("/friend") || request.operation.ends_with("/block") {
            let by_name = request.operation == "POST /users/friend";
            let other = if by_name {
                let found_user = self.users.iter().find(|(_, u)| {
                    body["username"]
                        == format!("{}#{}", text(&u["username"]), text(&u["discriminator"]))
                });
                found(found_user.map(|(id, _)| id.clone()), "NotFound")?
            } else {
                target.to_owned()
            };
            if other == user {
                return fail("InvalidOperation");
            }
            let status = match (request.operation, self.relation(user, &other)) {
                ("PUT /users/{target}/block", "Blocked") => return fail("NoEffect"),
                ("PUT /users/{target}/block", "BlockedOther") => ("Blocked", "Blocked"),
                ("PUT /users/{target}/block", _) => ("Blocked", "BlockedOther"),
                ("DELETE /users/{target}/block", "Blocked")
                    if self.relation(&other, user) == "Blocked" =>
                {
                    ("BlockedOther", "Blocked")
                }
                ("DELETE /users/{target}/block", "Blocked") => ("None", "None"),
                ("DELETE /users/{target}/friend", "Friend" | "Incoming" | "Outgoing") => {
                    ("None", "None")
                }
                ("DELETE /users/{target}/friend" | "DELETE /users/{target}/block", _) => {
                    return fail("NoEffect");
                }
                (_, "Friend") => return fail("AlreadyFriends"),
                (_, "Outgoing") => return fail("AlreadySentRequest"),
                (_, "Blocked") => return fail("Blocked"),
                (_, "BlockedOther") => return fail("BlockedByOther"),
                (_, "Incoming") => ("Friend", "Friend"),
                _ => ("Outgoing", "Incoming"),
            };
            self.relate(user, &other, status);
            return Ok(self.view(&other, user));
        }
        Ok(match request.operation {
            "GET /users/@me" | "GET /users/{target}" => {
                self.view(if target.is_empty() { user } else { target }, user)
            }
            "PATCH /users/{target}" => {
                if target != user {
                    return fail("NotPrivileged");
                }
                let body = self.with_files(body, &[("avatar", "avatars")], user)?;
                let profile =
                    self.with_files(&body["profile"], &[("background", "backgrounds")], user)?;
                let entry = self.profiles.entry(user.into()).or_insert(json!({}));
                let removed = json!({ "content": profile["content"], "background": profile["background"], "remove": body["remove"] });
                edit(
                    entry,
                    &removed,
                    &["content", "background"],
                    &[
                        ("ProfileContent", "content"),
                        ("ProfileBackground", "background"),
                    ],
                );
                let object = found(self.users.get_mut(user), "NotFound")?;
                let (data, clear) = edit(
                    object,
                    &body,
                    &["display_name", "pronouns", "avatar", "status"],
                    &[
                        ("Avatar", "avatar"),
                        ("DisplayName", "display_name"),
                        ("Pronouns", "pronouns"),
                    ],
                );
                for (name, field) in [("StatusText", "text"), ("StatusPresence", "presence")] {
                    if has(&clear, name)
                        && let Some(status) = object["status"].as_object_mut()
                    {
                        status.remove(field);
                    }
                }
                self.user_update(user, &data, &clear);
                self.view(user, user)
            }
            "PATCH /users/@me/username" => {
                if body["password"] != self.accounts[user].password {
                    return fail("InvalidCredentials");
                }
                // The real server refuses the names of its team.
                if body["username"] == "admin" {
                    return fail("InvalidUsername");
                }
                let object = found(self.users.get_mut(user), "NotFound")?;
                object["username"] = body["username"].clone();
                self.user_update(user, &json!({ "username": body["username"] }), &json!([]));
                self.view(user, user)
            }
            "GET /users/{target}/flags" => {
                json!({ "flags": self.users[target]["flags"].as_u64().unwrap_or(0) })
            }
            "GET /users/{target}/profile" => {
                self.profiles.get(target).cloned().unwrap_or(json!({}))
            }
            "GET /users/dms" => self
                .channels
                .values()
                .filter(|channel| has(&channel["recipients"], user))
                .cloned()
                .collect(),
            "GET /users/{target}/dm" => return self.open_dm(user, target),
            "GET /users/{target}/mutual" => {
                if target == user {
                    return fail("InvalidOperation");
                }
                let friends = |id: &str| -> Vec<String> {
                    self.relations
                        .iter()
                        .filter(|((from, _), status)| from == id && **status == "Friend")
                        .map(|((_, to), _)| to.clone())
                        .collect()
                };
                let mine = friends(user);
                let users: Vec<String> = friends(target)
                    .into_iter()
                    .filter(|id| mine.contains(id))
                    .collect();
                let servers: Vec<&String> = self
                    .servers
                    .keys()
                    .filter(|id| self.is_member(id, user) && self.is_member(id, target))
                    .collect();
                let channels: Vec<&String> = self
                    .channels
                    .iter()
                    .filter(|(_, c)| {
                        c["channel_type"] == "Group"
                            && has(&c["recipients"], user)
                            && has(&c["recipients"], target)
                    })
                    .map(|(id, _)| id)
                    .collect();
                json!({ "users": users, "servers": servers, "channels": channels })
            }
            _ => return fail("FeatureDisabled"),
        })
    }

    pub(crate) fn open_dm(&mut self, user: &str, target: &str) -> Outcome<Value> {
        if target == user {
            return found(
                self.channels
                    .values()
                    .find(|channel| channel["user"] == user)
                    .cloned(),
                "NotFound",
            );
        }
        let existing = self.channels.values().find(|channel| {
            channel["channel_type"] == "DirectMessage"
                && has(&channel["recipients"], user)
                && has(&channel["recipients"], target)
        });
        if let Some(channel) = existing {
            return Ok(channel.clone());
        }
        let id = self.ids.next();
        let channel = json!({ "channel_type": "DirectMessage", "_id": id, "active": true, "recipients": [user, target] });
        self.channels.insert(id.clone(), channel.clone());
        let mut event = channel.clone();
        event["type"] = "ChannelCreate".into();
        self.publish_channel(&id, &event);
        Ok(channel)
    }

    /// Tells the friends and the people of the same servers and groups.
    pub(crate) fn user_update(&mut self, user: &str, data: &Value, clear: &Value) {
        let audience: Vec<String> = self
            .accounts
            .keys()
            .filter(|other| {
                *other == user
                    || self.relation(user, other) == "Friend"
                    || self
                        .servers
                        .keys()
                        .any(|id| self.is_member(id, user) && self.is_member(id, other))
                    || self
                        .channels
                        .values()
                        .any(|c| has(&c["recipients"], user) && has(&c["recipients"], other))
            })
            .cloned()
            .collect();
        self.publish(
            &audience,
            &json!({ "type": "UserUpdate", "id": user, "data": data, "clear": clear }),
        );
    }

    fn conversations(&mut self, request: &Request, target: &str) -> Outcome<Value> {
        let (user, body) = (request.user, request.body);
        let held = self.permissions(target, user);
        let server = self
            .channels
            .get(target)
            .and_then(|channel| channel["server"].as_str())
            .map(str::to_owned);
        let second = request.params.get(1).map_or("", String::as_str);
        Ok(match request.operation {
            "GET /channels/{target}" => self.channels[target].clone(),
            "PATCH /channels/{target}" => {
                need(held, MANAGE_CHANNEL)?;
                let before = self.channels[target].clone();
                if before["channel_type"] == "DirectMessage"
                    || before["channel_type"] == "SavedMessages"
                {
                    return fail("InvalidOperation");
                }
                if let Some(owner) = body["owner"].as_str() {
                    if before["owner"] != user {
                        return fail("NotOwner");
                    }
                    if !has(&before["recipients"], owner) {
                        return fail("NotInGroup");
                    }
                }
                let body = self.with_files(body, &[("icon", "icons")], user)?;
                let object = found(self.channels.get_mut(target), "NotFound")?;
                let (data, clear) = edit(
                    object,
                    &body,
                    &[
                        "name",
                        "description",
                        "owner",
                        "icon",
                        "nsfw",
                        "voice",
                        "slowmode",
                    ],
                    &[
                        ("Description", "description"),
                        ("Icon", "icon"),
                        ("DefaultPermissions", "default_permissions"),
                        ("Voice", "voice"),
                        ("Slowmode", "slowmode"),
                    ],
                );
                let channel = self.update_channel(target, &data, &clear)?;
                if let Some(server) = server {
                    let previous: Map<String, Value> = data
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(field, _)| (field.clone(), before[field].clone()))
                        .collect();
                    let action = json!({ "type": "ChannelEdit", "channel": target, "before": previous, "after": data });
                    self.audit(&server, user, request.reason, None, action);
                } else {
                    for (field, system) in [
                        (
                            "name",
                            json!({ "type": "channel_renamed", "name": body["name"], "by": user }),
                        ),
                        (
                            "description",
                            json!({ "type": "channel_description_changed", "by": user }),
                        ),
                        (
                            "icon",
                            json!({ "type": "channel_icon_changed", "by": user }),
                        ),
                        (
                            "owner",
                            json!({ "type": "channel_ownership_changed", "from": before["owner"], "to": body["owner"] }),
                        ),
                    ] {
                        if !data[field].is_null() {
                            self.system_message(target, system);
                        }
                    }
                }
                channel
            }
            "DELETE /channels/{target}" => {
                match text(&self.channels[target]["channel_type"]) {
                    "DirectMessage" => {
                        if let Some(channel) = self.channels.get_mut(target) {
                            channel["active"] = false.into();
                        }
                        self.update_channel(target, &json!({ "active": false }), &json!([]))?;
                    }
                    "Group" => {
                        let silent = request
                            .query
                            .get("leave_silently")
                            .is_some_and(|value| value == "true");
                        self.remove_from_group(target, user, user, silent)?;
                    }
                    "TextChannel" => {
                        need(held, MANAGE_CHANNEL)?;
                        let action = json!({ "type": "ChannelDelete", "channel": target, "name": self.channels[target]["name"] });
                        self.drop_channel(target);
                        self.audit(
                            &server.unwrap_or_default(),
                            user,
                            request.reason,
                            None,
                            action,
                        );
                    }
                    _ => return fail("NoEffect"),
                }
                Value::Null
            }
            "GET /channels/{target}/members" => {
                if self.channels[target]["channel_type"] != "Group" {
                    return fail("InvalidOperation");
                }
                self.views(
                    list(&self.channels[target]["recipients"]).iter().map(text),
                    user,
                )
            }
            "POST /channels/create" => {
                let mut recipients = vec![user.to_owned()];
                for other in list(&body["users"])
                    .iter()
                    .map(text)
                    .filter(|other| *other != user)
                {
                    if self.relation(user, other) != "Friend" {
                        return fail("NotFriends");
                    }
                    recipients.push(other.into());
                }
                let id = self.ids.next();
                let mut group = json!({
                    "channel_type": "Group", "_id": id, "name": body["name"], "owner": user, "recipients": recipients
                });
                edit(&mut group, body, &["description", "nsfw"], &[]);
                self.channels.insert(id.clone(), group.clone());
                let mut event = group.clone();
                event["type"] = "ChannelCreate".into();
                self.publish_channel(&id, &event);
                group
            }
            "PUT /channels/{group_id}/recipients/{member_id}" => {
                need(held, INVITE)?;
                if self.relation(user, second) != "Friend" {
                    return fail("NotFriends");
                }
                self.add_to_group(target, second, user)?;
                Value::Null
            }
            "DELETE /channels/{group_id}/recipients/{member_id}" => {
                if self.channels[target]["owner"] != user {
                    return fail("NotOwner");
                }
                if second == user {
                    return fail("CannotRemoveYourself");
                }
                if !has(&self.channels[target]["recipients"], second) {
                    return fail("NotInGroup");
                }
                self.remove_from_group(target, second, user, false)?;
                Value::Null
            }
            "PUT /channels/{target}/permissions/{role_id}" => {
                need(held, MANAGE_PERMISSIONS)?;
                let server = found(server, "InvalidOperation")?;
                found(self.servers[&server]["roles"].get(second), "InvalidRole")?;
                let change =
                    json!({ "a": body["permissions"]["allow"], "d": body["permissions"]["deny"] });
                let object = found(self.channels.get_mut(target), "NotFound")?;
                if object["role_permissions"].is_null() {
                    object["role_permissions"] = json!({});
                }
                object["role_permissions"][second] = change;
                let data = json!({ "role_permissions": object["role_permissions"] });
                let action = json!({
                    "type": "ChannelRolePermissionsEdit", "channel": target, "role": second, "permissions": body["permissions"]
                });
                self.audit(&server, user, request.reason, None, action);
                self.update_channel(target, &data, &json!([]))?
            }
            "PUT /channels/{target}/permissions/default" => {
                need(held, MANAGE_PERMISSIONS)?;
                let object = found(self.channels.get_mut(target), "NotFound")?;
                let data = match (&server, body["permissions"].is_object()) {
                    (None, false) => json!({ "permissions": body["permissions"] }),
                    (Some(_), true) => json!({
                        "default_permissions": { "a": body["permissions"]["allow"], "d": body["permissions"]["deny"] }
                    }),
                    _ => return fail("InvalidOperation"),
                };
                edit(object, &data, &["permissions", "default_permissions"], &[]);
                self.update_channel(target, &data, &json!([]))?
            }
            "GET /channels/{target}/messages" => return self.history(request, target),
            "POST /channels/{target}/search" => {
                if body["query"].is_string() == body["pinned"].is_boolean() {
                    return fail("InvalidOperation");
                }
                return self.history(request, target);
            }
            "POST /channels/{target}/messages" => return self.send(request, target),
            "GET /channels/{target}/messages/{msg}" => {
                need(held, HISTORY)?;
                self.message(target, second)?
            }
            "PATCH /channels/{target}/messages/{msg}" => {
                if self.message(target, second)?["author"] != user {
                    return fail("CannotEditMessage");
                }
                if text(&body["content"]).len() > 2000 {
                    return fail("PayloadTooLarge");
                }
                let data = json!({ "content": body["content"], "edited": now() });
                self.change_message(target, second, data, json!([]))?
            }
            "DELETE /channels/{target}/messages/{msg}" => {
                let author = text(&self.message(target, second)?["author"]).to_owned();
                if author != user {
                    need(held, MANAGE_MESSAGES)?;
                    if let Some(server) = server {
                        let action =
                            json!({ "type": "MessageDelete", "author": author, "channel": target });
                        self.audit(&server, user, request.reason, Some(&author), action);
                    }
                }
                self.messages
                    .get_mut(target)
                    .map(|messages| messages.remove(second));
                self.publish_channel(
                    target,
                    &json!({ "type": "MessageDelete", "id": second, "channel": target }),
                );
                Value::Null
            }
            "DELETE /channels/{target}/messages/bulk" => {
                need(held, MANAGE_MESSAGES)?;
                let week = date(OffsetDateTime::now_utc() - Duration::days(7));
                if list(&body["ids"]).is_empty()
                    || list(&body["ids"]).len() > 100
                    || week.is_empty()
                {
                    return fail("InvalidOperation");
                }
                for id in list(&body["ids"]) {
                    self.messages
                        .get_mut(target)
                        .map(|messages| messages.remove(text(id)));
                }
                self.publish_channel(
                    target,
                    &json!({ "type": "BulkMessageDelete", "channel": target, "ids": body["ids"] }),
                );
                if let Some(server) = server {
                    let action = json!({ "type": "MessageBulkDelete", "channel": target, "count": list(&body["ids"]).len() });
                    self.audit(&server, user, request.reason, None, action);
                }
                Value::Null
            }
            "POST /channels/{target}/messages/{msg}/pin"
            | "DELETE /channels/{target}/messages/{msg}/pin" => {
                need(held, MANAGE_MESSAGES)?;
                let pin = request.operation.starts_with("POST");
                let pinned = self.message(target, second)?["pinned"] == true;
                if pin == pinned {
                    return fail(if pin { "AlreadyPinned" } else { "NotPinned" });
                }
                let (data, clear) = if pin {
                    (json!({ "pinned": true }), json!([]))
                } else {
                    (json!({}), json!(["Pinned"]))
                };
                self.change_message(target, second, data, clear)?;
                let kind = if pin {
                    "message_pinned"
                } else {
                    "message_unpinned"
                };
                self.system_message(target, json!({ "type": kind, "id": second, "by": user }));
                Value::Null
            }
            "PUT /channels/{target}/messages/{msg}/reactions/{emoji}" => {
                self.react(request, "MessageReact")?;
                Value::Null
            }
            "DELETE /channels/{target}/messages/{msg}/reactions/{emoji}" => {
                self.react(request, "MessageUnreact")?;
                Value::Null
            }
            "DELETE /channels/{target}/messages/{msg}/reactions" => {
                need(held, MANAGE_MESSAGES)?;
                self.change_message(target, second, json!({ "reactions": {} }), json!([]))?;
                Value::Null
            }
            "PUT /channels/{target}/ack/{message}" => {
                let unread = self.unread(target, user);
                unread["last_id"] = second.into();
                unread["mentions"] = list(&unread["mentions"])
                    .iter()
                    .filter(|id| text(id) > second)
                    .cloned()
                    .collect();
                self.publish(
                    &[user.to_owned()],
                    &json!({ "type": "ChannelAck", "id": target, "user": user, "message_id": second }),
                );
                Value::Null
            }
            "POST /channels/{target}/invites" => {
                need(held, INVITE)?;
                let code = crate::id::token()[44..].to_owned();
                let mut invite = json!({ "type": "Group", "_id": code, "creator": user, "channel": target, "uses": 0 });
                if let Some(server) = &server {
                    invite["type"] = "Server".into();
                    invite["server"] = server.clone().into();
                }
                edit(&mut invite, body, &["max_uses", "expires"], &[]);
                self.invites.insert(code, invite.clone());
                invite
            }
            "GET /channels/{channel_id}/webhooks" => {
                need(held, MANAGE_WEBHOOKS)?;
                self.webhooks
                    .values()
                    .filter(|webhook| webhook["channel_id"] == target)
                    .cloned()
                    .collect()
            }
            "POST /channels/{channel_id}/webhooks" => {
                need(held, MANAGE_WEBHOOKS)?;
                let id = self.ids.next();
                let webhook = json!({
                    "id": id, "name": body["name"], "creator_id": user, "channel_id": target,
                    "permissions": 1 << 22, "token": crate::id::token()
                });
                self.webhooks.insert(id, webhook.clone());
                let mut event = webhook.clone();
                event["type"] = "WebhookCreate".into();
                event.as_object_mut().map(|event| event.remove("token"));
                self.publish_channel(target, &event);
                webhook
            }
            _ => return fail("FeatureDisabled"),
        })
    }

    pub(crate) fn create_server(&mut self, name: &Value, owner: &str) -> Outcome<Value> {
        let id = self.ids.next();
        self.servers.insert(
            id.clone(),
            json!({
                "_id": id, "owner": owner, "name": name, "channels": [], "roles": {},
                "default_permissions": SERVER_DEFAULT, "approximate_member_count": 0
            }),
        );
        let general = self.new_channel(&id, &json!({ "name": "General" }));
        if let Some(server) = self.servers.get_mut(&id) {
            server["system_messages"] = json!({ "user_joined": general["_id"] });
            server["categories"] =
                json!([{ "id": "default", "title": "Default", "channels": [general["_id"]] }]);
        }
        let joined = self.join_server(&id, owner)?;
        Ok(json!({ "server": joined["server"], "channels": joined["channels"] }))
    }

    fn communities(&mut self, request: &Request, target: &str) -> Outcome<Value> {
        let (user, body, reason) = (request.user, request.body, request.reason);
        if request.operation == "POST /servers/create" {
            return self.create_server(&body["name"], user);
        }
        let held = self.server_permissions(target, user);
        let second = request.params.get(1).map_or("", String::as_str);
        let key = (target.to_owned(), second.to_owned());
        Ok(match request.operation {
            "GET /servers/{target}" => {
                let mut server = self.servers[target].clone();
                if request
                    .query
                    .get("include_channels")
                    .is_some_and(|value| value == "true")
                {
                    server["channels"] = self.visible_channels(target, user).into();
                }
                server
            }
            "DELETE /servers/{target}" => {
                if self.servers[target]["owner"] == user {
                    self.publish_server(target, &json!({ "type": "ServerDelete", "id": target }));
                    for channel in self.visible_channels(target, user) {
                        self.drop_channel(text(&channel["_id"]));
                    }
                    self.members.retain(|(server, _), _| server != target);
                    self.servers.remove(target);
                } else {
                    self.leave_server(target, user, "Leave");
                }
                Value::Null
            }
            "PATCH /servers/{target}" => {
                need(held, MANAGE_SERVER)?;
                let body =
                    self.with_files(body, &[("icon", "icons"), ("banner", "banners")], user)?;
                let before = self.servers[target].clone();
                let object = found(self.servers.get_mut(target), "NotFound")?;
                let (data, clear) = edit(
                    object,
                    &body,
                    &[
                        "name",
                        "description",
                        "icon",
                        "banner",
                        "categories",
                        "system_messages",
                        "owner",
                    ],
                    &[
                        ("Description", "description"),
                        ("Categories", "categories"),
                        ("SystemMessages", "system_messages"),
                        ("Icon", "icon"),
                        ("Banner", "banner"),
                    ],
                );
                let previous: Map<String, Value> = data
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(field, _)| (field.clone(), before[field].clone()))
                    .collect();
                self.audit(
                    target,
                    user,
                    reason,
                    None,
                    json!({ "type": "ServerEdit", "before": previous, "after": data }),
                );
                self.update_server(target, &data, &clear)?
            }
            "PUT /servers/{target}/ack" => {
                for channel in self.visible_channels(target, user) {
                    if let Some(last) = channel["last_message_id"].as_str() {
                        let id = text(&channel["_id"]);
                        *self.unread(id, user) = json!({ "_id": { "channel": id, "user": user }, "last_id": last, "mentions": [] });
                        self.publish(
                            &[user.to_owned()],
                            &json!({ "type": "ChannelAck", "id": id, "user": user, "message_id": last }),
                        );
                    }
                }
                Value::Null
            }
            "POST /servers/{server}/channels" => {
                need(held, MANAGE_CHANNEL)?;
                let channel = self.new_channel(target, body);
                let mut event = channel.clone();
                event["type"] = "ChannelCreate".into();
                self.publish_server(target, &event);
                let action = json!({ "type": "ChannelCreate", "channel": channel["_id"], "name": channel["name"] });
                self.audit(target, user, reason, None, action);
                channel
            }
            "GET /servers/{target}/members" => {
                let online = request
                    .query
                    .get("exclude_offline")
                    .is_some_and(|value| value == "true");
                let ids: Vec<String> = self
                    .server_audience(target)
                    .into_iter()
                    .filter(|id| !online || self.view(id, user)["online"] == true)
                    .collect();
                let members: Vec<&Value> = ids
                    .iter()
                    .map(|id| &self.members[&(target.to_owned(), id.clone())])
                    .collect();
                json!({ "members": members, "users": self.views(ids.iter().map(String::as_str), user) })
            }
            "GET /servers/{server_id}/members/{member_id}" => {
                found(self.members.get(&key).cloned(), "NotFound")?
            }
            "PATCH /servers/{server_id}/members/{member_id}" => {
                if second != user {
                    self.outrank(target, user, second)?;
                    for (field, permission) in [
                        ("nickname", NICKNAMES),
                        ("roles", ASSIGN_ROLES),
                        ("timeout", TIMEOUT),
                    ] {
                        if !body[field].is_null() {
                            need(held, permission)?;
                        }
                    }
                } else if !body["roles"].is_null() {
                    need(held, ASSIGN_ROLES)?;
                } else if !body["timeout"].is_null() {
                    return fail("CannotTimeoutYourself");
                }
                let body = self.with_files(body, &[("avatar", "avatars")], user)?;
                let member = found(self.members.get_mut(&key), "NotFound")?;
                let before = member.clone();
                let (data, clear) = edit(
                    member,
                    &body,
                    &["nickname", "pronouns", "avatar", "roles", "timeout"],
                    &[
                        ("Nickname", "nickname"),
                        ("Pronouns", "pronouns"),
                        ("Avatar", "avatar"),
                        ("Roles", "roles"),
                        ("Timeout", "timeout"),
                    ],
                );
                let member = member.clone();
                let event = json!({ "type": "ServerMemberUpdate", "id": member["_id"], "data": data, "clear": clear });
                self.publish_server(target, &event);
                if second != user {
                    let previous: Map<String, Value> = data
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(field, _)| (field.clone(), before[field].clone()))
                        .collect();
                    let action = json!({ "type": "MemberEdit", "user": second, "before": previous, "after": data });
                    self.audit(target, user, reason, Some(second), action);
                }
                member
            }
            "DELETE /servers/{server_id}/members/{member_id}" => {
                need(held, KICK)?;
                self.outrank(target, user, second)?;
                self.leave_server(target, second, "Kick");
                self.audit(
                    target,
                    user,
                    reason,
                    Some(second),
                    json!({ "type": "MemberKick", "user": second }),
                );
                Value::Null
            }
            "PUT /servers/{server}/bans/{target}" => {
                need(held, BAN)?;
                if self.is_member(target, second) {
                    self.outrank(target, user, second)?;
                    self.leave_server(target, second, "Ban");
                }
                let reason = body["reason"].as_str().map(str::to_owned);
                self.audit(
                    target,
                    user,
                    reason.as_deref(),
                    Some(second),
                    json!({ "type": "BanCreate", "user": second }),
                );
                self.bans.insert(key, reason.clone());
                json!({ "_id": { "server": target, "user": second }, "reason": reason })
            }
            "DELETE /servers/{server}/bans/{target}" => {
                need(held, BAN)?;
                found(self.bans.remove(&key), "NotFound")?;
                self.audit(
                    target,
                    user,
                    reason,
                    Some(second),
                    json!({ "type": "BanDelete", "user": second }),
                );
                Value::Null
            }
            "GET /servers/{target}/bans" => {
                need(held, BAN)?;
                let bans: Vec<Value> = self
                    .bans
                    .iter()
                    .filter(|((server, _), _)| server == target)
                    .map(|((_, id), reason)| json!({ "_id": { "server": target, "user": id }, "reason": reason }))
                    .collect();
                let users: Vec<Value> = bans
                    .iter()
                    .filter_map(|ban| self.users.get(text(&ban["_id"]["user"])))
                    .map(|u| json!({ "_id": u["_id"], "username": u["username"], "discriminator": u["discriminator"] }))
                    .collect();
                json!({ "users": users, "bans": bans })
            }
            "GET /servers/{target}/invites" => {
                need(held, MANAGE_SERVER)?;
                self.invites
                    .values()
                    .filter(|invite| invite["server"] == target)
                    .cloned()
                    .collect()
            }
            "POST /servers/{target}/roles" => {
                need(held, MANAGE_ROLE)?;
                let id = self.ids.next();
                let rank = self.servers[target]["roles"]
                    .as_object()
                    .map_or(0, Map::len);
                let role = json!({ "_id": id, "name": body["name"], "permissions": { "a": 0, "d": 0 }, "rank": rank });
                found(self.servers.get_mut(target), "NotFound")?["roles"][&id] = role.clone();
                let event = json!({ "type": "ServerRoleUpdate", "id": target, "role_id": id, "data": role, "clear": [] });
                self.publish_server(target, &event);
                self.audit(
                    target,
                    user,
                    reason,
                    None,
                    json!({ "type": "RoleCreate", "role": id, "name": body["name"] }),
                );
                json!({ "id": id, "role": role })
            }
            "GET /servers/{target}/roles/{role_id}" => found(
                self.servers[target]["roles"].get(second).cloned(),
                "InvalidRole",
            )?,
            "PATCH /servers/{target}/roles/{role_id}" => {
                need(held, MANAGE_ROLE)?;
                found(self.servers[target]["roles"].get(second), "InvalidRole")?;
                let body = self.with_files(body, &[("icon", "icons")], user)?;
                let role = &mut found(self.servers.get_mut(target), "NotFound")?["roles"][second];
                let (data, clear) = edit(
                    role,
                    &body,
                    &["name", "colour", "hoist", "icon"],
                    &[("Colour", "colour"), ("Icon", "icon")],
                );
                let role = role.clone();
                let event = json!({ "type": "ServerRoleUpdate", "id": target, "role_id": second, "data": data, "clear": clear });
                self.publish_server(target, &event);
                role
            }
            "DELETE /servers/{target}/roles/{role_id}" => {
                need(held, MANAGE_ROLE)?;
                let roles =
                    found(self.servers.get_mut(target), "NotFound")?["roles"].as_object_mut();
                let role = found(roles.and_then(|roles| roles.remove(second)), "InvalidRole")?;
                for ((server, _), member) in &mut self.members {
                    if server == target {
                        remove_item(&mut member["roles"], second);
                    }
                }
                self.publish_server(
                    target,
                    &json!({ "type": "ServerRoleDelete", "id": target, "role_id": second }),
                );
                self.audit(
                    target,
                    user,
                    reason,
                    None,
                    json!({ "type": "RoleDelete", "role": second, "name": role["name"] }),
                );
                Value::Null
            }
            "PATCH /servers/{target}/roles/ranks" => {
                need(held, MANAGE_ROLE)?;
                let object = found(self.servers.get_mut(target), "NotFound")?;
                if list(&body["ranks"]).len() != object["roles"].as_object().map_or(0, Map::len) {
                    return fail("InvalidOperation");
                }
                for (rank, role) in list(&body["ranks"]).iter().enumerate() {
                    let role = found(object["roles"].get_mut(text(role)), "InvalidRole")?;
                    role["rank"] = rank.into();
                }
                let server = object.clone();
                self.publish_server(target, &json!({ "type": "ServerRoleRanksUpdate", "id": target, "ranks": body["ranks"] }));
                server
            }
            "PUT /servers/{target}/permissions/{role_id}" => {
                need(held, MANAGE_PERMISSIONS)?;
                let object = found(self.servers.get_mut(target), "NotFound")?;
                let role = found(object["roles"].get_mut(second), "InvalidRole")?;
                role["permissions"] =
                    json!({ "a": body["permissions"]["allow"], "d": body["permissions"]["deny"] });
                let data = json!({ "permissions": role["permissions"] });
                let server = object.clone();
                let event = json!({ "type": "ServerRoleUpdate", "id": target, "role_id": second, "data": data, "clear": [] });
                self.publish_server(target, &event);
                server
            }
            "PUT /servers/{target}/permissions/default" => {
                need(held, MANAGE_PERMISSIONS)?;
                let data = json!({ "default_permissions": body["permissions"] });
                found(self.servers.get_mut(target), "NotFound")?["default_permissions"] =
                    body["permissions"].clone();
                self.update_server(target, &data, &json!([]))?
            }
            "GET /servers/{target}/emojis" => self
                .emojis
                .values()
                .filter(|emoji| emoji["parent"]["id"] == target)
                .cloned()
                .collect(),
            "GET /servers/{target}/audit_logs" => {
                need(held, AUDIT)?;
                let limit = request
                    .query
                    .get("limit")
                    .and_then(|limit| limit.parse().ok())
                    .unwrap_or(50);
                let matches = |entry: &&Value| {
                    entry["server"] == target
                        && request
                            .query
                            .get("user")
                            .is_none_or(|user| entry["user"] == *user)
                        && request
                            .query
                            .get("target")
                            .is_none_or(|target| entry["target"] == *target)
                        && request
                            .query
                            .get("before")
                            .is_none_or(|before| text(&entry["_id"]) < before.as_str())
                };
                let entries: Vec<&Value> = self
                    .audit
                    .iter()
                    .rev()
                    .filter(matches)
                    .take(limit)
                    .collect();
                let authors = entries.iter().map(|entry| text(&entry["user"]));
                let members: Vec<&Value> = authors
                    .clone()
                    .filter_map(|id| self.members.get(&(target.to_owned(), id.to_owned())))
                    .take(1)
                    .collect();
                json!({ "audit_logs": entries, "users": self.views(authors, user), "members": members })
            }
            _ => return fail("FeatureDisabled"),
        })
    }

    fn manage_customisation(&self, server: &Value, user: &str) -> Result<(), Fail> {
        need(
            self.server_permissions(text(server), user),
            MANAGE_CUSTOMISATION,
        )
    }

    fn others(&mut self, request: &Request, target: &str) -> Outcome<Value> {
        let (user, body, reason) = (request.user, request.body, request.reason);
        Ok(match request.operation {
            "GET /" => root(&self.base),
            "GET /onboard/hello" => json!({ "onboarding": !self.account(user)?.named }),
            "POST /policy/acknowledge" => {
                self.account(user)?.policy_accepted = true;
                Value::Null
            }
            "GET /sync/unreads" => self.unreads_of(user),
            "POST /sync/settings/fetch" => {
                let settings = &self.account(user)?.settings;
                let selected: Map<String, Value> = settings
                    .iter()
                    .filter(|(key, _)| has(&body["keys"], key))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                selected.into()
            }
            "POST /sync/settings/set" => {
                let time =
                    i64::try_from(OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000)
                        .unwrap_or(0);
                let mut update = Map::new();
                for (key, value) in body.as_object().into_iter().flatten() {
                    update.insert(key.clone(), json!([time, value]));
                }
                self.account(user)?.settings.extend(update.clone());
                self.publish(
                    &[user.to_owned()],
                    &json!({ "type": "UserSettingsUpdate", "id": user, "update": update }),
                );
                Value::Null
            }
            "POST /safety/report" => {
                self.reports.push(body.clone());
                Value::Null
            }
            "GET /invites/{target}" => {
                let invite = found(self.invites.get(target), "NotFound")?;
                let channel = &self.channels[text(&invite["channel"])];
                let mut preview = json!({
                    "type": invite["type"], "code": target, "channel_id": invite["channel"], "channel_name": channel["name"],
                    "user_name": self.users[text(&invite["creator"])]["username"]
                });
                if let Some(server) = invite["server"].as_str() {
                    preview["server_id"] = server.into();
                    preview["server_name"] = self.servers[server]["name"].clone();
                    preview["member_count"] = self.server_audience(server).len().into();
                }
                preview
            }
            "POST /invites/{target}" => {
                let invite = found(self.invites.get_mut(target), "NotFound")?;
                let uses = invite["uses"].as_u64().unwrap_or(0) + 1;
                if invite["max_uses"].as_u64().is_some_and(|max| uses > max) {
                    return fail("NotFound");
                }
                invite["uses"] = uses.into();
                let invite = invite.clone();
                if let Some(server) = invite["server"].as_str() {
                    self.join_server(server, user)?
                } else {
                    let group = text(&invite["channel"]);
                    self.add_to_group(group, user, text(&invite["creator"]))?;
                    let users = self.views(
                        list(&self.channels[group]["recipients"]).iter().map(text),
                        user,
                    );
                    json!({ "type": "Group", "channel": self.channels[group], "users": users })
                }
            }
            "DELETE /invites/{target}" => {
                let invite = found(self.invites.get(target), "NotFound")?;
                if invite["creator"] != user {
                    need(
                        self.server_permissions(text(&invite["server"]), user),
                        MANAGE_SERVER,
                    )?;
                }
                self.invites.remove(target);
                Value::Null
            }
            "GET /custom/emoji/{emoji_id}" => found(self.emojis.get(target).cloned(), "NotFound")?,
            "PUT /custom/emoji/{emoji_id}" => {
                self.manage_customisation(&body["parent"]["id"], user)?;
                let file = self.use_file(target, "emojis", user)?;
                let emoji = json!({
                    "_id": target, "parent": body["parent"], "creator_id": user, "name": body["name"],
                    "animated": file["metadata"]["animated"] == true
                });
                self.emojis.insert(target.into(), emoji.clone());
                let mut event = emoji.clone();
                event["type"] = "EmojiCreate".into();
                let server = text(&body["parent"]["id"]);
                self.publish_server(server, &event);
                self.audit(
                    server,
                    user,
                    reason,
                    None,
                    json!({ "type": "EmojiCreate", "emoji": target, "name": body["name"] }),
                );
                emoji
            }
            "PATCH /custom/emoji/{emoji_id}" => {
                let server = found(self.emojis.get(target), "NotFound")?["parent"]["id"].clone();
                self.manage_customisation(&server, user)?;
                let emoji = found(self.emojis.get_mut(target), "NotFound")?;
                emoji["name"] = body["name"].clone();
                let emoji = emoji.clone();
                self.publish_server(text(&server), &json!({ "type": "EmojiUpdate", "id": target, "data": { "name": body["name"] } }));
                emoji
            }
            "DELETE /custom/emoji/{emoji_id}" => {
                let server = found(self.emojis.get(target), "NotFound")?["parent"]["id"].clone();
                self.manage_customisation(&server, user)?;
                let removed = self.emojis.remove(target).unwrap_or_default();
                let action =
                    json!({ "type": "EmojiDelete", "emoji": target, "name": removed["name"] });
                let creator = removed["creator_id"].as_str();
                self.audit(text(&server), user, request.reason, creator, action);
                self.publish_server(
                    text(&server),
                    &json!({ "type": "EmojiDelete", "id": target }),
                );
                Value::Null
            }
            "GET /webhooks/{webhook_id}"
            | "PATCH /webhooks/{webhook_id}"
            | "DELETE /webhooks/{webhook_id}" => {
                let webhook = found(self.webhooks.get(target).cloned(), "NotFound")?;
                let channel = text(&webhook["channel_id"]);
                need(self.permissions(channel, user), MANAGE_WEBHOOKS)?;
                if request.operation.starts_with("GET") {
                    // This route sends the identifier of the avatar, not the file.
                    return Ok(json!({
                        "id": target, "name": webhook["name"], "avatar": webhook["avatar"]["_id"],
                        "channel_id": channel, "permissions": webhook["permissions"]
                    }));
                }
                if request.operation.starts_with("DELETE") {
                    self.webhooks.remove(target);
                    self.publish_channel(
                        channel,
                        &json!({ "type": "WebhookDelete", "id": target, "channel_id": channel }),
                    );
                    return Ok(Value::Null);
                }
                let body = self.with_files(body, &[("avatar", "avatars")], user)?;
                let object = found(self.webhooks.get_mut(target), "NotFound")?;
                let (data, clear) = edit(
                    object,
                    &body,
                    &["name", "avatar", "permissions"],
                    &[("Avatar", "avatar")],
                );
                let object = object.clone();
                let event = json!({ "type": "WebhookUpdate", "id": target, "channel_id": channel, "data": data, "remove": clear });
                self.publish_channel(channel, &event);
                object
            }
            _ => return fail("FeatureDisabled"),
        })
    }
}

fn root(base: &str) -> Value {
    let sizes = json!({
        "attachments": 20_000_000, "avatars": 4_000_000, "backgrounds": 6_000_000, "icons": 2_500_000,
        "banners": 6_000_000, "emojis": 500_000
    });
    let limits = json!({
        "outgoing_friend_requests": 10, "bots": 5, "message_length": 2000, "message_attachments": 5, "servers": 100,
        "voice_quality": 16000, "video": true, "video_resolution": [1080, 720], "video_aspect_ratio": [0.3, 2.5],
        "file_upload_size_limits": sizes
    });
    json!({
        "stoat": "0.16.6", "revolt": "0.16.6",
        "features": {
            "captcha": { "enabled": false, "key": "" },
            "email": false, "invite_only": false,
            "autumn": { "enabled": true, "url": format!("{base}/autumn") },
            "january": { "enabled": true, "url": format!("{base}/january") },
            "livekit": { "enabled": false, "nodes": [] },
            "limits": {
                "global": {
                    "group_size": 100, "message_embeds": 5, "message_replies": 5, "message_reactions": 20,
                    "server_emoji": 100, "server_roles": 200, "server_channels": 200, "body_limit_size": 20_000_000,
                    "restrict_server_creation": [], "new_user_hours": 72, "max_invite_duration_days": 30
                },
                "new_user": limits, "default": limits
            },
            "legal_links": { "terms_of_service": "", "privacy_policy": "", "guidelines": "" },
            "assets": base
        },
        "ws": format!("{}/ws", base.replacen("http", "ws", 1)), "app": base, "vapid": ""
    })
}
