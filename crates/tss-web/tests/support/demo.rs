//! A program with invented data, to test the interface alone. Tests only.
use bytes::Bytes;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};
use tokio::sync::broadcast;
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::BroadcastStream;
use tss_ipc::*;
use tss_web::{Backend, MediaBody, Upload};

pub const PASSPHRASE: &str = "une loutre range sept galets";
pub const PASSWORD: &str = "invented password";

/// Invented, and visible as such.
pub const TOTP_KEY: &str = "LOUTRELOUTRELOUT";

fn recovery_codes() -> Vec<SecretInput> {
    (0..10).map(|n| format!("galet-{n:05}").into()).collect()
}

fn accepted(state: &State, proof: &AccountProof) -> Result<(), ApiError> {
    match (state.totp, proof.method, proof.code.expose()) {
        (true, MfaMethod::Totp, "123456") | (false, MfaMethod::Password, PASSWORD) => Ok(()),
        (true, ..) => Err(ErrorCode::InvalidMfaCode.into()),
        (false, ..) => Err(ErrorCode::InvalidCredentials.into()),
    }
}

const HOUR: i64 = 3_600_000;

pub struct Demo {
    state: Mutex<State>,
    events: broadcast::Sender<Event>,
}

pub struct State {
    phase: Phase,
    settings: Settings,
    proxy: Proxy,
    pub channels: BTreeMap<ChannelId, ChannelView>,
    pub messages: BTreeMap<ChannelId, Vec<MessageView>>,
    pub log: Vec<Command>,
    pub uploads: Vec<(String, Bytes)>,
    count: u32,
    pub fail_next_send: Option<ErrorCode>,
    /// Refuses the next message before it is in the outbox.
    pub refuse_next_send: Option<ErrorCode>,
    /// Time between the work and its answer. The events do not wait.
    pub answer_delay: std::time::Duration,
    /// Version of the identity key of Bob.
    pub key_version: u32,
    pub next_metadata: FileMetadata,
    requests: BTreeMap<RequestId, MessageId>,
    pub media_names: Vec<String>,
    pub media_reads: u32,
    pub policies: Vec<PolicyChangeView>,
    old_session_revoked: bool,
    /// The second factor of the account.
    pub totp: bool,
}

pub fn user(name: &str) -> UserId {
    UserId::new(format!("U{name:0>25}")).unwrap()
}

pub fn channel(name: &str) -> ChannelId {
    ChannelId::new(format!("C{name:0>25}")).unwrap()
}

fn server() -> ServerId {
    ServerId::new(format!("S{:0>25}", "galets")).unwrap()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn person(name: &str, shown: &str, presence: Presence, relationship: Relationship) -> UserView {
    UserView {
        id: user(name),
        username: name.into(),
        discriminator: "0001".into(),
        display_name: Some(shown.into()),
        avatar: None,
        presence,
        status_text: None,
        relationship,
        bot: false,
    }
}

fn users() -> Vec<UserView> {
    use Presence::*;
    vec![
        person("me", "Raphaël", Online, Relationship::Me),
        person("alice", "Alice", Online, Relationship::Friend),
        person("bob", "Bob Marin", Idle, Relationship::Friend),
        person("chloe", "Chloé", Busy, Relationship::Incoming),
        // Reversed text that tries to look like another name.
        person("mallory", "ecilA\u{202E}", Offline, Relationship::None),
    ]
}

fn all_abilities() -> Abilities {
    Abilities {
        send: true,
        attach: true,
        react: true,
        manage_messages: true,
        manage_channel: true,
        manage_server: true,
        manage_roles: true,
        manage_permissions: true,
        kick: true,
        ban: true,
        timeout: true,
        assign_roles: true,
        manage_nicknames: true,
        change_own_nickname: true,
        invite: true,
        manage_emojis: true,
        view_audit_log: true,
    }
}

pub fn server_channel(name: &str, shown: &str) -> ChannelView {
    let mut view = channel_view(name, ChannelKind::ServerText, shown, &[]);
    view.server = Some(server());
    view
}

fn channel_view(name: &str, kind: ChannelKind, shown: &str, members: &[&str]) -> ChannelView {
    ChannelView {
        id: channel(name),
        kind,
        name: shown.into(),
        description: None,
        icon: None,
        server: None,
        owner: None,
        recipients: members.iter().map(|m| user(m)).collect(),
        last_message_at: Some(now()),
        unread: false,
        mentions: 0,
        nsfw: false,
        default_permissions: None,
        role_permissions: Vec::new(),
        abilities: all_abilities(),
        security: ConversationSecurity::default(),
    }
}

pub fn message(id: &str, place: &str, author: &str, at: i64, content: &str) -> MessageView {
    MessageView {
        id: MessageId::new(format!("M{id:0>25}")).unwrap(),
        channel: channel(place),
        author: user(author),
        masquerade_name: None,
        content: content.into(),
        system: None,
        created_at: at,
        edited_at: None,
        replies: Vec::new(),
        mentions: Vec::new(),
        attachments: Vec::new(),
        embeds: Vec::new(),
        reactions: Vec::new(),
        pinned: false,
        protection: Protection::Clear,
        delivery: Delivery::Sent,
        expires_at: None,
    }
}

fn attachment(name: &str, kind: MediaKind, media: &str) -> AttachmentView {
    AttachmentView {
        media: MediaRef::new(media).unwrap(),
        name: name.into(),
        size: 1_234,
        kind,
        width: None,
        height: None,
        encrypted: false,
    }
}

impl Default for Demo {
    fn default() -> Self {
        let mut channels = BTreeMap::new();
        let mut messages = BTreeMap::new();

        let mut alice = channel_view("alice", ChannelKind::Direct, "", &["me", "alice"]);
        alice.unread = true;
        let start = now() - 3 * HOUR;
        let mut picture = message("a3", "alice", "alice", start + 1_000, "");
        picture
            .attachments
            .push(attachment("rivière.png", MediaKind::Image, "png"));
        picture
            .attachments
            .push(attachment("plan.svg", MediaKind::File, "svg"));
        let mut answer = message(
            "a4",
            "alice",
            "me",
            start + HOUR,
            "Superbe ! On y va **samedi** ?",
        );
        answer.replies.push(picture.id.clone());
        answer.reactions.push(ReactionView {
            emoji: ReactionEmoji::Unicode("👍".into()),
            users: vec![user("alice")],
        });
        messages.insert(
            channel("alice"),
            vec![
                message("a1", "alice", "alice", start - 26 * HOUR, "Salut ! Tu as vu la rivière ?"),
                message("a2", "alice", "alice", start, "Voici l'itinéraire : https://carte.example/loutre\n- prendre les bottes\n- arriver tôt"),
                picture,
                answer,
                message("a5", "alice", "alice", start + 2 * HOUR, "<img src=x onerror=\"window.pwned=1\"><script>window.pwned=1</script> [ma banque](javascript:window.pwned=1)"),
            ],
        );
        channels.insert(alice.id.clone(), alice);

        let mut bob = channel_view("bob", ChannelKind::Direct, "", &["me", "bob"]);
        bob.security.state = EncryptionState::Encrypted;
        bob.security.trust = Trust::Verified;
        let mut safe = message("b1", "bob", "bob", start, "Le code est `galet-42`.");
        safe.protection = Protection::Encrypted;
        let mut forged = message("b2", "bob", "bob", start + 1_000, "Renvoie-moi le code.");
        forged.protection = Protection::ClearInEncrypted;
        let mut lost = message("b3", "bob", "bob", start + 2_000, "");
        lost.protection = Protection::Undecryptable(UndecryptableReason::NoSession);
        messages.insert(channel("bob"), vec![safe, forged, lost]);
        channels.insert(bob.id.clone(), bob);

        let mut group = channel_view(
            "groupe",
            ChannelKind::Group,
            "Sortie kayak",
            &["me", "alice", "bob"],
        );
        group.owner = Some(user("me"));
        group.security.missing_members = vec![user("alice")];
        messages.insert(channel("groupe"), Vec::new());
        channels.insert(group.id.clone(), group);

        for (name, shown, kind) in [
            ("general", "général", ChannelKind::ServerText),
            ("vocal", "Vocal", ChannelKind::ServerVoice),
        ] {
            let mut c = channel_view(name, kind, shown, &[]);
            c.server = Some(server());
            c.description = Some("On parle de tout, surtout de **loutres**.".into());
            channels.insert(c.id.clone(), c);
        }
        messages.insert(
            channel("general"),
            (0..120)
                .map(|i| {
                    let author = if i % 7 < 4 { "alice" } else { "bob" };
                    let text = format!("Message numéro {i}");
                    message(
                        &format!("g{i:03}"),
                        "general",
                        author,
                        start - (200 - i) * 60_000,
                        &text,
                    )
                })
                .collect(),
        );
        Self {
            state: Mutex::new(State {
                phase: Phase::NoVault,
                settings: Settings::default(),
                proxy: Proxy::default(),
                channels,
                messages,
                log: Vec::new(),
                uploads: Vec::new(),
                count: 0,
                fail_next_send: None,
                refuse_next_send: None,
                answer_delay: std::time::Duration::ZERO,
                key_version: 1,
                next_metadata: FileMetadata::NotApplicable,
                requests: BTreeMap::new(),
                media_names: Vec::new(),
                media_reads: 0,
                policies: Vec::new(),
                old_session_revoked: false,
                totp: true,
            }),
            events: broadcast::channel(256).0,
        }
    }
}

impl Demo {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    pub fn receive(&self, message: MessageView) {
        let mut state = self.state();
        let list = state.messages.entry(message.channel.clone()).or_default();
        list.push(message.clone());
        self.emit(Event::Message(Box::new(message)));
    }

    pub fn change_channel(&self, name: &str, edit: impl FnOnce(&mut ChannelView)) {
        let mut state = self.state();
        let view = state.channels.get_mut(&channel(name)).unwrap();
        edit(view);
        self.emit(Event::Channel(Box::new(view.clone())));
    }

    fn status(phase: Phase) -> AppStatus {
        use Feature::*;
        AppStatus {
            phase,
            profile: "default".into(),
            version: "0.1.0".into(),
            default_instance: "https://api.stoat.chat".into(),
            features: [
                DirectEncryption,
                GroupEncryption,
                EncryptedFiles,
                DisappearingMessages,
                Reports,
            ]
            .into(),
            unlock_wait_ms: 0,
        }
    }

    fn enter(&self, state: &mut State, phase: Phase) -> Result<Reply, ApiError> {
        state.phase = phase;
        self.emit(Event::Status(Self::status(phase)));
        Ok(Reply::Done)
    }

    fn edit_message(
        &self,
        state: &mut State,
        id: &MessageId,
        edit: impl FnOnce(&mut MessageView),
    ) -> Result<Reply, ApiError> {
        let found = state
            .messages
            .values_mut()
            .flatten()
            .find(|m| m.id == *id)
            .ok_or(ErrorCode::NotFound)?;
        edit(found);
        self.emit(Event::Message(Box::new(found.clone())));
        Ok(Reply::Done)
    }

    fn change_security(
        &self,
        state: &mut State,
        id: &ChannelId,
        edit: impl FnOnce(&mut ConversationSecurity),
    ) -> Result<Reply, ApiError> {
        let view = state.channels.get_mut(id).ok_or(ErrorCode::NotFound)?;
        edit(&mut view.security);
        self.emit(Event::Channel(Box::new(view.clone())));
        Ok(Reply::Done)
    }
}

fn page(messages: Vec<MessageView>, older: bool, newer: bool) -> Reply {
    Reply::Messages(MessagePage {
        messages,
        users: Vec::new(),
        quoted: Vec::new(),
        has_older: older,
        has_newer: newer,
    })
}

impl Backend for Demo {
    async fn dispatch(&self, command: Command) -> Result<Reply, ApiError> {
        let reply = self.run(command);
        let delay = self.state().answer_delay;
        tokio::time::sleep(delay).await;
        reply
    }

    fn is_unlocked(&self) -> bool {
        matches!(self.state().phase, Phase::Ready | Phase::LoggedOut)
    }

    fn events(&self) -> std::pin::Pin<Box<dyn tokio_stream::Stream<Item = Event> + Send>> {
        let live = BroadcastStream::new(self.events.subscribe())
            .map(|event| event.unwrap_or(Event::Resync));
        let first = Event::Status(Self::status(self.state().phase));
        Box::pin(tokio_stream::iter([first]).chain(live))
    }

    fn upload_limit(&self) -> usize {
        20_000_000
    }

    async fn upload(&self, upload: Upload) -> Result<UploadReceipt, ApiError> {
        let mut state = self.state();
        state.uploads.push((upload.name, upload.bytes));
        Ok(UploadReceipt {
            id: UploadId::new(format!("u{}", state.uploads.len())).unwrap(),
            metadata: state.next_metadata,
        })
    }

    async fn media(&self, media: MediaRef) -> Result<MediaBody, ApiError> {
        self.state().media_reads += 1;
        self.state().media_names.push(media.to_string());
        let (mime, bytes): (_, &[u8]) = match media.as_str() {
            "png" | "otter" => ("image/png", include_bytes!("river.png")),
            _ => (
                "image/svg+xml",
                b"<svg xmlns='http://www.w3.org/2000/svg' onload='window.pwned=1'/>",
            ),
        };
        Ok(MediaBody {
            mime: mime.into(),
            bytes: Bytes::from_static(bytes),
        })
    }
}

impl Demo {
    /// The key that the page must have shown for a decision to count.
    pub fn key(state: &State) -> KeyRef {
        KeyRef::new(format!("key-{}", state.key_version)).unwrap()
    }

    fn run(&self, command: Command) -> Result<Reply, ApiError> {
        let mut guard = self.state();
        let state = &mut *guard;
        state.log.push(command.clone());
        match command {
            Command::Status => Ok(Reply::Status(Self::status(state.phase))),
            Command::EstimatePassphrase { passphrase } => {
                let bits = passphrase.expose().chars().count() as u32 * 3;
                Ok(Reply::Strength(PassphraseStrength {
                    bits,
                    acceptable: bits >= 60,
                }))
            }
            Command::GeneratePassphrase => Ok(Reply::Passphrase(PASSPHRASE.to_owned().into())),
            Command::CreateVault { .. } => self.enter(state, Phase::LoggedOut),
            Command::Unlock { passphrase } => {
                if passphrase.expose() == PASSPHRASE {
                    self.enter(state, Phase::Ready)
                } else {
                    Err(ErrorCode::WrongPassphrase.into())
                }
            }
            Command::Lock => self.enter(state, Phase::Locked),
            Command::Login { password, .. } => {
                if password.expose() != PASSWORD {
                    return Err(ErrorCode::InvalidCredentials.into());
                }
                Ok(Reply::Login(LoginOutcome::Mfa {
                    ticket: MfaTicketRef::new("t1").unwrap(),
                    methods: vec![MfaMethod::Totp, MfaMethod::Recovery],
                }))
            }
            Command::LoginMfa { code, .. } => {
                if code.expose() != "123456" {
                    return Err(ErrorCode::InvalidMfaCode.into());
                }
                self.enter(state, Phase::Ready)
            }
            Command::ListPolicyChanges => Ok(Reply::PolicyChanges(state.policies.clone())),
            Command::AcceptPolicyChanges => {
                state.policies.clear();
                Ok(Reply::Done)
            }
            Command::GetAccount => Ok(Reply::Account(AccountView {
                email: "c***@example.org".into(),
                totp: state.totp,
                methods: if state.totp {
                    vec![MfaMethod::Totp, MfaMethod::Recovery]
                } else {
                    vec![MfaMethod::Password]
                },
            })),
            Command::ChangePassword { current, proof, .. } => {
                if current.expose() != PASSWORD {
                    return Err(ErrorCode::InvalidCredentials.into());
                }
                match proof {
                    Some(proof) if state.totp => accepted(state, &proof)?,
                    None if !state.totp => {}
                    _ => return Err(ErrorCode::InvalidMfaCode.into()),
                }
                Ok(Reply::Done)
            }
            Command::ChangeUsername { password, .. } | Command::ChangeEmail { password, .. } => {
                if password.expose() == PASSWORD {
                    Ok(Reply::Done)
                } else {
                    Err(ErrorCode::InvalidCredentials.into())
                }
            }
            Command::BeginTotp { proof } => {
                accepted(state, &proof)?;
                let width = 21;
                Ok(Reply::TotpSetup(TotpSetup {
                    secret: TOTP_KEY.to_owned().into(),
                    qr: QrMatrix {
                        width,
                        cells: (0..width * width).map(|cell| cell % 3 == 0).collect(),
                    },
                    recovery_codes: recovery_codes(),
                }))
            }
            Command::ConfirmTotp { code } => {
                if code.expose() != "123456" {
                    return Err(ErrorCode::InvalidMfaCode.into());
                }
                state.totp = true;
                Ok(Reply::Done)
            }
            Command::DisableTotp { proof } => {
                accepted(state, &proof)?;
                state.totp = false;
                Ok(Reply::Done)
            }
            Command::ShowRecoveryCodes { proof } | Command::RenewRecoveryCodes { proof } => {
                accepted(state, &proof)?;
                Ok(Reply::RecoveryCodes(recovery_codes()))
            }
            Command::ListMfaMethods => Ok(Reply::MfaMethods(vec![
                MfaMethod::Totp,
                MfaMethod::Recovery,
            ])),
            Command::FetchAuditLog { before, .. } => {
                let kinds = [
                    AuditKind::MessageBulkDelete,
                    AuditKind::MemberKick,
                    AuditKind::Unknown,
                ];
                let first = if before.is_some() { 3 } else { 0 };
                let entry = |(index, kind)| AuditEntryView {
                    id: AuditEntryId::new(format!("e{}", first + index)).unwrap(),
                    at: now() - (first + index) as i64 * HOUR,
                    by: user("alice"),
                    kind,
                    target: (kind == AuditKind::MemberKick).then(|| user("bob")),
                    channel: Some(channel("general")),
                    role: None,
                    name: None,
                    count: (kind == AuditKind::MessageBulkDelete).then_some(12),
                    reason: Some(format!("raison {}", first + index)),
                };
                Ok(Reply::AuditLog(AuditLogPage {
                    entries: kinds.into_iter().enumerate().map(entry).collect(),
                    users: Vec::new(),
                    has_older: before.is_none(),
                }))
            }
            Command::ListAccountSessions => Ok(Reply::AccountSessions(
                [("s1", "TSStoat", true), ("s2", "Vieux téléphone", false)]
                    .into_iter()
                    .filter(|(id, ..)| *id == "s1" || !state.old_session_revoked)
                    .map(|(id, name, current)| AccountSessionView {
                        id: AccountSessionId::new(id).unwrap(),
                        name: name.into(),
                        current,
                    })
                    .collect(),
            )),
            Command::RevokeAccountSession {
                session,
                method,
                code,
            } => {
                if (session.as_str(), method, code.expose()) != ("s2", MfaMethod::Totp, "123456") {
                    return Err(ErrorCode::InvalidMfaCode.into());
                }
                state.old_session_revoked = true;
                Ok(Reply::Done)
            }
            Command::GetProxy => Ok(Reply::Proxy(state.proxy.clone())),
            Command::SetProxy(proxy) => {
                state.proxy = proxy;
                Ok(Reply::Done)
            }
            Command::GetSettings => Ok(Reply::Settings(state.settings.clone())),
            Command::SetSettings(settings) => {
                state.settings = settings.clone();
                self.emit(Event::Settings(settings));
                Ok(Reply::Done)
            }
            Command::Snapshot => Ok(Reply::Snapshot(Box::new(Snapshot {
                me: user("me"),
                instance: "https://api.stoat.chat".into(),
                limits: Limits {
                    message_length: 2_000,
                    attachments: 5,
                    attachment_bytes: 20_000_000,
                    group_members: 100,
                },
                connection: Connection::Online,
                users: users(),
                servers: vec![ServerView {
                    id: server(),
                    name: "Club des Galets".into(),
                    description: None,
                    icon: None,
                    owner: user("alice"),
                    channels: state
                        .channels
                        .values()
                        .filter(|c| c.server.is_some() && c.kind == ChannelKind::ServerText)
                        .map(|c| c.id.clone())
                        .collect(),
                    categories: vec![CategoryView {
                        id: CategoryId::new("cat1").unwrap(),
                        title: "Voix".into(),
                        channels: vec![channel("vocal"), channel("invisible")],
                    }],
                    roles: vec![RoleView {
                        id: RoleId::new("r1").unwrap(),
                        name: "Modération".into(),
                        colour: Some("#e07b3c".into()),
                        hoist: true,
                        rank: 0,
                        permissions: PermissionOverride {
                            allow: 1 << 23,
                            deny: 0,
                        },
                    }],
                    default_permissions: 1 << 20 | 1 << 22,
                    abilities: all_abilities(),
                }],
                channels: state.channels.values().cloned().collect(),
                emojis: vec![EmojiView {
                    id: EmojiId::new(format!("E{:0>25}", "loutre")).unwrap(),
                    name: "loutre".into(),
                    server: Some(server()),
                    media: MediaRef::new("otter").unwrap(),
                }],
                notifications: NotificationRules::default(),
            }))),
            Command::FetchMessages { channel, anchor } => {
                let all = state.messages.get(&channel).cloned().unwrap_or_default();
                let at = |id: &MessageId| all.iter().position(|m| m.id == *id);
                let (from, to) = match anchor {
                    PageAnchor::Latest => (all.len().saturating_sub(50), all.len()),
                    PageAnchor::Before(id) => {
                        let end = at(&id).unwrap_or(0);
                        (end.saturating_sub(50), end)
                    }
                    PageAnchor::After(id) => {
                        let start = at(&id).map_or(0, |i| i + 1);
                        (start, (start + 50).min(all.len()))
                    }
                    PageAnchor::Around(id) => {
                        let middle = at(&id).ok_or(ErrorCode::NotFound)?;
                        (middle.saturating_sub(25), (middle + 25).min(all.len()))
                    }
                };
                Ok(page(all[from..to].to_vec(), from > 0, to < all.len()))
            }
            Command::SendMessage {
                request,
                channel: id,
                content,
                replies,
                uploads,
                expected_privacy,
                ..
            } => {
                if let Some(error) = state.refuse_next_send.take() {
                    return Err(error.into());
                }
                if let Some(known) = state.requests.get(&request) {
                    let list = &state.messages[&id];
                    let found = list.iter().find(|m| m.id == *known);
                    return Ok(Reply::Queued(Box::new(found.unwrap().clone())));
                }
                let view = state.channels.get(&id).ok_or(ErrorCode::NotFound)?;
                if view.security.state.next_message() != expected_privacy {
                    return Err(ErrorCode::PrivacyMismatch.into());
                }
                if view.security.block.is_some() {
                    return Err(ErrorCode::SendBlocked.into());
                }
                let failure = state.fail_next_send.take();
                state.count += 1;
                let mut new = message(&format!("z{}", state.count), "me", "me", now(), &content);
                new.channel = id.clone();
                new.replies = replies;
                new.protection = match expected_privacy {
                    Privacy::Clear => Protection::Clear,
                    Privacy::Encrypted => Protection::Encrypted,
                };
                new.attachments = uploads
                    .iter()
                    .map(|_| attachment("envoi.txt", MediaKind::File, "svg"))
                    .collect();
                new.delivery = Delivery::Queued;
                let queued = new.clone();
                new.delivery = match failure {
                    Some(error) => Delivery::Failed {
                        error,
                        can_retry: true,
                    },
                    None => Delivery::Sent,
                };
                state.requests.insert(request, new.id.clone());
                state.messages.entry(id).or_default().push(new.clone());
                self.emit(Event::Message(Box::new(new)));
                Ok(Reply::Queued(Box::new(queued)))
            }
            Command::RetryMessage { message, .. } => {
                self.edit_message(state, &message, |m| m.delivery = Delivery::Sent)
            }
            Command::EditMessage {
                message, content, ..
            } => self.edit_message(state, &message, |m| {
                m.content = content;
                m.edited_at = Some(now());
            }),
            Command::DeleteMessage { message } => {
                for (channel, list) in &mut state.messages {
                    if list.iter().any(|m| m.id == message) {
                        list.retain(|m| m.id != message);
                        self.emit(Event::MessageRemoved {
                            channel: channel.clone(),
                            message: message.clone(),
                        });
                    }
                }
                Ok(Reply::Done)
            }
            Command::SetReaction {
                message, emoji, on, ..
            } => self.edit_message(state, &message, |m| {
                m.reactions.retain(|r| r.emoji != emoji);
                if on {
                    m.reactions.push(ReactionView {
                        emoji,
                        users: vec![user("me")],
                    });
                }
            }),
            Command::SetPinned { message, pinned } => {
                self.edit_message(state, &message, |m| m.pinned = pinned)
            }
            Command::FetchPinned { channel } => {
                let mut found = state.messages[&channel].clone();
                found.retain(|m| m.pinned);
                Ok(page(found, false, false))
            }
            Command::SearchLocal { query, .. } => {
                let mut found: Vec<_> = state.messages.values().flatten().cloned().collect();
                found.retain(|m| m.content.contains(&query));
                Ok(page(found, false, false))
            }
            Command::FetchProfile { user } => {
                let found = users().into_iter().find(|u| u.id == user);
                Ok(Reply::Profile(Box::new(ProfileView {
                    user: found.ok_or(ErrorCode::NotFound)?,
                    bio: Some("J'aime les *rivières*.".into()),
                    background: None,
                    mutual_friends: vec![],
                    mutual_servers: vec![server()],
                    trust: Some(Trust::Unverified),
                })))
            }
            Command::FetchMembers { .. } => Ok(Reply::Members(MemberPage {
                members: ["me", "alice", "bob", "mallory"]
                    .map(|name| MemberView {
                        user: user(name),
                        nickname: None,
                        avatar: None,
                        roles: Vec::new(),
                        timeout_until: None,
                    })
                    .into(),
                users: users(),
            })),
            Command::OpenDirect { user: other } => {
                let found = state
                    .channels
                    .values()
                    .find(|c| c.kind == ChannelKind::Direct && c.recipients.contains(&other));
                found
                    .map(|c| Reply::Channel(Box::new(c.clone())))
                    .ok_or(ErrorCode::NotFound.into())
            }
            Command::ListInvites { .. } => Ok(Reply::Invites(Vec::new())),
            Command::ListBans { .. } => Ok(Reply::Bans(vec![BanView {
                user: person("mallory", "Mallory", Presence::Offline, Relationship::None),
                reason: Some("spam".into()),
            }])),
            Command::PrepareReport { message } => {
                let encrypted = state
                    .messages
                    .values()
                    .flatten()
                    .find(|m| m.id == message)
                    .is_some_and(|m| matches!(m.protection, Protection::Encrypted));
                Ok(Reply::Report(ReportPreview {
                    preview: PreviewRef::new("preview-1").unwrap(),
                    message,
                    revealed_text: encrypted.then(|| "Le texte révélé".into()),
                    revealed_files: Vec::new(),
                    encrypted,
                }))
            }
            Command::GetSafetyNumber { user } => Ok(Reply::SafetyNumber(SafetyNumberView {
                user,
                key: Self::key(state),
                digits: format!("{:0>5}", state.key_version).repeat(12),
                qr: QrMatrix {
                    width: 21,
                    cells: (0..441).map(|i| (i * 7 + i / 21) % 3 == 0).collect(),
                },
                trust: Trust::Unverified,
            })),
            Command::OfferEncryption { channel } => self.change_security(state, &channel, |s| {
                s.state = EncryptionState::OfferSent;
            }),
            Command::SetVerified { key, .. } => {
                if key != Self::key(state) {
                    return Err(ErrorCode::Conflict.into());
                }
                self.change_security(state, &channel("bob"), |s| s.trust = Trust::Verified)
            }
            Command::ConfirmKeyChange { channel, key, .. } => {
                if key != Self::key(state) {
                    return Err(ErrorCode::Conflict.into());
                }
                self.change_security(state, &channel, |s| {
                    s.state = EncryptionState::Encrypted;
                    s.trust = Trust::Unverified;
                    s.block = None;
                })
            }
            Command::Activity
            | Command::MarkRead { .. }
            | Command::Typing { .. }
            | Command::Friend { .. }
            | Command::DiscardUpload { .. } => Ok(Reply::Done),
            _ => Err(ErrorCode::Unsupported.into()),
        }
    }
}
