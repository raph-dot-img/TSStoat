use std::time::{Duration, SystemTime};

use tss_stoat::media::Upload;
use tss_stoat::model::{
    Category, Channel, Emoji, FieldsChannel, FieldsMember, FieldsRole, FieldsServer, FileTag,
    InvitePreview, JoinedInvite, NotificationPreference, Override,
};
use tss_stoat::permissions::Permissions;
use tss_stoat::{
    ApiErrorKind, AuditLogQuery, ChannelEdit, ChannelKind, Client, DefaultPermissions,
    DeleteMessages, Error, FileId, Id, MemberEdit, NewChannel, NewInvite, RoleEdit, SearchQuery,
    ServerAction, ServerEdit, Sort, WebhookEdit,
};

use crate::{Live, Pair, click, id, pair, text_message};

struct Community {
    pair: Pair,
    server: Id,
    general: Id,
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x03";

/// A server of Alice, where Bob is a member.
async fn community() -> Community {
    let pair = pair().await;
    let created = pair.alice.create_server("Club", &click()).await.unwrap();
    let general = created.channels[0].id().clone();
    let invite = pair
        .alice
        .create_invite(&general, &NewInvite::default(), &click())
        .await
        .unwrap();
    let tss_stoat::model::Invite::Server { code, .. } = invite else {
        panic!("server invite")
    };
    let InvitePreview::Server {
        server_name,
        member_count,
        ..
    } = pair.bob.fetch_invite(&code).await.unwrap()
    else {
        panic!("server invite")
    };
    assert_eq!((server_name.as_str(), member_count), ("Club", 1));
    let JoinedInvite::Server { server, channels } =
        pair.bob.join_invite(&code, &click()).await.unwrap()
    else {
        panic!("server invite")
    };
    assert_eq!((channels.len(), &server.id), (1, &created.server.id));
    assert_eq!(
        pair.alice
            .fetch_server_invites(&server.id)
            .await
            .unwrap()
            .len(),
        1
    );
    pair.alice.delete_invite(&code, &click()).await.unwrap();
    assert!(pair.bob.fetch_invite(&code).await.is_err());
    Community {
        pair,
        server: server.id,
        general,
    }
}

async fn image(client: &Client, tag: FileTag) -> FileId {
    let upload = Upload {
        name: "image.png".into(),
        bytes: PNG.into(),
    };
    client
        .upload_file(&tag, &upload, None, &click())
        .await
        .unwrap()
}

#[tokio::test]
async fn server_is_edited_and_left() {
    let Community {
        pair,
        server,
        general,
    } = community().await;
    let categories = vec![Category {
        id: "c1".into(),
        title: "Main".into(),
        channels: vec![general.clone()],
    }];
    let edit = ServerEdit {
        name: Some("Circle".into()),
        description: Some("About".into()),
        icon: Some(image(&pair.alice, FileTag::Icons).await),
        categories: Some(categories.clone()),
        ..ServerEdit::default()
    };
    let edited = pair
        .alice
        .edit_server(&server, &edit, &click())
        .await
        .unwrap();
    assert_eq!(
        (edited.name.as_str(), &edited.categories),
        ("Circle", &categories)
    );
    assert!(edited.icon.is_some());
    let remove = ServerEdit {
        remove: vec![FieldsServer::Icon, FieldsServer::Description],
        ..ServerEdit::default()
    };
    let edited = pair
        .alice
        .edit_server(&server, &remove, &click())
        .await
        .unwrap();
    assert_eq!((edited.icon, edited.description), (None, None));

    let fetched = pair.bob.fetch_server(&server).await.unwrap();
    assert_eq!(
        (fetched.channels.len(), &fetched.server.channels),
        (1, &vec![general])
    );
    let refused = pair.bob.edit_server(&server, &remove, &click()).await;
    assert!(
        matches!(refused, Err(Error::Api { kind: ApiErrorKind::MissingPermission(name), .. }) if name == "ManageServer")
    );

    pair.bob
        .delete_or_leave_server(&server, false, None, &click())
        .await
        .unwrap();
    assert!(pair.bob.fetch_server(&server).await.is_err());
    pair.alice
        .delete_or_leave_server(&server, false, None, &click())
        .await
        .unwrap();
    assert!(pair.alice.fetch_server(&server).await.is_err());
    pair.mock.assert_no_violation();
}

/// The real server writes the field `channels` twice: identifiers, then objects.
#[tokio::test]
async fn doubled_channels_field_is_read() {
    let Community {
        pair,
        server,
        general,
    } = community().await;
    let body = format!(
        r#"{{"_id":"{server}","owner":"{server}","name":"Club","default_permissions":0,"channels":["{general}"],
        "channels":[{{"channel_type":"TextChannel","_id":"{general}","server":"{server}","name":"General"}}]}}"#
    );
    pair.mock
        .fail_next("GET /servers/{target}", tss_mock::Fault::Body(body));
    let fetched = pair.alice.fetch_server(&server).await.unwrap();
    assert_eq!(
        (fetched.channels[0].id(), &fetched.server.channels),
        (&general, &vec![general.clone()])
    );
}

#[tokio::test]
async fn channels_are_managed() {
    let Community { pair, server, .. } = community().await;
    let mut bob = Live::connect(&pair.bob).await;
    let new = NewChannel {
        kind: ChannelKind::Text,
        name: "news".into(),
        ..NewChannel::default()
    };
    let channel = pair
        .alice
        .create_server_channel(&server, &new, &click())
        .await
        .unwrap()
        .id()
        .clone();
    bob.state_until(|state| state.channel(&channel).is_some())
        .await;
    assert!(
        bob.state
            .server(&server)
            .unwrap()
            .channels
            .contains(&channel)
    );

    let edit = ChannelEdit {
        description: Some("d".into()),
        slowmode: Some(5),
        ..ChannelEdit::default()
    };
    pair.alice
        .edit_channel(&channel, &edit, &click())
        .await
        .unwrap();
    let is_slow = |channel: Option<&Channel>| matches!(channel, Some(Channel::TextChannel(c)) if c.slowmode == Some(5));
    bob.state_until(|state| is_slow(state.channel(&channel)))
        .await;
    let edit = ChannelEdit {
        remove: vec![FieldsChannel::Slowmode],
        ..ChannelEdit::default()
    };
    let edited = pair
        .alice
        .edit_channel(&channel, &edit, &click())
        .await
        .unwrap();
    assert!(!is_slow(Some(&edited)));

    pair.alice
        .set_channel_notifications(&channel, &NotificationPreference::Mentions, &click())
        .await
        .unwrap();
    pair.alice
        .set_server_notifications(&server, &NotificationPreference::None, &click())
        .await
        .unwrap();
    assert_eq!(
        pair.alice
            .fetch_channel_notifications(&channel)
            .await
            .unwrap(),
        NotificationPreference::Mentions
    );
    assert_eq!(
        pair.alice
            .fetch_server_notifications(&server)
            .await
            .unwrap(),
        NotificationPreference::None
    );
    let alice = Live::connect(&pair.alice).await;
    assert_eq!(
        alice.state.notifications(&channel),
        Some(&NotificationPreference::Mentions)
    );

    pair.alice
        .send_message(&channel, &text_message("news"), &click())
        .await
        .unwrap();
    bob.state_until(|state| state.is_unread(&channel)).await;
    pair.bob.ack_server(&server, &click()).await.unwrap();
    bob.state_until(|state| !state.is_unread(&channel)).await;

    pair.alice
        .delete_channel(&channel, false, &click())
        .await
        .unwrap();
    bob.state_until(|state| state.channel(&channel).is_none())
        .await;
    assert!(
        !bob.state
            .server(&server)
            .unwrap()
            .channels
            .contains(&channel)
    );
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn roles_and_permissions_match_the_server() {
    let Community {
        pair,
        server,
        general,
    } = community().await;
    let mut bob = Live::connect(&pair.bob).await;
    let bob_id = id(&pair.bob_user.id);
    let now = SystemTime::now();
    let may_write = |state: &tss_stoat::state::StoatState| {
        state
            .channel_permissions(&general, now)
            .contains(Permissions::SEND_MESSAGE)
    };
    assert!(may_write(&bob.state));

    // Everyone loses the right to write, then a role gives it back.
    let bits = Permissions::SEND_MESSAGE.bits();
    let muted = DefaultPermissions::ServerChannel {
        permissions: Override {
            allow: 0,
            deny: bits,
        },
    };
    pair.alice
        .set_channel_default_permissions(&general, muted, &click())
        .await
        .unwrap();
    bob.state_until(|state| !may_write(state)).await;
    let refused = pair
        .bob
        .send_message(&general, &text_message("x"), &click())
        .await;
    assert!(matches!(
        refused,
        Err(Error::Api {
            kind: ApiErrorKind::MissingPermission(_),
            ..
        })
    ));

    let low = pair
        .alice
        .create_role(&server, "Member", &click())
        .await
        .unwrap()
        .id;
    let high = pair
        .alice
        .create_role(&server, "Writer", &click())
        .await
        .unwrap()
        .id;
    let allow = Override {
        allow: bits,
        deny: 0,
    };
    pair.alice
        .set_channel_role_permissions(&general, &high, allow, &click())
        .await
        .unwrap();
    let ranked = pair
        .alice
        .edit_role_ranks(&server, &[high.clone(), low.clone()], &click())
        .await
        .unwrap();
    assert_eq!((ranked.roles[&high].rank, ranked.roles[&low].rank), (0, 1));
    let edit = MemberEdit {
        roles: Some(vec![low.clone(), high.clone()]),
        ..MemberEdit::default()
    };
    pair.alice
        .edit_member(&server, &bob_id, &edit, &click())
        .await
        .unwrap();
    bob.state_until(may_write).await;
    pair.bob
        .send_message(&general, &text_message("x"), &click())
        .await
        .unwrap();
    assert_eq!(bob.state.member_rank(&server, &bob_id), Some(0));
    assert!(!bob.state.outranks(&server, pair.alice.user_id()));

    let edit = RoleEdit {
        name: Some("Author".into()),
        colour: Some("#ff0000".into()),
        ..RoleEdit::default()
    };
    assert_eq!(
        pair.alice
            .edit_role(&server, &high, &edit, &click())
            .await
            .unwrap()
            .name,
        "Author"
    );
    let edit = RoleEdit {
        remove: vec![FieldsRole::Colour],
        ..RoleEdit::default()
    };
    assert_eq!(
        pair.alice
            .edit_role(&server, &high, &edit, &click())
            .await
            .unwrap()
            .colour,
        None
    );
    let kick = Override {
        allow: Permissions::KICK_MEMBERS.bits(),
        deny: 0,
    };
    pair.alice
        .set_server_role_permissions(&server, &low, kick, &click())
        .await
        .unwrap();
    bob.state_until(|state| {
        state
            .server_permissions(&server, now)
            .contains(Permissions::KICK_MEMBERS)
    })
    .await;
    pair.alice
        .set_server_default_permissions(&server, 0, &click())
        .await
        .unwrap();
    // Without the right to see the channel, no other right remains.
    bob.state_until(|state| state.channel_permissions(&general, now) == Permissions::NONE)
        .await;

    pair.alice
        .delete_role(&server, &high, &click())
        .await
        .unwrap();
    assert!(pair.alice.fetch_role(&server, &high).await.is_err());
    assert_eq!(
        pair.alice.fetch_role(&server, &low).await.unwrap().name,
        "Member"
    );
    assert_eq!(
        pair.alice
            .fetch_member(&server, &bob_id)
            .await
            .unwrap()
            .roles,
        [low]
    );
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn members_are_moderated_with_a_reason() {
    let Community {
        pair,
        server,
        general,
    } = community().await;
    let mut alice = Live::connect(&pair.alice).await;
    let bob_id = id(&pair.bob_user.id);
    let members = pair.alice.fetch_members(&server, false).await.unwrap();
    assert_eq!((members.members.len(), members.users.len()), (2, 2));
    alice.state.add_members(members.members);
    assert!(alice.state.outranks(&server, &bob_id));

    let click = click();
    let action = ServerAction {
        action: &click,
        reason: Some("spam répété"),
    };
    let end = SystemTime::now() + Duration::from_secs(60);
    let edit = MemberEdit {
        nickname: Some("Bobby".into()),
        timeout: Some(time::OffsetDateTime::from(end).into()),
        ..MemberEdit::default()
    };
    pair.alice
        .edit_member(&server, &bob_id, &edit, action)
        .await
        .unwrap();
    assert!(
        pair.bob
            .send_message(&general, &text_message("x"), &click)
            .await
            .is_err()
    );
    let edit = MemberEdit {
        remove: vec![FieldsMember::Timeout, FieldsMember::Nickname],
        ..MemberEdit::default()
    };
    let member = pair
        .alice
        .edit_member(&server, &bob_id, &edit, action)
        .await
        .unwrap();
    assert_eq!((member.timeout, member.nickname), (None, None));
    assert!(
        pair.bob
            .kick_member(&server, pair.alice.user_id(), &click)
            .await
            .is_err()
    );

    let first = pair
        .bob
        .send_message(&general, &text_message("ad"), &click)
        .await
        .unwrap()
        .id;
    let second = pair
        .bob
        .send_message(&general, &text_message("keep"), &click)
        .await
        .unwrap()
        .id;
    pair.alice
        .pin_message(&general, &second, action)
        .await
        .unwrap();
    let pinned = SearchQuery {
        query: None,
        pinned: Some(true),
        before: None,
        after: None,
        sort: Sort::Latest,
    };
    assert_eq!(
        pair.alice
            .search_messages(&general, &pinned)
            .await
            .unwrap()
            .messages[0]
            .id,
        second
    );
    pair.alice
        .unpin_message(&general, &second, action)
        .await
        .unwrap();
    let wave = tss_stoat::EmojiRef::parse("👋").unwrap();
    pair.bob
        .add_reaction(&general, &second, &wave, &click)
        .await
        .unwrap();
    pair.alice
        .clear_reactions(&general, &second, &click)
        .await
        .unwrap();
    assert!(
        pair.alice
            .fetch_message(&general, &second)
            .await
            .unwrap()
            .reactions
            .is_empty()
    );
    pair.alice
        .bulk_delete_messages(&general, &[first, second.clone()], action)
        .await
        .unwrap();
    assert!(pair.alice.fetch_message(&general, &second).await.is_err());

    pair.alice
        .kick_member(&server, &bob_id, action)
        .await
        .unwrap();
    alice
        .state_until(|state| state.member(&server, &bob_id).is_none())
        .await;
    let ban = pair
        .alice
        .ban_member(
            &server,
            &bob_id,
            Some("spam"),
            DeleteMessages::Last(3600),
            &click,
        )
        .await
        .unwrap();
    assert_eq!(ban.reason.unwrap().as_str(), "spam");
    assert_eq!(pair.alice.fetch_bans(&server).await.unwrap().bans.len(), 1);
    pair.alice
        .unban_member(&server, &bob_id, action)
        .await
        .unwrap();

    let query = AuditLogQuery {
        user: Some(pair.alice.user_id().clone()),
        limit: Some(100),
        ..AuditLogQuery::default()
    };
    let log = pair.alice.fetch_audit_logs(&server, &query).await.unwrap();
    let entry = log
        .audit_logs
        .iter()
        .find(|entry| entry.action.kind == "MemberKick")
        .unwrap();
    assert_eq!(entry.reason.as_ref().unwrap().as_str(), "spam répété");
    assert_eq!(entry.target.as_ref(), Some(&bob_id));
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn emojis_and_webhooks() {
    let Community {
        pair,
        server,
        general,
    } = community().await;
    let mut bob = Live::connect(&pair.bob).await;
    let file = image(&pair.alice, FileTag::Emojis).await;
    let emoji: Emoji = pair
        .alice
        .create_emoji(&file, &server, "stoat", &click())
        .await
        .unwrap();
    bob.state_until(|state| state.emoji(&emoji.id).is_some())
        .await;
    pair.alice
        .edit_emoji(&emoji.id, "weasel", &click())
        .await
        .unwrap();
    bob.state_until(|state| {
        state
            .emoji(&emoji.id)
            .is_some_and(|emoji| emoji.name == "weasel")
    })
    .await;
    assert_eq!(
        pair.bob.fetch_emoji(&emoji.id).await.unwrap().name,
        "weasel"
    );
    assert_eq!(
        pair.bob.fetch_server_emojis(&server).await.unwrap().len(),
        1
    );
    assert!(
        pair.alice
            .edit_emoji(&emoji.id, "Bad Name", &click())
            .await
            .is_err()
    );
    pair.alice.delete_emoji(&emoji.id, &click()).await.unwrap();
    bob.state_until(|state| state.emoji(&emoji.id).is_none())
        .await;

    let hook = pair
        .alice
        .create_webhook(&general, "Builds", &click())
        .await
        .unwrap();
    let avatar = image(&pair.alice, FileTag::Avatars).await;
    let edit = WebhookEdit {
        name: Some("CI".into()),
        avatar: Some(avatar.clone()),
    };
    let edited = pair
        .alice
        .edit_webhook(&hook.id, &edit, &click())
        .await
        .unwrap();
    assert_eq!(
        (edited.name.as_str(), edited.avatar.as_ref()),
        ("CI", Some(&avatar))
    );
    assert_eq!(
        pair.alice.fetch_webhook(&hook.id).await.unwrap().avatar,
        Some(avatar)
    );
    assert_eq!(pair.alice.fetch_webhooks(&general).await.unwrap().len(), 1);
    pair.alice.delete_webhook(&hook.id, &click()).await.unwrap();
    assert!(
        pair.alice
            .fetch_webhooks(&general)
            .await
            .unwrap()
            .is_empty()
    );
    pair.mock.assert_no_violation();
}
