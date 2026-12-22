//! Views of hostile objects: what the interface would use must be safe, and what it shows must
//! keep its marks, because the interface signals them.
#![allow(clippy::unwrap_used)]

use std::time::SystemTime;

use serde_json::{Value, json};
use tss_core::media::{MediaBook, MediaSource};
use tss_core::views::{Views, error};
use tss_ipc::{
    ConversationSecurity, ErrorCode, MediaKind, MessageId, MessageView, Protection, ReactionEmoji,
    Relationship, ServerView, SystemNotice, UndecryptableReason,
};
use tss_stoat::model::{Message, Server, User};
use tss_stoat::state::StoatState;
use tss_stoat::{ApiErrorKind, Error, Id};

const ME: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA0";
const OTHER: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA1";
const ROOM: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA2";
const EMOJI: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA3";

fn with_views<T>(make: impl FnOnce(&Views<'_>) -> T) -> T {
    with_book(&MediaBook::default(), make)
}

fn with_book<T>(media: &MediaBook, make: impl FnOnce(&Views<'_>) -> T) -> T {
    make(&Views {
        state: &StoatState::new(Id::parse(ME).unwrap()),
        media,
        security: &|_| ConversationSecurity::default(),
        now: SystemTime::now(),
    })
}

fn message(protection: Protection) -> MessageView {
    let message: Message = serde_json::from_value(json!({
        "_id": OTHER, "channel": ROOM, "author": OTHER,
        "content": "the body",
        "masquerade": { "name": "Admin" },
        "attachments": [{
            "_id": "file", "tag": "attachments", "filename": "../../evil\u{202E}gnp.exe", "size": 3,
            "metadata": { "type": "Image", "width": 4, "height": 5 }, "content_type": "image/svg+xml"
        }],
        "embeds": [
            { "type": "Website", "title": "Bank", "url": "javascript:alert(1)" },
            { "type": "Website", "title": "Site", "url": "HTTPS://example.org/" },
            { "type": "Website" }, { "type": "None" }
        ],
        "reactions": { "👍": [ME], EMOJI: [OTHER], "🎉": [] }
    }))
    .unwrap();
    with_views(|views| {
        views.message(&message, protection, |id| {
            MessageId::new(id.as_str()).unwrap()
        })
    })
}

#[test]
fn i6_a_link_preview_cannot_carry_a_script() {
    let view = message(Protection::Clear);
    let urls: Vec<_> = view.embeds.iter().map(|e| e.url.as_deref()).collect();
    assert_eq!(urls, [None, Some("HTTPS://example.org/")]);
    // An SVG image is a program: it is only a file to download.
    assert_eq!(view.attachments[0].kind, MediaKind::File);
    assert_eq!(view.masquerade_name.as_deref(), Some("Admin"));
    let emojis: Vec<_> = view.reactions.into_iter().map(|r| r.emoji).collect();
    assert!(
        matches!(&emojis[..], [ReactionEmoji::Custom(id), ReactionEmoji::Unicode(thumb)]
            if id.as_str() == EMOJI && thumb == "👍")
    );
}

#[test]
fn i6_ciphertext_and_forged_previews_are_not_shown() {
    let reason = UndecryptableReason::Damaged;
    for protection in [Protection::Encrypted, Protection::Undecryptable(reason)] {
        let view = message(protection);
        assert_eq!(view.content, "");
        assert!(view.attachments.is_empty() && view.embeds.is_empty());
    }
    // The red alert needs the text, but not the previews of the instance.
    let alert = message(Protection::ClearInEncrypted);
    assert_eq!(alert.content, "the body");
    assert!(alert.embeds.is_empty());
}

fn server(change: impl FnOnce(&mut Value)) -> ServerView {
    let mut server = json!({
        "_id": ROOM, "owner": OTHER, "name": "x", "channels": [ME, OTHER], "default_permissions": 0,
        "roles": {}, "categories": []
    });
    change(&mut server);
    let server: Server = serde_json::from_value(server).unwrap();
    with_views(|views| views.server(&server))
}

#[test]
fn i6_a_role_colour_is_only_a_colour() {
    for (colour, shown) in [
        ("#a1B2c3", true),
        ("#fff", true),
        ("red;background:url(https://evil.example)", false),
        ("linear-gradient(red, blue)", false),
        ("var(--badge)", false),
        ("#12345", false),
        ("#é1", false),
    ] {
        let view = server(|server| {
            server["roles"][EMOJI] = json!({
                "_id": EMOJI, "name": "r", "permissions": { "a": -1, "d": 0 }, "colour": colour
            });
        });
        assert_eq!(view.roles[0].colour.is_some(), shown, "{colour}");
    }
}

#[test]
fn a_strange_category_does_not_hide_its_channels() {
    let view = server(|server| {
        server["categories"] = json!([
            { "id": "../x", "title": "bad", "channels": [ME] },
            { "id": "good", "title": "good", "channels": [OTHER] }
        ]);
    });
    assert_eq!(view.categories.len(), 1);
    assert_eq!(view.channels.len(), 1);
    assert_eq!(view.channels[0].as_str(), ME);
}

fn user(id: &str, relationship: &str) -> User {
    serde_json::from_value(json!({
        "_id": id, "username": "a\u{202E}b", "discriminator": "0001", "display_name": "",
        "relationship": relationship, "online": false,
        "avatar": { "_id": "face", "tag": "avatars", "filename": "a.png", "size": 1,
            "metadata": { "type": "File" }, "content_type": "image/png" }
    }))
    .unwrap()
}

#[test]
fn i6_nobody_else_can_be_me() {
    with_views(|views| {
        let stranger = views.user(&user(OTHER, "User"));
        assert_eq!(stranger.relationship, Relationship::None);
        assert_eq!(
            views.user(&user(ME, "Friend")).relationship,
            Relationship::Me
        );
        // The interface signals this character. It must arrive there.
        assert!(stranger.username.contains('\u{202E}'));
        assert_eq!(stranger.shown_name(), stranger.username);
    });
}

#[test]
fn a_file_keeps_its_handle() {
    let book = MediaBook::default();
    let face = |book| {
        with_book(book, |views| {
            views.user(&user(OTHER, "None")).avatar.unwrap()
        })
    };
    let handle = face(&book);
    assert_eq!(handle, face(&book));
    assert!(matches!(
        book.source(&handle),
        Some(MediaSource::Image { .. })
    ));
    book.clear();
    assert_eq!(book.source(&handle), None);
}

#[test]
fn an_unknown_notice_is_not_empty_text() {
    let message: Message = serde_json::from_value(json!({
        "_id": OTHER, "channel": ROOM, "author": OTHER, "system": { "type": "from_the_future" }
    }))
    .unwrap();
    let view = with_views(|views| {
        views.message(&message, Protection::Clear, |id| {
            MessageId::new(id.as_str()).unwrap()
        })
    });
    assert_eq!(view.system, Some(SystemNotice::Unknown));
}

#[test]
fn errors_have_a_stable_code() {
    let api = |status, kind| error(&Error::Api { status, kind }).code;
    assert_eq!(
        api(401, ApiErrorKind::InvalidSession),
        ErrorCode::NotLoggedIn
    );
    assert_eq!(
        api(403, ApiErrorKind::MissingPermission("x".into())),
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        api(500, ApiErrorKind::Other(String::new())),
        ErrorCode::InstanceRejected
    );
    let slow = error(&Error::Api {
        status: 429,
        kind: ApiErrorKind::InSlowmode {
            retry_after: std::time::Duration::from_secs(3),
        },
    });
    assert_eq!(
        (slow.code, slow.retry_after_ms),
        (ErrorCode::RateLimited, Some(3000))
    );
}
