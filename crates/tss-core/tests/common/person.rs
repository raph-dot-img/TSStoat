//! A whole program with its account, on the simulated server.

use std::time::Duration;

use bytes::Bytes;
use tokio::sync::broadcast::Receiver;
use tss_core::program::{ChosenFile, Program};
use tss_ipc::{
    ChannelId, ChannelView, Command, Delivery, EncryptionState, ErrorCode, Event, MessageId,
    MessagePage, MessageView, PageAnchor, Privacy, Protection, Reply, RequestId, UploadId, UserId,
};
use tss_mock::{MockServer, Options, TestUser};

use super::*;

pub struct Person {
    pub program: Program,
    pub events: Receiver<Event>,
    pub user: TestUser,
    base: tempfile::TempDir,
}

impl Person {
    pub async fn new(mock: &MockServer, user: &TestUser) -> Self {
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
            base,
        }
    }

    /// The directory of the profile.
    pub fn base(&self) -> &std::path::Path {
        self.base.path()
    }

    pub fn id(&self) -> UserId {
        UserId::new(&self.user.id).unwrap()
    }

    pub async fn run(&self, command: Command) -> Result<Reply, ErrorCode> {
        run(&self.program, command).await
    }

    pub async fn ok(&self, command: Command) -> Reply {
        self.run(command).await.unwrap()
    }

    pub async fn page(&self, channel: &ChannelId) -> MessagePage {
        let command = Command::FetchMessages {
            channel: channel.clone(),
            anchor: PageAnchor::Latest,
        };
        match self.ok(command).await {
            Reply::Messages(page) => page,
            other => panic!("{other:?}"),
        }
    }

    pub async fn channel(&self, channel: &ChannelId) -> ChannelView {
        let Reply::Snapshot(snapshot) = self.ok(Command::Snapshot).await else {
            panic!("another reply")
        };
        let found = snapshot.channels.into_iter().find(|c| c.id == *channel);
        found.unwrap()
    }

    pub async fn snapshot(&self) -> tss_ipc::Snapshot {
        match self.ok(Command::Snapshot).await {
            Reply::Snapshot(snapshot) => *snapshot,
            other => panic!("{other:?}"),
        }
    }

    /// Waits until the outbox of a channel is empty on the page.
    pub async fn idle(&self, channel: &ChannelId) {
        pause().await;
        for _ in 0..200 {
            let page = self.page(channel).await.messages;
            if page.iter().all(|m| m.delivery == Delivery::Sent) {
                return pause().await;
            }
            pause().await;
        }
        panic!("the outbox is not empty")
    }

    pub async fn state(&self, channel: &ChannelId) -> EncryptionState {
        self.channel(channel).await.security.state
    }

    pub async fn reach(&self, channel: &ChannelId, state: EncryptionState) {
        for _ in 0..400 {
            if self.state(channel).await == state {
                return;
            }
            pause().await;
        }
        panic!("{:?}, not {state:?}", self.channel(channel).await.security)
    }

    /// Waits for a message that the program shows without any request.
    pub async fn sees(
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

    pub async fn reads(&self, channel: &ChannelId, text: &str) -> MessageView {
        let message = self
            .sees(channel, |m| {
                m.content == text && m.delivery == Delivery::Sent
            })
            .await;
        assert_eq!(message.protection, Protection::Encrypted);
        message
    }

    pub async fn send(&self, channel: &ChannelId, text: &str) -> MessageView {
        self.send_with(channel, text, Vec::new(), Vec::new())
            .await
            .unwrap()
    }

    pub async fn send_with(
        &self,
        channel: &ChannelId,
        text: &str,
        replies: Vec<MessageId>,
        uploads: Vec<UploadId>,
    ) -> Result<MessageView, ErrorCode> {
        self.send_seen(channel, text, replies, uploads, Privacy::Encrypted)
            .await
    }

    pub async fn send_seen(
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

    pub async fn upload(&self, name: &str, bytes: &[u8]) -> UploadId {
        let file = ChosenFile {
            name: name.into(),
            keep_metadata: false,
            bytes: Bytes::copy_from_slice(bytes),
        };
        self.program.upload(file).await.unwrap().id
    }

    pub async fn restart(&mut self) {
        // Nothing stays in memory: the program starts from its database.
        self.program.sessions().shut_down().await;
        self.events = self.program.sessions().subscribe();
        unlock(&self.program).await;
        until(&mut self.events, online).await;
    }
}

pub async fn pause() {
    tokio::time::sleep(Duration::from_millis(25)).await;
}

/// Alice and Bob have a conversation in clear text.
pub async fn pair() -> (MockServer, Person, Person, ChannelId) {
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

pub async fn agree(alice: &Person, bob: &Person, channel: &ChannelId) {
    let place = || channel.clone();
    alice
        .ok(Command::OfferEncryption { channel: place() })
        .await;
    bob.reach(channel, EncryptionState::OfferReceived).await;
    bob.ok(Command::AcceptOffer { channel: place() }).await;
    bob.reach(channel, EncryptionState::Encrypted).await;
    alice.reach(channel, EncryptionState::Encrypted).await;
}
