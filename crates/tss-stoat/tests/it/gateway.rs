use secrecy::SecretString;
use serde_json::json;
use tss_mock::Hostility;
use tss_stoat::events::ServerEvent;
use tss_stoat::gateway::{GatewayEvent, StopReason};
use tss_stoat::model::{Presence, UserStatus};
use tss_stoat::{NewGroup, ProfileEdit};

use crate::{Live, click, connector, fast_gateway, id, pair, recipients, text_message};

#[tokio::test]
async fn first_state_and_live_changes() {
    let pair = pair().await;
    let bob_id = id(&pair.bob_user.id);
    pair.alice
        .send_message(&pair.dm, &text_message("x"), &click())
        .await
        .unwrap();
    let mut alice = Live::connect(&pair.alice).await;
    assert_eq!(
        alice.state.user(alice.state.me()).unwrap().username,
        "alice"
    );
    assert!(alice.state.channel(&pair.dm).is_some());
    assert!(!alice.state.user(&bob_id).unwrap().online);

    let _bob = Live::connect(&pair.bob).await;
    alice
        .state_until(|state| state.user(&bob_id).unwrap().online)
        .await;
    let status = UserStatus {
        text: Some("away".into()),
        presence: Some(Presence::Idle),
    };
    pair.bob
        .edit_self(
            &ProfileEdit {
                status: Some(status.clone()),
                ..ProfileEdit::default()
            },
            &click(),
        )
        .await
        .unwrap();
    alice
        .state_until(|state| state.user(&bob_id).unwrap().status.as_ref() == Some(&status))
        .await;

    let group = NewGroup {
        name: "Team".into(),
        description: None,
        users: vec![bob_id],
    };
    let group = pair.bob_group(&group).await;
    alice
        .state_until(|state| recipients(state, &group) == 2)
        .await;
    pair.bob
        .delete_channel(&group, false, &click())
        .await
        .unwrap();
    alice
        .state_until(|state| recipients(state, &group) == 1)
        .await;
    pair.mock.assert_no_violation();
}

impl crate::Pair {
    async fn bob_group(&self, group: &NewGroup) -> tss_stoat::Id {
        self.alice
            .create_group(group, &click())
            .await
            .unwrap()
            .id()
            .clone()
    }
}

#[tokio::test]
async fn typing_is_shown_to_the_others() {
    let pair = pair().await;
    let (mut alice, bob) = (
        Live::connect(&pair.alice).await,
        Live::connect(&pair.bob).await,
    );
    bob.gateway.commands().begin_typing(&pair.dm, &click());
    let bob_id = id(&pair.bob_user.id);
    alice
        .until(|event, _| matches!(event, GatewayEvent::Event(ServerEvent::ChannelStartTyping { user, .. }) if *user == bob_id))
        .await;
    bob.gateway.commands().end_typing(&pair.dm, &click());
    alice
        .until(|event, _| {
            matches!(
                event,
                GatewayEvent::Event(ServerEvent::ChannelStopTyping { .. })
            )
        })
        .await;
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn reconnects_and_reads_what_it_missed() {
    let pair = pair().await;
    let first = pair.mock.post(pair.dm.as_str(), &pair.bob_user.id, "seen");
    let mut alice = Live::connect(&pair.alice).await;
    pair.mock.cut_connections();
    alice
        .until(|event, _| matches!(event, GatewayEvent::Disconnected { .. }))
        .await;
    let missed = pair
        .mock
        .post(pair.dm.as_str(), &pair.bob_user.id, "missed");
    alice
        .until(|event, _| matches!(event, GatewayEvent::Ready(_)))
        .await;
    assert_eq!(
        alice.state.channel(&pair.dm).unwrap().last_message_id(),
        Some(&id(&missed))
    );
    let read = pair
        .alice
        .catch_up(&pair.dm, &id(&first), 100)
        .await
        .unwrap();
    assert_eq!(read.messages.len(), 1);
    assert_eq!(read.messages[0].id, id(&missed));
}

#[tokio::test]
async fn silence_is_a_broken_connection() {
    let pair = pair().await;
    let mut alice = Live::connect(&pair.alice).await;
    // The server tells the user that they are online.
    alice
        .until(|event, _| matches!(event, GatewayEvent::Event(ServerEvent::UserUpdate { .. })))
        .await;
    // A quiet connection with answers to the pings stays open.
    let quiet =
        tokio::time::timeout(std::time::Duration::from_millis(500), alice.gateway.next()).await;
    assert!(quiet.is_err(), "{quiet:?}");
    pair.mock.set_hostility(Hostility {
        silent: true,
        ..Hostility::default()
    });
    alice
        .until(|event, _| matches!(event, GatewayEvent::Disconnected { .. }))
        .await;
    pair.mock.set_hostility(Hostility::default());
    alice
        .until(|event, _| matches!(event, GatewayEvent::Ready(_)))
        .await;
}

#[tokio::test]
async fn end_of_the_session_stops_the_connection() {
    let pair = pair().await;
    let mut alice = Live::connect(&pair.alice).await;
    pair.alice.logout(&click()).await.unwrap();
    alice
        .until(|event, _| *event == GatewayEvent::Stopped(StopReason::SessionEnded))
        .await;
    assert_eq!(alice.gateway.next().await, None);

    // A token that the server refuses does not cause a new try.
    let mut refused = pair.alice.connect_events(fast_gateway()).unwrap();
    assert_eq!(
        refused.next().await,
        Some(GatewayEvent::Stopped(StopReason::SessionEnded))
    );
}

#[tokio::test]
async fn dropping_the_gateway_closes_the_connection() {
    let pair = pair().await;
    let alice = Live::connect(&pair.alice).await;
    assert_eq!(pair.mock.connection_count(), 1);
    drop(alice);
    for _ in 0..100 {
        if pair.mock.connection_count() == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the connection is still open");
}

#[tokio::test]
async fn i2_the_token_is_never_in_an_address() {
    let pair = pair().await;
    let token = pair.mock.create_session(&pair.alice_user);
    let client = connector(&pair.mock)
        .await
        .resume(SecretString::from(token.clone()))
        .await
        .unwrap();
    let _live = Live::connect(&client).await;
    client
        .fetch_messages(&pair.dm, &tss_stoat::MessageQuery::Latest)
        .await
        .unwrap();
    client
        .media()
        .proxied("https://example.org/a.png", 10_000)
        .await
        .unwrap();
    assert!(!pair.mock.has_received(token.as_bytes()));
    // The simulated server refuses unknown address parameters and tokens on downloads.
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn i6_arbitrary_events_do_not_stop_the_client() {
    let pair = pair().await;
    let mut alice = Live::connect(&pair.alice).await;
    let stranger = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
    for event in [
        json!(null),
        json!([1, 2]),
        json!({ "type": 5 }),
        json!({ "type": "Message", "_id": "x" }),
        json!({ "type": "Message", "_id": stranger, "channel": stranger, "author": stranger }),
        json!({ "type": "ChannelUpdate", "id": stranger, "data": { "name": "x" } }),
        json!({ "type": "ServerRoleUpdate", "id": stranger, "role_id": stranger, "data": {} }),
        json!({ "type": "ChannelCreate", "channel_type": "TextChannel", "_id": stranger, "server": stranger, "name": "x" }),
        json!({ "type": "ServerMemberJoin", "id": stranger, "member": { "_id": { "server": stranger, "user": stranger }, "joined_at": "x" } }),
    ] {
        pair.mock.send_event(&pair.alice_user, &event);
    }
    pair.mock.send_event(
        &pair.alice_user,
        &json!({ "type": "ChannelDelete", "id": pair.dm.as_str() }),
    );
    alice
        .state_until(|state| state.channel(&pair.dm).is_none())
        .await;
    assert!(alice.state.channel(&id(stranger)).is_none());
}
