use tss_mock::Hostility;
use tss_stoat::events::ServerEvent;
use tss_stoat::gateway::GatewayEvent;
use tss_stoat::model::Message;
use tss_stoat::{Error, MessageQuery};

use crate::{Live, click, connector, id, pair, text_message};

const STRANGER: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

async fn next_messages(live: &mut Live, count: usize) -> Vec<Message> {
    let mut messages = Vec::new();
    while messages.len() < count {
        let event = live
            .until(|event, _| matches!(event, GatewayEvent::Event(ServerEvent::Message(_))))
            .await;
        if let GatewayEvent::Event(ServerEvent::Message(message)) = event {
            messages.push(*message);
        }
    }
    messages
}

#[tokio::test]
async fn i6_forged_authors_and_channels_are_refused() {
    let pair = pair().await;
    let message = pair
        .alice
        .send_message(&pair.dm, &text_message("x"), &click())
        .await
        .unwrap();

    pair.mock.set_hostility(Hostility {
        forge_author: Some(STRANGER.into()),
        ..Hostility::default()
    });
    let sent = pair
        .alice
        .send_message(&pair.dm, &text_message("y"), &click())
        .await;
    assert!(matches!(sent, Err(Error::InvalidResponse(_))));

    pair.mock.set_hostility(Hostility {
        forge_channel: Some(STRANGER.into()),
        ..Hostility::default()
    });
    let page = pair
        .alice
        .fetch_messages(&pair.dm, &MessageQuery::Latest)
        .await
        .unwrap();
    assert_eq!((page.messages.len(), page.rejected), (0, 2));
    assert!(matches!(
        pair.alice.fetch_message(&pair.dm, &message.id).await,
        Err(Error::InvalidResponse(_))
    ));
}

#[tokio::test]
async fn i6_catch_up_ends_when_the_server_repeats_a_page() {
    let pair = pair().await;
    let first = pair.mock.post(pair.dm.as_str(), &pair.bob_user.id, "first");
    for n in 0..120 {
        pair.mock
            .post(pair.dm.as_str(), &pair.bob_user.id, &format!("m{n}"));
    }
    // Every message gets the same old identifier: the position of the client can never advance.
    let page: Vec<_> = (0..100)
        .map(|_| serde_json::json!({ "_id": first, "channel": pair.dm.as_str(), "author": pair.bob_user.id }))
        .collect();
    pair.mock.fail_next(
        "GET /channels/{target}/messages",
        tss_mock::Fault::Body(serde_json::json!(page).to_string()),
    );
    let missed = pair
        .alice
        .catch_up(&pair.dm, &id(&first), 1_000)
        .await
        .unwrap();
    assert_eq!((missed.messages.len(), missed.rejected), (0, 100));
    assert_eq!(
        pair.alice
            .catch_up(&pair.dm, &id(&first), 1_000)
            .await
            .unwrap()
            .messages
            .len(),
        120
    );
}

#[tokio::test]
async fn i6_replayed_and_reordered_events_are_visible_to_the_caller() {
    let pair = pair().await;
    let mut bob = Live::connect(&pair.bob).await;
    pair.mock.set_hostility(Hostility {
        replay: true,
        ..Hostility::default()
    });
    let sent = pair
        .alice
        .send_message(&pair.dm, &text_message("a"), &click())
        .await
        .unwrap();
    let received = next_messages(&mut bob, 2).await;
    assert!(received.iter().all(|message| message.id == sent.id));

    pair.mock.set_hostility(Hostility {
        reorder: true,
        ..Hostility::default()
    });
    let older = pair
        .alice
        .send_message(&pair.dm, &text_message("b"), &click())
        .await
        .unwrap();
    let newer = pair
        .alice
        .send_message(&pair.dm, &text_message("c"), &click())
        .await
        .unwrap();
    let received = next_messages(&mut bob, 2).await;
    assert_eq!((&received[0].id, &received[1].id), (&newer.id, &older.id));
    // The late message does not move the last message back.
    assert_eq!(
        bob.state.channel(&pair.dm).unwrap().last_message_id(),
        Some(&newer.id)
    );
}

#[tokio::test]
async fn i6_dropped_events_are_found_in_the_history() {
    let pair = pair().await;
    let start = pair
        .alice
        .send_message(&pair.dm, &text_message("start"), &click())
        .await
        .unwrap();
    pair.mock.set_hostility(Hostility {
        drop: true,
        ..Hostility::default()
    });
    let hidden = pair
        .alice
        .send_message(&pair.dm, &text_message("hidden"), &click())
        .await
        .unwrap();
    let read = pair.bob.catch_up(&pair.dm, &start.id, 100).await.unwrap();
    assert_eq!(
        read.messages.last().map(|message| &message.id),
        Some(&hidden.id)
    );
}

#[tokio::test]
async fn i6_giant_answers_are_cut() {
    let pair = pair().await;
    pair.mock.set_hostility(Hostility {
        giant_answers: Some(200_000_000),
        ..Hostility::default()
    });
    let config = tss_stoat::ClientConfig {
        max_response_bytes: 1_000_000,
        ..crate::fast_client()
    };
    let api = tss_stoat::ApiUrl::parse(&pair.mock.url()).unwrap();
    let result = tss_stoat::Connector::discover(api, config).await;
    assert!(matches!(
        result,
        Err(Error::ResponseTooLarge { limit: 1_000_000 })
    ));
}

#[tokio::test]
async fn i6_an_added_member_is_visible() {
    let pair = pair().await;
    let bob = id(&pair.bob_user.id);
    let group = tss_stoat::NewGroup {
        name: "Team".into(),
        description: None,
        users: vec![bob],
    };
    let group = pair
        .alice
        .create_group(&group, &click())
        .await
        .unwrap()
        .id()
        .clone();
    pair.mock.set_hostility(Hostility {
        ghost_member: Some(STRANGER.into()),
        ..Hostility::default()
    });
    let channel = pair.alice.fetch_channel(&group).await.unwrap();
    assert!(channel.recipients().contains(&id(STRANGER)));
}

#[tokio::test]
async fn i7_errors_and_debug_output_hide_the_content() {
    let pair = pair().await;
    let message = pair
        .alice
        .send_message(&pair.dm, &text_message("very secret text"), &click())
        .await
        .unwrap();
    let body = r#"{"_id":"very secret text","type":"very secret text"}"#;
    pair.mock
        .fail_next("GET /users/@me", tss_mock::Fault::Body(body.into()));
    let error = pair.alice.fetch_self().await.unwrap_err();
    let refused = connector(&pair.mock)
        .await
        .resume("very secret text\n".into())
        .await
        .unwrap_err();
    for output in [
        format!("{message:?}"),
        format!("{error:?} {error}"),
        format!("{refused:?}"),
        format!("{:?}", pair.alice),
    ] {
        assert!(!output.contains("secret"), "{output}");
    }
}
