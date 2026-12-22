//! Nothing secret in what the program says to its page.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use common::person::*;
use common::*;
use serde_json::json;
use tss_crypto::Engine;
use tss_ipc::{Command, EncryptionState, PageAnchor, Reply, SendBlock};
use tss_store::{Profile, Space};

/// The ways to write bytes in a JSON answer: hexadecimal, both forms of base64
/// at each alignment, and a list of numbers. Each text is cut to `SHOWN`.
fn written_forms(bytes: &[u8]) -> Vec<String> {
    let mut forms = vec![
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        bytes.iter().map(|b| format!("{b:02X}")).collect(),
        serde_json::to_string(bytes).unwrap()[1..].to_owned(),
    ];
    for alphabet in ["+/", "-_"] {
        let digits: Vec<char> = ('A'..='Z')
            .chain('a'..='z')
            .chain('0'..='9')
            .chain(alphabet.chars())
            .collect();
        for before in 0..3 {
            let bits: Vec<u8> = std::iter::repeat_n(&0, before)
                .chain(bytes)
                .flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1))
                .collect();
            // The first characters also hold bits of the bytes before.
            let skipped = (before * 8).div_ceil(6);
            forms.push(
                bits.as_chunks::<6>()
                    .0
                    .iter()
                    .skip(skipped)
                    .map(|six| digits[six.iter().fold(0, |sum, b| sum * 2 + usize::from(*b))])
                    .collect(),
            );
        }
    }
    for form in &mut forms {
        assert!(form.len() >= SHOWN);
        form.truncate(SHOWN);
    }
    forms
}

const SHOWN: usize = 20;

/// Searches pieces of 16 bytes: at least one is whole in each key of 32 bytes.
fn finds(said: &HashSet<&[u8]>, secret: &[u8]) -> bool {
    secret
        .as_chunks::<16>()
        .0
        .iter()
        .filter(|piece| {
            let different: HashSet<_> = piece.iter().collect();
            // Not a counter, a padding or an identifier.
            different.len() > 9 && !piece.iter().all(u8::is_ascii)
        })
        .flat_map(|piece| written_forms(piece))
        .any(|form| said.contains(form.as_bytes()))
}

#[tokio::test]
async fn i2_no_reply_and_no_event_holds_a_key_or_a_session_state() {
    let (mock, alice, bob, channel) = pair().await;
    let said = Arc::new(Mutex::new(String::new()));
    let mut heard = alice.program.sessions().subscribe();
    let listener = Arc::clone(&said);
    let listener = tokio::spawn(async move {
        while let Ok(event) = heard.recv().await {
            listener.lock().unwrap().push_str(&json!(event).to_string());
        }
    });
    let ask = async |command: Command| {
        let reply = alice.ok(command).await;
        said.lock().unwrap().push_str(&json!(reply).to_string());
        reply
    };

    agree(&alice, &bob, &channel).await;
    alice.send(&channel, "un").await;
    bob.reads(&channel, "un").await;
    bob.send(&channel, "deux").await;
    alice.reads(&channel, "deux").await;
    let create = Command::CreateGroup {
        name: "Kayak".into(),
        members: vec![bob.id()],
    };
    let Reply::Channel(group) = ask(create).await else {
        panic!("another reply")
    };
    let group = group.id;
    for person in [&alice, &bob] {
        let channel = group.clone();
        person.ok(Command::OfferEncryption { channel }).await;
    }
    alice.reach(&group, EncryptionState::Encrypted).await;
    let block = alice.channel(&group).await.security.block;
    if let Some(SendBlock::NewMembers { list, .. }) = block {
        let channel = group.clone();
        ask(Command::ConfirmMembers { channel, list }).await;
    }
    alice.send(&group, "trois").await;

    let passphrase = "bruyère-canot-lanterne-mardi-sifflet";
    let Reply::LinkRecipient(recipient) = bob.ok(Command::BeginDeviceLink).await else {
        panic!("another reply")
    };
    for command in [
        Command::Status,
        Command::Snapshot,
        Command::GetSettings,
        Command::GetSafetyNumber { user: bob.id() },
        Command::ListDevices,
        Command::ListAccountSessions,
        Command::BeginDeviceLink,
        Command::CreateLinkPackage { recipient },
        Command::ExportBackup {
            passphrase: secret(passphrase),
        },
        Command::RenewSession {
            channel: channel.clone(),
        },
        Command::FetchMessages {
            channel: channel.clone(),
            anchor: PageAnchor::Latest,
        },
    ] {
        ask(command).await;
    }

    let Person {
        program,
        user,
        base,
        ..
    } = alice;
    program.sessions().shut_down().await;
    drop(program);
    listener.await.unwrap();
    let said = said.lock().unwrap();
    for text in [PASSPHRASE, passphrase, &user.password] {
        assert!(!said.contains(text));
    }
    let said: HashSet<&[u8]> = said.as_bytes().windows(SHOWN).collect();

    // What the vault holds is what must not be found.
    let database = Profile::open(base.path(), "test")
        .unwrap()
        .unlock(&PASSPHRASE.into())
        .unwrap();
    for space in [
        "signal_account",
        "signal_session",
        "signal_signed_prekey",
        "signal_kyber_prekey",
        "signal_sender_key",
    ] {
        assert!(Engine::SPACES.contains(&space));
        let records = database.scan(Space::new(space)).unwrap();
        assert!(!records.is_empty(), "{space}");
        for record in records {
            let value = record.unwrap().value;
            assert!(!finds(&said, &value), "{space}");
            // The search itself works, whatever the place in the answer.
            let answer = json!({ "a": 1, "key": value.to_vec() }).to_string();
            let planted = answer.as_bytes().windows(SHOWN).collect();
            assert!(finds(&planted, &value), "{space}");
        }
    }
    mock.assert_no_violation();
}
