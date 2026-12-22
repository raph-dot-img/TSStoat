//! Encrypted conversations when the instance or the network misbehaves.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::person::*;
use serde_json::json;
use tss_ipc::{
    ChannelId, Command, EncryptionState, ErrorCode, MessageView, Privacy, Protection, SendBlock,
    Trust,
};
use tss_mock::{Fault, Hostility, MockServer, TestUser};

const SEND: &str = "POST /channels/{target}/messages";

/// The instance says that this is the direct conversation of these two people.
fn announce(mock: &MockServer, to: &TestUser, channel: &str, people: [&TestUser; 2]) {
    let event = json!({
        "type": "ChannelCreate",
        "channel_type": "DirectMessage",
        "_id": channel,
        "active": true,
        "recipients": [people[0].id, people[1].id],
    });
    mock.send_event(to, &event);
}

async fn is_blocked(person: &Person, channel: &ChannelId, block: SendBlock) {
    for _ in 0..200 {
        if person.channel(channel).await.security.block.as_ref() == Some(&block) {
            return;
        }
        pause().await;
    }
    panic!("{:?}", person.channel(channel).await.security)
}

#[tokio::test]
async fn i6_a_channel_that_changes_its_person_sends_nothing() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    alice.send(&channel, "for Bob").await;
    bob.reads(&channel, "for Bob").await;
    let carol = mock.create_user("carol");
    announce(&mock, &alice.user, channel.as_str(), [&alice.user, &carol]);
    is_blocked(&alice, &channel, SendBlock::PersonChanged).await;
    assert_eq!(
        alice.channel(&channel).await.security.trust,
        Trust::Unverified
    );
    let before = mock.records().len();
    for privacy in [Privacy::Encrypted, Privacy::Clear] {
        let sent = alice.send_seen(&channel, "for Carol", vec![], vec![], privacy);
        assert_eq!(sent.await, Err(ErrorCode::SendBlocked));
    }
    let end = Command::EndEncryption {
        channel: channel.clone(),
    };
    assert!(alice.run(end).await.is_err());
    let sent = mock.records().split_off(before);
    assert!(!sent.iter().any(|record| record.operation == SEND));

    // The true person comes back: the conversation goes on.
    announce(
        &mock,
        &alice.user,
        channel.as_str(),
        [&alice.user, &bob.user],
    );
    for _ in 0..200 {
        if alice.channel(&channel).await.security.block.is_none() {
            break;
        }
        pause().await;
    }
    alice.send(&channel, "Bob again").await;
    bob.reads(&channel, "Bob again").await;
}

#[tokio::test]
async fn i3_a_new_channel_with_the_same_person_asks_before_clear_text() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    let new = ChannelId::new("01M5RAYY7V89HXNNNNJNN7003C").unwrap();
    announce(&mock, &alice.user, new.as_str(), [&alice.user, &bob.user]);
    let known = |snapshot: &tss_ipc::Snapshot| snapshot.channels.iter().any(|c| c.id == new);
    for _ in 0..200 {
        if known(&alice.snapshot().await) {
            break;
        }
        pause().await;
    }
    is_blocked(&alice, &new, SendBlock::EncryptedElsewhere).await;
    let sent = alice.send_seen(&new, "x", vec![], vec![], Privacy::Clear);
    assert_eq!(sent.await, Err(ErrorCode::SendBlocked));
    let allow = Command::AllowClear {
        channel: new.clone(),
    };
    alice.ok(allow).await;
    let security = alice.channel(&new).await.security;
    assert_eq!(
        (security.block, security.state),
        (None, EncryptionState::Plain)
    );
}

#[tokio::test]
async fn i3_a_clear_message_that_waits_for_the_rate_limit_does_not_leave_after_the_acceptance() {
    let (mock, alice, bob, channel) = pair().await;
    bob.ok(Command::OfferEncryption {
        channel: channel.clone(),
    })
    .await;
    alice.reach(&channel, EncryptionState::OfferReceived).await;
    let limited = || mock.fail_next(SEND, Fault::Limited(1_500));
    limited();
    let send = |text| alice.send_seen(&channel, text, vec![], vec![], Privacy::Clear);
    send("MARKER-waiting").await.unwrap();
    // The refused call was recorded. Only a later one counts.
    for _ in 0..200 {
        if mock
            .records()
            .iter()
            .any(|r| r.operation == SEND && r.body.windows(6).any(|part| part == b"MARKER"))
        {
            break;
        }
        pause().await;
    }
    let before = mock.records().len();
    alice
        .ok(Command::AcceptOffer {
            channel: channel.clone(),
        })
        .await;
    alice.reach(&channel, EncryptionState::Encrypted).await;
    alice
        .sees(&channel, |m| {
            m.content == "MARKER-waiting" && matches!(m.delivery, tss_ipc::Delivery::Failed { .. })
        })
        .await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let later = mock.records().split_off(before);
    let leaked = |body: &[u8]| body.windows(6).any(|part| part == b"MARKER");
    assert!(!later.iter().any(|record| leaked(&record.body)));
}

#[tokio::test]
async fn a_deleted_message_does_not_come_back_with_its_edit() {
    let (mock, alice, mut bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    bob.send(&channel, "before").await;
    alice.reads(&channel, "before").await;
    bob.program.sessions().shut_down().await;
    let long = format!("secret {}", "é".repeat(3_000));
    alice.send(&channel, &long).await;
    let message = alice.reads(&channel, &long).await;
    let edited = format!("corrected {}", "é".repeat(3_000));
    alice
        .ok(Command::EditMessage {
            message: message.id.clone(),
            content: edited.clone(),
            expected_privacy: Privacy::Encrypted,
        })
        .await;
    alice.reads(&channel, &edited).await;
    // The edit has its own message, which nobody reads.
    let sent = |mock: &MockServer| {
        let records = mock.records();
        records.iter().filter(|r| r.operation == SEND).count()
    };
    let before = sent(&mock);
    for _ in 0..40 {
        if sent(&mock) > before {
            break;
        }
        pause().await;
    }
    pause().await;
    let deletions = || {
        let records = mock.records();
        let is_deletion = |r: &&tss_mock::Record| r.operation.starts_with("DELETE /channels");
        records.iter().filter(is_deletion).count()
    };
    alice
        .ok(Command::DeleteMessage {
            message: message.id,
        })
        .await;
    assert_eq!(deletions(), 2);
    alice.send(&channel, "after").await;
    bob.restart().await;
    bob.reads(&channel, "after").await;
    let page = bob.page(&channel).await.messages;
    assert!(
        !page.iter().any(|m| m.content.contains("corrected")),
        "{page:#?}"
    );
}

/// The gateway loses a message, then this program sends one: the position in the
/// history must not jump over the lost one.
#[tokio::test]
async fn a_message_missed_during_an_own_send_is_read_later() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    bob.send(&channel, "one").await;
    alice.reads(&channel, "one").await;
    let lossy = |drop| {
        mock.set_hostility(Hostility {
            drop,
            ..Hostility::default()
        });
    };
    lossy(true);
    // A change that nobody can see on a page: the end is asked.
    bob.ok(Command::EndEncryption {
        channel: channel.clone(),
    })
    .await;
    bob.idle(&channel).await;
    alice.send(&channel, "two").await;
    // Not on the page of Alice, which would read everything again.
    bob.reads(&channel, "two").await;
    pause().await;
    lossy(false);
    assert_eq!(
        alice.channel(&channel).await.security.end_requested_by,
        None
    );
    mock.cut_connections();
    for _ in 0..400 {
        if alice.channel(&channel).await.security.end_requested_by == Some(bob.id()) {
            return;
        }
        pause().await;
    }
    panic!("the request of Bob is lost")
}

#[tokio::test]
async fn i6_one_broken_file_does_not_hide_the_next_messages() {
    let (mock, alice, mut bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    bob.send(&channel, "before").await;
    alice.reads(&channel, "before").await;
    bob.program.sessions().shut_down().await;
    let long = "é".repeat(3_000);
    alice.send(&channel, &long).await;
    alice.reads(&channel, &long).await;
    alice
        .ok(Command::EndEncryption {
            channel: channel.clone(),
        })
        .await;
    alice.idle(&channel).await;
    for _ in 0..12 {
        mock.fail_next("DOWNLOAD", Fault::Status(500));
    }
    bob.restart().await;
    for _ in 0..400 {
        if bob.channel(&channel).await.security.end_requested_by == Some(alice.id()) {
            return;
        }
        pause().await;
    }
    panic!("the messages after the broken one are hidden")
}

#[tokio::test]
async fn i6_a_page_without_progress_ends_the_catch_up() {
    let (mock, alice, mut bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    alice.send(&channel, "one").await;
    bob.reads(&channel, "one").await;
    bob.program.sessions().shut_down().await;
    // Each answer is a full page of messages of another channel.
    let elsewhere = json!({
        "_id": "01M5RAYY7V89HXNNNNJNN7003C",
        "channel": "01M5RAYY7V89HXNNNNJNN7003D",
        "author": alice.user.id,
        "content": "x",
    });
    let page = serde_json::to_string(&vec![elsewhere; 100]).unwrap();
    for _ in 0..5 {
        mock.fail_next("GET /channels/{target}/messages", Fault::Body(page.clone()));
    }
    let before = mock.records().len();
    bob.restart().await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let later = mock.records().split_off(before);
    let reads = later
        .iter()
        .filter(|record| record.operation == "GET /channels/{target}/messages")
        .count();
    // The keys and the connection are ready in any order, and each can start a
    // catch-up. A catch-up reads one page here. A loop would use the five pages.
    assert!((1..=2).contains(&reads), "{reads} reads");
}

#[tokio::test]
async fn i3_a_clear_message_that_arrives_while_the_program_is_closed_gets_a_warning() {
    let (mock, alice, mut bob, channel) = pair().await;
    let is_red = |m: &MessageView| m.protection == Protection::ClearInEncrypted;
    agree(&alice, &bob, &channel).await;
    bob.program.sessions().shut_down().await;
    mock.post(channel.as_str(), &alice.user.id, "Come to the harbour");
    bob.restart().await;
    bob.sees(&channel, |m| {
        m.content == "Come to the harbour" && is_red(m)
    })
    .await;
}
