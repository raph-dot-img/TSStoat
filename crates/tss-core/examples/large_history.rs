//! Measures the opening of a vault with a long encrypted history (SPEC.md, section 14).
//!
//! `cargo run --release -p tss-core --example large_history`
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::person::*;
use common::*;
use secrecy::SecretString;
use serde_json::{Value, json};
use tss_crypto::wire::{Body, Content, LogicalId};
use tss_ipc::{Command, Protection, Reply};
use tss_stoat::Id;
use tss_store::{Batch, Profile, Space};

const COUNT: u64 = 50_000;
const MESSAGES: Space = Space::new("secure_message");

/// Memory of this process, in megabytes. The simulated server is in it too.
fn memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with("VmRSS:"));
    let kilobytes = line.unwrap().split_whitespace().nth(1).unwrap();
    kilobytes.parse::<u64>().unwrap() / 1024
}

/// Copies one message of the vault, with another text, another ID and another date.
fn fill(base: &Path, channel: &str) {
    let mut database = Profile::open(base, "test")
        .unwrap()
        .unlock(&SecretString::from(PASSPHRASE))
        .unwrap();
    let mut entries = database.group(MESSAGES, channel.as_bytes()).unwrap();
    let entry = entries.pop().unwrap().unwrap();
    let model: Value = serde_json::from_slice(&entry.value).unwrap();
    let bytes: Vec<u8> = serde_json::from_value(model["content"].clone()).unwrap();
    let mut content = Content::decode_padded(&bytes).unwrap();
    let start = content.sent_ms - COUNT * 60_000;
    let prefix = entry.key.len() - 16;
    for part in 0..COUNT / 1_000 {
        let mut batch = Batch::new();
        for number in part * 1_000..(part + 1) * 1_000 {
            let mut id = [0; 16];
            id[..8].copy_from_slice(&number.to_be_bytes());
            content.logical_id = LogicalId(id);
            content.sent_ms = start + number * 60_000;
            content.body = Body::Text(format!(
                "Message {number}. Meet at the jetty tomorrow morning, with the maps and the café list."
            ));
            let stored = json!({
                "stoat_id": Id::first_at(content.sent_ms),
                "content": content.encode_padded().unwrap().to_vec(),
            });
            let key = [&entry.key[..prefix], &id[..]].concat();
            let value = serde_json::to_vec(&stored).unwrap();
            batch.put_in_group(MESSAGES, channel.as_bytes(), &key, &value);
        }
        database.commit(&batch).unwrap();
    }
}

#[tokio::main]
async fn main() {
    let (_mock, mut alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    bob.send(&channel, "template").await;
    alice.reads(&channel, "template").await;
    bob.program.sessions().shut_down().await;
    alice.program.sessions().shut_down().await;
    // The program holds the lock of its profile.
    let other = tempfile::tempdir().unwrap();
    drop(std::mem::replace(&mut alice.program, program(other.path())));
    fill(alice.base.path(), channel.as_str());
    alice.program = program(alice.base.path());
    println!("{COUNT} messages are in the vault");
    println!("memory while locked: {} MB", memory());

    let start = Instant::now();
    unlock(&alice.program).await;
    println!("vault open: {:?}", start.elapsed());
    alice.snapshot().await;
    println!("interface ready: {:?}", start.elapsed());
    let find = |query: &str| Command::SearchLocal {
        channel: None,
        query: query.into(),
    };
    loop {
        let Reply::Messages(page) = alice.ok(find("message 49999.")).await else {
            panic!("another reply")
        };
        if let Some(message) = page.messages.first() {
            assert_eq!(message.protection, Protection::Encrypted);
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    println!("history readable: {:?}", start.elapsed());
    let search = Instant::now();
    alice.ok(find("missing")).await;
    println!("local search: {:?}", search.elapsed());
    alice.events = alice.program.sessions().subscribe();
    let page = Instant::now();
    alice.page(&channel).await;
    println!("page of messages: {:?}", page.elapsed());
    tokio::time::sleep(Duration::from_secs(8)).await;
    println!("memory at rest: {} MB", memory());
}
