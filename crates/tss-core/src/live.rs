//! The account while it is signed in: events of the instance towards the page,
//! orders of the user towards the instance, and the messages between the two.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use tss_ipc::{
    self as ipc, ApiError, Command, Connection, ErrorCode, Event, MessageId, MessagePage,
    PageAnchor, Protection, ReactionEmoji, Reply, RequestId, Settings, UploadId,
};
use tss_stoat::events::{Ready, ServerEvent};
use tss_stoat::gateway::GatewayCommands;
use tss_stoat::media::Upload;
use tss_stoat::model::{Channel, FileTag, Message};
use tss_stoat::state::StoatState;
use tss_stoat::{Client, EmojiRef, HumanAction, Id, MessageQuery, Nonce, SearchQuery, Sort, Text};
use tss_store::Batch;

use crate::clear::{Learned, Orders};
use crate::conversation::{Privacy, State};
use crate::error::outbox_error;
use crate::media::{MediaBook, MediaSource, sniff};
use crate::outbox::{self, Item, OutboxError, Outcome, Status};
use crate::session::{Open, Sessions, lock};
use crate::timeline::{Outgoing, Timeline, name_of};
use crate::views::{self, Views, id, is_listed};

type Result<T, E = ApiError> = std::result::Result<T, E>;

/// Largest page of the instance.
const PAGE: usize = 100;
/// Quoted messages that one page reads from the instance.
const MAX_QUOTED: usize = 5;
const MAX_FOUND: usize = 100;
const FIRST_WAIT: Duration = Duration::from_secs(1);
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

    /// State of the encryption of a conversation.
    #[allow(clippy::unused_self, reason = "the encryption layer will answer")]
    fn conversation(&self, _channel: &Id) -> State {
        State::Plain
    }

    fn security(_channel: &Id) -> ipc::ConversationSecurity {
        ipc::ConversationSecurity::default()
    }

    pub fn views<T>(&self, job: impl FnOnce(&Views<'_>) -> T) -> T {
        job(&Views {
            state: &self.state,
            media: &self.media,
            security: &Self::security,
            now: SystemTime::now(),
        })
    }

    fn client(&self) -> Result<Client> {
        self.client.clone().ok_or_else(|| ErrorCode::Offline.into())
    }

    fn message_view(&self, message: &Message) -> ipc::MessageView {
        self.views(|views| self.timeline.view(views, message, Protection::Clear))
    }

    fn queued_view(&self, outgoing: &Outgoing) -> ipc::MessageView {
        self.views(|views| self.timeline.outgoing_view(views, outgoing))
    }

    /// The current form of a message, on Stoat or not.
    fn named_view(&self, name: &MessageId) -> Option<ipc::MessageView> {
        if let Some(outgoing) = self.timeline.outgoing(name) {
            return Some(self.queued_view(outgoing));
        }
        let message = self.timeline.seen(&self.timeline.stoat_id(name)?)?;
        Some(self.message_view(message))
    }

    /// Refuses a clear order if the page showed something else (I3, I4).
    fn check_privacy(&self, channel: &Id, seen: ipc::Privacy) -> Result<()> {
        match (self.conversation(channel).privacy(), seen) {
            (Privacy::Clear, ipc::Privacy::Clear)
            | (Privacy::Encrypted, ipc::Privacy::Encrypted) => Ok(()),
            (Privacy::Blocked, ipc::Privacy::Encrypted) => Err(ErrorCode::SendBlocked.into()),
            _ => Err(ErrorCode::PrivacyMismatch.into()),
        }
    }

    fn channel_event(&self, channel: &Id) -> Event {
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
                let me = self.state.me().clone();
                changes.delivered = self.timeline.see((**message).clone(), &me);
                let author = message
                    .user
                    .as_ref()
                    .and_then(|user| self.user_event(&user.id));
                author
                    .into_iter()
                    .chain([
                        Event::Message(Box::new(self.message_view(message))),
                        self.channel_event(&message.channel),
                    ])
                    .collect()
            }
            ServerEvent::MessageUpdate {
                id, data, clear, ..
            } => self.change_message(id, |message| message.update(data, clear)),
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
                vec![self.removed(channel, id), self.channel_event(channel)]
            }
            ServerEvent::BulkMessageDelete { channel, ids } => {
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
                vec![self.channel_event(id)]
            }
            ServerEvent::ChannelGroupLeave { id, .. } => vec![self.channel_event(id)],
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
            .map(|message| Event::Message(Box::new(self.message_view(message))))
            .into_iter()
            .collect()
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
    delivered: Option<Nonce>,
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

fn failed(error: tss_stoat::Error) -> ApiError {
    views::error(&error)
}

fn stoat(id: &impl std::fmt::Display) -> Result<Id> {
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
    fn lock(&self) -> Result<MutexGuard<'_, Link>> {
        let link = lock(&self.link);
        if link.closed {
            return Err(ErrorCode::Locked.into());
        }
        Ok(link)
    }

    /// The guard proves that the account is still open: after a lock, nothing
    /// may follow the change of phase.
    fn emit(&self, _link: &Link, events: impl IntoIterator<Item = Event>) {
        for event in events {
            self.sessions.emit(event);
        }
    }

    /// The connection is open. The page reads everything again.
    pub fn ready(&self, ready: Ready) {
        let Ok(mut link) = self.lock() else { return };
        link.state.ready(ready);
        self.emit(&link, [Event::Resync]);
    }

    /// Handles an event of the instance. It writes nothing on Stoat (I9).
    pub fn receive(&self, event: &ServerEvent) {
        let Ok(mut link) = self.lock() else { return };
        let changes = link.apply(event);
        self.emit(&link, changes.events);
        if let Some(nonce) = changes.delivered {
            self.spawn(Self::remove_delivered, nonce);
        }
        if let Some(server) = changes.unknown_member {
            self.spawn(Self::read_own_member, server);
        }
        if !changes.unknown_users.is_empty() {
            self.spawn(Self::read_users, changes.unknown_users);
        }
    }

    fn spawn<T, F>(&self, job: impl FnOnce(Self, T) -> F, with: T)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.open.spawn(job(self.clone(), with));
    }

    async fn remove_delivered(self, nonce: Nonce) {
        let database = &self.open.database;
        if let Err(error) = outbox::forget(database, &nonce).await {
            tracing::warn!(%error, "a delivered message stays in the outbox");
        }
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

    pub fn snapshot(&self) -> Result<Reply> {
        let link = self.lock()?;
        let connection = link.connection;
        let snapshot = match &link.client {
            Some(client) => link.views(|views| views.snapshot(client.instance(), connection)),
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
            Command::DeleteMessage { message } => {
                let (client, channel, message) = self.on_stoat(&message)?;
                client
                    .delete_message(&channel, &message, &HumanAction::from_click())
                    .await
                    .map_err(failed)?;
                self.receive(&ServerEvent::MessageDelete {
                    id: message,
                    channel,
                });
                Ok(Reply::Done)
            }
            Command::SetReaction {
                message,
                emoji,
                on,
                expected_privacy,
            } => self.react(&message, &emoji, on, expected_privacy).await,
            Command::SetPinned { message, pinned } => self.pin(&message, pinned).await,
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
            Command::Typing { channel, active } => self.typing(&stoat(&channel)?, active),
            Command::DiscardUpload { upload } => {
                self.open.uploads().remove(&upload);
                Ok(Reply::Done)
            }
            command => self.order(command).await,
        }
    }

    fn settings(&self) -> Settings {
        lock(&self.open.settings).clone()
    }

    /// Runs an order that touches neither a message nor the encryption.
    async fn order(&self, command: Command) -> Result<Reply> {
        let (client, state, media, session) = {
            let link = self.lock()?;
            (
                link.client()?,
                link.state.clone(),
                Arc::clone(&link.media),
                link.session.clone(),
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
                security: &Link::security,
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
        let permitted = match link.conversation(channel).privacy() {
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
        let me = link.state.me().clone();
        link.state.add_users(page.users.iter().cloned());
        link.state.add_members(page.members);
        for message in page.messages.iter().chain(&found) {
            delivered.extend(link.timeline.see(message.clone(), &me));
        }
        let (has_older, has_newer) = ends(&link, page.messages.last().map(|message| &message.id));
        let mut messages: Vec<ipc::MessageView> = page
            .messages
            .iter()
            .map(|message| link.message_view(message))
            .collect();
        if !has_newer {
            let waiting = link.timeline.waiting(channel);
            messages.extend(
                waiting
                    .into_iter()
                    .map(|outgoing| link.queued_view(outgoing)),
            );
        }
        let quoted: Vec<ipc::MessageView> = quoted
            .iter()
            .filter_map(|quoted| link.timeline.seen(quoted))
            .map(|message| link.message_view(message))
            .collect();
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
        for nonce in delivered {
            self.spawn(Self::remove_delivered, nonce);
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
        found.sort_by(|a, b| a.id.cmp(&b.id));
        let extra = found.len().saturating_sub(MAX_FOUND);
        let messages = found[extra..]
            .iter()
            .map(|message| link.message_view(message))
            .collect();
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
        let (item, view) = {
            let mut link = self.lock()?;
            if let Some(known) = link.timeline.known_request(&request) {
                let view = link.named_view(known).ok_or(ErrorCode::NotFound)?;
                return Ok(Reply::Queued(Box::new(view)));
            }
            let outgoing = self.prepare(&link, &draft, expected)?;
            let item = outgoing.item.clone();
            let name = link.timeline.queue(request.clone(), outgoing);
            let view = link.named_view(&name).ok_or(ErrorCode::Internal)?;
            (item, view)
        };
        // On the disk before the first network call (I8).
        let mut batch = Batch::new();
        let saved = match item.save(&mut batch) {
            Ok(()) => self.open.commit(batch).await,
            Err(error) => Err(outbox_error(&error)),
        };
        let mut link = self.lock()?;
        if let Err(error) = saved {
            link.timeline.abandon(&request);
            return Err(error);
        }
        for upload in &draft.uploads {
            self.open.uploads().remove(upload);
        }
        self.emit(&link, [Event::Message(Box::new(view.clone()))]);
        self.start_lane(&mut link, &item.channel);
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
            error: None,
            progress: None,
            sending: false,
            held: false,
        })
    }

    async fn retry(&self, name: &MessageId, expected: ipc::Privacy) -> Result<Reply> {
        let item = {
            let link = self.lock()?;
            let outgoing = link.timeline.outgoing(name).ok_or(ErrorCode::NotFound)?;
            if outgoing.sending {
                return Err(ErrorCode::Conflict.into());
            }
            if outgoing.lost_a_file() {
                return Err(ErrorCode::NotFound.into());
            }
            link.check_privacy(&outgoing.item.channel, expected)?;
            if outgoing.item.is_clear() != (expected == ipc::Privacy::Clear) {
                return Err(ErrorCode::PrivacyMismatch.into());
            }
            outgoing.item.clone()
        };
        let channel = item.channel.clone();
        // An unknown result stays unknown: the next try looks for it first.
        if item.status == Status::Refused {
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

    async fn discard(&self, name: &MessageId) -> Result<Reply> {
        let (channel, nonce) = {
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
            (outgoing.item.channel.clone(), outgoing.item.nonce.clone())
        };
        outbox::forget(&self.open.database, &nonce)
            .await
            .map_err(|error| outbox_error(&error))?;
        let mut link = self.lock()?;
        link.timeline.discard(name);
        let removed = Event::MessageRemoved {
            channel: id(&channel),
            message: name.clone(),
        };
        self.emit(&link, [removed]);
        Ok(Reply::Done)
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
        let edited = client
            .edit_message(
                &channel,
                &message,
                &Text::from(content),
                &HumanAction::from_click(),
            )
            .await
            .map_err(failed)?;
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
        let emoji = emoji_ref(emoji)?;
        let (client, channel, message) = self.on_stoat(name)?;
        self.lock()?.check_privacy(&channel, expected)?;
        let action = HumanAction::from_click();
        let user_id = client.user_id().clone();
        let event = if on {
            client
                .add_reaction(&channel, &message, &emoji, &action)
                .await
                .map_err(failed)?;
            ServerEvent::MessageReact {
                id: message,
                channel_id: channel,
                user_id,
                emoji_id: emoji,
            }
        } else {
            client
                .remove_reaction(&channel, &message, &emoji, &action)
                .await
                .map_err(failed)?;
            ServerEvent::MessageUnreact {
                id: message,
                channel_id: channel,
                user_id,
                emoji_id: emoji,
            }
        };
        self.receive(&event);
        Ok(Reply::Done)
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

    // Outbox.

    fn show_outgoing(&self, link: &Link, name: &MessageId) {
        if let Some(outgoing) = link.timeline.outgoing(name) {
            self.emit(link, [Event::Message(Box::new(link.queued_view(outgoing)))]);
        }
    }

    /// Wakes the tasks that send, when the connection is back.
    pub fn resume_lanes(&self) {
        let Ok(mut link) = self.lock() else { return };
        link.back.notify_waiters();
        for channel in link.timeline.busy_channels() {
            self.start_lane(&mut link, &channel);
        }
    }

    fn start_lane(&self, link: &mut Link, channel: &Id) {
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
        let privacy = {
            let link = lock(&self.link);
            let outgoing = link.timeline.outgoing(&name_of(nonce));
            let outgoing = outgoing.ok_or(OutboxError::Missing)?;
            link.conversation(&outgoing.item.channel).privacy()
        };
        outbox::deliver(client, &self.open.database, nonce, privacy, |_, _| {}).await
    }

    /// Gives the files of a message to the instance. They are not public until
    /// the message exists.
    async fn upload_files(&self, client: &Client, nonce: &Nonce) -> Result<(), OutboxError> {
        let name = name_of(nonce);
        let mut before = 0;
        for index in 0.. {
            let (file, action, privacy) = {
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
                let privacy = link.conversation(&outgoing.item.channel).privacy();
                (
                    file.ok_or(OutboxError::FileLost)?,
                    outgoing.item.action(),
                    privacy,
                )
            };
            // A clear file must not leave after the change to encryption (I3).
            if privacy != Privacy::Clear {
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
        let error = match result {
            Ok(Outcome::Delivered(message)) => {
                let events = link.apply(&ServerEvent::Message(message)).events;
                self.emit(&link, events);
                return None;
            }
            // The echo of the instance arrived before this failure.
            _ if link.timeline.outgoing(&name).is_none() => {
                self.spawn(Self::remove_delivered, nonce.clone());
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
        let hopeless = !matches!(
            error.code,
            ErrorCode::Offline | ErrorCode::RateLimited | ErrorCode::InstanceRejected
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
            (link.client()?.media(), source)
        };
        let media = match &source {
            MediaSource::Image { tag, id } => client.preview(tag, id, MAX_IMAGE).await,
            MediaSource::File(file) => client.original(file, MAX_FILE).await,
            MediaSource::Outgoing { .. } => return Err(ErrorCode::NotFound.into()),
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

struct Draft {
    channel: Id,
    content: String,
    replies: Vec<MessageId>,
    mention_replied: bool,
    uploads: Vec<UploadId>,
}
