//! Orders without encryption, against the simulated server. No test uses the network.
#![allow(clippy::unwrap_used, clippy::expect_used)] // clippy.toml covers only functions marked as tests.

use std::time::{Duration, SystemTime};

use secrecy::SecretString;
use tss_core::clear::{Orders, Uploads};
use tss_core::media::{MediaBook, MediaSource};
use tss_core::reports::{Draft, Subject};
use tss_core::views::Views;
use tss_ipc::{
    Abilities, AccountProof, AccountView, ApiError, AuditKind, CategoryId, CategoryView, Change,
    ChannelKind, ChannelView, Command, Connection, ConversationSecurity, EncryptionState,
    ErrorCode, FriendAction, MessageId, MfaMethod, PermissionOverride, PermissionTarget, Presence,
    Relationship, Reply, SecretInput, ServerView, Snapshot, TotpSetup, UploadId, UserId, UserView,
};
use tss_mock::{Fault, MockServer, Options, TestUser};
use tss_stoat::gateway::{Gateway, GatewayConfig, GatewayEvent};
use tss_stoat::media::Upload;
use tss_stoat::state::StoatState;
use tss_stoat::{ApiUrl, Client, ClientConfig, Connector, HumanAction, Id};

/// PNG signature and header: enough for the simulated server, which reads the first bytes only.
const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

/// One program: a client, its state and its handles.
struct Program {
    client: Client,
    gateway: Gateway,
    state: StoatState,
    media: MediaBook,
    security: ConversationSecurity,
}

fn upload(id: &UploadId) -> Option<Upload> {
    (id.as_str() == "picture").then(|| Upload {
        name: "picture.png".into(),
        bytes: PNG.into(),
    })
}

impl Program {
    async fn start(mock: &MockServer, user: &TestUser) -> Self {
        let config = ClientConfig {
            request_timeout: Duration::from_secs(2),
            ..ClientConfig::default()
        };
        let client = Connector::discover(ApiUrl::parse(&mock.url()).unwrap(), config)
            .await
            .unwrap()
            .resume(SecretString::from(mock.create_session(user)))
            .await
            .unwrap();
        let gateway = client.connect_events(GatewayConfig::default()).unwrap();
        let mut program = Self {
            state: StoatState::new(client.user_id().clone()),
            client,
            gateway,
            media: MediaBook::default(),
            security: ConversationSecurity::default(),
        };
        program.until(|snapshot| !snapshot.users.is_empty()).await;
        program
    }

    async fn run(&mut self, command: Command) -> Result<Reply, ApiError> {
        let security = |_: &Id| self.security.clone();
        let uploads: Uploads<'_> = &upload;
        let done = Orders {
            client: &self.client,
            views: Views {
                state: &self.state,
                media: &self.media,
                security: &security,
                now: SystemTime::now(),
            },
            uploads,
            session: None,
            action: &HumanAction::from_click(),
        }
        .run(command)
        .await?;
        done.learned.apply(&mut self.state);
        Ok(done.reply)
    }

    async fn ok(&mut self, command: Command) -> Reply {
        self.run(command).await.unwrap()
    }

    async fn code(&mut self, command: Command) -> ErrorCode {
        self.run(command).await.unwrap_err().code
    }

    fn snapshot(&self) -> Snapshot {
        let security = |_: &Id| self.security.clone();
        Views {
            state: &self.state,
            media: &self.media,
            security: &security,
            now: SystemTime::now(),
        }
        .snapshot(self.client.instance(), Connection::Online)
    }

    /// Applies events until the page would show what the test waits for.
    async fn until(&mut self, wanted: impl Fn(&Snapshot) -> bool) {
        let wait = async {
            while !wanted(&self.snapshot()) {
                match self.gateway.next().await.expect("the connection stopped") {
                    GatewayEvent::Ready(ready) => self.state.ready(*ready),
                    GatewayEvent::Event(event) => self.state.apply(&event),
                    _ => {}
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), wait)
            .await
            .expect("the change did not arrive");
    }

    fn me(&self) -> UserView {
        user(&self.snapshot(), self.client.user_id().as_str()).unwrap()
    }

    async fn friend(&mut self, other: &TestUser, action: FriendAction) {
        let user = user_id(other);
        self.ok(Command::Friend { user, action }).await;
    }
}

fn user_id(user: &TestUser) -> UserId {
    UserId::new(user.id.clone()).unwrap()
}

fn user(snapshot: &Snapshot, id: &str) -> Option<UserView> {
    snapshot.users.iter().find(|u| u.id.as_str() == id).cloned()
}

fn relation(snapshot: &Snapshot, other: &TestUser) -> Option<Relationship> {
    user(snapshot, &other.id).map(|user| user.relationship)
}

fn channel(reply: Reply) -> ChannelView {
    match reply {
        Reply::Channel(channel) => *channel,
        other => panic!("not a channel: {other:?}"),
    }
}

fn server(reply: Reply) -> ServerView {
    match reply {
        Reply::Server(server) => *server,
        other => panic!("not a server: {other:?}"),
    }
}

struct World {
    mock: MockServer,
    alice: Program,
    bob: Program,
    alice_user: TestUser,
    bob_user: TestUser,
}

async fn world(friends: bool) -> World {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice_user, bob_user) = (mock.create_user("alice"), mock.create_user("bob"));
    if friends {
        mock.befriend(&alice_user, &bob_user);
    }
    World {
        alice: Program::start(&mock, &alice_user).await,
        bob: Program::start(&mock, &bob_user).await,
        mock,
        alice_user,
        bob_user,
    }
}

#[tokio::test]
async fn friends_are_managed() {
    let World {
        mock,
        mut alice,
        mut bob,
        alice_user,
        bob_user,
    } = world(false).await;
    let name = format!("bob#{}", bob.me().discriminator);
    alice.ok(Command::AddFriendByName { username: name }).await;
    assert_eq!(
        relation(&alice.snapshot(), &bob_user),
        Some(Relationship::Outgoing)
    );
    bob.until(|s| relation(s, &alice_user) == Some(Relationship::Incoming))
        .await;
    bob.friend(&alice_user, FriendAction::Add).await;
    alice
        .until(|s| relation(s, &bob_user) == Some(Relationship::Friend))
        .await;
    assert_eq!(alice.me().relationship, Relationship::Me);

    alice.friend(&bob_user, FriendAction::Block).await;
    bob.until(|s| relation(s, &alice_user) == Some(Relationship::BlockedByOther))
        .await;
    alice.friend(&bob_user, FriendAction::Unblock).await;
    assert_eq!(
        relation(&alice.snapshot(), &bob_user),
        Some(Relationship::None)
    );
    let unknown = Command::AddFriendByName {
        username: "nobody#0000".into(),
    };
    assert_eq!(alice.code(unknown).await, ErrorCode::NotFound);
    mock.assert_no_violation();
}

#[tokio::test]
async fn profile_is_edited_and_read() {
    let World {
        mock,
        mut alice,
        mut bob,
        alice_user,
        ..
    } = world(true).await;
    let edit = |bio, status_text, presence, avatar| Command::EditProfile {
        display_name: Change::Set("Alice A.".into()),
        bio,
        status_text,
        presence,
        avatar,
    };
    let picture = Change::Set(UploadId::new("picture").unwrap());
    alice
        .ok(edit(
            Change::Set("Hello".into()),
            Change::Set("At work".into()),
            Some(Presence::Busy),
            picture,
        ))
        .await;
    bob.until(|s| {
        user(s, &alice_user.id).is_some_and(|u| u.presence == Presence::Busy && u.avatar.is_some())
    })
    .await;
    let profile = bob
        .ok(Command::FetchProfile {
            user: user_id(&alice_user),
        })
        .await;
    let Reply::Profile(profile) = profile else {
        panic!("not a profile")
    };
    assert_eq!(profile.bio.as_deref(), Some("Hello"));
    assert_eq!(profile.user.display_name.as_deref(), Some("Alice A."));
    assert_eq!(profile.user.status_text.as_deref(), Some("At work"));
    let avatar = profile.user.avatar.unwrap();
    assert!(matches!(
        bob.media.source(&avatar),
        Some(MediaSource::Image { .. })
    ));

    // An empty text removes the field, like "clear".
    alice
        .ok(edit(
            Change::Clear,
            Change::Set(String::new()),
            None,
            Change::Clear,
        ))
        .await;
    let me = alice.me();
    assert_eq!((me.status_text, me.avatar), (None, None));
    let offline = edit(
        Change::Keep,
        Change::Keep,
        Some(Presence::Offline),
        Change::Keep,
    );
    assert_eq!(alice.code(offline).await, ErrorCode::BadRequest);
    let missing = edit(
        Change::Keep,
        Change::Keep,
        None,
        Change::Set(UploadId::new("missing").unwrap()),
    );
    assert_eq!(alice.code(missing).await, ErrorCode::NotFound);
    mock.assert_no_violation();
}

#[tokio::test]
async fn groups_are_managed() {
    let World {
        mock,
        mut alice,
        mut bob,
        bob_user,
        ..
    } = world(true).await;
    let group = channel(
        alice
            .ok(Command::CreateGroup {
                name: "Trip".into(),
                members: vec![user_id(&bob_user)],
            })
            .await,
    );
    assert_eq!(group.kind, ChannelKind::Group);
    assert!(group.abilities.kick && group.abilities.manage_channel);
    let id = group.id.clone();
    bob.until(|s| s.channels.iter().any(|c| c.id == id)).await;
    let seen = bob
        .snapshot()
        .channels
        .into_iter()
        .find(|c| c.id == id)
        .unwrap();
    assert!(seen.abilities.send && !seen.abilities.kick);
    alice
        .ok(Command::EditChannel {
            channel: id.clone(),
            name: Some("Holidays".into()),
            description: Change::Set("July".into()),
            icon: Change::Set(UploadId::new("picture").unwrap()),
            nsfw: None,
        })
        .await;
    bob.until(|s| {
        s.channels.iter().any(|c| {
            c.name == "Holidays" && c.icon.is_some() && c.description.as_deref() == Some("July")
        })
    })
    .await;

    let allow = |allow, deny| Command::SetPermissions {
        target: PermissionTarget::ChannelDefault(id.clone()),
        value: PermissionOverride { allow, deny },
    };
    // A group has no refusal. The order must not lose it in silence.
    assert_eq!(alice.code(allow(0, 1 << 22)).await, ErrorCode::BadRequest);
    alice.ok(allow(1 << 20, 0)).await;
    bob.until(|s| s.channels.iter().any(|c| c.id == id && !c.abilities.send))
        .await;

    let user = user_id(&bob_user);
    alice
        .ok(Command::RemoveGroupMember {
            channel: id.clone(),
            user: user.clone(),
        })
        .await;
    bob.until(|s| s.channels.iter().all(|c| c.id != id)).await;
    alice
        .ok(Command::AddGroupMember {
            channel: id.clone(),
            user,
        })
        .await;
    bob.until(|s| s.channels.iter().any(|c| c.id == id)).await;
    alice
        .ok(Command::CloseChannel {
            channel: id.clone(),
        })
        .await;
    alice.until(|s| s.channels.iter().all(|c| c.id != id)).await;
    mock.assert_no_violation();
}

#[tokio::test]
async fn i4_an_opened_conversation_keeps_its_real_security() {
    let World {
        mock,
        mut alice,
        mut bob,
        alice_user,
        bob_user,
    } = world(true).await;
    alice.security.state = EncryptionState::Encrypted;
    let opened = channel(
        alice
            .ok(Command::OpenDirect {
                user: user_id(&bob_user),
            })
            .await,
    );
    assert_eq!(opened.kind, ChannelKind::Direct);
    assert_eq!(opened.security.state, EncryptionState::Encrypted);
    assert_eq!(opened.recipients.len(), 2);
    // A direct message has no settings and no member to manage.
    assert_eq!(
        opened.abilities,
        Abilities {
            send: true,
            attach: true,
            react: true,
            ..Abilities::default()
        }
    );

    mock.post(opened.id.as_str(), &alice_user.id, "hello");
    bob.until(|s| s.channels.iter().any(|c| c.unread)).await;
    bob.ok(Command::MarkRead {
        channel: opened.id.clone(),
    })
    .await;
    bob.until(|s| s.channels.iter().all(|c| !c.unread)).await;
    let acks = |mock: &MockServer| {
        mock.records()
            .iter()
            .filter(|record| record.operation.contains("/ack/"))
            .count()
    };
    let before = acks(&mock);
    bob.ok(Command::MarkRead { channel: opened.id }).await;
    assert_eq!(acks(&mock), before, "nothing new to read, nothing to send");
    mock.assert_no_violation();
}

#[tokio::test]
async fn servers_are_managed() {
    let World {
        mock,
        mut alice,
        mut bob,
        bob_user,
        ..
    } = world(false).await;
    let made = server(
        alice
            .ok(Command::CreateServer {
                name: "Club".into(),
            })
            .await,
    );
    assert!(made.abilities.manage_server);
    let id = made.id.clone();
    let room = channel(
        alice
            .ok(Command::CreateServerChannel {
                server: id.clone(),
                name: "news".into(),
            })
            .await,
    );
    alice
        .until(|s| {
            s.servers
                .iter()
                .any(|server| server.channels.contains(&room.id))
        })
        .await;
    alice
        .ok(Command::EditServer {
            server: id.clone(),
            name: Some("Book club".into()),
            description: Change::Set("Books".into()),
            icon: Change::Keep,
            categories: Some(vec![CategoryView {
                id: CategoryId::new("reading").unwrap(),
                title: "Reading".into(),
                channels: vec![room.id.clone()],
            }]),
        })
        .await;
    alice
        .until(|s| {
            s.servers.iter().any(|server| {
                server.name == "Book club"
                    && server.categories.len() == 1
                    && !server.channels.contains(&room.id)
            })
        })
        .await;

    let Reply::Role(role) = alice
        .ok(Command::CreateRole {
            server: id.clone(),
            name: "Reader".into(),
        })
        .await
    else {
        panic!("not a role")
    };
    alice
        .ok(Command::EditRole {
            server: id.clone(),
            role: role.id.clone(),
            name: None,
            colour: Change::Set("#12ab9f".into()),
            hoist: Some(true),
        })
        .await;
    for (target, value) in [
        (PermissionTarget::ServerDefault(id.clone()), (1 << 20, 0)),
        (
            PermissionTarget::ServerRole(id.clone(), role.id.clone()),
            (1 << 22, 0),
        ),
        (PermissionTarget::ChannelDefault(room.id.clone()), (0, 0)),
        (
            PermissionTarget::ChannelRole(room.id.clone(), role.id.clone()),
            (1 << 29, 1 << 22),
        ),
    ] {
        let value = PermissionOverride {
            allow: value.0,
            deny: value.1,
        };
        alice.ok(Command::SetPermissions { target, value }).await;
    }
    alice
        .until(|s| {
            s.channels
                .iter()
                .any(|c| c.id == room.id && !c.role_permissions.is_empty())
        })
        .await;
    let shown = alice.snapshot().servers.remove(0);
    let reader = shown.roles.iter().find(|r| r.id == role.id).unwrap();
    assert_eq!(
        (reader.colour.as_deref(), reader.hoist),
        (Some("#12ab9f"), true)
    );
    assert_eq!(shown.default_permissions, 1 << 20);

    // Bob joins.
    let Reply::Invite(invite) = alice
        .ok(Command::CreateInvite {
            channel: room.id.clone(),
        })
        .await
    else {
        panic!("not an invite")
    };
    assert_eq!(
        (invite.server_name.as_str(), invite.channel_name.as_str()),
        ("Book club", "news")
    );
    let Reply::Invite(preview) = bob
        .ok(Command::PreviewInvite {
            code: invite.code.clone(),
        })
        .await
    else {
        panic!("not an invite")
    };
    assert_eq!(preview.member_count, Some(1));
    let joined = server(
        bob.ok(Command::JoinInvite {
            code: invite.code.clone(),
        })
        .await,
    );
    assert!(!joined.abilities.manage_server);
    let can = |s: &Snapshot| {
        s.channels
            .iter()
            .find(|c| c.id == room.id)
            .map(|c| c.abilities)
    };
    assert!(!can(&bob.snapshot()).unwrap().react);

    // The role reaches bob: his own membership is known without a new connection.
    let bob_id = user_id(&bob_user);
    let member = |nickname, roles, timeout_until| Command::EditMember {
        server: id.clone(),
        user: bob_id.clone(),
        nickname,
        roles,
        timeout_until,
    };
    alice
        .ok(member(
            Change::Set("Bobby".into()),
            Some(vec![role.id.clone()]),
            Change::Keep,
        ))
        .await;
    bob.until(|s| can(s).is_some_and(|a| a.react && !a.send))
        .await;
    assert_eq!(
        bob.code(Command::CreateRole {
            server: id.clone(),
            name: "Boss".into()
        })
        .await,
        ErrorCode::PermissionDenied
    );
    let Reply::Members(page) = alice.ok(Command::FetchMembers { server: id.clone() }).await else {
        panic!("not members")
    };
    assert_eq!((page.members.len(), page.users.len()), (2, 2));
    let bobby = page.members.iter().find(|m| m.user == bob_id).unwrap();
    assert_eq!(bobby.nickname.as_deref(), Some("Bobby"));
    let later = 4_000_000_000_000;
    alice
        .ok(member(Change::Clear, None, Change::Set(later)))
        .await;
    bob.until(|s| can(s).is_some_and(|a| !a.react)).await;
    alice.ok(member(Change::Keep, None, Change::Clear)).await;
    bob.until(|s| can(s).is_some_and(|a| a.react)).await;

    let Reply::Invites(invites) = alice.ok(Command::ListInvites { server: id.clone() }).await
    else {
        panic!("not invites")
    };
    assert_eq!(invites.len(), 1);

    alice
        .ok(Command::BanMember {
            server: id.clone(),
            user: bob_id.clone(),
            reason: Some("spam".into()),
        })
        .await;
    bob.until(|s| s.servers.is_empty()).await;
    let Reply::Bans(bans) = alice.ok(Command::ListBans { server: id.clone() }).await else {
        panic!("not bans")
    };
    assert_eq!(
        (bans[0].user.username.as_str(), bans[0].reason.as_deref()),
        ("bob", Some("spam"))
    );
    let join = Command::JoinInvite {
        code: invite.code.clone(),
    };
    assert_eq!(bob.code(join.clone()).await, ErrorCode::PermissionDenied);
    alice
        .ok(Command::UnbanMember {
            server: id.clone(),
            user: bob_id.clone(),
        })
        .await;
    bob.ok(join.clone()).await;
    alice
        .ok(Command::KickMember {
            server: id.clone(),
            user: bob_id,
        })
        .await;
    bob.until(|s| s.servers.is_empty()).await;
    bob.ok(join).await;
    bob.ok(Command::LeaveServer { server: id.clone() }).await;
    bob.until(|s| s.servers.is_empty()).await;

    alice.ok(Command::DeleteInvite { code: invite.code }).await;
    alice
        .ok(Command::DeleteRole {
            server: id.clone(),
            role: role.id,
        })
        .await;
    alice.until(|s| s.servers[0].roles.is_empty()).await;
    alice.ok(Command::LeaveServer { server: id }).await;
    alice.until(|s| s.servers.is_empty()).await;
    mock.assert_no_violation();
}

#[tokio::test]
async fn account_sessions_need_a_proof() {
    let World {
        mock,
        mut alice,
        alice_user,
        ..
    } = world(false).await;
    mock.create_session(&alice_user);
    mock.create_session(&alice_user);
    let sessions = |reply| match reply {
        Reply::AccountSessions(sessions) => sessions,
        other => panic!("not sessions: {other:?}"),
    };
    let all = sessions(alice.ok(Command::ListAccountSessions).await);
    assert_eq!(all.len(), 3);
    let last = all.last().unwrap().id.clone();
    let revoke = |code: &str| Command::RevokeAccountSession {
        session: last.clone(),
        method: MfaMethod::Password,
        code: code.to_owned().into(),
    };
    assert_eq!(
        alice.code(revoke("wrong")).await,
        ErrorCode::InvalidCredentials
    );
    assert_eq!(
        sessions(alice.ok(Command::ListAccountSessions).await).len(),
        3
    );
    alice.ok(revoke(&alice_user.password)).await;
    assert_eq!(
        sessions(alice.ok(Command::ListAccountSessions).await).len(),
        2
    );
    alice
        .ok(Command::RevokeOtherAccountSessions {
            method: MfaMethod::Password,
            code: alice_user.password.clone().into(),
        })
        .await;
    assert_eq!(
        sessions(alice.ok(Command::ListAccountSessions).await).len(),
        1
    );
    mock.assert_no_violation();
}

async fn account(program: &mut Program) -> AccountView {
    match program.ok(Command::GetAccount).await {
        Reply::Account(account) => account,
        other => panic!("not an account: {other:?}"),
    }
}

fn typed(text: &str) -> SecretInput {
    text.to_owned().into()
}

fn by(method: MfaMethod, code: &str) -> AccountProof {
    AccountProof {
        method,
        code: typed(code),
    }
}

async fn begin(program: &mut Program, proof: AccountProof) -> TotpSetup {
    match program.ok(Command::BeginTotp { proof }).await {
        Reply::TotpSetup(setup) => setup,
        other => panic!("not a key: {other:?}"),
    }
}

fn codes(reply: Reply) -> Vec<String> {
    match reply {
        Reply::RecoveryCodes(codes) => codes.iter().map(|c| c.expose().to_owned()).collect(),
        other => panic!("not codes: {other:?}"),
    }
}

#[tokio::test]
async fn the_name_the_address_and_the_password_change() {
    let World {
        mock,
        mut alice,
        alice_user,
        ..
    } = world(false).await;
    assert_eq!(
        account(&mut alice).await,
        AccountView {
            email: "a***@example.org".into(),
            totp: false,
            methods: vec![MfaMethod::Password],
        }
    );
    let password = alice_user.password.as_str();
    let name = |username: &str, password: &str| Command::ChangeUsername {
        username: username.into(),
        password: typed(password),
    };
    assert_eq!(
        alice.code(name("alicia", "wrong")).await,
        ErrorCode::InvalidCredentials
    );
    assert_eq!(
        alice.code(name("alicia", "a wrong password")).await,
        ErrorCode::InvalidCredentials
    );
    for refused in ["admin", "a", "two words"] {
        assert_eq!(
            alice.code(name(refused, password)).await,
            ErrorCode::InvalidUsername,
            "{refused}"
        );
    }
    alice.ok(name(" alicia ", password)).await;
    // Without waiting for the event.
    assert_eq!(alice.me().username, "alicia");

    let email = |password: &str| Command::ChangeEmail {
        email: "new@example.org".into(),
        password: typed(password),
        proof: None,
    };
    assert_eq!(
        alice.code(email("wrong")).await,
        ErrorCode::InvalidCredentials
    );
    for refused in ["new@blocked.example", "new@unreachable.example"] {
        let command = Command::ChangeEmail {
            email: refused.into(),
            password: typed(password),
            proof: None,
        };
        assert_eq!(
            alice.code(command).await,
            ErrorCode::EmailRefused,
            "{refused}"
        );
    }
    alice.ok(email(password)).await;
    assert_eq!(account(&mut alice).await.email, "n***@example.org");

    let change = |current: &str, new: &str| Command::ChangePassword {
        current: typed(current),
        new: typed(new),
        proof: None,
    };
    for weak in ["short", "password1"] {
        assert_eq!(
            alice.code(change(password, weak)).await,
            ErrorCode::WeakPassword
        );
    }
    let new = "a longer password";
    assert_eq!(
        alice.code(change("wrong", new)).await,
        ErrorCode::InvalidCredentials
    );
    alice.ok(change(password, new)).await;
    assert_eq!(
        alice.code(change(password, new)).await,
        ErrorCode::InvalidCredentials
    );

    // The server did the change, and its answer is lost: the program must not say "refused".
    mock.fail_next("PATCH /auth/account/change/password", Fault::LostAnswer);
    assert_eq!(
        alice.code(change(new, "another password")).await,
        ErrorCode::AnswerLost
    );
    alice.ok(change("another password", new)).await;
    mock.assert_no_violation();
}

#[tokio::test]
async fn the_second_factor_is_turned_on_and_off() {
    let World {
        mock,
        mut alice,
        alice_user,
        ..
    } = world(false).await;
    let password = alice_user.password.as_str();
    let wrong = Command::BeginTotp {
        proof: by(MfaMethod::Password, "wrong"),
    };
    assert_eq!(alice.code(wrong).await, ErrorCode::InvalidCredentials);

    let first = begin(&mut alice, by(MfaMethod::Password, password)).await;
    assert_eq!(first.recovery_codes.len(), 10);
    assert!(first.qr.width > 20);
    let debug = format!("{first:?}");
    assert!(!debug.contains(first.secret.expose()) && !debug.contains("true"));
    assert!(
        !account(&mut alice).await.totp,
        "not active before the code"
    );

    // A second try shows the same codes. Otherwise the user could keep dead ones.
    let setup = begin(&mut alice, by(MfaMethod::Password, password)).await;
    let texts = |setup: &TotpSetup| -> Vec<String> {
        let codes = setup.recovery_codes.iter();
        codes.map(|c| c.expose().to_owned()).collect()
    };
    assert_eq!(texts(&first), texts(&setup));

    let confirm = |code: &str| Command::ConfirmTotp { code: typed(code) };
    assert_eq!(alice.code(confirm("0")).await, ErrorCode::InvalidMfaCode);
    let now = || tss_mock::totp_code(setup.secret.expose());
    alice.ok(confirm(&now())).await;
    let view = account(&mut alice).await;
    assert!(view.totp);
    assert_eq!(view.methods, [MfaMethod::Totp, MfaMethod::Recovery]);
    let again = Command::BeginTotp {
        proof: by(MfaMethod::Totp, &now()),
    };
    assert_eq!(alice.code(again).await, ErrorCode::Conflict);

    // Now the password alone is not enough.
    let change = |proof| Command::ChangePassword {
        current: typed(password),
        new: typed("a longer password"),
        proof,
    };
    assert_eq!(alice.code(change(None)).await, ErrorCode::InvalidMfaCode);
    let proof = Some(by(MfaMethod::Totp, &now()));
    alice.ok(change(proof)).await;

    let known = texts(&setup);
    // A typing error costs no recovery code.
    for (current, new, error) in [
        ("a longer password", "short", ErrorCode::WeakPassword),
        ("short", "another password", ErrorCode::InvalidCredentials),
    ] {
        let command = Command::ChangePassword {
            current: typed(current),
            new: typed(new),
            proof: Some(by(MfaMethod::Recovery, &known[0])),
        };
        assert_eq!(alice.code(command).await, error);
    }
    // A lost answer is not a wrong code, and the ticket is not sent twice.
    mock.fail_next("POST /auth/mfa/recovery", Fault::LostAnswer);
    let lost = Command::ShowRecoveryCodes {
        proof: by(MfaMethod::Totp, &now()),
    };
    assert_eq!(alice.code(lost).await, ErrorCode::AnswerLost);
    let show = Command::ShowRecoveryCodes {
        proof: by(MfaMethod::Recovery, &known[0]),
    };
    assert_eq!(
        codes(alice.ok(show).await),
        known[1..],
        "a code serves once"
    );
    let renew = Command::RenewRecoveryCodes {
        proof: by(MfaMethod::Totp, &now()),
    };
    let fresh = codes(alice.ok(renew).await);
    assert_eq!(fresh.len(), 10);
    let disable = |code: &str| Command::DisableTotp {
        proof: by(MfaMethod::Recovery, code),
    };
    assert_eq!(
        alice.code(disable(&known[1])).await,
        ErrorCode::InvalidMfaCode
    );
    alice.ok(disable(&fresh[0])).await;
    assert!(!account(&mut alice).await.totp);
    mock.assert_no_violation();
}

#[tokio::test]
async fn i6_a_strange_authenticator_key_is_refused() {
    let World {
        mock,
        mut alice,
        alice_user,
        ..
    } = world(false).await;
    for key in [
        "",
        "SHORT",
        "AAAAAAAAAAAAAAAA&issuer=Bank",
        "aaaaaaaaaaaaaaaaaaaa",
    ] {
        let body = serde_json::json!({ "secret": key }).to_string();
        mock.fail_next("POST /auth/mfa/totp", Fault::Body(body));
        let command = Command::BeginTotp {
            proof: by(MfaMethod::Password, &alice_user.password),
        };
        assert_eq!(alice.code(command).await, ErrorCode::InstanceRejected);
    }
}

#[tokio::test]
async fn an_order_of_another_module_is_refused() {
    let World {
        mut alice, mock, ..
    } = world(false).await;
    let before = mock.records().len();
    assert_eq!(
        alice.code(Command::ListDevices).await,
        ErrorCode::Unsupported
    );
    let malformed = Command::Friend {
        user: UserId::new("not-a-ulid").unwrap(),
        action: FriendAction::Add,
    };
    assert_eq!(alice.code(malformed).await, ErrorCode::BadRequest);
    assert_eq!(mock.records().len(), before, "nothing left the program");
}

#[tokio::test]
async fn a_report_sends_what_the_preview_shows() {
    let World {
        mock,
        mut alice,
        bob_user,
        ..
    } = world(true).await;
    let user = user_id(&bob_user);
    let room = channel(alice.ok(Command::OpenDirect { user }).await).id;
    let message = mock.post(room.as_str(), &bob_user.id, "ciphertext");
    let draft = |text| {
        Draft::new(Subject {
            local: &MessageId::new(message.clone()).unwrap(),
            message: &Id::parse(message.clone()).unwrap(),
            encrypted: true,
            text: Some(text),
            files: &[],
        })
    };
    let (seen, changed) = (draft("an insult"), draft("an edited insult"));
    let action = HumanAction::from_click();
    let submit = |draft: Draft, reason: &'static str| {
        let (client, action) = (alice.client.clone(), &action);
        let seen = seen.preview().preview.clone();
        async move {
            draft
                .submit(&client, &seen, reason, "Please look", action)
                .await
        }
    };
    let code = |result: Result<(), ApiError>| result.unwrap_err().code;
    assert_eq!(
        code(submit(changed, "Harassment").await),
        ErrorCode::Conflict
    );
    assert_eq!(
        code(submit(seen.clone(), "Because").await),
        ErrorCode::BadRequest
    );
    assert!(
        !mock.has_received(b"insult"),
        "nothing left before the report"
    );
    submit(seen.clone(), "Harassment").await.unwrap();
    let sent = mock.records().pop().unwrap();
    assert_eq!(sent.operation, "POST /safety/report");
    let body = String::from_utf8(sent.body).unwrap();
    assert!(body.contains("an insult") && body.contains("Please look"));
    mock.assert_no_violation();
}

#[tokio::test]
async fn a_server_is_administered() {
    let World {
        mock,
        mut alice,
        mut bob,
        ..
    } = world(false).await;
    let club = Command::CreateServer {
        name: "Club".into(),
    };
    let id = server(alice.ok(club).await).id;
    let mut roles = Vec::new();
    for name in ["Reader", "Guide"] {
        let role = Command::CreateRole {
            server: id.clone(),
            name: name.into(),
        };
        let Reply::Role(role) = alice.ok(role).await else {
            panic!("not a role")
        };
        roles.push(role.id);
    }
    for _ in 0..2 {
        roles.reverse();
        let order = Command::OrderRoles {
            server: id.clone(),
            roles: roles.clone(),
        };
        alice.ok(order).await;
        let shown = |s: &Snapshot| s.servers[0].roles.iter().map(|r| r.id.clone()).collect();
        alice
            .until(|s| <Vec<_> as PartialEq>::eq(&shown(s), &roles))
            .await;
    }

    let make = |name: &str, image: &str| Command::CreateEmoji {
        server: id.clone(),
        name: name.into(),
        image: UploadId::new(image).unwrap(),
    };
    assert_eq!(
        alice.code(make("otter", "missing")).await,
        ErrorCode::NotFound
    );
    alice.ok(make("otter", "picture")).await;
    alice.until(|s| s.emojis.len() == 1).await;
    let emoji = alice.snapshot().emojis[0].id.clone();
    let rename = Command::RenameEmoji {
        emoji: emoji.clone(),
        name: "weasel".into(),
    };
    assert_eq!(
        bob.code(rename.clone()).await,
        ErrorCode::PermissionDenied,
        "bob is not in the server"
    );
    alice.ok(rename).await;
    alice.until(|s| s.emojis[0].name == "weasel").await;
    // Bob can still show it when he meets it in a message.
    let fetch = Command::FetchEmoji {
        emoji: emoji.clone(),
    };
    let Reply::Emoji(seen) = bob.ok(fetch).await else {
        panic!("not an emoji")
    };
    assert_eq!((&seen.id, seen.name.as_str()), (&emoji, "weasel"));
    alice.ok(Command::DeleteEmoji { emoji }).await;
    alice.until(|s| s.emojis.is_empty()).await;

    let log = |before| Command::FetchAuditLog {
        server: id.clone(),
        before,
    };
    let Reply::AuditLog(page) = alice.ok(log(None)).await else {
        panic!("not a log")
    };
    let last = &page.entries[0];
    assert_eq!(last.kind, AuditKind::EmojiDelete);
    assert_eq!(last.by.as_str(), alice.client.user_id().as_str());
    assert!(last.at > 0);
    assert!(!page.has_older);
    assert_eq!(page.users.len(), 1);
    let created = page
        .entries
        .iter()
        .find(|entry| entry.kind == AuditKind::RoleCreate);
    assert!(created.is_some_and(|entry| entry.role.is_some() && entry.name.is_some()));
    let Reply::AuditLog(older) = alice.ok(log(Some(last.id.clone()))).await else {
        panic!("not a log")
    };
    assert_eq!(older.entries, page.entries[1..]);
    assert!(bob.run(log(None)).await.is_err());
    mock.assert_no_violation();
}

#[tokio::test]
async fn a_whole_server_is_marked_as_read() {
    let World {
        mock,
        mut alice,
        bob_user,
        ..
    } = world(false).await;
    let club = Command::CreateServer {
        name: "Club".into(),
    };
    let id = server(alice.ok(club).await).id;
    for name in ["news", "talk"] {
        let new = Command::CreateServerChannel {
            server: id.clone(),
            name: name.into(),
        };
        let room = channel(alice.ok(new).await).id;
        mock.post(room.as_str(), &bob_user.id, "hello");
    }
    let unread = |s: &Snapshot| s.channels.iter().filter(|c| c.unread).count();
    alice.until(|s| unread(s) == 2).await;
    alice.ok(Command::MarkServerRead { server: id }).await;
    alice.until(|s| unread(s) == 0).await;
    mock.assert_no_violation();
}

#[tokio::test]
async fn new_terms_are_shown_until_the_user_accepts_them() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    mock.change_policy(&user);
    let mut alice = Program::start(&mock, &user).await;
    let count = |reply| match reply {
        Reply::PolicyChanges(changes) => changes.len(),
        other => panic!("not terms: {other:?}"),
    };
    assert_eq!(count(alice.ok(Command::ListPolicyChanges).await), 1);
    let accepted = |mock: &MockServer| {
        let records = mock.records();
        records
            .iter()
            .any(|record| record.operation == "POST /policy/acknowledge")
    };
    assert!(!accepted(&mock), "I9: only a click accepts the terms");
    alice.ok(Command::AcceptPolicyChanges).await;
    assert!(accepted(&mock));
    assert_eq!(count(alice.ok(Command::ListPolicyChanges).await), 0);

    let Reply::MfaMethods(methods) = alice.ok(Command::ListMfaMethods).await else {
        panic!("not methods")
    };
    assert_eq!(methods, [MfaMethod::Password]);
    mock.assert_no_violation();
}
