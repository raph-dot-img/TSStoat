//! The account while it is signed in: events of the instance towards the page,
//! orders of the user towards the instance, and the messages between the two.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use tss_ipc::{
    self as ipc, ApiError, Command, Connection, ErrorCode, Event, MessageId, MessagePage,
    PageAnchor, ReactionEmoji, Reply, RequestId, Settings, UploadId,
};
use tss_stoat::events::{Ready, ServerEvent};
use tss_stoat::gateway::GatewayCommands;
use tss_stoat::media::Upload;
use tss_stoat::model::{Channel, FileTag, Message, UserSettings};
use tss_stoat::state::StoatState;
use tss_stoat::{Client, EmojiRef, HumanAction, Id, MessageQuery, Nonce, SearchQuery, Sort, Text};
use tss_store::Batch;

use crate::clear::{Learned, Orders};
use crate::conversation::Privacy;
use crate::error::outbox_error;
use crate::exchange::{Delivered, Scope};
use crate::media::{MediaBook, MediaSource, sniff};
use crate::notifications;
use crate::outbox::{self, Item, OutboxError, Outcome, Status};
use crate::reports::{self, Subject};
use crate::sealed::{Book, Work, now};
use crate::secure::LineBody;
use crate::secure::{SealedKind, note_delivery};
use crate::session::{Open, Sessions, lock};
use crate::timeline::{Outgoing, Timeline, name_of};
use crate::views::{self, Views, id, is_listed};

pub(crate) type Result<T, E = ApiError> = std::result::Result<T, E>;

/// Largest page of the instance.
pub(crate) const PAGE: usize = 100;
/// Quoted messages that one page reads from the instance.
const MAX_QUOTED: usize = 5;
const MAX_FOUND: usize = 100;
const FIRST_WAIT: Duration = Duration::from_secs(1);
/// How long an order can wait, for example for the rate limit.
const LONGEST_ORDER: Duration = Duration::from_secs(20);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// Small versions of images, and files whose size the instance does not say.
const MAX_IMAGE: u64 = 16 * 1024 * 1024;
const MAX_FILE: u64 = 128 * 1024 * 1024;

/// Everything about the signed-in account, behind one lock.
pub(crate) struct Link {
    /// Absent until the instance has answered once.
    pub client: Option<Client>,
    pub commands: Option<GatewayCommands>,
    /// Name of our session on the instance, if we know it.
    pub session: Option<Id>,
    /// Host of the instance.
    pub instance: String,
    pub state: StoatState,
    pub connection: Connection,
    pub media: Arc<MediaBook>,
    pub timeline: Timeline,
    /// The encrypted conversations.
    pub sealed: Book,
    /// Only one task at a time gives the members of a group to the engine.
    pub members_turn: Arc<tokio::sync::Mutex<()>>,
    /// Notification rules of the account and their date, as Stoat keeps them.
    pub notifications: Option<(i64, String)>,
    /// One change of these rules at a time.
    pub notifications_turn: Arc<tokio::sync::Mutex<()>>,
    /// The connection came back: tasks that wait try again now.
    pub back: Arc<tokio::sync::Notify>,
    /// The vault is locked or the session is over. Nothing goes to the page.
    pub closed: bool,
}

impl Link {
    pub fn new(me: Id) -> Self {
        Self {
            client: None,
            commands: None,
            session: None,
            instance: String::new(),
            state: StoatState::new(me),
            connection: Connection::Connecting,
            media: Arc::default(),
            timeline: Timeline::default(),
            sealed: Book::default(),
            members_turn: Arc::default(),
            notifications: None,
            notifications_turn: Arc::default(),
            back: Arc::default(),
            closed: false,
        }
    }

    /// Forgets everything that the page or the network could still ask for.
    pub fn close(&mut self) {
        *self = Self {
            closed: true,
            ..Self::new(Id::system())
        };
    }

    pub fn views<T>(&self, job: impl FnOnce(&Views<'_>) -> T) -> T {
        job(&Views {
            state: &self.state,
            media: &self.media,
            security: &|channel| self.security(channel),
            now: SystemTime::now(),
        })
    }

    fn notification_rules(&self) -> ipc::NotificationRules {
        let text = self.notifications.as_ref().map(|(_, text)| text);
        text.map(|text| notifications::read(text))
            .unwrap_or_default()
    }

    /// Keeps the rules, and tells the page if the update contains them.
    fn learn_notifications(&mut self, update: &UserSettings) -> Option<Event> {
        let (date, text) = update.get(notifications::KEY)?;
        // An answer can arrive after a newer event.
        if self
            .notifications
            .as_ref()
            .is_some_and(|(known, _)| known > date)
        {
            return None;
        }
        self.notifications = Some((*date, text.as_str().to_owned()));
        Some(Event::NotificationRules(self.notification_rules()))
    }

    pub fn client(&self) -> Result<Client> {
        self.client.clone().ok_or_else(|| ErrorCode::Offline.into())
    }

    /// The current form of a message, on Stoat or not.
    pub fn named_view(&self, name: &MessageId) -> Option<ipc::MessageView> {
        if let Some(outgoing) = self.timeline.outgoing(name) {
            return self.queued_view(outgoing);
        }
        let message = self.timeline.seen(&self.timeline.stoat_id(name)?)?;
        self.message_view(message)
    }

    /// What a report of this message tells to the moderators.
    fn report(&self, name: &MessageId) -> Result<reports::Draft> {
        let stoat = self.timeline.stoat_id(name);
        let message = stoat.and_then(|stoat| self.timeline.seen(&stoat));
        let message = message.ok_or(ErrorCode::NotFound)?;
        let line = self.sealed.line_on(&message.channel, &message.id);
        let files: Vec<String> = line
            .iter()
            .flat_map(|line| &line.attachments)
            .map(|file| file.name.clone())
            .collect();
        Ok(reports::Draft::new(Subject {
            local: name,
            message: &message.id,
            encrypted: line.is_some() || crate::sealed::form(message).is_some(),
            text: match line.as_ref().map(|line| &line.body) {
                Some(LineBody::Text(text)) => Some(text),
                _ => None,
            },
            files: &files,
        }))
    }

    /// Refuses a clear order if the page showed something else (I3, I4).
    fn check_privacy(&self, channel: &Id, seen: ipc::Privacy) -> Result<()> {
        match (self.privacy(channel), seen) {
            (Privacy::Clear, ipc::Privacy::Clear)
            | (Privacy::Encrypted, ipc::Privacy::Encrypted) => Ok(()),
            (Privacy::Blocked, _) => Err(ErrorCode::SendBlocked.into()),
            _ => Err(ErrorCode::PrivacyMismatch.into()),
        }
    }

    pub fn channel_event(&self, channel: &Id) -> Event {
        match self.state.channel(channel) {
            Some(channel) if is_listed(channel) => {
                Event::Channel(Box::new(self.views(|views| views.channel(channel))))
            }
            _ => Event::ChannelRemoved(id(channel)),
        }
    }

    fn user_event(&self, user: &Id) -> Option<Event> {
        let user = self.state.user(user)?;
        Some(Event::User(self.views(|views| views.user(user))))
    }

    fn server_event(&self, server: &Id) -> Option<Event> {
        let server = self.state.server(server)?;
        Some(Event::Server(Box::new(
            self.views(|views| views.server(server)),
        )))
    }

    fn member_event(&self, server: &Id, user: &Id) -> Option<Event> {
        let member = self.state.member(server, user)?;
        Some(Event::Member {
            server: id(server),
            member: self.views(|views| views.member(member)),
        })
    }

    fn emoji_event(&self, emoji: &Id) -> Option<Event> {
        let emoji = self.state.emoji(emoji)?;
        self.views(|views| views.emoji(emoji)).map(Event::Emoji)
    }

    fn channels_of(&self, server: &Id) -> Vec<Id> {
        self.state
            .channels()
            .filter(|channel| channel.server() == Some(server))
            .map(|channel| channel.id().clone())
            .collect()
    }

    /// A server and its channels: a role changes what the user can do in each.
    fn server_and_channels(&self, server: &Id) -> Vec<Event> {
        let channels = self.channels_of(server);
        self.server_event(server)
            .into_iter()
            .chain(channels.iter().map(|channel| self.channel_event(channel)))
            .collect()
    }

    /// Applies an event, and gives what changed for the page (ADR 0204).
    pub fn apply(&mut self, event: &ServerEvent) -> Changes {
        let gone = self.before(event);
        self.state.apply(event);
        let mut changes = Changes::default();
        changes.events = self.after(event, &mut changes);
        changes.events.extend(gone);
        if let ServerEvent::UserSettingsUpdate { update } = event {
            let rules = self.learn_notifications(update);
            changes.events.extend(rules);
        }
        changes
    }

    /// Objects that this event removes together with another one.
    fn before(&self, event: &ServerEvent) -> Vec<Event> {
        let server = match event {
            ServerEvent::ServerDelete { id } => id,
            ServerEvent::ServerMemberLeave { id, user } if user == self.state.me() => id,
            _ => return Vec::new(),
        };
        let emojis = self.state.emojis().filter(|emoji| {
            matches!(&emoji.parent, tss_stoat::model::EmojiParent::Server { id } if id == server)
        });
        let channels = self.channels_of(server);
        channels
            .iter()
            .map(|channel| Event::ChannelRemoved(id(channel)))
            .chain(emojis.map(|emoji| Event::EmojiRemoved(id(&emoji.id))))
            .chain([Event::ServerRemoved(id(server))])
            .collect()
    }

    fn after(&mut self, event: &ServerEvent, changes: &mut Changes) -> Vec<Event> {
        match event {
            ServerEvent::Message(message) => {
                let unread = self.is_unread_envelope(message);
                changes.delivered = self.see((**message).clone());
                if message.system.is_none()
                    && self.privacy(&message.channel) != Privacy::Clear
                    && crate::sealed::form(message).is_none()
                {
                    self.sealed.suspect(&message.id);
                }
                // The engine reads it first. For our own, the history follows.
                let shown = if unread && changes.delivered.is_none() {
                    changes.sealed = Some((message.channel.clone(), message.id.clone()));
                    Vec::new()
                } else if changes
                    .delivered
                    .as_ref()
                    .is_some_and(|d| d.sealed.is_some())
                {
                    Vec::new()
                } else {
                    self.message_events(message)
                };
                let author = message
                    .user
                    .as_ref()
                    .and_then(|user| self.user_event(&user.id));
                author
                    .into_iter()
                    .chain(shown)
                    .chain([self.channel_event(&message.channel)])
                    .collect()
            }
            ServerEvent::MessageUpdate {
                id, data, clear, ..
            } => {
                let events = self.change_message(id, |message| message.update(data, clear));
                // A sealed edit takes the place of its target.
                let unread = self.timeline.seen(id);
                let unread = unread.filter(|message| self.is_unread_envelope(message));
                changes.sealed = unread.map(|message| (message.channel.clone(), id.clone()));
                events
            }
            ServerEvent::MessageAppend { id, append, .. } => self.change_message(id, |message| {
                message.embeds.extend(append.embeds.iter().cloned());
            }),
            ServerEvent::MessageReact {
                id,
                user_id,
                emoji_id,
                ..
            } => self.change_message(id, |message| add_reaction(message, emoji_id, user_id)),
            ServerEvent::MessageUnreact {
                id,
                user_id,
                emoji_id,
                ..
            } => self.change_message(id, |message| {
                if let Some(users) = message.reactions.get_mut(emoji_id) {
                    users.retain(|user| user != user_id);
                }
            }),
            ServerEvent::MessageRemoveReaction { id, emoji_id, .. } => {
                self.change_message(id, |message| drop(message.reactions.remove(emoji_id)))
            }
            ServerEvent::MessageDelete { id, channel } => {
                changes.erased.push((channel.clone(), id.clone()));
                vec![self.removed(channel, id), self.channel_event(channel)]
            }
            ServerEvent::BulkMessageDelete { channel, ids } => {
                let erased = ids.iter().map(|id| (channel.clone(), id.clone()));
                changes.erased.extend(erased);
                let mut events: Vec<Event> =
                    ids.iter().map(|id| self.removed(channel, id)).collect();
                events.push(self.channel_event(channel));
                events
            }
            ServerEvent::ServerCreate { server, emojis, .. } => {
                if self.state.member(&server.id, self.state.me()).is_none() {
                    changes.unknown_member = Some(server.id.clone());
                }
                let mut events = self.server_and_channels(&server.id);
                events.extend(
                    emojis
                        .iter()
                        .filter_map(|emoji| self.emoji_event(&emoji.id)),
                );
                events
            }
            ServerEvent::ServerUpdate { id, .. }
            | ServerEvent::ServerRoleUpdate { id, .. }
            | ServerEvent::ServerRoleRanksUpdate { id, .. } => self.server_and_channels(id),
            ServerEvent::ServerRoleDelete { id, .. } => {
                let members: Vec<Id> = self
                    .state
                    .members(id)
                    .map(|member| member.id.user.clone())
                    .collect();
                let mut events = self.server_and_channels(id);
                events.extend(
                    members
                        .iter()
                        .filter_map(|user| self.member_event(id, user)),
                );
                events
            }
            ServerEvent::ServerMemberUpdate { id, .. } => {
                let mut events: Vec<Event> = self
                    .member_event(&id.server, &id.user)
                    .into_iter()
                    .collect();
                if id.user == *self.state.me() {
                    events.extend(self.server_and_channels(&id.server));
                }
                events
            }
            ServerEvent::ServerMemberJoin { id, member } => {
                self.member_event(id, &member.id.user).into_iter().collect()
            }
            ServerEvent::ServerMemberLeave { id: server, user } if user != self.state.me() => {
                vec![Event::MemberRemoved {
                    server: id(server),
                    user: id(user),
                }]
            }
            // `before` has already listed what is gone.
            ServerEvent::ServerMemberLeave { .. } | ServerEvent::ServerDelete { .. } => Vec::new(),
            ServerEvent::UserUpdate { id, .. } => self.user_event(id).into_iter().collect(),
            ServerEvent::UserRelationship { user } => {
                // A block also changes what the user can do in the direct messages.
                let direct = self.state.channels().filter(|channel| {
                    matches!(channel, Channel::DirectMessage(dm) if dm.recipients.contains(&user.id))
                });
                let direct: Vec<Event> = direct
                    .map(|channel| self.channel_event(channel.id()))
                    .collect();
                self.user_event(&user.id)
                    .into_iter()
                    .chain(direct)
                    .collect()
            }
            // Too many objects change at once: the page reads everything again.
            ServerEvent::UserPlatformWipe { .. } => vec![Event::Resync],
            ServerEvent::EmojiCreate(emoji) => self.emoji_event(&emoji.id).into_iter().collect(),
            ServerEvent::EmojiUpdate { id, .. } => self.emoji_event(id).into_iter().collect(),
            ServerEvent::EmojiDelete { id: emoji } => vec![Event::EmojiRemoved(id(emoji))],
            ServerEvent::ChannelCreate(channel) => {
                changes.unknown_users = self.unknown(channel.recipients());
                let server = channel
                    .server()
                    .and_then(|server| self.server_event(server));
                [self.channel_event(channel.id())]
                    .into_iter()
                    .chain(server)
                    .collect()
            }
            ServerEvent::ChannelUpdate { id, .. } | ServerEvent::ChannelAck { id, .. } => {
                vec![self.channel_event(id)]
            }
            ServerEvent::ChannelGroupJoin { id, user } => {
                changes.unknown_users = self.unknown(std::slice::from_ref(user));
                changes.members = Some(id.clone());
                vec![self.channel_event(id)]
            }
            ServerEvent::ChannelGroupLeave { id, .. } => {
                changes.members = Some(id.clone());
                vec![self.channel_event(id)]
            }
            ServerEvent::ChannelDelete { id: channel } => {
                // The state no longer knows the server of the channel.
                let servers: Vec<Id> = self.state.servers().map(|s| s.id.clone()).collect();
                [Event::ChannelRemoved(id(channel))]
                    .into_iter()
                    .chain(
                        servers
                            .iter()
                            .filter_map(|server| self.server_event(server)),
                    )
                    .collect()
            }
            ServerEvent::ChannelStartTyping { id: channel, user }
            | ServerEvent::ChannelStopTyping { id: channel, user } => {
                if user == self.state.me() {
                    return Vec::new();
                }
                vec![Event::Typing {
                    channel: id(channel),
                    user: id(user),
                    active: matches!(event, ServerEvent::ChannelStartTyping { .. }),
                }]
            }
            ServerEvent::UserSettingsUpdate { .. }
            | ServerEvent::UserSlowmodes { .. }
            | ServerEvent::WebhookCreate(_)
            | ServerEvent::WebhookUpdate { .. }
            | ServerEvent::WebhookDelete { .. }
            | ServerEvent::Ignored => Vec::new(),
        }
    }

    fn unknown(&self, users: &[Id]) -> Vec<Id> {
        users
            .iter()
            .filter(|user| self.state.user(user).is_none())
            .cloned()
            .collect()
    }

    fn change_message(&mut self, message: &Id, change: impl FnOnce(&mut Message)) -> Vec<Event> {
        let Some(found) = self.timeline.seen_mut(message) else {
            return Vec::new();
        };
        change(found);
        self.timeline
            .seen(message)
            .map(|message| self.message_events(message))
            .unwrap_or_default()
    }

    fn removed(&mut self, channel: &Id, message: &Id) -> Event {
        self.timeline.forget(message);
        Event::MessageRemoved {
            channel: id(channel),
            message: self.timeline.name(message),
        }
    }

    fn learn(&mut self, learned: &Learned) -> Vec<Event> {
        learned.apply(&mut self.state);
        let mut events: Vec<Event> = Vec::new();
        events.extend(learned.users.iter().filter_map(|u| self.user_event(&u.id)));
        for (server, _) in &learned.servers {
            events.extend(self.server_and_channels(&server.id));
        }
        events.extend(learned.channels.iter().map(|c| self.channel_event(c.id())));
        for member in &learned.members {
            events.extend(self.member_event(&member.id.server, &member.id.user));
            if member.id.user == *self.state.me() {
                events.extend(self.server_and_channels(&member.id.server));
            }
        }
        events
    }
}

/// What an event of the instance changed.
#[derive(Default)]
pub(crate) struct Changes {
    pub events: Vec<Event>,
    /// This message of the outbox is on Stoat.
    delivered: Option<Delivered>,
    /// The engine has to read this message, in this channel.
    sealed: Option<(Id, Id)>,
    /// Messages that are no longer on Stoat, with their channels.
    erased: Vec<(Id, Id)>,
    /// The members of this group changed.
    members: Option<Id>,
    /// The instance did not say what the user may do in this server.
    unknown_member: Option<Id>,
    unknown_users: Vec<Id>,
}

fn add_reaction(message: &mut Message, emoji: &EmojiRef, user: &Id) {
    let users = message.reactions.entry(emoji.clone()).or_default();
    if !users.contains(user) {
        users.push(user.clone());
    }
}

pub(crate) fn failed(error: tss_stoat::Error) -> ApiError {
    views::error(&error)
}

pub(crate) fn stoat(id: &impl std::fmt::Display) -> Result<Id> {
    Id::parse(id.to_string()).map_err(|_| ErrorCode::BadRequest.into())
}

fn emoji_ref(emoji: &ReactionEmoji) -> Result<EmojiRef> {
    match emoji {
        ReactionEmoji::Custom(id) => stoat(id).map(EmojiRef::from),
        ReactionEmoji::Unicode(emoji) => {
            EmojiRef::parse(emoji.as_str()).map_err(|_| ErrorCode::BadRequest.into())
        }
    }
}

/// The parts that a task needs to work for the account. It does nothing more
/// once the account is closed.
#[derive(Clone)]
pub(crate) struct Live {
    pub sessions: Arc<Sessions>,
    pub open: Arc<Open>,
    pub link: Arc<Mutex<Link>>,
}

impl Live {
    pub fn lock(&self) -> Result<MutexGuard<'_, Link>> {
        let link = lock(&self.link);
        if link.closed {
            return Err(ErrorCode::Locked.into());
        }
        Ok(link)
    }

    /// The guard proves that the account is still open: after a lock, nothing
    /// may follow the change of phase.
    pub fn emit(&self, _link: &Link, events: impl IntoIterator<Item = Event>) {
        for event in events {
            self.sessions.emit(event);
        }
    }

    /// The connection is open. The page reads everything again.
    pub fn ready(&self, ready: Ready) {
        let Ok(mut link) = self.lock() else { return };
        link.state.ready(ready);
        self.emit(&link, [Event::Resync]);
        drop(link);
        self.spawn(Self::read_notifications, ());
        self.catch_up();
    }

    /// Handles an event of the instance. It writes nothing on Stoat (I9).
    pub fn receive(&self, event: &ServerEvent) {
        let Ok(mut link) = self.lock() else { return };
        let changes = link.apply(event);
        self.emit(&link, changes.events);
        if let Some(delivered) = changes.delivered {
            self.spawn(Self::settle_later, delivered);
        }
        if let Some((channel, message)) = changes.sealed {
            self.add_work(&mut link, &channel, Work::Message(message));
        }
        if let Some(channel) = changes.members
            && link.sealed.overview(&channel).is_some()
        {
            self.add_work(&mut link, &channel, Work::Members);
        }
        for (channel, message) in changes.erased {
            if let Some(line) = link.sealed.line_on(&channel, &message) {
                self.spawn(Self::erase_later, (channel, line));
            }
        }
        if let Some(server) = changes.unknown_member {
            self.spawn(Self::read_own_member, server);
        }
        if !changes.unknown_users.is_empty() {
            self.spawn(Self::read_users, changes.unknown_users);
        }
    }

    pub fn spawn<T, F>(&self, job: impl FnOnce(Self, T) -> F, with: T)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.open.spawn(job(self.clone(), with));
    }

    async fn settle_later(self, delivered: Delivered) {
        self.settle(delivered).await;
    }

    async fn erase_later(self, (channel, line): (Id, crate::secure::Line)) {
        self.erase(&channel, &line).await;
    }

    async fn read_own_member(self, server: Id) {
        let Ok(client) = self.lock().and_then(|link| link.client()) else {
            return;
        };
        let me = client.user_id().clone();
        if let Ok(member) = client.fetch_member(&server, &me).await
            && let Ok(mut link) = self.lock()
        {
            let events = link.learn(&Learned {
                members: vec![member],
                ..Learned::default()
            });
            self.emit(&link, events);
        }
    }

    async fn read_users(self, users: Vec<Id>) {
        let Ok(client) = self.lock().and_then(|link| link.client()) else {
            return;
        };
        for user in users {
            if let Ok(user) = client.fetch_user(&user).await
                && let Ok(mut link) = self.lock()
            {
                let events = link.learn(&Learned {
                    users: vec![user],
                    ..Learned::default()
                });
                self.emit(&link, events);
            }
        }
    }

    async fn read_notifications(self, (): ()) {
        let Ok(client) = self.lock().and_then(|link| link.client()) else {
            return;
        };
        if let Ok(found) = client.fetch_settings(&[notifications::KEY]).await
            && let Ok(mut link) = self.lock()
        {
            let event = link.learn_notifications(&found);
            self.emit(&link, event);
        }
    }

    async fn set_notification_rule(
        &self,
        target: &ipc::NotificationTarget,
        rule: ipc::NotificationRule,
    ) -> Result<Reply> {
        let (client, turn) = {
            let link = self.lock()?;
            (link.client()?, Arc::clone(&link.notifications_turn))
        };
        let _turn = turn.lock().await;
        // Another client can have changed the rules since the last event.
        let found = client
            .fetch_settings(&[notifications::KEY])
            .await
            .map_err(failed)?;
        let (date, old) = match found.get(notifications::KEY) {
            Some((date, text)) => (*date, Some(text.as_str())),
            None => (0, None),
        };
        let new = notifications::change(old, target, rule).ok_or(ErrorCode::InstanceRejected)?;
        let values = HashMap::from([(notifications::KEY.to_owned(), new.clone())]);
        client
            .set_settings(&values, &HumanAction::from_click())
            .await
            .map_err(failed)?;
        let mut link = self.lock()?;
        // The event of this change has a later date.
        link.notifications = Some((date, new));
        self.emit(&link, [Event::NotificationRules(link.notification_rules())]);
        Ok(Reply::Done)
    }

    pub fn snapshot(&self) -> Result<Reply> {
        let link = self.lock()?;
        let connection = link.connection;
        let snapshot = match &link.client {
            Some(client) => ipc::Snapshot {
                notifications: link.notification_rules(),
                ..link.views(|views| views.snapshot(client.instance(), connection))
            },
            // The page opens before the instance answers. `Resync` follows.
            None => ipc::Snapshot {
                me: id(link.state.me()),
                instance: link.instance.clone(),
                limits: ipc::Limits {
                    message_length: 0,
                    attachments: 0,
                    attachment_bytes: 0,
                    group_members: 0,
                },
                connection,
                users: Vec::new(),
                servers: Vec::new(),
                channels: Vec::new(),
                emojis: Vec::new(),
                notifications: link.notification_rules(),
            },
        };
        Ok(Reply::Snapshot(Box::new(snapshot)))
    }

    pub async fn dispatch(&self, command: Command) -> Result<Reply> {
        match command {
            Command::Snapshot => self.snapshot(),
            Command::FetchMessages { channel, anchor } => {
                self.fetch_messages(&stoat(&channel)?, &anchor).await
            }
            Command::SendMessage {
                request,
                channel,
                content,
                replies,
                mention_replied,
                uploads,
                expected_privacy,
            } => {
                let draft = Draft {
                    channel: stoat(&channel)?,
                    content,
                    replies,
                    mention_replied,
                    uploads,
                };
                self.send(request, draft, expected_privacy).await
            }
            Command::RetryMessage {
                message,
                expected_privacy,
            } => self.retry(&message, expected_privacy).await,
            Command::DiscardMessage { message } => self.discard(&message).await,
            Command::EditMessage {
                message,
                content,
                expected_privacy,
            } => self.edit(&message, content, expected_privacy).await,
            Command::DeleteMessage { message } => self.delete(&message).await,
            Command::DeleteMessages { messages } => self.delete_all(&messages).await,
            Command::ClearReactions { message } => self.clear_reactions(&message).await,
            Command::SetReaction {
                message,
                emoji,
                on,
                expected_privacy,
            } => self.react(&message, &emoji, on, expected_privacy).await,
            Command::SetPinned { message, pinned } => self.pin(&message, pinned).await,
            Command::PrepareReport { message } => {
                let draft = self.lock()?.report(&message)?;
                Ok(Reply::Report(draft.preview().clone()))
            }
            Command::SubmitReport {
                message,
                preview,
                reason,
                comment,
            } => {
                let (client, draft) = {
                    let link = self.lock()?;
                    (link.client()?, link.report(&message)?)
                };
                let action = HumanAction::from_click();
                draft
                    .submit(&client, &preview, &reason, &comment, &action)
                    .await?;
                Ok(Reply::Done)
            }
            Command::FetchPinned { channel } => {
                let query = SearchQuery {
                    query: None,
                    pinned: Some(true),
                    before: None,
                    after: None,
                    sort: Sort::Latest,
                };
                self.search(&stoat(&channel)?, &query).await
            }
            Command::SearchInstance { channel, query } => {
                let channel = stoat(&channel)?;
                // The instance would learn what the user looks for (I3).
                self.lock()?.check_privacy(&channel, ipc::Privacy::Clear)?;
                let query = SearchQuery {
                    query: Some(Text::from(query)),
                    pinned: None,
                    before: None,
                    after: None,
                    sort: Sort::Latest,
                };
                self.search(&channel, &query).await
            }
            Command::SearchLocal { channel, query } => {
                self.search_local(channel.as_ref().map(stoat).transpose()?.as_ref(), &query)
            }
            Command::MarkRead { channel } if !self.settings().send_read_receipts => {
                self.mark_read_here(&stoat(&channel)?)
            }
            Command::SetNotificationRule { target, rule } => {
                self.set_notification_rule(&target, rule).await
            }
            Command::MarkServerRead { server } if !self.settings().send_read_receipts => {
                let channels = {
                    let link = self.lock()?;
                    let server = link.state.server(&stoat(&server)?);
                    server.ok_or(ErrorCode::NotFound)?.channels.clone()
                };
                for channel in &channels {
                    // The server also names the channels that the user cannot see.
                    match self.mark_read_here(channel) {
                        Err(error) if error.code != ErrorCode::NotFound => return Err(error),
                        _ => {}
                    }
                }
                Ok(Reply::Done)
            }
            Command::Typing { channel, active } => self.typing(&stoat(&channel)?, active),
            Command::DiscardUpload { upload } => {
                self.open.uploads().remove(&upload);
                Ok(Reply::Done)
            }
            command @ (Command::OfferEncryption { .. }
            | Command::AcceptOffer { .. }
            | Command::DeclineOffer { .. }
            | Command::CancelOffer { .. }
            | Command::RenewSession { .. }
            | Command::AllowClear { .. }
            | Command::GetSafetyNumber { .. }
            | Command::SetVerified { .. }
            | Command::CompareQr { .. }
            | Command::ConfirmKeyChange { .. }
            | Command::RefuseKeyChange { .. }
            | Command::ConfirmMembers { .. }
            | Command::EndEncryption { .. }
            | Command::SetTimer { .. }) => self.encryption(command).await,
            command @ (Command::ListDevices
            | Command::RevokeDevice { .. }
            | Command::BeginDeviceLink
            | Command::CreateLinkPackage { .. }
            | Command::InspectLinkPackage { .. }
            | Command::FinishDeviceLink { .. }
            | Command::ExportBackup { .. }
            | Command::InspectBackup { .. }
            | Command::ImportBackup { .. }) => self.devices(command).await,
            Command::FetchProfile { user } => {
                let trust = self.trust(&stoat(&user)?).await;
                let reply = self.order(Command::FetchProfile { user }).await?;
                Ok(match reply {
                    Reply::Profile(profile) => {
                        Reply::Profile(Box::new(ipc::ProfileView { trust, ..*profile }))
                    }
                    reply => reply,
                })
            }
            command => self.order(command).await,
        }
    }

    pub fn settings(&self) -> Settings {
        lock(&self.open.settings).clone()
    }

    /// Runs an order that touches neither a message nor the encryption.
    async fn order(&self, command: Command) -> Result<Reply> {
        let _turn = if crate::account::changes_account(&command) {
            Some(self.open.account_orders.lock().await)
        } else {
            None
        };
        let (client, state, media, session, security) = {
            let link = self.lock()?;
            (
                link.client()?,
                link.state.clone(),
                Arc::clone(&link.media),
                link.session.clone(),
                link.securities(),
            )
        };
        let action = HumanAction::from_click();
        let used = Mutex::new(Vec::new());
        let uploads = |name: &UploadId| {
            let file = self.open.uploads().get(name)?;
            lock(&used).push(name.clone());
            Some(file)
        };
        let done = Orders {
            client: &client,
            views: Views {
                state: &state,
                media: &media,
                security: &|channel| security.get(channel).cloned().unwrap_or_default(),
                now: SystemTime::now(),
            },
            uploads: &uploads,
            session: session.as_ref(),
            action: &action,
        }
        .run(command)
        .await?;
        let mut link = self.lock()?;
        let events = link.learn(&done.learned);
        self.emit(&link, events);
        for name in lock(&used).drain(..) {
            self.open.uploads().remove(&name);
        }
        Ok(done.reply)
    }

    /// Keeps the read position in this program only.
    fn mark_read_here(&self, channel: &Id) -> Result<Reply> {
        let position = {
            let link = self.lock()?;
            let channel = link.state.channel(channel).ok_or(ErrorCode::NotFound)?;
            channel
                .last_message_id()
                .map(|last| (last.clone(), link.state.me().clone()))
        };
        if let Some((message_id, user)) = position {
            self.receive(&ServerEvent::ChannelAck {
                id: channel.clone(),
                user,
                message_id,
            });
        }
        Ok(Reply::Done)
    }

    fn typing(&self, channel: &Id, active: bool) -> Result<Reply> {
        let settings = self.settings();
        let link = self.lock()?;
        let permitted = match link.privacy(channel) {
            Privacy::Clear => settings.typing_in_clear,
            Privacy::Encrypted | Privacy::Blocked => settings.typing_in_encrypted,
        };
        if let Some(commands) = link.commands.as_ref().filter(|_| permitted) {
            let action = HumanAction::from_click();
            if active {
                commands.begin_typing(channel, &action);
            } else {
                commands.end_typing(channel, &action);
            }
        }
        Ok(Reply::Done)
    }

    // Reading.

    async fn fetch_messages(&self, channel: &Id, anchor: &PageAnchor) -> Result<Reply> {
        let (client, query) = {
            let link = self.lock()?;
            link.state.channel(channel).ok_or(ErrorCode::NotFound)?;
            // A message that is not on Stoat is after all the others.
            let on_stoat = |name: &MessageId| link.timeline.stoat_id(name);
            let query = match anchor {
                PageAnchor::Latest => MessageQuery::Latest,
                PageAnchor::Before(name) => {
                    on_stoat(name).map_or(MessageQuery::Latest, MessageQuery::Before)
                }
                PageAnchor::After(name) => {
                    on_stoat(name).map_or(MessageQuery::Latest, MessageQuery::After)
                }
                PageAnchor::Around(name) => {
                    on_stoat(name).map_or(MessageQuery::Latest, MessageQuery::Nearby)
                }
            };
            (link.client()?, query)
        };
        let page = client
            .fetch_messages(channel, &query)
            .await
            .map_err(failed)?;
        let full = page.messages.len() + page.rejected >= PAGE;
        self.show_page(channel, &client, page, |link, last| match query {
            MessageQuery::Latest | MessageQuery::Before(_) => {
                (full, matches!(query, MessageQuery::Before(_)))
            }
            MessageQuery::After(_) => (true, full),
            MessageQuery::Nearby(_) => {
                let newest = link
                    .state
                    .channel(channel)
                    .and_then(Channel::last_message_id);
                (true, last.is_some() && last < newest)
            }
        })
        .await
    }

    async fn search(&self, channel: &Id, query: &SearchQuery) -> Result<Reply> {
        let client = {
            let link = self.lock()?;
            link.state.channel(channel).ok_or(ErrorCode::NotFound)?;
            link.client()?
        };
        let page = client
            .search_messages(channel, query)
            .await
            .map_err(failed)?;
        // No message of the outbox belongs in a list of results.
        self.show_page(channel, &client, page, |_, _| (false, true))
            .await
            .map(|reply| match reply {
                Reply::Messages(page) => Reply::Messages(MessagePage {
                    has_newer: false,
                    ..page
                }),
                reply => reply,
            })
    }

    /// Makes the page that the interface shows. `ends` tells whether older and
    /// newer messages exist, from the newest message of the page.
    async fn show_page(
        &self,
        channel: &Id,
        client: &Client,
        mut page: tss_stoat::MessagePage,
        ends: impl FnOnce(&Link, Option<&Id>) -> (bool, bool),
    ) -> Result<Reply> {
        page.messages.sort_by(|a, b| a.id.cmp(&b.id));
        page.messages.dedup_by(|a, b| a.id == b.id);
        self.read_page(channel, &page.messages).await?;
        let here: HashSet<&Id> = page.messages.iter().map(|message| &message.id).collect();
        let quoted: HashSet<Id> = page
            .messages
            .iter()
            .flat_map(|message| &message.replies)
            .filter(|quoted| !here.contains(quoted))
            .cloned()
            .collect();
        let missing: Vec<Id> = {
            let link = self.lock()?;
            quoted
                .iter()
                .filter(|quoted| link.timeline.seen(quoted).is_none())
                .take(MAX_QUOTED)
                .cloned()
                .collect()
        };
        let mut found = Vec::new();
        for message in &missing {
            // A quoted message can be deleted. The page then says so.
            found.extend(client.fetch_message(channel, message).await);
        }

        let mut delivered = Vec::new();
        let mut link = self.lock()?;
        link.state.add_users(page.users.iter().cloned());
        link.state.add_members(page.members);
        for message in page.messages.iter().chain(&found) {
            delivered.extend(link.see(message.clone()));
        }
        let (has_older, has_newer) = ends(&link, page.messages.last().map(|message| &message.id));
        let mut messages: Vec<ipc::MessageView> = page
            .messages
            .iter()
            .filter_map(|message| link.message_view(message))
            .collect();
        if !has_newer {
            let waiting = link.timeline.waiting(channel);
            for view in waiting.into_iter().filter_map(|o| link.queued_view(o)) {
                // A change of a message shows that message, already on the page.
                if messages.iter().all(|known| known.id != view.id) {
                    messages.push(view);
                }
            }
        }
        let mut quoted: Vec<ipc::MessageView> = quoted
            .iter()
            .filter_map(|quoted| link.timeline.seen(quoted))
            .filter_map(|message| link.message_view(message))
            .collect();
        // A sealed answer names its message inside.
        for name in messages.iter().flat_map(|message| &message.replies) {
            let known = |view: &ipc::MessageView| view.id == *name;
            if !messages.iter().any(known)
                && !quoted.iter().any(known)
                && let Some(view) = link.quoted_line(channel, name)
            {
                quoted.push(view);
            }
        }
        let authors: HashSet<&Id> = page.users.iter().map(|user| &user.id).collect();
        let quoted_authors: HashSet<Id> = quoted
            .iter()
            .filter_map(|message| stoat(&message.author).ok())
            .filter(|author| !authors.contains(author))
            .collect();
        let users = link.views(|views| {
            let quoted_users = quoted_authors
                .iter()
                .filter_map(|author| views.state.user(author));
            page.users
                .iter()
                .filter_map(|user| views.state.user(&user.id))
                .chain(quoted_users)
                .map(|user| views.user(user))
                .collect()
        });
        drop(link);
        for delivered in delivered {
            self.spawn(Self::settle_later, delivered);
        }
        Ok(Reply::Messages(MessagePage {
            messages,
            users,
            quoted,
            has_older,
            has_newer,
        }))
    }

    /// Searches the messages that the program has. Nothing leaves.
    fn search_local(&self, channel: Option<&Id>, query: &str) -> Result<Reply> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Err(ErrorCode::BadRequest.into());
        }
        let link = self.lock()?;
        let mut found: Vec<&Message> = link
            .timeline
            .all_seen()
            .filter(|message| channel.is_none_or(|channel| message.channel == *channel))
            .filter(|message| {
                message
                    .content
                    .as_ref()
                    .is_some_and(|text| text.as_str().to_lowercase().contains(&query))
            })
            .collect();
        // The ciphertext of a sealed message is not a result.
        found.retain(|message| crate::sealed::form(message).is_none());
        let mut messages: Vec<ipc::MessageView> = found
            .into_iter()
            .filter_map(|message| link.message_view(message))
            .collect();
        messages.extend(link.search_lines(channel, &query));
        messages.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        let messages = messages.split_off(messages.len().saturating_sub(MAX_FOUND));
        Ok(Reply::Messages(MessagePage {
            messages,
            users: Vec::new(),
            quoted: Vec::new(),
            has_older: false,
            has_newer: false,
        }))
    }

    // Writing.

    async fn send(
        &self,
        request: RequestId,
        draft: Draft,
        expected: ipc::Privacy,
    ) -> Result<Reply> {
        {
            let mut link = self.lock()?;
            if let Some(known) = link.timeline.known_request(&request) {
                let view = link.named_view(known).ok_or(ErrorCode::NotFound)?;
                return Ok(Reply::Queued(Box::new(view)));
            }
            link.state
                .channel(&draft.channel)
                .ok_or(ErrorCode::NotFound)?;
            link.check_privacy(&draft.channel, expected)?;
            // The same request can come twice at the same time.
            if !link.sealed.preparing.insert(request.clone()) {
                return Err(ErrorCode::Conflict.into());
            }
        }
        let sent = match expected {
            ipc::Privacy::Encrypted => self.send_sealed(request.clone(), draft).await,
            _ => self.send_clear(request.clone(), draft, expected).await,
        };
        self.lock()?.sealed.preparing.remove(&request);
        sent
    }

    async fn send_clear(
        &self,
        request: RequestId,
        draft: Draft,
        expected: ipc::Privacy,
    ) -> Result<Reply> {
        let outgoing = {
            let link = self.lock()?;
            self.prepare(&link, &draft, expected)?
        };
        // On the disk before the first network call (I8), and before the task that
        // sends can see it.
        let mut batch = Batch::new();
        outgoing
            .item
            .save(&mut batch)
            .map_err(|error| outbox_error(&error))?;
        self.open.commit(batch).await?;
        let mut link = self.lock()?;
        for upload in &draft.uploads {
            self.open.uploads().remove(upload);
        }
        let name = link.timeline.queue(Some(request), outgoing);
        let view = link.named_view(&name).ok_or(ErrorCode::Internal)?;
        self.emit(&link, [Event::Message(Box::new(view.clone()))]);
        self.start_lane(&mut link, &draft.channel);
        Ok(Reply::Queued(Box::new(view)))
    }

    /// Checks a new message and makes its item. Nothing changes.
    fn prepare(&self, link: &Link, draft: &Draft, expected: ipc::Privacy) -> Result<Outgoing> {
        let channel = link
            .state
            .channel(&draft.channel)
            .ok_or(ErrorCode::NotFound)?;
        link.check_privacy(&draft.channel, expected)?;
        if draft.content.trim().is_empty() && draft.uploads.is_empty() {
            return Err(ErrorCode::BadRequest.into());
        }
        if let Some(client) = &link.client {
            let limits = views::limits(client.instance(), link.state.me(), SystemTime::now());
            let too_many = |count: usize, limit: u32| count > limit as usize;
            if too_many(draft.content.len(), limits.message_length)
                || too_many(draft.uploads.len(), limits.attachments)
            {
                return Err(ErrorCode::TooLarge.into());
            }
        }
        let uploads = self.open.uploads();
        let files: Vec<Upload> = draft
            .uploads
            .iter()
            .map(|name| uploads.get(name).ok_or(ErrorCode::NotFound))
            .collect::<Result<_, _>>()?;
        let replies = draft
            .replies
            .iter()
            .map(|name| Some((link.timeline.stoat_id(name)?, draft.mention_replied)))
            .collect::<Option<_>>()
            .ok_or(ErrorCode::NotFound)?;
        let message = link
            .conversation(&draft.channel)
            .permit_clear(Privacy::Clear, draft.content.clone())
            .map_err(|_| ErrorCode::PrivacyMismatch)?;
        let slots = files
            .iter()
            .map(|file| outbox::FileSlot {
                name: file.name.clone(),
                size: file.bytes.len() as u64,
                kind: views::media_kind(sniff(&file.bytes)),
                stoat: None,
            })
            .collect();
        let item = Item::clear(
            draft.channel.clone(),
            &message,
            slots,
            replies,
            channel.last_message_id().cloned(),
            &HumanAction::from_click(),
        )
        .map_err(|error| outbox_error(&error))?;
        Ok(Outgoing {
            item,
            files,
            sealed: None,
            error: None,
            progress: None,
            sending: false,
            held: false,
        })
    }

    async fn retry(&self, name: &MessageId, expected: ipc::Privacy) -> Result<Reply> {
        let name = &self.lock()?.in_outbox(name).ok_or(ErrorCode::NotFound)?;
        let item = {
            let link = self.lock()?;
            let outgoing = link.timeline.outgoing(name).ok_or(ErrorCode::NotFound)?;
            if outgoing.sending {
                return Err(ErrorCode::Conflict.into());
            }
            if outgoing.lost_a_file() {
                return Err(ErrorCode::NotFound.into());
            }
            // A step of the key exchange leaves in any state.
            if matches!(outgoing.sealed, None | Some(SealedKind::Message(_))) {
                link.check_privacy(&outgoing.item.channel, expected)?;
            }
            if outgoing.sealed.is_none()
                && outgoing.item.is_clear() != (expected == ipc::Privacy::Clear)
            {
                return Err(ErrorCode::PrivacyMismatch.into());
            }
            outgoing.item.clone()
        };
        let channel = item.channel.clone();
        let is_message = {
            let link = self.lock()?;
            let outgoing = link.timeline.outgoing(name).ok_or(ErrorCode::NotFound)?;
            // The one that the lane tries by itself has a recent key.
            let stopped = matches!(outgoing.delivery(), ipc::Delivery::Failed { .. });
            stopped && matches!(outgoing.sealed, Some(SealedKind::Message(_)))
        };
        if is_message {
            self.set_sending(name, true)?;
            let result = self.seal_again(&item).await;
            self.set_sending(name, false)?;
            result?;
        } else if item.status == Status::Refused {
            // An unknown result stays unknown: the next try looks for it first.
            outbox::set_status(&self.open.database, &item.nonce, Status::Waiting)
                .await
                .map_err(|error| outbox_error(&error))?;
        }
        let mut link = self.lock()?;
        let Some(outgoing) = link.timeline.outgoing_mut(name) else {
            return Ok(Reply::Done);
        };
        if outgoing.item.status == Status::Refused {
            outgoing.item.status = Status::Waiting;
        }
        outgoing.held = false;
        outgoing.error = None;
        self.show_outgoing(&link, name);
        self.start_lane(&mut link, &channel);
        Ok(Reply::Done)
    }

    fn set_sending(&self, name: &MessageId, sending: bool) -> Result<()> {
        if let Some(outgoing) = self.lock()?.timeline.outgoing_mut(name) {
            outgoing.sending = sending;
        }
        Ok(())
    }

    /// Gives new keys to a message, except if Stoat already has it.
    async fn seal_again(&self, item: &outbox::Item) -> Result<()> {
        if item.status == Status::Unknown {
            let client = self.lock()?.client()?;
            if outbox::find(&client, item).await.map_err(failed)?.is_some() {
                return Ok(());
            }
        }
        let nonce = item.nonce.clone();
        self.change(Scope::One(item.channel.clone()), move |secure| {
            secure.seal_again(&nonce, now())
        })
        .await?;
        if let Some(outgoing) = self.lock()?.timeline.outgoing_mut(&name_of(&item.nonce)) {
            outgoing.item.status = Status::Waiting;
        }
        Ok(())
    }

    async fn discard(&self, name: &MessageId) -> Result<Reply> {
        let name = &self.lock()?.in_outbox(name).ok_or(ErrorCode::NotFound)?;
        let (channel, nonce, sealed) = {
            let mut link = self.lock()?;
            let outgoing = link
                .timeline
                .outgoing_mut(name)
                .ok_or(ErrorCode::NotFound)?;
            if outgoing.sending {
                return Err(ErrorCode::Conflict.into());
            }
            // The lane must not take it while the disk works.
            outgoing.held = true;
            (
                outgoing.item.channel.clone(),
                outgoing.item.nonce.clone(),
                outgoing.sealed,
            )
        };
        match sealed {
            Some(kind) => self.discard_sealed(&channel, &nonce, kind).await?,
            None => outbox::forget(&self.open.database, &nonce)
                .await
                .map_err(|error| outbox_error(&error))?,
        }
        let mut link = self.lock()?;
        link.timeline.discard(name);
        let removed = Event::MessageRemoved {
            channel: id(&channel),
            message: name.clone(),
        };
        self.emit(&link, [removed]);
        Ok(Reply::Done)
    }

    /// Deletes a message of Stoat. A long edit is a message of its own: it must not
    /// survive. The message is last, so that the user can try again after a failure.
    async fn delete(&self, name: &MessageId) -> Result<Reply> {
        let (client, channel, message) = self.on_stoat(name)?;
        self.stop_changes(&channel, &message).await?;
        let messages = {
            let link = self.lock()?;
            match link.sealed.line_on(&channel, &message) {
                Some(line) => link.sealed.messages_of(&channel, &line),
                None => vec![message],
            }
        };
        for message in messages {
            let action = HumanAction::from_click();
            let deleted = client.delete_message(&channel, &message, &action).await;
            deleted.map_err(failed)?;
            self.receive(&ServerEvent::MessageDelete {
                id: message,
                channel: channel.clone(),
            });
        }
        Ok(Reply::Done)
    }

    /// Gives up the changes of a line that wait in the outbox. One that is leaving now
    /// has to arrive first, and the history has to know its Stoat identifier: without
    /// it, the deletion would forget this change.
    async fn stop_changes(&self, channel: &Id, message: &Id) -> Result<()> {
        let end = tokio::time::Instant::now() + LONGEST_ORDER;
        while tokio::time::Instant::now() < end {
            let (changes, is_settling) = {
                let link = self.lock()?;
                let changes = link.waiting_changes(channel, message);
                (changes, link.is_settling(channel, message))
            };
            if changes.is_empty() && !is_settling {
                return Ok(());
            }
            for (name, sending) in changes {
                if !sending && let Err(error) = self.discard(&name).await {
                    // Its delivery started or ended since.
                    let is_late = matches!(error.code, ErrorCode::Conflict | ErrorCode::NotFound);
                    if !is_late {
                        return Err(error);
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(ErrorCode::Conflict.into())
    }

    /// Finds a message that is on Stoat, with its channel.
    fn on_stoat(&self, name: &MessageId) -> Result<(Client, Id, Id)> {
        let link = self.lock()?;
        let message = link
            .timeline
            .stoat_id(name)
            .and_then(|id| link.timeline.seen(&id))
            .ok_or(ErrorCode::NotFound)?;
        Ok((link.client()?, message.channel.clone(), message.id.clone()))
    }

    async fn edit(
        &self,
        name: &MessageId,
        content: String,
        expected: ipc::Privacy,
    ) -> Result<Reply> {
        let (client, channel, message) = self.on_stoat(name)?;
        self.lock()?.check_privacy(&channel, expected)?;
        if expected == ipc::Privacy::Encrypted {
            return self.edit_sealed(name, content).await;
        }
        self.refuse_sealed(&message)?;
        let text = Text::from(content);
        let edited = self
            .write_clear(&channel, &client, |client| {
                let (channel, message, text) = (channel.clone(), message.clone(), text.clone());
                async move {
                    let action = HumanAction::from_click();
                    client
                        .edit_message(&channel, &message, &text, &action)
                        .await
                }
            })
            .await?;
        let mut link = self.lock()?;
        let events = link.change_message(&message, |message| *message = edited);
        self.emit(&link, events);
        Ok(Reply::Done)
    }

    async fn react(
        &self,
        name: &MessageId,
        emoji: &ReactionEmoji,
        on: bool,
        expected: ipc::Privacy,
    ) -> Result<Reply> {
        let (client, channel, message) = self.on_stoat(name)?;
        self.lock()?.check_privacy(&channel, expected)?;
        if expected == ipc::Privacy::Encrypted {
            return self.react_sealed(name, emoji, on).await;
        }
        self.refuse_sealed(&message)?;
        let emoji = emoji_ref(emoji)?;
        self.write_clear(&channel, &client, |client| {
            let (channel, message, emoji) = (channel.clone(), message.clone(), emoji.clone());
            async move {
                let action = HumanAction::from_click();
                match on {
                    true => {
                        client
                            .add_reaction(&channel, &message, &emoji, &action)
                            .await
                    }
                    false => {
                        client
                            .remove_reaction(&channel, &message, &emoji, &action)
                            .await
                    }
                }
            }
        })
        .await?;
        let (id, channel_id, emoji_id) = (message, channel, emoji);
        let user_id = client.user_id().clone();
        let event = match on {
            true => ServerEvent::MessageReact {
                id,
                channel_id,
                user_id,
                emoji_id,
            },
            false => ServerEvent::MessageUnreact {
                id,
                channel_id,
                user_id,
                emoji_id,
            },
        };
        self.receive(&event);
        Ok(Reply::Done)
    }

    /// Changes a clear message. The conversation can become encrypted during a wait
    /// for the rate limit, so each try checks it again (I3).
    async fn write_clear<T, F>(
        &self,
        channel: &Id,
        client: &Client,
        call: impl Fn(Client) -> F,
    ) -> Result<T>
    where
        F: Future<Output = tss_stoat::Result<T>>,
    {
        let client = client.without_waiting();
        let mut left = LONGEST_ORDER;
        loop {
            self.lock()?.check_privacy(channel, ipc::Privacy::Clear)?;
            match call(client.clone()).await {
                Err(tss_stoat::Error::RateLimited { retry_after }) if retry_after <= left => {
                    left -= retry_after;
                    tokio::time::sleep(retry_after).await;
                }
                result => return result.map_err(failed),
            }
        }
    }

    /// After the end of the encryption, a clear edit or a clear reaction would
    /// tell the instance something about a sealed message (I3).
    fn refuse_sealed(&self, message: &Id) -> Result<()> {
        let link = self.lock()?;
        match link.timeline.seen(message) {
            Some(message) if crate::sealed::form(message).is_some() => {
                Err(ErrorCode::PrivacyMismatch.into())
            }
            _ => Ok(()),
        }
    }

    async fn pin(&self, name: &MessageId, pinned: bool) -> Result<Reply> {
        let (client, channel, message) = self.on_stoat(name)?;
        let action = HumanAction::from_click();
        if pinned {
            client.pin_message(&channel, &message, &action).await
        } else {
            client.unpin_message(&channel, &message, &action).await
        }
        .map_err(failed)?;
        let mut link = self.lock()?;
        let events = link.change_message(&message, |message| message.pinned = Some(pinned));
        self.emit(&link, events);
        Ok(Reply::Done)
    }

    async fn delete_all(&self, names: &[MessageId]) -> Result<Reply> {
        let first = names.first().ok_or(ErrorCode::BadRequest)?;
        let (client, channel, _) = self.on_stoat(first)?;
        let mut messages = Vec::new();
        for name in names {
            let (_, other, message) = self.on_stoat(name)?;
            if other != channel {
                return Err(ErrorCode::BadRequest.into());
            }
            messages.push(message);
        }
        client
            .bulk_delete_messages(&channel, &messages, &HumanAction::from_click())
            .await
            .map_err(failed)?;
        self.receive(&ServerEvent::BulkMessageDelete {
            channel,
            ids: messages,
        });
        Ok(Reply::Done)
    }

    async fn clear_reactions(&self, name: &MessageId) -> Result<Reply> {
        let (client, channel, message) = self.on_stoat(name)?;
        self.refuse_sealed(&message)?;
        client
            .clear_reactions(&channel, &message, &HumanAction::from_click())
            .await
            .map_err(failed)?;
        let mut link = self.lock()?;
        let events = link.change_message(&message, |message| message.reactions.clear());
        self.emit(&link, events);
        Ok(Reply::Done)
    }

    // Outbox.

    pub fn show_outgoing(&self, link: &Link, name: &MessageId) {
        let outgoing = link.timeline.outgoing(name);
        let view = outgoing.and_then(|outgoing| link.queued_view(outgoing));
        self.emit(link, view.map(|view| Event::Message(Box::new(view))));
    }

    /// Wakes the tasks that send, when the connection is back.
    pub fn resume_lanes(&self) {
        let Ok(mut link) = self.lock() else { return };
        link.back.notify_waiters();
        for channel in link.timeline.busy_channels() {
            self.start_lane(&mut link, &channel);
        }
    }

    pub fn start_lane(&self, link: &mut Link, channel: &Id) {
        if link.timeline.lanes.insert(channel.clone()) {
            self.spawn(Self::lane, channel.clone());
        }
    }

    /// Sends the messages of one channel, one after the other, in the order of
    /// the clicks.
    async fn lane(self, channel: Id) {
        let mut wait = FIRST_WAIT;
        loop {
            let (nonce, client, back) = {
                let Ok(mut link) = self.lock() else { return };
                let client = link.client.clone();
                let Some((nonce, client)) = link.timeline.next(&channel).zip(client) else {
                    link.timeline.lanes.remove(&channel);
                    return;
                };
                if let Some(outgoing) = link.timeline.outgoing_mut(&name_of(&nonce)) {
                    outgoing.sending = true;
                }
                (nonce, client, Arc::clone(&link.back))
            };
            // Listens before the try, so that a return during the try counts.
            let back = back.notified();
            tokio::pin!(back);
            back.as_mut().enable();

            let result = self.try_once(&client, &nonce).await;
            let Some(delay) = self.after_try(&nonce, result) else {
                wait = FIRST_WAIT;
                continue;
            };
            tokio::select! {
                () = tokio::time::sleep(delay.max(wait)) => {}
                () = &mut back => {}
            }
            wait = (wait * 2).min(LONGEST_WAIT);
        }
    }

    async fn try_once(&self, client: &Client, nonce: &Nonce) -> Result<Outcome, OutboxError> {
        self.upload_files(client, nonce).await?;
        let (channel, sealed) = {
            let link = lock(&self.link);
            let outgoing = link.timeline.outgoing(&name_of(nonce));
            let outgoing = outgoing.ok_or(OutboxError::Missing)?;
            (outgoing.item.channel.clone(), outgoing.sealed)
        };
        let live = self.clone();
        let privacy = move || lock(&live.link).privacy(&channel);
        let noted = nonce.clone();
        let finish = move |message: &Message, batch: &mut Batch| {
            if sealed.is_some() {
                note_delivery(&noted, &message.id, batch);
            }
        };
        outbox::deliver(client, &self.open.database, nonce, privacy, finish).await
    }

    /// Gives the files of a message to the instance. They are not public until
    /// the message exists.
    async fn upload_files(&self, client: &Client, nonce: &Nonce) -> Result<(), OutboxError> {
        let name = name_of(nonce);
        // The state of the conversation is checked before each file.
        let client = client.without_waiting();
        let mut before = 0;
        for index in 0.. {
            let (file, action, permitted) = {
                let link = lock(&self.link);
                let outgoing = link.timeline.outgoing(&name).ok_or(OutboxError::Missing)?;
                let Some(slot) = outgoing.item.files().get(index) else {
                    break;
                };
                if slot.stoat.is_some() {
                    before += slot.size;
                    continue;
                }
                let file = outgoing.files.get(index).cloned();
                // A clear file must not leave after the change to encryption (I3).
                let permitted = !outgoing.item.is_clear()
                    || link.privacy(&outgoing.item.channel) == Privacy::Clear;
                (
                    file.ok_or(OutboxError::FileLost)?,
                    outgoing.item.action(),
                    permitted,
                )
            };
            if !permitted {
                return Err(OutboxError::NoLongerClear);
            }
            let (progress, mut moved) = tokio::sync::watch::channel(0_u64);
            let upload = client.upload_file(&FileTag::Attachments, &file, Some(&progress), &action);
            tokio::pin!(upload);
            let stoat = loop {
                tokio::select! {
                    result = &mut upload => break result?,
                    Ok(()) = moved.changed() => {
                        let sent = before + *moved.borrow_and_update();
                        self.show_progress(&name, sent);
                    }
                }
            };
            outbox::set_file(&self.open.database, nonce, index, stoat.clone()).await?;
            if let Some(outgoing) = lock(&self.link).timeline.outgoing_mut(&name) {
                outgoing.item.set_file(index, stoat);
            }
            before += file.bytes.len() as u64;
        }
        Ok(())
    }

    fn show_progress(&self, name: &MessageId, sent: u64) {
        let Ok(mut link) = self.lock() else { return };
        if let Some(outgoing) = link.timeline.outgoing_mut(name) {
            outgoing.progress = Some(sent);
        }
        self.show_outgoing(&link, name);
    }

    /// Records the result of a try. Gives the wait before another try of the
    /// same message, or `None` to go to the next one.
    fn after_try(&self, nonce: &Nonce, result: Result<Outcome, OutboxError>) -> Option<Duration> {
        let name = name_of(nonce);
        let mut link = self.lock().ok()?;
        // The echo of the instance arrived before this result. The message can already
        // be deleted: it must not come back.
        let sealed = link.timeline.outgoing(&name)?.sealed;
        let error = match result {
            Ok(Outcome::Delivered(message)) => {
                // A sealed edit replaced a message, so it brings no new one.
                let edited = link.timeline.seen(&message.id).is_some();
                let changes = if edited {
                    link.timeline.replaced(&name, &message.id);
                    let new = (*message).clone();
                    Changes {
                        delivered: Some(Delivered {
                            nonce: nonce.clone(),
                            message: *message,
                            sealed,
                        }),
                        events: link.change_message(&new.id.clone(), |message| *message = new),
                        ..Changes::default()
                    }
                } else {
                    link.apply(&ServerEvent::Message(message))
                };
                self.emit(&link, changes.events);
                if let Some(delivered) = changes.delivered {
                    self.spawn(Self::settle_later, delivered);
                }
                return None;
            }
            Ok(Outcome::Kept(status, error)) => {
                if let Some(outgoing) = link.timeline.outgoing_mut(&name) {
                    outgoing.item.status = status;
                }
                views::error(&error)
            }
            Err(OutboxError::Stoat(error)) => {
                // Only the upload of a file ends here, so nothing is published.
                if error.delivery() == tss_stoat::Delivery::Rejected
                    && let Some(outgoing) = link.timeline.outgoing_mut(&name)
                {
                    outgoing.held = true;
                }
                views::error(&error)
            }
            Err(error) => {
                if let Some(outgoing) = link.timeline.outgoing_mut(&name) {
                    outgoing.held = true;
                }
                outbox_error(&error)
            }
        };
        let outgoing = link.timeline.outgoing_mut(&name)?;
        outgoing.sending = false;
        outgoing.progress = None;
        outgoing.error = Some(error.code);
        // Another try gives the same answer: the user has to decide.
        let hopeless = !error.code.is_offline()
            && !matches!(
                error.code,
                ErrorCode::RateLimited | ErrorCode::InstanceRejected
            );
        if hopeless {
            outgoing.held = true;
        }
        let stopped = outgoing.held || outgoing.item.status == Status::Refused;
        self.show_outgoing(&link, &name);
        if let Some(retry_after_ms) = error.retry_after_ms {
            self.emit(&link, [Event::RateLimited { retry_after_ms }]);
        }
        (!stopped).then(|| Duration::from_millis(error.retry_after_ms.unwrap_or_default()))
    }

    // Files.

    pub async fn media(&self, media: &ipc::MediaRef) -> Result<Bytes> {
        let (client, source) = {
            let link = self.lock()?;
            let source = link.media.source(media).ok_or(ErrorCode::NotFound)?;
            if let MediaSource::Outgoing { message, index } = &source {
                let outgoing = link.timeline.outgoing(message);
                let file = outgoing.and_then(|outgoing| outgoing.files.get(*index));
                return Ok(file.ok_or(ErrorCode::NotFound)?.bytes.clone());
            }
            if let MediaSource::Made(number) = source {
                let made = link.sealed.made.clone();
                let made = made.filter(|_| number == link.sealed.made_count);
                return made.ok_or_else(|| ErrorCode::NotFound.into());
            }
            (link.client()?.media(), source)
        };
        if let MediaSource::Sealed {
            channel,
            author,
            line,
            sha256,
        } = &source
        {
            return self.sealed_file(channel, author, *line, sha256).await;
        }
        let media = match &source {
            MediaSource::Image { tag, id } => client.preview(tag, id, MAX_IMAGE).await,
            MediaSource::File(file) => client.original(file, MAX_FILE).await,
            MediaSource::Outgoing { .. } | MediaSource::Sealed { .. } | MediaSource::Made(_) => {
                return Err(ErrorCode::NotFound.into());
            }
        };
        Ok(media.map_err(failed)?.bytes)
    }

    /// Largest attachment of the account.
    pub fn attachment_limit(&self) -> Option<u64> {
        let link = self.lock().ok()?;
        let instance = link.client.as_ref()?.instance();
        Some(views::limits(instance, link.state.me(), SystemTime::now()).attachment_bytes)
    }
}

pub(crate) struct Draft {
    pub channel: Id,
    pub content: String,
    pub replies: Vec<MessageId>,
    pub mention_replied: bool,
    pub uploads: Vec<UploadId>,
}

#[cfg(test)]
mod tests;
