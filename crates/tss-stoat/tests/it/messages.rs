use tss_mock::Fault;
use tss_stoat::{
    ApiErrorKind, Delivery, EmojiRef, Error, Id, MessageQuery, Reply, SearchQuery, Sort,
};

use crate::{Live, Pair, click, id, pair, text_message};

const SEND: &str = "POST /channels/{target}/messages";

fn contents(messages: &[tss_stoat::model::Message]) -> Vec<&str> {
    messages
        .iter()
        .filter_map(|message| message.content.as_ref())
        .map(|content| content.as_str())
        .collect()
}

fn fill(pair: &Pair, count: usize) -> Vec<Id> {
    (0..count)
        .map(|n| {
            id(&pair
                .mock
                .post(pair.dm.as_str(), &pair.bob_user.id, &format!("m{n}")))
        })
        .collect()
}

#[tokio::test]
async fn plain_message_arrives_at_the_other_side() {
    let pair = pair().await;
    let mut bob = Live::connect(&pair.bob).await;
    let sent = pair
        .alice
        .send_message(&pair.dm, &text_message("bonjour"), &click())
        .await
        .unwrap();
    assert_eq!(&sent.author, pair.alice.user_id());
    let (dm, sent_id) = (pair.dm.clone(), sent.id.clone());
    bob.state_until(|state| {
        state
            .channel(&dm)
            .and_then(|channel| channel.last_message_id())
            == Some(&sent_id)
    })
    .await;
    assert!(bob.state.is_unread(&dm));
    let read = pair.bob.fetch_message(&dm, &sent_id).await.unwrap();
    assert_eq!(read.content.unwrap().as_str(), "bonjour");

    pair.bob.ack_message(&dm, &sent_id, &click()).await.unwrap();
    bob.state_until(|state| !state.is_unread(&dm)).await;
    assert_eq!(
        pair.bob.fetch_unreads().await.unwrap()[0].last_id.as_ref(),
        Some(&sent_id)
    );
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn replies_mentions_edits_and_deletions() {
    let pair = pair().await;
    let mut bob = Live::connect(&pair.bob).await;
    let first = pair
        .bob
        .send_message(&pair.dm, &text_message("question"), &click())
        .await
        .unwrap();
    let mut answer = text_message("answer");
    answer.replies = vec![Reply {
        id: first.id.clone(),
        mention: true,
        fail_if_not_exists: true,
    }];
    let answer = pair
        .alice
        .send_message(&pair.dm, &answer, &click())
        .await
        .unwrap();
    assert_eq!(answer.replies, std::slice::from_ref(&first.id));
    let dm = pair.dm.clone();
    bob.state_until(|state| {
        state
            .unread(&dm)
            .is_some_and(|unread| unread.mentions.contains(&answer.id))
    })
    .await;

    let edited = pair
        .alice
        .edit_message(&dm, &answer.id, &"better answer".into(), &click())
        .await
        .unwrap();
    assert!(edited.edited.is_some());
    assert_eq!(edited.content.unwrap().as_str(), "better answer");
    let refused = pair
        .bob
        .edit_message(&dm, &answer.id, &"stolen".into(), &click())
        .await;
    assert!(matches!(refused, Err(Error::Api { status: 403, .. })));

    pair.alice
        .delete_message(&dm, &answer.id, &click())
        .await
        .unwrap();
    bob.state_until(|state| {
        state
            .unread(&dm)
            .is_some_and(|unread| unread.mentions.is_empty())
    })
    .await;
    let gone = pair.alice.fetch_message(&dm, &answer.id).await;
    assert!(matches!(
        gone,
        Err(Error::Api {
            status: 404,
            kind: ApiErrorKind::NotFound
        })
    ));

    // The original is gone: the reply fails, or loses its link, as the user chose.
    let mut lost = text_message("late");
    lost.replies = vec![Reply {
        id: answer.id.clone(),
        mention: false,
        fail_if_not_exists: true,
    }];
    assert!(pair.alice.send_message(&dm, &lost, &click()).await.is_err());
    lost.nonce = tss_stoat::Nonce::random().unwrap();
    lost.replies[0].fail_if_not_exists = false;
    assert!(
        pair.alice
            .send_message(&dm, &lost, &click())
            .await
            .unwrap()
            .replies
            .is_empty()
    );
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn reactions_and_pins() {
    let pair = pair().await;
    let message = pair
        .alice
        .send_message(&pair.dm, &text_message("hi"), &click())
        .await
        .unwrap()
        .id;
    let thumb = EmojiRef::parse("👍").unwrap();
    pair.bob
        .add_reaction(&pair.dm, &message, &thumb, &click())
        .await
        .unwrap();
    pair.alice
        .add_reaction(&pair.dm, &message, &thumb, &click())
        .await
        .unwrap();
    let read = pair.alice.fetch_message(&pair.dm, &message).await.unwrap();
    assert_eq!(read.reactions[&thumb].len(), 2);
    pair.bob
        .remove_reaction(&pair.dm, &message, &thumb, &click())
        .await
        .unwrap();
    let read = pair.alice.fetch_message(&pair.dm, &message).await.unwrap();
    assert_eq!(
        read.reactions[&thumb],
        std::slice::from_ref(pair.alice.user_id())
    );
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn history_is_read_in_pages() {
    let pair = pair().await;
    let ids = fill(&pair, 250);
    let latest = pair
        .alice
        .fetch_messages(&pair.dm, &MessageQuery::Latest)
        .await
        .unwrap();
    assert_eq!(
        (latest.messages.len(), &latest.messages[0].id),
        (100, &ids[249])
    );
    assert_eq!(latest.users.len(), 1);
    let older = pair
        .alice
        .fetch_messages(&pair.dm, &MessageQuery::Before(ids[150].clone()))
        .await
        .unwrap();
    assert_eq!(
        (older.messages.len(), &older.messages[0].id),
        (100, &ids[149])
    );
    let around = pair
        .alice
        .fetch_messages(&pair.dm, &MessageQuery::Nearby(ids[100].clone()))
        .await
        .unwrap();
    assert!(around.messages.iter().any(|message| message.id == ids[100]));

    let missed = pair.alice.catch_up(&pair.dm, &ids[9], 1_000).await.unwrap();
    assert_eq!(
        missed
            .messages
            .iter()
            .map(|message| &message.id)
            .collect::<Vec<_>>(),
        ids[10..].iter().collect::<Vec<_>>()
    );
    assert!(!missed.more && missed.rejected == 0);
    let part = pair.alice.catch_up(&pair.dm, &ids[9], 100).await.unwrap();
    assert!(part.more && part.messages.len() == 100);
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn search_finds_plain_text() {
    let pair = pair().await;
    fill(&pair, 12);
    let query = |text: &str| SearchQuery {
        query: Some(text.into()),
        pinned: None,
        before: None,
        after: None,
        sort: Sort::Oldest,
    };
    let found = pair
        .alice
        .search_messages(&pair.dm, &query("M1"))
        .await
        .unwrap();
    assert_eq!(contents(&found.messages), ["m1", "m10", "m11"]);
    assert!(
        pair.alice
            .search_messages(&pair.dm, &query(""))
            .await
            .is_err()
    );
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn i8_a_lost_answer_is_found_by_its_nonce() {
    let pair = pair().await;
    let before = fill(&pair, 3).pop().unwrap();
    let message = text_message("once only");

    pair.mock.fail_next(SEND, Fault::LostAnswer);
    let error = pair
        .alice
        .send_message(&pair.dm, &message, &click())
        .await
        .unwrap_err();
    assert_eq!(error.delivery(), Delivery::Unknown);
    let found = pair
        .alice
        .find_by_nonce(&pair.dm, &message.nonce, Some(&before))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.content.as_ref().unwrap().as_str(), "once only");
    assert_eq!(
        pair.alice
            .find_by_nonce(&pair.dm, &message.nonce, None)
            .await
            .unwrap(),
        Some(found)
    );
    // The client did not send the message twice by itself.
    let sends = pair
        .mock
        .records()
        .into_iter()
        .filter(|record| record.operation == SEND)
        .count();
    assert_eq!(sends, 1);

    pair.mock.fail_next(SEND, Fault::LostRequest);
    let lost = text_message("never arrived");
    assert_eq!(
        pair.alice
            .send_message(&pair.dm, &lost, &click())
            .await
            .unwrap_err()
            .delivery(),
        Delivery::Unknown
    );
    assert_eq!(
        pair.alice
            .find_by_nonce(&pair.dm, &lost.nonce, Some(&before))
            .await
            .unwrap(),
        None
    );
    // The second try carries the same bytes.
    pair.alice
        .send_message(&pair.dm, &lost, &click())
        .await
        .unwrap();
    let sent: Vec<_> = pair
        .mock
        .records()
        .into_iter()
        .filter(|record| record.operation == SEND)
        .collect();
    assert_eq!(sent[1].body, sent[2].body);
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn limits_are_checked_before_the_network() {
    let pair = pair().await;
    // The server counts bytes: 1 001 times 2 bytes is too long, although it is 1 001 characters.
    for content in ["", &"é".repeat(1_001)] {
        let error = pair
            .alice
            .send_message(&pair.dm, &text_message(content), &click())
            .await
            .unwrap_err();
        assert!(matches!(error, Error::InvalidRequest(_)), "{error}");
    }
    assert!(
        pair.mock
            .records()
            .iter()
            .all(|record| record.operation != SEND)
    );
    pair.alice
        .send_message(&pair.dm, &text_message(&"é".repeat(1_000)), &click())
        .await
        .unwrap();
}
