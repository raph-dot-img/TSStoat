//! Messages from the click to the instance and back, against the simulated server.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use bytes::Bytes;
use common::*;
use serde_json::json;
use tokio::sync::broadcast::Receiver;
use tss_core::program::{ChosenFile, Program};
use tss_ipc::{
    ChannelId, Command, Delivery, ErrorCode, Event, FileMetadata, FriendAction, MessageId,
    MessagePage, MessageView, PageAnchor, Privacy, Protection, ReactionEmoji, Relationship, Reply,
    RequestId, Settings, UploadId, UserId,
};
use tss_mock::{Fault, Hostility, MockServer, Options, TestUser};

struct Scene {
    mock: MockServer,
    alice: TestUser,
    bob: TestUser,
    program: Program,
    events: Receiver<Event>,
    channel: ChannelId,
    _base: tempfile::TempDir,
}

/// Alice is signed in, and has a conversation with Bob.
async fn scene() -> Scene {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice, &bob);
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();
    create(&program).await;
    run(&program, login(&mock, &alice)).await.unwrap();
    until(&mut events, online).await;
    let user = UserId::new(&bob.id).unwrap();
    let reply = run(&program, Command::OpenDirect { user }).await.unwrap();
    let Reply::Channel(channel) = reply else {
        panic!("another reply")
    };
    Scene {
        mock,
        alice,
        bob,
        program,
        events,
        channel: channel.id,
        _base: base,
    }
}

impl Scene {
    fn message(&self, request: &str, content: &str) -> Command {
        Command::SendMessage {
            request: RequestId::new(request).unwrap(),
            channel: self.channel.clone(),
            content: content.into(),
            replies: Vec::new(),
            mention_replied: false,
            uploads: Vec::new(),
            expected_privacy: Privacy::Clear,
        }
    }

    async fn send(&self, request: &str, content: &str) -> MessageView {
        self.queue(self.message(request, content)).await
    }

    async fn queue(&self, command: Command) -> MessageView {
        match run(&self.program, command).await.unwrap() {
            Reply::Queued(message) => *message,
            other => panic!("{other:?}"),
        }
    }

    async fn page(&self, command: Command) -> MessagePage {
        match run(&self.program, command).await.unwrap() {
            Reply::Messages(page) => page,
            other => panic!("{other:?}"),
        }
    }

    async fn latest(&self) -> MessagePage {
        self.page(Command::FetchMessages {
            channel: self.channel.clone(),
            anchor: PageAnchor::Latest,
        })
        .await
    }

    /// Waits for this message in this form.
    async fn message_that(
        &mut self,
        id: &MessageId,
        wanted: impl Fn(&MessageView) -> bool,
    ) -> MessageView {
        let mut found = None;
        let slot = std::cell::RefCell::new(&mut found);
        until(&mut self.events, |event| match event {
            Event::Message(message) if message.id == *id && wanted(message) => {
                **slot.borrow_mut() = Some((**message).clone());
                true
            }
            _ => false,
        })
        .await;
        found.unwrap()
    }

    async fn sent(&mut self, id: &MessageId) -> MessageView {
        self.message_that(id, |message| message.delivery == Delivery::Sent)
            .await
    }

    fn sends(&self) -> usize {
        let records = self.mock.records();
        records
            .iter()
            .filter(|record| record.operation == "POST /channels/{target}/messages")
            .count()
    }

    async fn upload(&self, name: &str, bytes: &'static [u8]) -> UploadId {
        let file = ChosenFile {
            name: name.into(),
            keep_metadata: false,
            bytes: Bytes::from_static(bytes),
        };
        self.program.upload(file).await.unwrap().id
    }
}

#[tokio::test]
async fn a_message_keeps_its_name_from_the_click_to_the_end() {
    let mut scene = scene().await;
    let queued = scene.send("r1", "hi **Bob**").await;
    assert_eq!(queued.delivery, Delivery::Queued);
    let sent = scene.sent(&queued.id).await;
    assert_eq!(sent.content, "hi **Bob**");
    assert_eq!(sent.protection, Protection::Clear);

    // The page of the instance shows it once, under the same name.
    let page = scene.latest().await;
    let names: Vec<_> = page.messages.iter().map(|m| &m.id).collect();
    assert_eq!(names, [&queued.id]);
    assert!(!page.has_older && !page.has_newer);

    // The same click again gives the same message.
    let again = scene.send("r1", "hi **Bob**").await;
    assert_eq!(again.id, queued.id);
    assert_eq!(again.delivery, Delivery::Sent);
    assert_eq!(scene.sends(), 1);

    // Bob answers.
    let id = scene
        .mock
        .post(scene.channel.as_str(), &scene.bob.id, "hi Alice");
    let id = MessageId::new(id).unwrap();
    let answer = scene.sent(&id).await;
    assert_eq!(answer.author.as_str(), scene.bob.id);
    until(&mut scene.events, |event| {
        matches!(event, Event::Channel(channel) if channel.id == answer.channel && channel.unread)
    })
    .await;
    scene.mock.assert_no_violation();
}

#[tokio::test]
async fn edit_react_pin_reply_and_delete() {
    let mut scene = scene().await;
    // Stoat has no pinned message in a private conversation.
    let name = "Otters".to_owned();
    let reply = run(&scene.program, Command::CreateServer { name }).await;
    let Reply::Server(server) = reply.unwrap() else {
        panic!("another reply")
    };
    let order = Command::CreateServerChannel {
        server: server.id,
        name: "burrow".into(),
    };
    let Reply::Channel(channel) = run(&scene.program, order).await.unwrap() else {
        panic!("another reply")
    };
    scene.channel = channel.id;
    let id = scene.send("r1", "first").await.id;
    scene.sent(&id).await;

    let edit = Command::EditMessage {
        message: id.clone(),
        content: "corrected".into(),
        expected_privacy: Privacy::Clear,
    };
    run(&scene.program, edit).await.unwrap();
    let edited = scene.message_that(&id, |m| m.content == "corrected").await;
    assert!(edited.edited_at.is_some());

    let reaction = |on| Command::SetReaction {
        message: id.clone(),
        emoji: ReactionEmoji::Unicode("👍".into()),
        on,
        expected_privacy: Privacy::Clear,
    };
    run(&scene.program, reaction(true)).await.unwrap();
    let liked = scene.message_that(&id, |m| !m.reactions.is_empty()).await;
    assert_eq!(liked.reactions[0].users.len(), 1);
    run(&scene.program, reaction(false)).await.unwrap();
    scene.message_that(&id, |m| m.reactions.is_empty()).await;

    let pin = Command::SetPinned {
        message: id.clone(),
        pinned: true,
    };
    run(&scene.program, pin).await.unwrap();
    scene.message_that(&id, |m| m.pinned).await;
    let channel = scene.channel.clone();
    let pinned = scene.page(Command::FetchPinned { channel }).await;
    assert_eq!(pinned.messages[0].id, id);

    let mut reply = scene.message("r2", "reply");
    if let Command::SendMessage { replies, .. } = &mut reply {
        replies.push(id.clone());
    }
    let reply = scene.queue(reply).await;
    let reply = scene.sent(&reply.id).await;
    assert_eq!(reply.replies, std::slice::from_ref(&id));

    let message = id.clone();
    run(&scene.program, Command::DeleteMessage { message })
        .await
        .unwrap();
    until(
        &mut scene.events,
        |event| matches!(event, Event::MessageRemoved { message, .. } if *message == id),
    )
    .await;
    scene.mock.assert_no_violation();
}

#[tokio::test]
async fn i4_a_message_for_another_privacy_does_not_leave() {
    let scene = scene().await;
    let mut command = scene.message("r1", "SECRET");
    if let Command::SendMessage {
        expected_privacy, ..
    } = &mut command
    {
        *expected_privacy = Privacy::Encrypted;
    }
    let error = run(&scene.program, command).await.unwrap_err();
    assert_eq!(error, ErrorCode::PrivacyMismatch);
    assert_eq!(scene.sends(), 0);
    assert!(!scene.mock.has_received(b"SECRET"));
}

#[tokio::test]
async fn a_lost_answer_gives_one_message() {
    let mut scene = scene().await;
    scene
        .mock
        .fail_next("POST /channels/{target}/messages", Fault::LostAnswer);
    let first = scene.send("r1", "one").await.id;
    let second = scene.send("r2", "two").await.id;
    scene.sent(&second).await;
    let page = scene.latest().await;
    let names: Vec<_> = page.messages.iter().map(|m| &m.id).collect();
    assert_eq!(names, [&first, &second]);
    assert!(page.messages.iter().all(|m| m.delivery == Delivery::Sent));
}

/// The event of the instance shows the message before the answer to the sending.
#[tokio::test]
async fn a_late_answer_does_not_bring_a_deleted_message_back() {
    let mut scene = scene().await;
    scene
        .mock
        .fail_next("POST /channels/{target}/messages", Fault::Delay(700));
    let message = scene.send("r1", "gone").await.id;
    scene
        .message_that(&message, |m| m.delivery == Delivery::Sent)
        .await;
    let delete = Command::DeleteMessage {
        message: message.clone(),
    };
    run(&scene.program, delete).await.unwrap();
    until(
        &mut scene.events,
        |event| matches!(event, Event::MessageRemoved { message: gone, .. } if *gone == message),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    while let Ok(event) = scene.events.try_recv() {
        assert!(!matches!(event, Event::Message(_)), "{event:?}");
    }
}

#[tokio::test]
async fn a_refused_message_waits_for_the_user() {
    let mut scene = scene().await;
    let refuse = || {
        let operation = "POST /channels/{target}/messages";
        scene.mock.fail_next(operation, Fault::Status(403));
    };
    refuse();
    refuse();
    let first = scene.send("r1", "one").await.id;
    let is_failed = |m: &MessageView| {
        matches!(
            m.delivery,
            Delivery::Failed {
                can_retry: true,
                ..
            }
        )
    };
    let second = scene.send("r2", "two").await.id;
    scene.message_that(&second, is_failed).await;
    // Both stay visible at the end of the conversation.
    let page = scene.latest().await;
    assert!(page.messages.len() == 2 && page.messages.iter().all(is_failed));

    let retry = Command::RetryMessage {
        message: first.clone(),
        expected_privacy: Privacy::Clear,
    };
    run(&scene.program, retry).await.unwrap();
    scene.sent(&first).await;
    let message = second.clone();
    run(&scene.program, Command::DiscardMessage { message })
        .await
        .unwrap();
    until(
        &mut scene.events,
        |event| matches!(event, Event::MessageRemoved { message, .. } if *message == second),
    )
    .await;
    assert_eq!(scene.latest().await.messages.len(), 1);
}

#[tokio::test]
async fn i9_nothing_leaves_by_itself_after_a_restart() {
    let mut scene = scene().await;
    for _ in 0..4 {
        let operation = "POST /channels/{target}/messages";
        scene.mock.fail_next(operation, Fault::LostRequest);
    }
    let queued = scene.send("r1", "later").await;
    while scene.sends() == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    run(&scene.program, Command::Lock).await.unwrap();
    let before = scene.sends();
    unlock(&scene.program).await;
    until(&mut scene.events, online).await;

    let page = scene.latest().await;
    assert_eq!(page.messages.len(), 1);
    let held = &page.messages[0];
    assert_eq!((&held.id, &*held.content), (&queued.id, "later"));
    assert!(matches!(
        held.delivery,
        Delivery::Failed {
            can_retry: true,
            ..
        }
    ));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(scene.sends(), before);

    let retry = Command::RetryMessage {
        message: queued.id.clone(),
        expected_privacy: Privacy::Clear,
    };
    run(&scene.program, retry).await.unwrap();
    scene.sent(&queued.id).await;
    assert_eq!(scene.latest().await.messages.len(), 1);
}

#[tokio::test]
async fn files_leave_with_their_message() {
    let mut scene = scene().await;
    let upload = scene.upload("notes.txt", b"the text").await;
    let mut command = scene.message("r1", "");
    if let Command::SendMessage { uploads, .. } = &mut command {
        uploads.push(upload.clone());
    }
    let queued = scene.queue(command.clone()).await;
    let file = &queued.attachments[0];
    assert_eq!((&*file.name, file.size), ("notes.txt", 8));
    assert_eq!(
        scene.program.media(file.media.clone()).await.unwrap().bytes,
        "the text"
    );
    let sent = scene.sent(&queued.id).await;
    let found = scene
        .program
        .media(sent.attachments[0].media.clone())
        .await
        .unwrap();
    assert_eq!(found.bytes, "the text");
    assert_eq!(found.mime, "application/octet-stream");

    // The message took the file: another one cannot use it.
    if let Command::SendMessage { request, .. } = &mut command {
        *request = RequestId::new("r2").unwrap();
    }
    let error = run(&scene.program, command).await.unwrap_err();
    assert_eq!(error, ErrorCode::NotFound);
    // A handle that the program did not make leads nowhere.
    let forged = tss_ipc::MediaRef::new("m999").unwrap();
    let error = scene.program.media(forged).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn uploads_say_what_happened_to_the_metadata() {
    let scene = scene().await;
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    for (bytes, keep_metadata, expected) in [
        (png.clone(), false, FileMetadata::Removed),
        (png, true, FileMetadata::Kept),
        (b"text".to_vec(), false, FileMetadata::NotApplicable),
    ] {
        let file = ChosenFile {
            name: "x".into(),
            keep_metadata,
            bytes: bytes.into(),
        };
        let receipt = scene.program.upload(file).await.unwrap();
        assert_eq!(receipt.metadata, expected);
    }
}

#[tokio::test]
async fn i6_replayed_and_reordered_events_change_nothing() {
    let mut scene = scene().await;
    scene.mock.set_hostility(Hostility {
        replay: true,
        ..Hostility::default()
    });
    let id = scene.send("r1", "one").await.id;
    scene.sent(&id).await;
    let answer = scene
        .mock
        .post(scene.channel.as_str(), &scene.bob.id, "two");
    scene.sent(&MessageId::new(&answer).unwrap()).await;
    assert_eq!(scene.latest().await.messages.len(), 2);

    // The instance says that Bob used our nonce: it is not our message.
    scene
        .mock
        .fail_next("POST /channels/{target}/messages", Fault::Status(403));
    let mine = scene.send("r2", "three").await.id;
    let forged = json!({
        "type": "Message", "_id": "01ZZZZZZZZZZZZZZZZZZZZZZZZ", "channel": scene.channel,
        "author": scene.bob.id, "content": "forged", "nonce": mine,
    });
    scene.mock.send_event(&scene.alice, &forged);
    scene
        .sent(&MessageId::new("01ZZZZZZZZZZZZZZZZZZZZZZZZ").unwrap())
        .await;
    let page = scene.latest().await;
    assert!(
        page.messages
            .iter()
            .any(|m| m.id == mine && m.content == "three")
    );
}

#[tokio::test]
async fn searches_and_read_marks() {
    let mut scene = scene().await;
    let id = scene
        .mock
        .post(scene.channel.as_str(), &scene.bob.id, "Meeting at the Café");
    scene.sent(&MessageId::new(&id).unwrap()).await;
    for command in [
        Command::SearchLocal {
            channel: None,
            query: "café".into(),
        },
        Command::SearchInstance {
            channel: scene.channel.clone(),
            query: "Café".into(),
        },
    ] {
        let page = scene.page(command).await;
        assert_eq!(page.messages.len(), 1);
    }

    // Without read receipts, the instance learns nothing.
    let quiet = Settings {
        send_read_receipts: false,
        ..Settings::default()
    };
    run(&scene.program, Command::SetSettings(quiet))
        .await
        .unwrap();
    let channel = scene.channel.clone();
    let before = scene.mock.records().len();
    run(&scene.program, Command::MarkRead { channel })
        .await
        .unwrap();
    until(
        &mut scene.events,
        |event| matches!(event, Event::Channel(channel) if !channel.unread),
    )
    .await;
    assert_eq!(scene.mock.records().len(), before);
}

#[tokio::test]
async fn changes_of_people_and_servers_reach_the_page() {
    let mut scene = scene().await;
    let user = UserId::new(&scene.bob.id).unwrap();
    let block = Command::Friend {
        user,
        action: FriendAction::Block,
    };
    run(&scene.program, block).await.unwrap();
    until(
        &mut scene.events,
        |event| matches!(event, Event::User(user) if user.relationship == Relationship::Blocked),
    )
    .await;

    let name = "Otters".to_owned();
    let reply = run(&scene.program, Command::CreateServer { name })
        .await
        .unwrap();
    let Reply::Server(server) = reply else {
        panic!("another reply")
    };
    assert!(server.abilities.manage_server);
    let id = server.id.clone();
    until(
        &mut scene.events,
        |event| matches!(event, Event::Server(server) if server.id == id),
    )
    .await;
    let Reply::Snapshot(snapshot) = run(&scene.program, Command::Snapshot).await.unwrap() else {
        panic!("another reply")
    };
    assert_eq!(snapshot.servers.len(), 1);

    run(&scene.program, Command::LeaveServer { server: id.clone() })
        .await
        .unwrap();
    until(
        &mut scene.events,
        |event| matches!(event, Event::ServerRemoved(server) if *server == id),
    )
    .await;
}

#[tokio::test]
async fn a_moderator_cleans_a_channel() {
    let mut scene = scene().await;
    let club = Command::CreateServer {
        name: "Club".into(),
    };
    let Reply::Server(club) = run(&scene.program, club).await.unwrap() else {
        panic!("not a server")
    };
    let direct = scene.channel.clone();
    let private = scene.send("r0", "private").await;
    scene.sent(&private.id).await;
    let news = Command::CreateServerChannel {
        server: club.id.clone(),
        name: "news".into(),
    };
    let Reply::Channel(news) = run(&scene.program, news).await.unwrap() else {
        panic!("not a channel")
    };
    scene.channel = news.id;
    for content in ["ad", "another ad", "keep"] {
        let channel = scene.channel.as_str();
        scene.mock.post(channel, &scene.bob.id, content);
    }
    let messages = scene.latest().await.messages;
    let names: Vec<MessageId> = messages.iter().map(|m| m.id.clone()).collect();

    let like = Command::SetReaction {
        message: names[2].clone(),
        emoji: ReactionEmoji::Unicode("👍".into()),
        on: true,
        expected_privacy: Privacy::Clear,
    };
    run(&scene.program, like).await.unwrap();
    scene
        .message_that(&names[2], |m| !m.reactions.is_empty())
        .await;
    let message = names[2].clone();
    run(&scene.program, Command::ClearReactions { message })
        .await
        .unwrap();
    scene
        .message_that(&names[2], |m| m.reactions.is_empty())
        .await;

    let delete = |messages: &[MessageId]| Command::DeleteMessages {
        messages: messages.to_vec(),
    };
    for wrong in [&[][..], &[names[0].clone(), private.id.clone()]] {
        assert_eq!(
            run(&scene.program, delete(wrong)).await.unwrap_err(),
            ErrorCode::BadRequest
        );
    }
    run(&scene.program, delete(&names[..2])).await.unwrap();
    let left = scene.latest().await.messages;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, names[2]);
    scene.channel = direct;
    assert_eq!(scene.latest().await.messages.len(), 1);

    // Without read receipts, the instance learns nothing about the server either.
    let quiet = Settings {
        send_read_receipts: false,
        ..Settings::default()
    };
    run(&scene.program, Command::SetSettings(quiet))
        .await
        .unwrap();
    let before = scene.mock.records().len();
    let server = club.id;
    run(&scene.program, Command::MarkServerRead { server })
        .await
        .unwrap();
    until(
        &mut scene.events,
        |event| matches!(event, Event::Channel(channel) if channel.server.is_some() && !channel.unread),
    )
    .await;
    assert_eq!(scene.mock.records().len(), before);
    scene.mock.assert_no_violation();
}
