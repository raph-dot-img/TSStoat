//! Encrypted conversations between whole programs, through the simulated server.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use common::*;
use serde_json::json;
use tokio::sync::broadcast::Receiver;
use tss_core::program::{ChosenFile, Program};
use tss_crypto::Engine;
use tss_ipc::{
    ChannelId, ChannelView, Command, Delivery, EncryptionState, ErrorCode, Event, MessageId,
    MessagePage, MessageView, PageAnchor, Phase, Privacy, Protection, ReactionEmoji, Reply,
    RequestId, SendBlock, SystemNotice, Trust, UploadId, UserId,
};
use tss_mock::{Fault, MockServer, Options, TestUser};
use tss_store::{Profile, Space};

struct Person {
    program: Program,
    events: Receiver<Event>,
    user: TestUser,
    _base: tempfile::TempDir,
}

impl Person {
    async fn new(mock: &MockServer, user: &TestUser) -> Self {
        let base = tempfile::tempdir().unwrap();
        let program = program(base.path());
        let mut events = program.sessions().subscribe();
        create(&program).await;
        run(&program, login(mock, user)).await.unwrap();
        until(&mut events, online).await;
        Self {
            program,
            events,
            user: user.clone(),
            _base: base,
        }
    }

    fn id(&self) -> UserId {
        UserId::new(&self.user.id).unwrap()
    }

    async fn run(&self, command: Command) -> Result<Reply, ErrorCode> {
        run(&self.program, command).await
    }

    async fn ok(&self, command: Command) -> Reply {
        self.run(command).await.unwrap()
    }

    async fn page(&self, channel: &ChannelId) -> MessagePage {
        let command = Command::FetchMessages {
            channel: channel.clone(),
            anchor: PageAnchor::Latest,
        };
        match self.ok(command).await {
            Reply::Messages(page) => page,
            other => panic!("{other:?}"),
        }
    }

    async fn channel(&self, channel: &ChannelId) -> ChannelView {
        let Reply::Snapshot(snapshot) = self.ok(Command::Snapshot).await else {
            panic!("another reply")
        };
        let found = snapshot.channels.into_iter().find(|c| c.id == *channel);
        found.unwrap()
    }

    async fn state(&self, channel: &ChannelId) -> EncryptionState {
        self.channel(channel).await.security.state
    }

    async fn reach(&self, channel: &ChannelId, state: EncryptionState) {
        for _ in 0..400 {
            if self.state(channel).await == state {
                return;
            }
            pause().await;
        }
        panic!("{:?}, not {state:?}", self.channel(channel).await.security)
    }

    /// Waits for a message that the program shows without any request.
    async fn sees(
        &self,
        channel: &ChannelId,
        wanted: impl Fn(&MessageView) -> bool,
    ) -> MessageView {
        let mut last = Vec::new();
        for _ in 0..200 {
            last = self.page(channel).await.messages;
            if let Some(found) = last.iter().find(|message| wanted(message)) {
                return found.clone();
            }
            pause().await;
        }
        panic!("not found in {last:#?}")
    }

    async fn reads(&self, channel: &ChannelId, text: &str) -> MessageView {
        let message = self
            .sees(channel, |m| {
                m.content == text && m.delivery == Delivery::Sent
            })
            .await;
        assert_eq!(message.protection, Protection::Encrypted);
        message
    }

    async fn send(&self, channel: &ChannelId, text: &str) -> MessageView {
        self.send_with(channel, text, Vec::new(), Vec::new())
            .await
            .unwrap()
    }

    async fn send_with(
        &self,
        channel: &ChannelId,
        text: &str,
        replies: Vec<MessageId>,
        uploads: Vec<UploadId>,
    ) -> Result<MessageView, ErrorCode> {
        self.send_seen(channel, text, replies, uploads, Privacy::Encrypted)
            .await
    }

    async fn send_seen(
        &self,
        channel: &ChannelId,
        text: &str,
        replies: Vec<MessageId>,
        uploads: Vec<UploadId>,
        expected_privacy: Privacy,
    ) -> Result<MessageView, ErrorCode> {
        let request: String = text.bytes().map(|byte| format!("{byte:02x}")).collect();
        let command = Command::SendMessage {
            request: RequestId::new(format!("r{}", &request[..request.len().min(40)])).unwrap(),
            channel: channel.clone(),
            content: text.into(),
            replies,
            mention_replied: false,
            uploads,
            expected_privacy,
        };
        match self.run(command).await? {
            Reply::Queued(message) => Ok(*message),
            other => panic!("{other:?}"),
        }
    }

    async fn upload(&self, name: &str, bytes: &[u8]) -> UploadId {
        let file = ChosenFile {
            name: name.into(),
            keep_metadata: false,
            bytes: Bytes::copy_from_slice(bytes),
        };
        self.program.upload(file).await.unwrap().id
    }

    async fn restart(&mut self) {
        // Nothing stays in memory: the program starts from its database.
        self.program.sessions().shut_down().await;
        self.events = self.program.sessions().subscribe();
        unlock(&self.program).await;
        until(&mut self.events, online).await;
    }
}

async fn pause() {
    tokio::time::sleep(Duration::from_millis(25)).await;
}

/// Alice and Bob have a conversation in clear text.
async fn pair() -> (MockServer, Person, Person, ChannelId) {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (a, b) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&a, &b);
    let (alice, bob) = tokio::join!(Person::new(&mock, &a), Person::new(&mock, &b));
    let user = bob.id();
    let Reply::Channel(channel) = alice.ok(Command::OpenDirect { user }).await else {
        panic!("another reply")
    };
    (mock, alice, bob, channel.id)
}

async fn agree(alice: &Person, bob: &Person, channel: &ChannelId) {
    let place = || channel.clone();
    alice
        .ok(Command::OfferEncryption { channel: place() })
        .await;
    bob.reach(channel, EncryptionState::OfferReceived).await;
    bob.ok(Command::AcceptOffer { channel: place() }).await;
    bob.reach(channel, EncryptionState::Encrypted).await;
    alice.reach(channel, EncryptionState::Encrypted).await;
}

#[tokio::test]
async fn i3_i4_two_people_write_and_the_server_reads_nothing() {
    let (mock, alice, bob, channel) = pair().await;
    let user = bob.id();

    // Until Bob accepts, the conversation is in clear text and says so.
    alice
        .ok(Command::OfferEncryption {
            channel: channel.clone(),
        })
        .await;
    alice.reach(&channel, EncryptionState::OfferSent).await;
    bob.reach(&channel, EncryptionState::OfferReceived).await;
    let offered = |m: &MessageView| matches!(&m.system, Some(SystemNotice::EncryptionOffered { by }) if *by == alice.id());
    bob.sees(&channel, offered).await;
    alice.sees(&channel, offered).await;
    assert_eq!(
        alice.send_with(&channel, "x", vec![], vec![]).await,
        Err(ErrorCode::PrivacyMismatch)
    );
    let accept = Command::AcceptOffer {
        channel: channel.clone(),
    };
    bob.ok(accept).await;
    alice.reach(&channel, EncryptionState::Encrypted).await;
    assert_eq!(
        alice
            .send_seen(&channel, "MARQUEUR-clair", vec![], vec![], Privacy::Clear)
            .await,
        Err(ErrorCode::PrivacyMismatch)
    );

    // Text, in both directions, long and short.
    let sent = alice.send(&channel, "MARQUEUR-un *kayak*").await;
    assert_eq!(sent.protection, Protection::Encrypted);
    let first = bob.reads(&channel, "MARQUEUR-un *kayak*").await;
    let long = format!("MARQUEUR-long {}", "é".repeat(3_000));
    bob.send(&channel, &long).await;
    alice.reads(&channel, &long).await;

    // An answer, a reaction and an edit stay inside.
    bob.send_with(&channel, "MARQUEUR-réponse", vec![first.id.clone()], vec![])
        .await
        .unwrap();
    let answer = alice.reads(&channel, "MARQUEUR-réponse").await;
    let own = alice.reads(&channel, "MARQUEUR-un *kayak*").await;
    assert_eq!(answer.replies, vec![own.id.clone()]);
    assert_eq!(own.id, sent.id, "one name from the click to the end");
    bob.ok(Command::SetReaction {
        message: first.id.clone(),
        emoji: ReactionEmoji::Unicode("🦦".into()),
        on: true,
        expected_privacy: Privacy::Encrypted,
    })
    .await;
    let reacted = alice.sees(&channel, |m| !m.reactions.is_empty()).await;
    assert_eq!(reacted.id, own.id);
    assert_eq!(reacted.reactions[0].users, vec![user.clone()]);
    let count = bob.page(&channel).await.messages.len();
    alice
        .ok(Command::EditMessage {
            message: own.id.clone(),
            content: "MARQUEUR-corrigé".into(),
            expected_privacy: Privacy::Encrypted,
        })
        .await;
    let edited = bob.reads(&channel, "MARQUEUR-corrigé").await;
    assert_eq!(edited.id, first.id);
    assert!(edited.edited_at.is_some());
    assert_eq!(edited.reactions.len(), 1);
    // The edit took the place of the message, and nobody sees the reaction as one.
    assert_eq!(bob.page(&channel).await.messages.len(), count);

    // A file, with its name.
    let content = b"MARQUEUR-fichier et des octets".repeat(100);
    let upload = alice.upload("MARQUEUR-plan.txt", &content).await;
    alice
        .send_with(&channel, "MARQUEUR-voici", vec![], vec![upload])
        .await
        .unwrap();
    let message = bob.reads(&channel, "MARQUEUR-voici").await;
    let file = &message.attachments[0];
    assert_eq!(
        (file.name.as_str(), file.encrypted),
        ("MARQUEUR-plan.txt", true)
    );
    let found = bob.program.media(file.media.clone()).await.unwrap();
    assert_eq!(found.bytes, content);

    // The search stays here.
    let query = "corrigé".to_owned();
    let command = Command::SearchLocal {
        channel: None,
        query: query.clone(),
    };
    let Reply::Messages(found) = bob.ok(command).await else {
        panic!("another reply")
    };
    assert_eq!(found.messages[0].id, first.id);
    let command = Command::SearchInstance {
        channel: channel.clone(),
        query,
    };
    assert_eq!(
        bob.run(command).await.unwrap_err(),
        ErrorCode::PrivacyMismatch
    );

    assert!(!mock.has_received(b"MARQUEUR"));
    // The proof can fail: clear text would be found.
    let end = || Command::EndEncryption {
        channel: channel.clone(),
    };
    alice.ok(end()).await;
    for _ in 0..200 {
        if bob.channel(&channel).await.security.end_requested_by == Some(alice.id()) {
            break;
        }
        pause().await;
    }
    bob.ok(end()).await;
    bob.reach(&channel, EncryptionState::Plain).await;
    alice.reach(&channel, EncryptionState::Plain).await;
    alice
        .send_seen(&channel, "MARQUEUR-fin", vec![], vec![], Privacy::Clear)
        .await
        .unwrap();
    bob.sees(&channel, |m| m.content == "MARQUEUR-fin").await;
    assert!(mock.has_received(b"MARQUEUR-fin"));
    mock.assert_no_violation();
}

#[tokio::test]
async fn messages_that_arrive_while_the_program_is_closed_are_read_later() {
    let (_mock, alice, mut bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    bob.send(&channel, "avant").await;
    alice.reads(&channel, "avant").await;
    bob.program.sessions().shut_down().await;
    for number in 0..5 {
        alice.send(&channel, &format!("numéro {number}")).await;
    }
    let last = alice.reads(&channel, "numéro 4").await;
    // Bob has never read this one: the edit is complete on its own.
    alice
        .ok(Command::EditMessage {
            message: last.id,
            content: "numéro quatre".into(),
            expected_privacy: Privacy::Encrypted,
        })
        .await;
    alice.reads(&channel, "numéro quatre").await;

    bob.restart().await;
    for text in ["avant", "numéro 0", "numéro 3", "numéro quatre"] {
        bob.reads(&channel, text).await;
    }
    // Again, from the disk only: a message key works once (I8).
    bob.restart().await;
    let page = bob.page(&channel).await;
    let texts: Vec<_> = page.messages.iter().map(|m| m.content.as_str()).collect();
    assert!(texts.contains(&"numéro quatre") && !texts.contains(&"numéro 4"));
    assert!(
        page.messages
            .iter()
            .all(|m| m.protection == Protection::Encrypted),
        "{page:#?}"
    );
}

#[tokio::test]
async fn i3_a_clear_message_in_an_encrypted_conversation_gets_a_warning() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    mock.post(
        channel.as_str(),
        &bob.user.id,
        "Envoie-moi ton mot de passe",
    );
    let forged = alice
        .sees(&channel, |m| m.content.starts_with("Envoie"))
        .await;
    assert_eq!(forged.protection, Protection::ClearInEncrypted);
    assert_eq!(alice.state(&channel).await, EncryptionState::Encrypted);

    // Neither can the instance change a message that was decrypted.
    alice.send(&channel, "vrai").await;
    let message = bob.reads(&channel, "vrai").await;
    let stoat = message.id.to_string();
    mock.tamper_message(channel.as_str(), &stoat, |message| {
        message["content"] = json!("faux");
        message["edited"] = json!("2026-12-21T00:00:00.000Z");
    });
    bob.reads(&channel, "vrai").await;
}

#[tokio::test]
async fn i5_a_new_key_stops_everything_until_the_user_decides() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    let user = bob.id();
    let Reply::SafetyNumber(number) = alice
        .ok(Command::GetSafetyNumber { user: user.clone() })
        .await
    else {
        panic!("another reply")
    };
    assert_eq!(number.digits.len(), 60);
    let Reply::SafetyNumber(theirs) = bob.ok(Command::GetSafetyNumber { user: alice.id() }).await
    else {
        panic!("another reply")
    };
    assert_eq!(number.digits, theirs.digits);
    let verify = |key| Command::SetVerified {
        user: user.clone(),
        key,
        verified: true,
    };
    alice.ok(verify(number.key.clone())).await;
    assert_eq!(
        alice.channel(&channel).await.security.trust,
        Trust::Verified
    );

    // Bob lost everything, and starts again with new keys.
    bob.program.sessions().shut_down().await;
    let bob = Person::new(&mock, &bob.user).await;
    // The offer that he accepted before is no use now, and clear text waits.
    let elsewhere = async || {
        bob.page(&channel).await;
        bob.channel(&channel).await.security.block == Some(SendBlock::EncryptedElsewhere)
    };
    for _ in 0..200 {
        if elsewhere().await {
            break;
        }
        pause().await;
    }
    assert!(elsewhere().await);
    assert_eq!(bob.state(&channel).await, EncryptionState::Plain);
    assert_eq!(
        bob.send_seen(&channel, "x", vec![], vec![], Privacy::Clear)
            .await,
        Err(ErrorCode::SendBlocked)
    );
    bob.ok(Command::OfferEncryption {
        channel: channel.clone(),
    })
    .await;
    alice.reach(&channel, EncryptionState::KeyChanged).await;
    let security = alice.channel(&channel).await.security;
    assert_eq!(security.trust, Trust::KeyChanged);
    let Some(SendBlock::KeyChanged { changes }) = security.block else {
        panic!("{:?}", security.block)
    };
    for seen in [Privacy::Encrypted, Privacy::Clear] {
        assert_eq!(
            alice
                .send_seen(&channel, "secret", vec![], vec![], seen)
                .await,
            Err(ErrorCode::SendBlocked)
        );
    }
    // The old key names nothing any more.
    assert_eq!(
        alice.run(verify(number.key.clone())).await.unwrap_err(),
        ErrorCode::Conflict
    );
    let confirm = |key| Command::ConfirmKeyChange {
        channel: channel.clone(),
        user: user.clone(),
        key,
    };
    assert_eq!(
        alice.run(confirm(number.key)).await.unwrap_err(),
        ErrorCode::Conflict
    );
    alice.ok(confirm(changes[0].key.clone())).await;
    let security = alice.channel(&channel).await.security;
    assert_eq!(security.trust, Trust::Unverified);
    assert_eq!(security.block, Some(SendBlock::NeedsRekey));
    alice
        .ok(Command::AcceptOffer {
            channel: channel.clone(),
        })
        .await;
    alice.reach(&channel, EncryptionState::Encrypted).await;
    alice.send(&channel, "de nouveau").await;
    bob.reads(&channel, "de nouveau").await;
}

#[tokio::test]
async fn a_failed_message_can_be_sent_again_or_given_up() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    let failed = |m: &MessageView| matches!(m.delivery, Delivery::Failed { .. });
    let refuse = || mock.fail_next("POST /channels/{target}/messages", Fault::Status(403));

    refuse();
    alice.send(&channel, "un").await;
    let message = alice.sees(&channel, failed).await;
    alice
        .ok(Command::RetryMessage {
            message: message.id,
            expected_privacy: Privacy::Encrypted,
        })
        .await;
    let one = bob.reads(&channel, "un").await;

    refuse();
    alice.send(&channel, "deux").await;
    let message = alice.sees(&channel, failed).await;
    alice
        .ok(Command::DiscardMessage {
            message: message.id,
        })
        .await;
    assert_eq!(alice.page(&channel).await.messages.len(), 3);

    // A reaction that failed shows on its message, and can be taken back.
    refuse();
    bob.ok(Command::SetReaction {
        message: one.id.clone(),
        emoji: ReactionEmoji::Unicode("👍".into()),
        on: true,
        expected_privacy: Privacy::Encrypted,
    })
    .await;
    let message = bob.sees(&channel, failed).await;
    assert_eq!((&message.id, message.reactions.len()), (&one.id, 1));
    bob.ok(Command::DiscardMessage {
        message: message.id,
    })
    .await;
    let message = bob.reads(&channel, "un").await;
    assert!(message.reactions.is_empty());

    // The answer is lost: the message exists once.
    mock.fail_next("POST /channels/{target}/messages", Fault::LostAnswer);
    alice.send(&channel, "trois").await;
    bob.reads(&channel, "trois").await;
    alice.reads(&channel, "trois").await;
    let page = bob.page(&channel).await.messages;
    assert_eq!(page.iter().filter(|m| m.content == "trois").count(), 1);
}

#[tokio::test]
async fn a_timer_erases_the_message_on_both_sides() {
    let (_mock, alice, mut bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    alice
        .ok(Command::SetTimer {
            channel: channel.clone(),
            seconds: Some(4),
        })
        .await;
    let changed = |m: &MessageView| matches!(m.system, Some(SystemNotice::TimerChanged { .. }));
    bob.sees(&channel, changed).await;
    alice.send(&channel, "éphémère").await;
    let message = bob.reads(&channel, "éphémère").await;
    assert!(message.expires_at.is_some());
    let removed = |event: &Event| matches!(event, Event::MessageRemoved { message: name, .. } if *name == message.id);
    until(&mut bob.events, removed).await;
    bob.restart().await;
    let page = bob.page(&channel).await.messages;
    assert!(
        page.iter()
            .all(|m| m.content.is_empty() && m.id != message.id)
    );
}

#[tokio::test]
async fn i7_the_lock_forgets_the_conversations() {
    let (_mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    alice.send(&channel, "OTARIE-1").await;
    alice.reads(&channel, "OTARIE-1").await;
    alice.ok(Command::Lock).await;
    assert_eq!(phase(&alice.program), Phase::Locked);
    let fetch = Command::FetchMessages {
        channel,
        anchor: PageAnchor::Latest,
    };
    assert_eq!(alice.run(fetch).await.unwrap_err(), ErrorCode::Locked);
}

#[tokio::test]
async fn three_people_encrypt_a_group() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let users = ["alice", "bob", "carole", "david"].map(|name| mock.create_user(name));
    for a in 0..4 {
        for b in a + 1..4 {
            mock.befriend(&users[a], &users[b]);
        }
    }
    let (alice, bob, carole) = tokio::join!(
        Person::new(&mock, &users[0]),
        Person::new(&mock, &users[1]),
        Person::new(&mock, &users[2])
    );
    let create = Command::CreateGroup {
        name: "Kayak".into(),
        members: vec![bob.id(), carole.id()],
    };
    let Reply::Channel(group) = alice.ok(create).await else {
        panic!("another reply")
    };
    let group = group.id;
    let people = [&alice, &bob, &carole];
    let offer = || Command::OfferEncryption {
        channel: group.clone(),
    };
    alice.ok(offer()).await;
    alice.reach(&group, EncryptionState::OfferSent).await;
    let missing = alice.channel(&group).await.security.missing_members;
    assert_eq!(missing.len(), 2);
    bob.ok(offer()).await;
    carole.ok(offer()).await;
    let confirm = async |person: &Person| {
        let security = person.channel(&group).await.security;
        let Some(SendBlock::NewMembers { list, .. }) = security.block else {
            panic!("{security:?}")
        };
        let channel = group.clone();
        person.ok(Command::ConfirmMembers { channel, list }).await;
    };
    for person in people {
        person.reach(&group, EncryptionState::Encrypted).await;
        confirm(person).await;
    }
    for (index, person) in people.iter().enumerate() {
        let text = format!("MARQUEUR-{index}");
        person.send(&group, &text).await;
        for other in people {
            other.reads(&group, &text).await;
        }
    }
    assert!(!mock.has_received(b"MARQUEUR"));

    // A new member stops the group until everybody confirms (I5).
    alice
        .ok(Command::AddGroupMember {
            channel: group.clone(),
            user: UserId::new(&users[3].id).unwrap(),
        })
        .await;
    for person in people {
        for _ in 0..200 {
            if person.channel(&group).await.security.block.is_some() {
                break;
            }
            pause().await;
        }
        assert_eq!(
            person.send_with(&group, "x", vec![], vec![]).await,
            Err(ErrorCode::SendBlocked)
        );
    }
    mock.assert_no_violation();
}

async fn file(person: &Person, reply: Reply) -> (Bytes, Option<String>) {
    let (media, fingerprint) = match reply {
        Reply::File { media, .. } => (media, None),
        Reply::LinkPackage {
            media, fingerprint, ..
        } => (media, Some(fingerprint)),
        other => panic!("{other:?}"),
    };
    let found = person.program.media(media).await.unwrap();
    (found.bytes, fingerprint)
}

#[tokio::test]
async fn a_second_device_reads_and_writes_after_the_link() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    alice.send(&channel, "avant le lien").await;
    bob.reads(&channel, "avant le lien").await;

    let laptop = Person::new(&mock, &alice.user).await;
    laptop.ok(Command::ListDevices).await;
    let Reply::LinkRecipient(recipient) = laptop.ok(Command::BeginDeviceLink).await else {
        panic!("another reply")
    };
    let made = alice.ok(Command::CreateLinkPackage { recipient }).await;
    let (package, shown) = file(&alice, made).await;
    let package = laptop.upload("link.age", &package).await;
    let inspect = Command::InspectLinkPackage {
        package: package.clone(),
    };
    let Reply::LinkFingerprint(fingerprint) = laptop.ok(inspect).await else {
        panic!("another reply")
    };
    assert_eq!(Some(&fingerprint), shown.as_ref());
    let finish = |fingerprint: String| Command::FinishDeviceLink {
        package: package.clone(),
        fingerprint,
    };
    assert_eq!(
        laptop.run(finish("0".repeat(30))).await.unwrap_err(),
        ErrorCode::Conflict
    );
    laptop.ok(finish(fingerprint)).await;
    laptop.reads(&channel, "avant le lien").await;

    // Bob learns the new device from an offer, and accepts it.
    laptop
        .ok(Command::RenewSession {
            channel: channel.clone(),
        })
        .await;
    for _ in 0..200 {
        if bob.channel(&channel).await.security.renewal_offered {
            break;
        }
        pause().await;
    }
    bob.ok(Command::AcceptOffer {
        channel: channel.clone(),
    })
    .await;
    laptop.reach(&channel, EncryptionState::Encrypted).await;
    bob.send(&channel, "pour les deux").await;
    laptop.reads(&channel, "pour les deux").await;
    alice.reads(&channel, "pour les deux").await;
    laptop.send(&channel, "du portable").await;
    bob.reads(&channel, "du portable").await;
    alice.reads(&channel, "du portable").await;

    // The portable is stolen: Bob is told, and nothing leaves before his decision.
    let Reply::Devices(devices) = alice.ok(Command::ListDevices).await else {
        panic!("another reply")
    };
    assert_eq!(devices.len(), 2);
    let other = devices.into_iter().find(|device| !device.current).unwrap();
    alice
        .ok(Command::RevokeDevice {
            device: other.id,
            stolen: true,
        })
        .await;
    alice.reach(&channel, EncryptionState::NeedsRekey).await;
    alice
        .ok(Command::RenewSession {
            channel: channel.clone(),
        })
        .await;
    bob.reach(&channel, EncryptionState::KeyChanged).await;
}

#[tokio::test]
async fn a_backup_gives_the_history_back() {
    let (mock, alice, bob, channel) = pair().await;
    agree(&alice, &bob, &channel).await;
    alice.send(&channel, "à garder").await;
    bob.reads(&channel, "à garder").await;
    let passphrase = || secret("bruyère-canot-lanterne-mardi-sifflet");
    let export = |passphrase| Command::ExportBackup { passphrase };
    assert_eq!(
        bob.run(export(secret("court"))).await.unwrap_err(),
        ErrorCode::WeakPassphrase
    );
    let made = bob.ok(export(passphrase())).await;
    let (backup, _) = file(&bob, made).await;
    bob.program.sessions().shut_down().await;

    let bob = Person::new(&mock, &bob.user).await;
    bob.ok(Command::ListDevices).await;
    let name = bob.upload("backup.age", &backup).await;
    let inspect = |passphrase| Command::InspectBackup {
        file: name.clone(),
        passphrase,
    };
    assert_eq!(
        bob.run(inspect(secret("une autre phrase longue")))
            .await
            .unwrap_err(),
        ErrorCode::WrongPassphrase
    );
    let Reply::Backup(summary) = bob.ok(inspect(passphrase())).await else {
        panic!("another reply")
    };
    assert!(summary.messages >= 1);
    bob.ok(Command::ImportBackup {
        file: name.clone(),
        passphrase: passphrase(),
        keep_devices: false,
    })
    .await;
    bob.reads(&channel, "à garder").await;
    // The sessions are never in a backup: a new exchange is necessary (I8).
    assert_eq!(bob.state(&channel).await, EncryptionState::NeedsRekey);
    bob.ok(Command::RenewSession {
        channel: channel.clone(),
    })
    .await;
    for _ in 0..200 {
        if alice.channel(&channel).await.security.renewal_offered {
            break;
        }
        pause().await;
    }
    // The key is the same, so nothing blocks Alice.
    alice
        .ok(Command::AcceptOffer {
            channel: channel.clone(),
        })
        .await;
    bob.reach(&channel, EncryptionState::Encrypted).await;
    alice.send(&channel, "te revoilà").await;
    bob.reads(&channel, "te revoilà").await;
}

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
        _base: base,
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
