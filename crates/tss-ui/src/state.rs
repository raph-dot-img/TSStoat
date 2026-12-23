//! State of the page. It is a copy of what the program sent: closing or locking
//! drops all of it.
use crate::api::{self, BlobUrl};
use crate::draft::Draft;
use crate::i18n::{self, Texts, error_text};
use crate::text::plain_name;
use futures_util::future::{AbortHandle, Abortable};
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tss_ipc::*;

/// Rows kept in the page. Older ones are loaded again on demand.
const MAX_ROWS: usize = 300;
const TYPING_LIFETIME_MS: u32 = 6_000;
/// The program is gone after that, and its automatic lock with it.
const EMPTY_WHEN_LOST_MS: u32 = 5_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Starting,
    NoSession,
    Ready,
    Lost,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Route {
    Friends,
    Channel(ChannelId),
}

#[derive(Clone, PartialEq, Eq)]
pub enum Dialog {
    Settings,
    Profile(UserId),
    Safety(UserId),
    Link(String),
    NewGroup,
    AddToGroup(ChannelId),
    AddServer,
    ServerSettings(ServerId),
    ChannelSettings(ChannelId),
    NewChannel(ServerId),
    Member(ServerId, UserId),
    Pinned(ChannelId),
    Search,
    Report(MessageId),
    Timer(ChannelId),
    React(MessageId),
    Confirm {
        text: String,
        command: Box<ConfirmCommand>,
    },
}

/// A command kept in a dialog. `Command` has no equality because of its
/// secrets, and a confirmation never carries one.
#[derive(Clone)]
pub struct ConfirmCommand(pub Command);

impl PartialEq for ConfirmCommand {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}
impl Eq for ConfirmCommand {}

#[derive(Clone)]
pub struct Row {
    pub id: MessageId,
    pub at: TimestampMs,
    /// Another row for the same message is another element of the page. Without
    /// this, the element would keep the signal of the first row.
    pub serial: u64,
    pub message: ArcRwSignal<MessageView>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Toast {
    pub key: u64,
    pub text: String,
    pub error: bool,
}

type MediaCache = HashMap<MediaRef, ArcRwSignal<Option<Arc<BlobUrl>>>>;

#[derive(Clone, Copy)]
pub struct Ui {
    pub link: RwSignal<Link>,
    pub status: RwSignal<Option<AppStatus>>,
    pub settings: RwSignal<Settings>,
    /// `None` until the program answers.
    pub proxy: RwSignal<Option<Proxy>>,
    pub connection: RwSignal<Connection>,
    pub me: RwSignal<Option<UserId>>,
    pub limits: RwSignal<Option<Limits>>,
    pub users: RwSignal<HashMap<UserId, UserView>>,
    pub servers: RwSignal<Vec<ServerView>>,
    pub channels: RwSignal<HashMap<ChannelId, ChannelView>>,
    pub emojis: RwSignal<HashMap<EmojiId, EmojiView>>,
    pub members: RwSignal<HashMap<ServerId, HashMap<UserId, MemberView>>>,
    pub typing: RwSignal<HashMap<(ChannelId, UserId), u64>>,
    pub drafts: RwSignal<HashMap<ChannelId, Draft>>,
    pub server: RwSignal<Option<ServerId>>,
    pub route: RwSignal<Route>,
    pub dialog: RwSignal<Option<Dialog>>,
    pub nav_open: RwSignal<bool>,
    pub members_open: RwSignal<bool>,
    pub toasts: RwSignal<Vec<Toast>>,
    pub rows: RwSignal<Vec<Row>>,
    pub quoted: RwSignal<HashMap<MessageId, MessageView>>,
    pub has_older: RwSignal<bool>,
    pub has_newer: RwSignal<bool>,
    pub rules: RwSignal<NotificationRules>,
    pub loading: RwSignal<bool>,
    /// Changes when a picture gets its size and moves the rows.
    pub layout: RwSignal<u32>,
    /// Messages that a moderator chose, to delete them together.
    pub chosen: RwSignal<Vec<MessageId>>,
    /// Unknown emojis that the page already asked for.
    asked_emojis: StoredValue<HashSet<EmojiId>>,
    media: StoredValue<MediaCache>,
    /// Work that must stop when the page empties itself.
    tasks: StoredValue<HashMap<u64, AbortHandle>>,
    /// Requests in progress, and the events that arrived since the oldest one.
    crossing: StoredValue<(usize, Vec<Event>)>,
    /// Names the last loss of the link.
    lost: StoredValue<u64>,
    /// Changes when another timeline replaces the current one.
    timeline: StoredValue<u64>,
    counter: StoredValue<u64>,
    notified_at: StoredValue<TimestampMs>,
    active_at: StoredValue<f64>,
}

pub fn ui() -> Ui {
    expect_context()
}

impl Ui {
    pub fn new() -> Self {
        let french = window()
            .navigator()
            .language()
            .is_none_or(|language| language.starts_with("fr"));
        let settings = Settings {
            locale: if french { Locale::Fr } else { Locale::En },
            ..Settings::default()
        };
        Self {
            link: RwSignal::new(Link::Starting),
            status: RwSignal::new(None),
            settings: RwSignal::new(settings),
            proxy: RwSignal::new(None),
            connection: RwSignal::new(Connection::Connecting),
            me: RwSignal::new(None),
            limits: RwSignal::new(None),
            users: RwSignal::default(),
            servers: RwSignal::default(),
            channels: RwSignal::default(),
            emojis: RwSignal::default(),
            members: RwSignal::default(),
            typing: RwSignal::default(),
            drafts: RwSignal::default(),
            server: RwSignal::new(None),
            route: RwSignal::new(Route::Friends),
            dialog: RwSignal::new(None),
            nav_open: RwSignal::new(false),
            members_open: RwSignal::new(true),
            toasts: RwSignal::default(),
            rows: RwSignal::default(),
            quoted: RwSignal::default(),
            has_older: RwSignal::new(false),
            has_newer: RwSignal::new(false),
            rules: RwSignal::new(NotificationRules::default()),
            loading: RwSignal::new(false),
            layout: RwSignal::new(0),
            chosen: RwSignal::default(),
            asked_emojis: StoredValue::default(),
            media: StoredValue::default(),
            tasks: StoredValue::default(),
            crossing: StoredValue::default(),
            timeline: StoredValue::new(0),
            lost: StoredValue::new(0),
            counter: StoredValue::new(0),
            notified_at: StoredValue::new(js_sys::Date::now() as TimestampMs),
            active_at: StoredValue::new(0.0),
        }
    }

    // Texts.

    pub fn texts(self) -> &'static Texts {
        i18n::texts(self.settings.with(|s| s.locale))
    }

    /// A text that follows the language.
    pub fn t(
        self,
        pick: fn(&'static Texts) -> &'static str,
    ) -> impl Fn() -> &'static str + Copy + Send + Sync + 'static {
        move || pick(self.texts())
    }

    /// Before the instance answers, nobody knows if a list is empty.
    pub fn t_or_loading(
        self,
        pick: fn(&'static Texts) -> &'static str,
    ) -> impl Fn() -> &'static str + Copy + Send + Sync + 'static {
        move || {
            let texts = self.texts();
            if self.connection.get() == Connection::Online {
                pick(texts)
            } else {
                texts.loading
            }
        }
    }

    pub fn french(self) -> bool {
        self.settings.with(|s| s.locale == Locale::Fr)
    }

    pub fn error_text(self, error: &ApiError) -> String {
        let texts = i18n::texts(self.settings.with_untracked(|s| s.locale));
        let mut text = error_text(texts, error.code).to_owned();
        if let Some(ms) = error.retry_after_ms {
            text.push_str(&format!(" ({} s)", ms.div_ceil(1000)));
        }
        text
    }

    // Commands.

    pub fn next_key(self) -> u64 {
        self.counter
            .try_update_value(|n| {
                *n += 1;
                *n
            })
            .unwrap_or_default()
    }

    pub fn toast(self, text: impl Into<String>, error: bool) {
        let key = self.next_key();
        let text = text.into();
        self.toasts.update(|all| {
            all.retain(|toast| toast.text != text);
            all.push(Toast { key, text, error });
        });
        spawn_local(async move {
            TimeoutFuture::new(if error { 9_000 } else { 4_000 }).await;
            self.toasts.update(|all| all.retain(|t| t.key != key));
        });
    }

    /// `true` also while the program has not answered: a warning too many does no harm.
    pub fn has_proxy(self) -> bool {
        self.proxy.with(|proxy| *proxy != Some(Proxy::Direct))
    }

    /// Stays until the user closes it: missing it would cost something.
    pub fn keep_notice(self, text: impl Into<String>) {
        let (key, text) = (self.next_key(), text.into());
        self.toasts.update(|all| {
            all.retain(|toast| toast.text != text);
            all.push(Toast {
                key,
                text,
                error: true,
            });
        });
    }

    pub fn fail(self, error: &ApiError) {
        self.toast(self.error_text(error), true);
    }

    /// Runs work that shows or keeps content of the conversations. It stops when
    /// the page empties itself, so a late answer cannot put anything back.
    pub fn spawn(self, work: impl Future<Output = ()> + 'static) {
        let key = self.next_key();
        let (handle, registration) = AbortHandle::new_pair();
        self.tasks.update_value(|all| drop(all.insert(key, handle)));
        spawn_local(async move {
            let _ = Abortable::new(work, registration).await;
            self.tasks.update_value(|all| drop(all.remove(&key)));
        });
    }

    /// Commands and events have no common order. A request that starts here
    /// applies its answer, then calls [`Crossing::replay`]: the events win.
    pub fn crossing(self) -> Crossing {
        let since = self
            .crossing
            .try_update_value(|(running, events)| {
                *running += 1;
                events.len()
            })
            .unwrap_or_default();
        Crossing { ui: self, since }
    }

    /// Runs a command and shows its error, if any.
    pub fn ask(self, command: Command, then: impl FnOnce(Reply) + 'static) {
        self.spawn(async move {
            let crossing = self.crossing();
            match api::send(self, command).await {
                Ok(reply) => {
                    then(reply);
                    crossing.replay();
                }
                Err(error) => self.refused(&error),
            }
        });
    }

    /// Gets what the open dialog shows. On a failure, the dialog closes: it has
    /// nothing to show, and the error is visible in the page.
    pub fn ask_for_dialog<T: Send + Sync + 'static>(
        self,
        command: Command,
        slot: RwSignal<Option<T>>,
        pick: impl FnOnce(Reply) -> Option<T> + 'static,
    ) {
        self.spawn(async move {
            let crossing = self.crossing();
            match api::send(self, command).await {
                Ok(reply) => {
                    slot.try_set(pick(reply));
                    crossing.replay();
                }
                Err(error) => {
                    // The slot goes away with its dialog.
                    if !slot.is_disposed() {
                        self.dialog.set(None);
                    }
                    self.refused(&error);
                }
            }
        });
    }

    /// Shows the error. If the page was late, it also asks for the real state.
    pub fn refused(self, error: &ApiError) {
        self.fail(error);
        if matches!(
            error.code,
            ErrorCode::Conflict | ErrorCode::PrivacyMismatch | ErrorCode::SendBlocked
        ) {
            self.load_snapshot(false);
        }
    }

    pub fn act(self, command: Command) {
        self.ask(command, |_| {});
    }

    pub fn confirm(self, text: impl Into<String>, command: Command) {
        self.dialog.set(Some(Dialog::Confirm {
            text: text.into(),
            command: Box::new(ConfirmCommand(command)),
        }));
    }

    pub fn has(self, feature: Feature) -> bool {
        self.status
            .with(|s| s.as_ref().is_some_and(|s| s.features.contains(&feature)))
    }

    /// The user touched the page. This is the only source of the read marks:
    /// they never leave without an action (I9).
    pub fn user_is_active(self) {
        const EVERY_MS: f64 = 30_000.0;
        let ready = self
            .status
            .with_untracked(|s| s.as_ref().is_some_and(|s| s.phase == Phase::Ready));
        if !ready {
            return;
        }
        let now = js_sys::Date::now();
        if now - self.active_at.get_value() > EVERY_MS {
            self.active_at.set_value(now);
            self.act(Command::Activity);
        }
        if let Route::Channel(id) = self.route.get_untracked()
            && !self.has_newer.get_untracked()
        {
            self.mark_read(id);
        }
    }

    fn mark_read(self, id: ChannelId) {
        let unread = self
            .channels
            .with_untracked(|all| all.get(&id).is_some_and(|c| c.unread || c.mentions > 0));
        if unread {
            self.channels.update(|all| {
                if let Some(channel) = all.get_mut(&id) {
                    channel.unread = false;
                    channel.mentions = 0;
                }
            });
            self.act(Command::MarkRead { channel: id });
        }
    }

    pub fn mark_server_read(self, server: ServerId) {
        let command = Command::MarkServerRead {
            server: server.clone(),
        };
        self.ask(command, move |_| {
            self.channels.update(|all| {
                for channel in all.values_mut() {
                    if channel.server.as_ref() == Some(&server) {
                        channel.unread = false;
                        channel.mentions = 0;
                    }
                }
            });
        });
    }

    // Lookups.

    pub fn user(self, id: &UserId) -> Option<UserView> {
        self.users.with(|all| all.get(id).cloned())
    }

    pub fn channel(self, id: &ChannelId) -> Option<ChannelView> {
        self.channels.with(|all| all.get(id).cloned())
    }

    pub fn server_view(self, id: &ServerId) -> Option<ServerView> {
        self.servers
            .with(|all| all.iter().find(|s| s.id == *id).cloned())
    }

    pub fn is_me(self, id: &UserId) -> bool {
        self.me.with(|me| me.as_ref() == Some(id))
    }

    /// Nickname in the server, else display name, else username.
    pub fn name_in(self, id: &UserId, server: Option<&ServerId>) -> String {
        let nickname = server.and_then(|server| {
            self.members
                .with(|all| all.get(server)?.get(id)?.nickname.clone())
        });
        nickname
            .or_else(|| {
                self.users
                    .with(|all| all.get(id).map(|u| u.shown_name().to_owned()))
            })
            .unwrap_or_else(|| id.as_str().chars().rev().take(6).collect())
    }

    pub fn name(self, id: &UserId) -> String {
        plain_name(&self.name_in(id, None))
    }

    pub fn other_person(self, channel: &ChannelView) -> Option<UserId> {
        (channel.kind == ChannelKind::Direct)
            .then(|| {
                channel
                    .recipients
                    .iter()
                    .find(|id| !self.is_me(id))
                    .cloned()
            })
            .flatten()
    }

    pub fn channel_name(self, channel: &ChannelView) -> String {
        if channel.kind == ChannelKind::SavedNotes {
            return self.texts().saved_notes.to_owned();
        }
        match self.other_person(channel) {
            Some(user) => self.name(&user),
            None => plain_name(&channel.name),
        }
    }

    // Media.

    /// Address of a picture, shared by all the places that show it.
    pub fn picture(self, media: &MediaRef) -> ArcRwSignal<Option<Arc<BlobUrl>>> {
        if let Some(found) = self.media.with_value(|all| all.get(media).cloned()) {
            return found;
        }
        let signal = ArcRwSignal::new(None);
        self.media
            .update_value(|all| drop(all.insert(media.clone(), signal.clone())));
        let (slot, media) = (signal.clone(), media.clone());
        self.spawn(async move {
            match api::media(self, &media).await {
                Ok(url) => slot.set(Some(Arc::new(url))),
                // The next display tries again.
                Err(_) => self.media.update_value(|all| drop(all.remove(&media))),
            }
        });
        signal
    }

    /// Picture that the page already has, or already asked for another reason.
    pub fn known_picture(self, media: &MediaRef) -> Option<Arc<BlobUrl>> {
        let found = self.media.with_value(|all| all.get(media).cloned());
        found.and_then(|signal| signal.get())
    }

    /// Asks once for an emoji of a server that the user is not in.
    pub fn find_emoji(self, id: &EmojiId) {
        // A message full of invented emojis must not use all the rate limit.
        const MAX: usize = 100;
        let new = self
            .asked_emojis
            .try_update_value(|all| all.len() < MAX && all.insert(id.clone()));
        if new != Some(true) {
            return;
        }
        let command = Command::FetchEmoji { emoji: id.clone() };
        self.spawn(async move {
            // It can be deleted: the message then keeps its mark.
            if let Ok(Reply::Emoji(emoji)) = api::send(self, command).await {
                self.store(Event::Emoji(emoji));
            }
        });
    }

    // Conversation.

    /// Privacy that the user sees for this channel now.
    pub fn seen_privacy(self, channel: &ChannelId) -> Privacy {
        self.channels.with_untracked(|all| {
            all.get(channel)
                .map_or(Privacy::Clear, |c| c.security.state.next_message())
        })
    }

    pub fn edit_draft(self, channel: &ChannelId, edit: impl FnOnce(&mut Draft)) {
        let seen = self.seen_privacy(channel);
        self.drafts
            .update(|all| all.entry(channel.clone()).or_default().change(seen, edit));
    }

    pub fn open(self, id: ChannelId) {
        self.open_at(id, PageAnchor::Latest);
    }

    pub fn open_at(self, id: ChannelId, anchor: PageAnchor) {
        self.server
            .set(self.channel_untracked(&id).and_then(|c| c.server));
        self.nav_open.set(false);
        self.route.set(Route::Channel(id.clone()));
        self.load(id.clone(), anchor.clone());
        if anchor == PageAnchor::Latest {
            self.mark_read(id);
        }
    }

    fn channel_untracked(self, id: &ChannelId) -> Option<ChannelView> {
        self.channels.with_untracked(|all| all.get(id).cloned())
    }

    pub fn is_open(self, id: &ChannelId) -> bool {
        self.route
            .with_untracked(|r| matches!(r, Route::Channel(open) if open == id))
    }

    /// Replaces the timeline.
    pub fn load(self, channel: ChannelId, anchor: PageAnchor) {
        self.timeline.update_value(|n| *n += 1);
        self.rows.set(Vec::new());
        self.chosen.set(Vec::new());
        self.quoted.set(HashMap::new());
        self.has_older.set(false);
        self.has_newer.set(false);
        self.fetch(channel, anchor);
    }

    /// Adds a page to the timeline.
    pub fn fetch(self, channel: ChannelId, anchor: PageAnchor) {
        self.loading.set(true);
        let backwards = matches!(anchor, PageAnchor::Before(_));
        let command = Command::FetchMessages {
            channel: channel.clone(),
            anchor: anchor.clone(),
        };
        let timeline = self.timeline.get_value();
        self.spawn(async move {
            let crossing = self.crossing();
            let reply = api::send(self, command).await;
            // The user may have gone elsewhere in the meantime. Two pages that do
            // not touch would hide the messages between them.
            if !self.is_open(&channel) || self.timeline.get_value() != timeline {
                return;
            }
            self.loading.set(false);
            // New messages can remove the oldest rows in the meantime.
            if let PageAnchor::Before(first) = &anchor
                && self
                    .rows
                    .with_untracked(|rows| rows.first().is_none_or(|row| row.id != *first))
            {
                return;
            }
            match reply {
                Ok(Reply::Messages(page)) => {
                    if anchor == PageAnchor::Latest || backwards || self.rows_empty() {
                        self.has_older.set(page.has_older);
                    }
                    if !backwards {
                        self.has_newer.set(page.has_newer);
                    }
                    self.learn(page.users);
                    self.quoted.update(|all| {
                        all.extend(page.quoted.into_iter().map(|m| (m.id.clone(), m)))
                    });
                    self.insert(page.messages, backwards);
                    crossing.replay();
                    // The control that opened the conversation can be gone, and
                    // the keyboard would start again at the top of the page.
                    if focus_is_lost() {
                        crate::dialogs::focus_by_id("messages");
                    }
                }
                Ok(_) => {}
                Err(error) => self.fail(&error),
            }
        });
    }

    fn rows_empty(self) -> bool {
        self.rows.with_untracked(Vec::is_empty)
    }

    pub fn learn(self, users: Vec<UserView>) {
        if !users.is_empty() {
            self.users
                .update(|all| all.extend(users.into_iter().map(|u| (u.id.clone(), u))));
        }
    }

    pub fn find_message(self, id: &MessageId) -> Option<MessageView> {
        self.rows
            .with(|rows| rows.iter().find(|r| r.id == *id).map(|r| r.message.clone()))
            .map(|m| m.get())
            .or_else(|| self.quoted.with(|all| all.get(id).cloned()))
    }

    /// `keep_old` tells which end to cut when there are too many rows.
    fn insert(self, messages: Vec<MessageView>, keep_old: bool) {
        let mut new = Vec::new();
        self.rows.with_untracked(|rows| {
            for message in messages {
                match rows.iter().find(|row| row.id == message.id) {
                    Some(row) if row.at == message.created_at => row.message.set(message),
                    _ => new.push(Row {
                        id: message.id.clone(),
                        at: message.created_at,
                        serial: self.next_key(),
                        message: ArcRwSignal::new(message),
                    }),
                }
            }
        });
        if new.is_empty() {
            return;
        }
        let cut = self
            .rows
            .try_update(|rows| {
                let ids: HashSet<_> = new.iter().map(|row| row.id.clone()).collect();
                rows.retain(|row| !ids.contains(&row.id));
                rows.append(&mut new);
                rows.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
                let extra = rows.len().saturating_sub(MAX_ROWS);
                if keep_old {
                    rows.truncate(MAX_ROWS);
                } else {
                    rows.drain(..extra);
                }
                extra > 0
            })
            .unwrap_or_default();
        if cut {
            if keep_old {
                self.has_newer.set(true);
            } else {
                self.has_older.set(true);
            }
        }
    }

    pub fn show_message(self, message: MessageView) {
        if self.is_open(&message.channel) {
            let known = self
                .rows
                .with_untracked(|rows| rows.iter().any(|r| r.id == message.id));
            // A gap would hide missing messages, so wait for the recent page.
            if known || !self.has_newer.get_untracked() {
                self.insert(vec![message], false);
            }
        }
    }

    /// Shows a message of the outbox. Someone who sends while they read old
    /// messages goes back to the recent ones, to see what happens to it.
    pub fn show_queued(self, message: MessageView) {
        if self.is_open(&message.channel) && self.has_newer.get_untracked() {
            self.load(message.channel, PageAnchor::Latest);
        } else {
            self.show_message(message);
        }
    }

    // Events.

    pub fn link_lost(self) {
        if self.link.get_untracked() != Link::Ready {
            return;
        }
        self.link.set(Link::Lost);
        let key = self.next_key();
        self.lost.set_value(key);
        spawn_local(async move {
            TimeoutFuture::new(EMPTY_WHEN_LOST_MS).await;
            if self.link.get_untracked() == Link::Lost && self.lost.get_value() == key {
                self.clear();
            }
        });
    }

    /// Removes every trace of the conversations from the page.
    pub fn clear(self) {
        self.tasks.update_value(|all| {
            for (_, task) in all.drain() {
                task.abort();
            }
        });
        self.crossing.update_value(|(_, events)| events.clear());
        self.connection.set(Connection::Connecting);
        self.loading.set(false);
        self.has_older.set(false);
        self.has_newer.set(false);
        self.dialog.set(None);
        self.route.set(Route::Friends);
        self.server.set(None);
        self.me.set(None);
        self.limits.set(None);
        self.rows.set(Vec::new());
        self.chosen.set(Vec::new());
        self.asked_emojis.set_value(HashSet::new());
        self.quoted.set(HashMap::new());
        self.users.set(HashMap::new());
        self.servers.set(Vec::new());
        self.channels.set(HashMap::new());
        self.emojis.set(HashMap::new());
        self.rules.set(NotificationRules::default());
        self.members.set(HashMap::new());
        self.typing.set(HashMap::new());
        self.drafts.set(HashMap::new());
        self.toasts.set(Vec::new());
        // Dropping the entries revokes the blob addresses.
        self.media.set_value(HashMap::new());
    }

    /// Asks for the whole state. `timeline` also loads the open conversation
    /// again, for a page that missed events.
    pub fn load_snapshot(self, timeline: bool) {
        self.ask(Command::Snapshot, move |reply| {
            let Reply::Snapshot(snapshot) = reply else {
                return;
            };
            self.limits.set(Some(snapshot.limits));
            self.connection.set(snapshot.connection);
            self.learn(snapshot.users);
            self.servers.set(snapshot.servers);
            self.asked_emojis.set_value(HashSet::new());
            self.emojis.set(
                snapshot
                    .emojis
                    .into_iter()
                    .map(|e| (e.id.clone(), e))
                    .collect(),
            );
            self.channels.set(
                snapshot
                    .channels
                    .into_iter()
                    .map(|c| (c.id.clone(), c))
                    .collect(),
            );
            self.rules.set(snapshot.notifications);
            self.me.set(Some(snapshot.me));
            if let Route::Channel(id) = self.route.get_untracked() {
                if self.channel_untracked(&id).is_none() {
                    self.route.set(Route::Friends);
                } else if timeline {
                    self.load(id, PageAnchor::Latest);
                }
            }
        });
    }

    pub fn set_status(self, status: AppStatus) {
        let before = self.status.with_untracked(|s| s.as_ref().map(|s| s.phase));
        let phase = status.phase;
        self.link.set(Link::Ready);
        self.status.set(Some(status));
        if phase != Phase::Ready {
            self.clear();
        }
        if phase == Phase::Locked {
            self.proxy.set(None);
        }
        if matches!(phase, Phase::Ready | Phase::LoggedOut) && before != Some(phase) {
            self.ask(Command::GetSettings, move |reply| {
                if let Reply::Settings(settings) = reply {
                    self.settings.set(settings);
                }
            });
            self.proxy.set(None);
            self.ask(Command::GetProxy, move |reply| {
                if let Reply::Proxy(proxy) = reply {
                    self.proxy.set(Some(proxy));
                }
            });
        }
        if phase == Phase::Ready {
            self.load_snapshot(true);
        }
    }

    pub fn apply(self, event: Event) {
        let phase = self
            .status
            .with_untracked(|s| s.as_ref().map_or(Phase::Locked, |s| s.phase));
        match event {
            Event::Status(status) => return self.set_status(status),
            Event::Settings(value) if phase == Phase::LoggedOut => {
                return self.settings.set(value);
            }
            // A locked page must stay empty, whatever arrives late.
            _ if phase != Phase::Ready => return,
            Event::Resync => return self.load_snapshot(true),
            Event::Typing {
                channel,
                user,
                active,
            } => return self.set_typing((channel, user), active),
            Event::RateLimited { retry_after_ms } => {
                let text = i18n::fill(self.texts().rate_limited, retry_after_ms.div_ceil(1000));
                return self.toast(text, true);
            }
            Event::Message(ref message) => {
                self.typing.update(|all| {
                    all.remove(&(message.channel.clone(), message.author.clone()));
                });
                self.notify(message);
                self.tell_failure(message);
            }
            _ => {}
        }
        self.crossing.update_value(|(running, events)| {
            if *running > 0 {
                events.push(event.clone());
            }
        });
        self.store(event);
    }

    /// A failure in a conversation that is not on the screen is easy to miss.
    fn tell_failure(self, message: &MessageView) {
        if matches!(message.delivery, Delivery::Failed { .. }) && !self.is_open(&message.channel) {
            let name = untrack(|| {
                self.channel(&message.channel)
                    .map(|c| self.channel_name(&c))
                    .unwrap_or_default()
            });
            let texts = i18n::texts(self.settings.with_untracked(|s| s.locale));
            self.toast(i18n::fill(texts.failed_elsewhere, name), true);
        }
    }

    /// Keeps the new value of an object. Doing it twice changes nothing.
    fn store(self, event: Event) {
        match event {
            Event::Status(_) | Event::Resync | Event::Typing { .. } | Event::RateLimited { .. } => {
            }
            Event::Connection(value) => self.connection.set(value),
            Event::Settings(value) => self.settings.set(value),
            Event::NotificationRules(value) => self.rules.set(value),
            Event::User(user) => self.learn(vec![user]),
            Event::Server(server) => {
                self.servers
                    .update(|all| match all.iter_mut().find(|s| s.id == server.id) {
                        Some(old) => *old = *server,
                        None => all.push(*server),
                    })
            }
            Event::ServerRemoved(id) => {
                if self.server.with_untracked(|s| s.as_ref() == Some(&id)) {
                    self.server.set(None);
                    self.route.set(Route::Friends);
                }
                self.servers.update(|all| all.retain(|s| s.id != id));
                self.members.update(|all| drop(all.remove(&id)));
            }
            Event::Channel(channel) => self
                .channels
                .update(|all| drop(all.insert(channel.id.clone(), *channel))),
            Event::ChannelRemoved(id) => {
                if self.is_open(&id) {
                    self.route.set(Route::Friends);
                }
                self.channels.update(|all| drop(all.remove(&id)));
                self.drafts.update(|all| drop(all.remove(&id)));
            }
            Event::Emoji(emoji) => self
                .emojis
                .update(|all| drop(all.insert(emoji.id.clone(), emoji))),
            Event::EmojiRemoved(id) => self.emojis.update(|all| drop(all.remove(&id))),
            Event::Member { server, member } => self.members.update(|all| {
                if let Some(members) = all.get_mut(&server) {
                    members.insert(member.user.clone(), member);
                }
            }),
            Event::MemberRemoved { server, user } => self.members.update(|all| {
                if let Some(members) = all.get_mut(&server) {
                    members.remove(&user);
                }
            }),
            Event::Message(message) => self.show_message(*message),
            Event::MessageRemoved { channel, message } => {
                if self.is_open(&channel) {
                    self.rows.update(|rows| rows.retain(|r| r.id != message));
                    self.chosen.update(|all| all.retain(|id| *id != message));
                    self.quoted.update(|all| drop(all.remove(&message)));
                }
            }
        }
    }

    fn set_typing(self, who: (ChannelId, UserId), active: bool) {
        if !active {
            self.typing.update(|all| {
                all.remove(&who);
            });
            return;
        }
        let key = self.next_key();
        self.typing.update(|all| {
            all.insert(who.clone(), key);
        });
        spawn_local(async move {
            TimeoutFuture::new(TYPING_LIFETIME_MS).await;
            self.typing.update(|all| {
                if all.get(&who) == Some(&key) {
                    all.remove(&who);
                }
            });
        });
    }

    fn notify(self, message: &MessageView) {
        let settings = self.settings.get_untracked();
        let is_new = message.created_at > self.notified_at.get_value()
            && message.delivery == Delivery::Sent
            && message.system.is_none()
            && !untrack(|| self.is_me(&message.author));
        let blocked = self.users.with_untracked(|all| {
            all.get(&message.author)
                .is_some_and(|u| u.relationship == Relationship::Blocked)
        });
        let mentioned = untrack(|| message.mentions.iter().any(|id| self.is_me(id)));
        let allowed = self.channels.with_untracked(|all| {
            all.get(&message.channel).is_some_and(|channel| {
                self.rules.with_untracked(|rules| {
                    let server = channel.server.as_ref();
                    rules.allows(&channel.id, server, mentioned, crate::notify::now())
                })
            })
        });
        if !is_new {
            return;
        }
        self.notified_at.set_value(message.created_at);
        let page_hidden = !document().has_focus().unwrap_or(true);
        if blocked || !allowed || !settings.notifications || !page_hidden {
            return;
        }
        let texts = i18n::texts(settings.locale);
        let options = web_sys::NotificationOptions::new();
        let title = if settings.notification_content {
            options.set_body(&message.content.chars().take(160).collect::<String>());
            untrack(|| self.name(&message.author))
        } else {
            texts.notification_hidden.to_owned()
        };
        // Refused by the browser: the message still shows in the page.
        let _ = web_sys::Notification::new_with_options(&title, &options);
    }
}

pub fn focus_is_lost() -> bool {
    document()
        .active_element()
        .is_none_or(|element| element.tag_name() == "BODY")
}

/// A request in progress.
pub struct Crossing {
    ui: Ui,
    since: usize,
}

impl Crossing {
    /// Applies again the events that arrived during the request.
    pub fn replay(&self) {
        let events = self
            .ui
            .crossing
            .with_value(|(_, events)| events.get(self.since..).map(<[_]>::to_vec));
        for event in events.unwrap_or_default() {
            self.ui.store(event);
        }
    }
}

impl Drop for Crossing {
    fn drop(&mut self) {
        self.ui.crossing.update_value(|(running, events)| {
            *running = running.saturating_sub(1);
            if *running == 0 {
                events.clear();
            }
        });
    }
}
