//! A program that stops at any moment, while it sends and receives (I8).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::person::*;
use common::*;
use tss_core::program::Program;
use tss_ipc::{ChannelId, Command, Delivery, MessageView, Privacy, Protection, Reply, RequestId};
use tss_store::Profile;

const ROUNDS: u64 = 12;
const EACH: usize = 3;

/// The old program released its profile: all its tasks are gone.
async fn released(base: &Path) {
    for _ in 0..200 {
        if Profile::open(base, "test").is_ok() {
            return;
        }
        pause().await;
    }
    panic!("the profile is still in use")
}

async fn write(program: &Program, channel: &ChannelId, text: &str) -> bool {
    let command = Command::SendMessage {
        request: RequestId::new(format!("r{text}")).unwrap(),
        channel: channel.clone(),
        content: text.into(),
        replies: Vec::new(),
        mention_replied: false,
        uploads: Vec::new(),
        expected_privacy: Privacy::Encrypted,
    };
    matches!(run(program, command).await, Ok(Reply::Queued(_)))
}

#[tokio::test(flavor = "multi_thread")]
async fn i8_a_brutal_stop_loses_no_message_and_uses_no_key_twice() {
    let (mock, mut alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    alice.program.sessions().shut_down().await;
    let base = alice.base.path().to_owned();
    // The profile has one program at a time.
    let other = tempfile::tempdir().unwrap();
    drop(std::mem::replace(&mut alice.program, program(other.path())));

    // What the page of Alice was told: these messages can no longer be lost.
    let accepted = Arc::new(Mutex::new(Vec::new()));
    let mut from_bob = Vec::new();
    for round in 0..ROUNDS {
        released(&base).await;
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (place, target, list) = (base.clone(), channel.clone(), Arc::clone(&accepted));
        let (ready, started) = tokio::sync::oneshot::channel();
        runtime.spawn(async move {
            let program = program(&place);
            let mut events = program.sessions().subscribe();
            unlock(&program).await;
            until(&mut events, online).await;
            ready.send(()).unwrap();
            for number in 0..EACH {
                let text = format!("a{round}-{number}");
                if write(&program, &target, &text).await {
                    list.lock().unwrap().push(text);
                }
            }
            std::future::pending::<()>().await;
        });
        started.await.unwrap();
        for number in 0..EACH {
            let text = format!("b{round}-{number}");
            bob.send(&channel, &text).await;
            from_bob.push(text);
        }
        // Another moment in each round, in the middle of the work.
        tokio::time::sleep(Duration::from_millis(round * 7)).await;
        runtime.shutdown_background();
    }

    released(&base).await;
    alice.program = program(&base);
    alice.events = alice.program.sessions().subscribe();
    unlock(&alice.program).await;
    until(&mut alice.events, online).await;
    let accepted = accepted.lock().unwrap().clone();
    assert!(accepted.len() > ROUNDS as usize, "{accepted:?}");

    for text in &from_bob {
        alice.reads(&channel, text).await;
    }
    // Nothing leaves alone after a start (I9): the user sends what did not leave.
    for text in &accepted {
        let settled = |m: &MessageView| {
            m.content == *text && matches!(m.delivery, Delivery::Sent | Delivery::Failed { .. })
        };
        let message = alice.sees(&channel, settled).await;
        if message.delivery != Delivery::Sent {
            let retry = Command::RetryMessage {
                message: message.id,
                expected_privacy: Privacy::Encrypted,
            };
            alice.ok(retry).await;
            alice.reads(&channel, text).await;
        }
        bob.reads(&channel, text).await;
    }
    for person in [&alice, &bob] {
        let page = person.page(&channel).await.messages;
        assert!(
            page.iter().all(|m| m.protection == Protection::Encrypted),
            "{page:#?}"
        );
        for text in accepted.iter().chain(&from_bob) {
            let count = page.iter().filter(|m| m.content == *text).count();
            assert_eq!(count, 1, "{text}");
        }
    }
    // The next message of each side goes through.
    alice.send(&channel, "at last").await;
    bob.reads(&channel, "at last").await;
    bob.send(&channel, "oui").await;
    alice.reads(&channel, "oui").await;
    mock.assert_no_violation();
}
