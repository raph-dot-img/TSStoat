//! Deletions while the engine is busy, so before it knows what Stoat received.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::mpsc::Sender;

use tss_ipc::{ChannelId, Command, Privacy};
use tss_mock::MockServer;

use super::*;
use crate::common::person::*;

const SEND: &str = "POST /channels/{target}/messages";
const DELETE: &str = "DELETE /channels/{target}/messages/{msg}";

fn count(mock: &MockServer, operation: &str) -> usize {
    let records = mock.records();
    records.iter().filter(|r| r.operation == operation).count()
}

/// The engine does nothing until the result is dropped.
fn hold_engine(live: &Live) -> Sender<()> {
    let (hold, held) = std::sync::mpsc::channel::<()>();
    let live = live.clone();
    tokio::spawn(async move {
        let job = move |_: &mut crate::secure::Secure| {
            let _ = held.recv();
            Ok::<_, crate::secure::SecureError>(())
        };
        live.engine(job).await
    });
    hold
}

/// Waits until Stoat has one more message and the outbox knows it.
async fn arrives(mock: &MockServer, live: &Live, channel: &ChannelId, before: usize) {
    let channel = stoat(channel).unwrap();
    for _ in 0..400 {
        let is_waiting = !live.lock().unwrap().timeline.waiting(&channel).is_empty();
        if count(mock, SEND) > before && !is_waiting {
            return;
        }
        pause().await;
    }
    panic!("the message did not arrive")
}

/// Orders the deletion, then frees the engine once the order had time to go wrong.
async fn delete(alice: &Person, message: MessageId, hold: Sender<()>) {
    let release = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        drop(hold);
    };
    tokio::join!(alice.ok(Command::DeleteMessage { message }), release);
}

/// A long edit is a message of its own on Stoat. It must not survive, even if the
/// engine has not recorded its arrival yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_deletion_takes_an_edit_that_just_arrived() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    let long = "é".repeat(3_000);
    alice.send(&channel, &long).await;
    let message = alice.reads(&channel, &long).await.id;
    let live = alice.program.sessions().live().unwrap();
    let before = count(&mock, SEND);
    alice
        .ok(Command::EditMessage {
            message: message.clone(),
            content: format!("corrected {long}"),
            expected_privacy: Privacy::Encrypted,
        })
        .await;
    let hold = hold_engine(&live);
    arrives(&mock, &live, &channel, before).await;
    delete(&alice, message, hold).await;
    assert_eq!(count(&mock, DELETE), 2);
}

/// The text of a deleted message must not stay on this device either.
#[tokio::test(flavor = "multi_thread")]
async fn a_deletion_just_after_the_sending_leaves_no_line() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    let live = alice.program.sessions().live().unwrap();
    let before = count(&mock, SEND);
    let message = alice.send(&channel, "secret").await.id;
    let hold = hold_engine(&live);
    arrives(&mock, &live, &channel, before).await;
    delete(&alice, message, hold).await;
    assert_eq!(count(&mock, DELETE), 1);
    let place = stoat(&channel).unwrap();
    for _ in 0..200 {
        let place = place.clone();
        let stored = live.engine(move |secure| secure.messages(&place)).await;
        let on_disk = !stored.unwrap().is_empty();
        if !on_disk && live.lock().unwrap().sealed.lines_in(None).is_empty() {
            return;
        }
        pause().await;
    }
    panic!("the deleted message stays on this device")
}
