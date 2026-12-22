//! The outbox against the simulated server, with failures at each step.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use secrecy::SecretString;
use tss_core::conversation::{Event, Privacy, State};
use tss_core::outbox::{
    Item, OutboxError, Outcome, SharedDatabase, Status, deliver, load, load_all,
};
use tss_mock::{Fault, MockServer, Options};
use tss_stoat::{ApiUrl, Client, ClientConfig, Connector, HumanAction, Id, Nonce};
use tss_store::{Batch, Profile, Space};
use tss_wire as transport;

const SEND: &str = "POST /channels/{target}/messages";
const UPLOAD: &str = "UPLOAD /{tag}";
const HISTORY: Space = Space::new("history");
const RATCHET: Space = Space::new("ratchet");
const PASSPHRASE: &str = "velours-cactus-orbite-lundi";

struct World {
    mock: MockServer,
    client: Client,
    channel: Id,
    database: SharedDatabase,
    base: tempfile::TempDir,
}

async fn world() -> World {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice, &bob);
    let config = ClientConfig {
        request_timeout: Duration::from_secs(2),
        ..ClientConfig::default()
    };
    let client = Connector::discover(ApiUrl::parse(&mock.url()).unwrap(), config)
        .await
        .unwrap()
        .resume(SecretString::from(mock.create_session(&alice)))
        .await
        .unwrap();
    let channel = client
        .open_dm(&Id::parse(bob.id).unwrap(), &HumanAction::from_click())
        .await
        .unwrap()
        .id()
        .clone();
    let base = tempfile::tempdir().unwrap();
    let database = Profile::open(base.path(), "a")
        .unwrap()
        .create(&SecretString::from(PASSPHRASE))
        .unwrap();
    World {
        mock,
        client,
        channel,
        database: SharedDatabase::new(database),
        base,
    }
}

impl World {
    fn clear(&self, text: &str) -> Item {
        let message = State::Plain
            .permit_clear(Privacy::Clear, text.into())
            .unwrap();
        let action = HumanAction::from_click();
        Item::clear(
            self.channel.clone(),
            &message,
            Vec::new(),
            Vec::new(),
            None,
            &action,
        )
        .unwrap()
    }

    fn sealed(&self, envelope: Vec<u8>) -> Item {
        let action = HumanAction::from_click();
        let notice = transport::NOTICE_MESSAGE;
        Item::sealed(
            self.channel.clone(),
            envelope,
            notice,
            Vec::new(),
            None,
            &action,
        )
        .unwrap()
    }

    fn store(&self, item: &Item) {
        let mut batch = Batch::new();
        item.save(&mut batch).unwrap();
        self.database
            .run(|database| Ok(database.commit(&batch)?))
            .unwrap();
    }

    async fn deliver(&self, nonce: &Nonce, privacy: Privacy) -> Result<Outcome, OutboxError> {
        deliver(
            &self.client,
            &self.database,
            nonce,
            || privacy,
            |message, batch| {
                batch.put(HISTORY, message.id.as_str().as_bytes(), b"line");
            },
        )
        .await
    }

    async fn kept(&self, nonce: &Nonce, privacy: Privacy) -> Status {
        match self.deliver(nonce, privacy).await.unwrap() {
            Outcome::Kept(status, _) => {
                assert_eq!(
                    self.database
                        .run(|database| load(database, nonce))
                        .unwrap()
                        .status,
                    status
                );
                status
            }
            Outcome::Delivered(_) => panic!("delivered"),
        }
    }

    async fn delivered(&self, nonce: &Nonce, privacy: Privacy) -> String {
        let Outcome::Delivered(message) = self.deliver(nonce, privacy).await.unwrap() else {
            panic!("not delivered")
        };
        // The item leaves, and the history gets its line, together.
        assert!(matches!(
            self.database.run(|database| load(database, nonce)),
            Err(OutboxError::Missing)
        ));
        let key = message.id.as_str().as_bytes();
        let line = self
            .database
            .run(|database| Ok(database.get(HISTORY, key)?));
        assert!(line.unwrap().is_some());
        message.content.unwrap().into_string()
    }

    /// Texts of the messages that exist on the server.
    async fn on_server(&self) -> Vec<String> {
        self.client
            .fetch_messages(&self.channel, &tss_stoat::MessageQuery::Latest)
            .await
            .unwrap()
            .messages
            .into_iter()
            .filter_map(|message| Some(message.content?.into_string()))
            .collect()
    }

    fn calls(&self, operation: &str) -> usize {
        self.mock
            .records()
            .iter()
            .filter(|record| record.operation == operation)
            .count()
    }
}

#[tokio::test]
async fn a_clear_message_is_delivered_once() {
    let world = world().await;
    let item = world.clear("bonjour");
    world.store(&item);
    assert_eq!(
        world.delivered(&item.nonce, Privacy::Clear).await,
        "bonjour"
    );
    assert_eq!(world.on_server().await, ["bonjour"]);
    world.mock.assert_no_violation();
}

#[tokio::test]
async fn i8_a_lost_answer_does_not_make_a_second_message() {
    let world = world().await;
    let item = world.sealed(vec![7; 100]);
    world.store(&item);
    world.mock.fail_next(SEND, Fault::LostAnswer);
    let kept = world.kept(&item.nonce, Privacy::Encrypted).await;
    assert_eq!(kept, Status::Unknown);
    world.delivered(&item.nonce, Privacy::Encrypted).await;
    assert_eq!(world.on_server().await.len(), 1);
    assert_eq!(world.calls(SEND), 1);
}

#[tokio::test]
async fn i8_each_try_sends_the_same_bytes() {
    let world = world().await;
    let item = world.sealed(vec![7; 100]);
    world.store(&item);
    for fault in [Fault::LostRequest, Fault::Status(500), Fault::LostRequest] {
        world.mock.fail_next(SEND, fault);
        let kept = world.kept(&item.nonce, Privacy::Encrypted).await;
        assert_eq!(kept, Status::Unknown);
    }
    let text = world.delivered(&item.nonce, Privacy::Encrypted).await;
    assert_eq!(transport::decode_text(&text).unwrap(), vec![7; 100]);
    assert_eq!(world.on_server().await, [text]);
}

/// The program stops after the send and before it saves the result.
#[tokio::test]
async fn i8_a_crash_after_the_send_is_repaired_at_the_next_start() {
    let mut world = world().await;
    let item = world.sealed(vec![7; 100]);
    // The ratchet state goes to the disk with the item.
    let mut batch = Batch::new();
    batch.put(RATCHET, b"session", b"after");
    item.save(&mut batch).unwrap();
    world
        .database
        .run(|database| Ok(database.commit(&batch)?))
        .unwrap();

    world.mock.fail_next(SEND, Fault::LostAnswer);
    world.kept(&item.nonce, Privacy::Encrypted).await;

    world.database.close();
    assert!(matches!(
        world.deliver(&item.nonce, Privacy::Encrypted).await,
        Err(OutboxError::Closed)
    ));
    let reopened = Profile::open(world.base.path(), "a")
        .unwrap()
        .unlock(&SecretString::from(PASSPHRASE))
        .unwrap();
    world.database = SharedDatabase::new(reopened);

    let waiting = world.database.run(|database| load_all(database)).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].nonce, item.nonce);
    world.delivered(&item.nonce, Privacy::Encrypted).await;
    assert_eq!(world.on_server().await.len(), 1);
    assert_eq!(world.calls(SEND), 1);
}

#[tokio::test]
async fn i3_a_clear_item_is_not_sent_once_the_conversation_is_protected() {
    let world = world().await;
    let item = world.clear("MARKER");
    world.store(&item);
    let encrypted = State::OfferSent {
        offer: world.channel.clone(),
    }
    .next(Event::AcceptanceReceived)
    .unwrap();
    for privacy in [encrypted.privacy(), Privacy::Blocked] {
        assert!(matches!(
            world.deliver(&item.nonce, privacy).await,
            Err(OutboxError::NoLongerClear)
        ));
    }
    assert!(!world.mock.has_received(b"MARKER"));
    assert_eq!(world.calls(SEND), 0);
}

#[tokio::test]
async fn a_long_envelope_becomes_one_attachment() {
    let world = world().await;
    let item = world.sealed(vec![7; 5_000]);
    world.store(&item);
    // A failed upload publishes nothing, so a new try is safe.
    world.mock.fail_next("UPLOAD", Fault::LostRequest);
    let kept = world.kept(&item.nonce, Privacy::Encrypted).await;
    assert_eq!(kept, Status::Waiting);
    // The file is there, then the message fails: the file is not sent again.
    world.mock.fail_next(SEND, Fault::LostRequest);
    let kept = world.kept(&item.nonce, Privacy::Encrypted).await;
    assert_eq!(kept, Status::Unknown);
    let uploads = world.calls(UPLOAD);

    let text = world.delivered(&item.nonce, Privacy::Encrypted).await;
    assert_eq!(text, transport::NOTICE_MESSAGE);
    assert_eq!(world.calls(UPLOAD), uploads);
    assert!(world.mock.has_received(&[7; 5_000]));
    world.mock.assert_no_violation();
}

#[tokio::test]
async fn a_refused_message_waits_for_the_user() {
    let world = world().await;
    let item = world.clear("bonjour");
    world.store(&item);
    world.mock.fail_next(SEND, Fault::Status(403));
    let kept = world.kept(&item.nonce, Privacy::Clear).await;
    assert_eq!(kept, Status::Refused);
    world.delivered(&item.nonce, Privacy::Clear).await;
}

#[tokio::test]
async fn i7_debug_output_hides_the_content() {
    let world = world().await;
    let text = format!("{:?}", world.clear("MARKER"));
    assert!(!text.contains("MARKER"), "{text}");
}
