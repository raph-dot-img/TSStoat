//! Encrypted conversations between real databases. The channel is a list of
//! messages, as a Stoat server would show them.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};

use secrecy::SecretString;
use tss_core::conversation::{Privacy, Side, State};
use tss_core::outbox::{self, Item, SharedDatabase};
use tss_core::secure::{
    Click, ContactTrust, Incoming, Kind, LineBody, Secure, SecureError, lines, note_delivery,
};
use tss_crypto::wire::{AccountId, Body, Envelope};
use tss_crypto::{Change, CryptoError, Draft, Engine, LinkRequest};
use tss_stoat::{HumanAction, Id};
use tss_store::{Batch, Profile, Space};

const NOW: u64 = 1_798_000_000_000;
const DAY: u64 = 86_400_000;
const HOST: &str = "stoat.test";

fn id(text: &str) -> Id {
    Id::parse(format!("01{text:0>24}")).unwrap()
}

fn message_id(number: usize) -> Id {
    id(&format!("M{number}"))
}

fn channel() -> Id {
    id("CHANNE1")
}

struct Device {
    secure: Secure,
    database: SharedDatabase,
    user: Id,
    kind: Kind,
    now: u64,
    _directory: tempfile::TempDir,
}

fn empty_database() -> (tempfile::TempDir, SharedDatabase) {
    let directory = tempfile::tempdir().unwrap();
    let database = Profile::open(directory.path(), "a")
        .unwrap()
        .create(&SecretString::from("velours-cactus-orbite-lundi"))
        .unwrap();
    (directory, SharedDatabase::new(database))
}

fn text(words: &str) -> Draft {
    Draft::new(Body::Text(words.to_owned()))
}

impl Device {
    fn new(user: &Id, kind: Kind) -> Self {
        let (directory, database) = empty_database();
        assert!(!Secure::exists(&database).unwrap());
        let secure = Secure::create(database.clone(), HOST, user, NOW).unwrap();
        Self {
            secure,
            database,
            user: user.clone(),
            kind,
            now: NOW,
            _directory: directory,
        }
    }

    /// A second device of the same account.
    fn link(&mut self) -> Self {
        let request = LinkRequest::new();
        let now = self.now;
        let package = self.secure.link_device(&request.recipient(), b"", now);
        let opened = request.open(&package.unwrap(), now).unwrap();
        let (engine, changes) = opened.link(now).unwrap();
        let (directory, database) = empty_database();
        let secure = Secure::adopt(database.clone(), engine, &changes).unwrap();
        Self {
            secure,
            database,
            user: self.user.clone(),
            kind: self.kind.clone(),
            now,
            _directory: directory,
        }
    }

    /// The program stops, and starts again with what is in the database.
    fn restart(&mut self) {
        self.secure = Secure::open(self.database.clone(), HOST, &self.user).unwrap();
    }

    fn click<T>(&mut self, run: impl FnOnce(&mut Secure, &Click<'_>) -> T) -> T {
        let (channel, action) = (channel(), HumanAction::from_click());
        let click = Click {
            channel: &channel,
            kind: &self.kind.clone(),
            after: None,
            replaces: None,
            action: &action,
            now: self.now,
        };
        run(&mut self.secure, &click)
    }

    fn state(&self) -> State {
        let conversation = self.secure.conversation(&channel()).unwrap();
        conversation.map_or(State::Plain, |c| c.state)
    }

    fn privacy(&self) -> Privacy {
        self.secure.privacy(&channel()).unwrap()
    }

    fn send(&mut self, words: &str) -> Result<Item, SecureError> {
        self.send_draft(text(words))
    }

    fn send_draft(&mut self, draft: Draft) -> Result<Item, SecureError> {
        let group = self.kind == Kind::Group;
        self.click(|secure, click| match group {
            true => secure.send_group(click, Privacy::Encrypted, draft, Vec::new()),
            false => secure.send_private(click, Privacy::Encrypted, draft, Vec::new()),
        })
        .map(|sent| sent.item)
    }

    /// The texts of the history, and whether Stoat has them.
    fn history(&self) -> Vec<(String, bool)> {
        let messages = self.secure.messages(&channel()).unwrap();
        let text = |body: &Body| match body {
            Body::Text(text) => text.clone(),
            other => other.kind().to_owned(),
        };
        messages
            .iter()
            .map(|m| (text(&m.content.body), m.stoat_id.is_some()))
            .collect()
    }

    fn lose_sessions(&mut self) {
        let space = Space::new("signal_session");
        let entries = self.database.run(|db| Ok(db.scan(space)?)).unwrap();
        let mut batch = Batch::new();
        for entry in entries {
            batch.delete(space, &entry.unwrap().key);
        }
        self.database.run(|db| Ok(db.commit(&batch)?)).unwrap();
        self.restart();
    }
}

/// Edits of other members and edits of control messages change nothing.
#[test]
fn i6_only_the_author_edits_a_text() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let item = bob.send("original").unwrap();
    channel.publish(&mut bob, &item);
    let original = bob.secure.messages(&self::channel()).unwrap().remove(0);
    let mut forged = original.clone();
    forged.content.sender.user = alice.user.as_str().parse().unwrap();
    forged.content.logical_id.0[0] ^= 1;
    forged.content.body = Body::Edit {
        target: original.content.logical_id,
        text: "forged".into(),
    };
    let shown = lines(&[original.clone(), forged.clone()]).unwrap();
    assert_eq!(shown[0].body, LineBody::Text("original".into()));
    forged.content.sender = original.content.sender.clone();
    let shown = lines(&[forged, original]).unwrap();
    assert_eq!(shown[0].body, LineBody::Text("forged".into()));
}

/// A channel of the server.
#[derive(Default)]
struct Channel(Vec<(Id, Id, Vec<u8>)>);

impl Channel {
    /// Stoat accepts the item, but the device does not know it yet.
    fn accept(&mut self, from: &Device, item: &Item) -> usize {
        let envelope = item.envelope().unwrap().to_vec();
        let number = self.0.len();
        self.0
            .push((message_id(number), from.user.clone(), envelope));
        number
    }

    /// A complete delivery, as `outbox::deliver` and the program do it.
    fn publish(&mut self, from: &mut Device, item: &Item) -> usize {
        let number = self.accept(from, item);
        let mut batch = Batch::new();
        item.remove(&mut batch);
        note_delivery(&item.nonce, &message_id(number), &mut batch);
        from.database.run(|db| Ok(db.commit(&batch)?)).unwrap();
        from.restart();
        from.secure.apply_deliveries(from.now).unwrap();
        number
    }

    fn show(&self, to: &mut Device, number: usize) -> Incoming {
        let (message, author, envelope) = &self.0[number];
        to.secure
            .receive(&channel(), &to.kind, author, message, envelope, to.now)
            .unwrap()
    }

    fn read(&self, to: &mut Device, number: usize) -> String {
        match self.show(to, number) {
            Incoming::Message { message, .. } => match &message.content.body {
                Body::Text(text) => text.clone(),
                other => other.kind().to_owned(),
            },
            other => panic!("{other:?}"),
        }
    }
}

fn private_pair() -> (Device, Device, Channel) {
    let (alice, bob) = (id("A11CE"), id("B0B"));
    let peer = |peer: &Id| Kind::Private { peer: peer.clone() };
    (
        Device::new(&alice, peer(&bob)),
        Device::new(&bob, peer(&alice)),
        Channel::default(),
    )
}

fn offer(from: &mut Device, to: &Device) -> Item {
    let peer = to.user.clone();
    from.click(|secure, click| secure.offer_private(click, &peer))
        .unwrap()
}

fn accept(by: &mut Device, number: usize) -> Item {
    by.click(|secure, click| secure.accept_offer(click, &message_id(number)))
        .unwrap()
}

fn connect(from: &mut Device, to: &mut Device, channel: &mut Channel) {
    let item = offer(from, to);
    let number = channel.publish(from, &item);
    assert!(matches!(channel.show(to, number), Incoming::Offer { .. }));
    let item = accept(to, number);
    let number = channel.publish(to, &item);
    assert!(matches!(
        channel.show(from, number),
        Incoming::Accepted { .. }
    ));
}

const ENCRYPTED: State = State::Encrypted { end: None };

#[test]
fn a_private_conversation_with_a_stop_after_each_step() {
    let (mut alice, mut bob, mut channel) = private_pair();
    let item = offer(&mut alice, &bob);
    assert_eq!(alice.state(), State::Plain, "the offer is not published");
    alice.restart();
    let number = channel.publish(&mut alice, &item);
    alice.restart();
    assert!(matches!(alice.state(), State::OfferSent { .. }));
    assert_eq!(alice.privacy(), Privacy::Clear);

    channel.show(&mut bob, number);
    bob.restart();
    assert!(matches!(bob.state(), State::OfferReceived { .. }));
    let item = accept(&mut bob, number);
    bob.restart();
    assert_eq!(bob.state(), ENCRYPTED);
    let number = channel.publish(&mut bob, &item);
    channel.show(&mut alice, number);
    alice.restart();
    assert_eq!(alice.state(), ENCRYPTED);

    for i in 0..3 {
        let words = format!("message {i}");
        for alice_writes in [true, false] {
            let (from, to) = match alice_writes {
                true => (&mut alice, &mut bob),
                false => (&mut bob, &mut alice),
            };
            let item = from.send(&words).unwrap();
            from.restart();
            // The item in the database is the same: a new try sends the same bytes.
            let saved = from
                .database
                .run(|db| outbox::load(db, &item.nonce))
                .unwrap();
            assert_eq!(saved.envelope(), item.envelope());
            let number = channel.publish(from, &saved);
            assert_eq!(channel.read(to, number), words);
            to.restart();
            assert!(matches!(channel.show(to, number), Incoming::AlreadyKnown));
        }
        alice.now += 1;
        bob.now += 1;
    }
    assert_eq!(alice.history().len(), 6);
    assert!(alice.history().iter().all(|(_, on_stoat)| *on_stoat));
    let texts = |d: &Device| d.history().into_iter().map(|(t, _)| t).collect::<Vec<_>>();
    assert_eq!(texts(&alice), texts(&bob));
}

#[test]
fn i8_a_stop_between_stoat_and_the_database_is_repaired_by_the_history() {
    let (mut alice, mut bob, mut channel) = private_pair();
    // Stoat has the offer, but Alice stopped before she knew it.
    let item = offer(&mut alice, &bob);
    let number = channel.accept(&alice, &item);
    alice.restart();
    assert!(matches!(
        channel.show(&mut alice, number),
        Incoming::OwnMessage(_)
    ));
    assert_eq!(
        alice.state(),
        State::OfferSent {
            offer: message_id(number)
        }
    );
    channel.show(&mut bob, number);
    let item = accept(&mut bob, number);
    let number = channel.publish(&mut bob, &item);
    channel.show(&mut alice, number);

    let item = alice.send("x").unwrap();
    let number = channel.accept(&alice, &item);
    alice.restart();
    assert_eq!(alice.history(), [("x".to_owned(), false)]);
    channel.show(&mut alice, number);
    assert_eq!(alice.history(), [("x".to_owned(), true)]);
    assert!(matches!(
        channel.show(&mut alice, number),
        Incoming::OwnMessage(_)
    ));
}

#[test]
fn an_acceptance_can_arrive_before_the_answer_about_the_offer() {
    let (mut alice, mut bob, mut channel) = private_pair();
    let item = offer(&mut alice, &bob);
    let number = channel.accept(&alice, &item);
    channel.show(&mut bob, number);
    let accepted = accept(&mut bob, number);
    let answer = channel.publish(&mut bob, &accepted);
    channel.show(&mut alice, answer);
    assert_eq!(alice.state(), ENCRYPTED);
    alice
        .secure
        .delivered(&item.nonce, &message_id(number), NOW)
        .unwrap();
    assert_eq!(alice.state(), ENCRYPTED);
}

#[test]
fn i3_never_sends_plaintext_in_encrypted_conversation() {
    let (mut alice, mut bob, mut channel) = private_pair();
    assert!(matches!(alice.send("x"), Err(SecureError::NotAllowed(_))));
    connect(&mut alice, &mut bob, &mut channel);
    // The interface showed "clear": nothing is sent, encrypted or not.
    let refused = alice
        .click(|secure, click| secure.send_private(click, Privacy::Clear, text("x"), Vec::new()));
    assert!(matches!(refused, Err(SecureError::NotAllowed(_))));

    alice.lose_sessions();
    let before = alice.database.run(|db| outbox::load_all(db)).unwrap().len();
    assert!(matches!(
        alice.send("secret"),
        Err(SecureError::Crypto(CryptoError::NoSession))
    ));
    alice.restart();
    assert_eq!(alice.state(), State::NeedsRekey);
    assert_eq!(alice.privacy(), Privacy::Blocked);
    let after = alice.database.run(|db| outbox::load_all(db)).unwrap();
    assert_eq!(after.len(), before);
    assert!(alice.history().is_empty());

    connect(&mut alice, &mut bob, &mut channel);
    let item = alice.send("renewed").unwrap();
    let number = channel.publish(&mut alice, &item);
    assert_eq!(channel.read(&mut bob, number), "renewed");
}

#[test]
fn crossed_offers_keep_only_the_first_one() {
    for alice_reads_first in [true, false] {
        let (mut alice, mut bob, mut channel) = private_pair();
        let (from_alice, from_bob) = (offer(&mut alice, &bob), offer(&mut bob, &alice));
        let first = channel.accept(&alice, &from_alice);
        let second = channel.accept(&bob, &from_bob);
        let known = |device: &mut Device, item: &Item, number| {
            device
                .secure
                .delivered(&item.nonce, &message_id(number), NOW)
                .unwrap();
        };
        if alice_reads_first {
            channel.show(&mut alice, second);
            channel.show(&mut bob, first);
        }
        known(&mut alice, &from_alice, first);
        known(&mut bob, &from_bob, second);
        if !alice_reads_first {
            channel.show(&mut alice, second);
            channel.show(&mut bob, first);
        }
        let offer = message_id(first);
        assert_eq!(
            alice.state(),
            State::OfferSent {
                offer: offer.clone()
            }
        );
        assert_eq!(bob.state(), State::OfferReceived { offer });
        // The offer of Bob is gone on both sides.
        assert!(
            !bob.secure
                .conversation(&self::channel())
                .unwrap()
                .unwrap()
                .own_offer
        );
        assert!(
            alice
                .click(|secure, click| secure.accept_offer(click, &message_id(second)))
                .is_err()
        );
        let shown = |device: &Device| {
            let all = device.secure.overviews().unwrap();
            let overview = &all[&self::channel()];
            (overview.offer.clone(), overview.security.renewal_offered)
        };
        assert_eq!(shown(&alice), (None, false));
        let item = accept(&mut bob, first);
        let number = channel.publish(&mut bob, &item);
        channel.show(&mut alice, number);
        assert_eq!(alice.state(), ENCRYPTED);
        // Nothing invites Alice to accept an offer that has no keys any more.
        assert_eq!(shown(&alice), (None, false));
    }
}

#[test]
fn an_offer_can_be_cancelled_declined_or_expire() {
    let (mut alice, mut bob, mut channel) = private_pair();
    let item = offer(&mut alice, &bob);
    let first = channel.publish(&mut alice, &item);
    channel.show(&mut bob, first);
    bob.secure
        .decline_offer(&self::channel(), &message_id(first))
        .unwrap();
    assert_eq!(bob.state(), State::Plain);
    // The history shows it again.
    assert!(matches!(
        channel.show(&mut bob, first),
        Incoming::AlreadyKnown
    ));
    assert_eq!(bob.state(), State::Plain);

    alice.secure.cancel_offer(&self::channel(), NOW).unwrap();
    assert_eq!(alice.state(), State::Plain);
    let item = offer(&mut alice, &bob);
    let second = channel.publish(&mut alice, &item);
    channel.show(&mut bob, second);
    for device in [&mut alice, &mut bob] {
        device.secure.expire(NOW + 6 * DAY).unwrap();
        assert_ne!(device.state(), State::Plain);
        device.secure.expire(NOW + 7 * DAY).unwrap();
        assert_eq!(device.state(), State::Plain);
    }

    // The user gives up an offer that never left.
    let item = offer(&mut alice, &bob);
    alice.secure.give_up(&item.nonce, NOW).unwrap();
    let conversation = alice.secure.conversation(&self::channel()).unwrap();
    assert!(!conversation.unwrap().own_offer);
    assert!(
        alice
            .database
            .run(|db| outbox::load_all(db))
            .unwrap()
            .iter()
            .all(|waiting| waiting.nonce != item.nonce)
    );
}

#[test]
fn a_message_that_never_left_is_forgotten() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let lost = alice.send("lost").unwrap();
    alice.secure.give_up(&lost.nonce, NOW).unwrap();
    assert!(alice.history().is_empty());
    let item = alice.send("next").unwrap();
    let number = channel.publish(&mut alice, &item);
    assert_eq!(channel.read(&mut bob, number), "next");
    // An acceptance that never left: the peer cannot read us.
    let item = offer(&mut alice, &bob);
    let number = channel.publish(&mut alice, &item);
    channel.show(&mut bob, number);
    let item = accept(&mut bob, number);
    bob.secure.give_up(&item.nonce, NOW).unwrap();
    assert_eq!(bob.state(), State::NeedsRekey);
}

#[test]
fn both_sides_end_the_encryption() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let end = |device: &mut Device| {
        device
            .click(|secure, click| secure.end_encryption(click))
            .unwrap()
            .item
    };
    let item = end(&mut alice);
    let number = channel.publish(&mut alice, &item);
    let late = alice.send("written before the answer").unwrap();
    let late = channel.publish(&mut alice, &late);
    channel.show(&mut bob, number);
    let asked = State::Encrypted {
        end: Some(Side::Peer),
    };
    assert_eq!(bob.state(), asked);
    let start = bob.secure.periods(&self::channel()).unwrap();
    assert_eq!(start, alice.secure.periods(&self::channel()).unwrap());
    // The acceptance is the second message.
    assert_eq!((&start[0].start, &start[0].end), (&message_id(1), &None));
    let item = end(&mut bob);
    assert_eq!(bob.state(), State::Plain);
    let number = channel.publish(&mut bob, &item);
    // A late message does not start the encryption again.
    assert_eq!(channel.read(&mut bob, late), "written before the answer");
    assert_eq!(bob.state(), State::Plain);
    channel.show(&mut alice, number);
    assert_eq!(alice.state(), State::Plain);
    assert_eq!(alice.privacy(), Privacy::Clear);
    for device in [&alice, &bob] {
        let periods = device.secure.periods(&self::channel()).unwrap();
        assert_eq!(periods.len(), 1);
        assert_eq!(periods[0].end, Some(message_id(number)));
    }
    // It can start again.
    connect(&mut bob, &mut alice, &mut channel);
    assert_eq!(alice.state(), ENCRYPTED);
    assert_eq!(alice.secure.periods(&self::channel()).unwrap().len(), 2);
}

#[test]
fn i5_a_new_key_blocks_until_the_user_decides() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let number = alice.secure.safety_number(&bob.user).unwrap();
    assert_eq!(
        number.digits,
        bob.secure.safety_number(&alice.user).unwrap().digits
    );
    alice.secure.mark_verified(&bob.user, &number).unwrap();
    let trust = |device: &Device, user: &Id| device.secure.contact_trust(user).unwrap();
    assert_eq!(trust(&alice, &bob.user), ContactTrust::Verified);

    bob.now += 1;
    bob.secure.reset_identity(bob.now).unwrap();
    assert_eq!(bob.state(), State::NeedsRekey);
    let item = offer(&mut bob, &alice);
    let message = channel.publish(&mut bob, &item);
    for _ in 0..2 {
        channel.show(&mut alice, message);
        alice.restart();
        assert_eq!(alice.state(), State::KeyChanged);
        assert_eq!(trust(&alice, &bob.user), ContactTrust::KeyChanged);
        assert!(matches!(alice.send("x"), Err(SecureError::NotAllowed(_))));
    }
    // The user must have seen the new number, not the old one.
    assert!(matches!(
        alice.secure.confirm_key(&bob.user, &number, NOW + 1),
        Err(SecureError::Outdated)
    ));
    let proposed = alice
        .secure
        .proposed_safety_number(&bob.user, NOW + 1)
        .unwrap()
        .unwrap();
    alice
        .secure
        .confirm_key(&bob.user, &proposed, NOW + 1)
        .unwrap();
    assert_eq!(alice.state(), State::NeedsRekey);
    assert_eq!(trust(&alice, &bob.user), ContactTrust::Unverified);
    alice.now += 1;
    let item = accept(&mut alice, message);
    let answer = channel.publish(&mut alice, &item);
    let shown = channel.show(&mut bob, answer);
    assert!(matches!(shown, Incoming::Accepted { .. }), "{shown:?}");
    let item = bob.send("new key").unwrap();
    let message = channel.publish(&mut bob, &item);
    assert_eq!(channel.read(&mut alice, message), "new key");
}

#[test]
fn i5_the_user_can_refuse_a_forged_key() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let number = alice.secure.safety_number(&bob.user).unwrap();
    // The server writes an offer in the name of Bob.
    let mut forger = Device::new(&bob.user, bob.kind.clone());
    let item = offer(&mut forger, &alice);
    let forged = channel.publish(&mut forger, &item);
    assert!(matches!(
        channel.show(&mut alice, forged),
        Incoming::KeyChanged { .. }
    ));
    alice.secure.refuse_key(&bob.user, NOW).unwrap();
    assert_eq!(alice.state(), State::NeedsRekey);
    assert_eq!(alice.secure.safety_number(&bob.user).unwrap(), number);
    assert!(
        alice
            .click(|secure, click| secure.accept_offer(click, &message_id(forged)))
            .is_err()
    );
    connect(&mut alice, &mut bob, &mut channel);
    assert_eq!(alice.state(), ENCRYPTED);
}

#[test]
fn i6_the_server_cannot_move_a_message() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let item = alice.send("x").unwrap();
    let envelope = item.envelope().unwrap();
    let mut receive = |place: &Id, kind: &Kind, author: &Id| {
        bob.secure
            .receive(place, kind, author, &message_id(50), envelope, NOW)
    };
    let (alice, mallory) = (alice.user.clone(), id("MA110RY"));
    let private = Kind::Private {
        peer: alice.clone(),
    };
    let other = Kind::Private {
        peer: mallory.clone(),
    };
    let here = self::channel();
    for result in [
        receive(&id("E1SEWHERE"), &private, &alice),
        receive(&here, &private, &mallory),
    ] {
        assert!(matches!(result, Ok(Incoming::Unreadable(_))));
    }
    // The channel changes its owner or its type.
    for kind in [&other, &Kind::Group] {
        assert!(matches!(
            receive(&here, kind, &alice),
            Err(SecureError::AnotherConversation)
        ));
    }
    assert!(matches!(
        receive(&here, &private, &alice),
        Ok(Incoming::Message { .. })
    ));
}

#[test]
fn edits_and_timers() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let item = alice.send_draft(Draft::new(Body::TimerChange(60))).unwrap();
    let number = channel.publish(&mut alice, &item);
    channel.show(&mut bob, number);
    let item = bob.send("short life").unwrap();
    channel.publish(&mut bob, &item);
    let sent = bob
        .secure
        .messages(&self::channel())
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(sent.content.timer_s, 60);

    let edit = |target| {
        Draft::new(Body::Edit {
            target,
            text: "corrected".into(),
        })
    };
    let own = sent.content.logical_id;
    let item = bob.send_draft(edit(own)).unwrap();
    let number = channel.publish(&mut bob, &item);
    assert_eq!(channel.read(&mut alice, number), "edit");
    for emoji in ["a", "b"] {
        let react = |body| Draft::new(body);
        let target = own;
        let emoji = emoji.to_owned();
        let add = react(Body::Reaction {
            target,
            emoji: emoji.clone(),
        });
        let item = alice.send_draft(add).unwrap();
        let number = channel.publish(&mut alice, &item);
        channel.show(&mut bob, number);
        if emoji == "b" {
            let item = alice
                .send_draft(react(Body::ReactionRemoval { target, emoji }))
                .unwrap();
            let number = channel.publish(&mut alice, &item);
            channel.show(&mut bob, number);
        }
    }
    let line = bob.secure.line(&self::channel(), own).unwrap();
    assert_eq!(line.len(), 1);
    assert!(line[0].edited);
    assert_eq!(line[0].body, LineBody::Text("corrected".into()));
    let reactions: Vec<_> = line[0].reactions.iter().collect();
    let by_alice = BTreeSet::from([alice.user.clone()]);
    assert_eq!(reactions, [(&"a".to_owned(), &by_alice)]);
    let all = bob.secure.all_messages().unwrap();
    assert_eq!(
        all[&self::channel()],
        bob.secure.messages(&self::channel()).unwrap()
    );
    // Alice cannot edit the message of Bob, nor a control message.
    let control = alice.secure.messages(&self::channel()).unwrap();
    let control = control
        .iter()
        .find(|m| matches!(m.content.body, Body::TimerChange(_)))
        .unwrap();
    for target in [own, control.content.logical_id] {
        assert!(matches!(
            alice.send_draft(edit(target)),
            Err(SecureError::NotEditable)
        ));
    }
    let author = bob.user.clone();
    bob.secure
        .forget_line(&self::channel(), &author, own)
        .unwrap();
    assert!(bob.secure.line(&self::channel(), own).unwrap().is_empty());
    assert_eq!(bob.history().len(), 1, "the change of the timer");
}

#[test]
fn a_second_device_never_falls_back_to_clear_text() {
    let (mut phone, mut bob, mut channel) = private_pair();
    let mut laptop = phone.link();
    connect(&mut phone, &mut bob, &mut channel);
    assert_eq!(laptop.privacy(), Privacy::Clear);
    let item = phone.send("from the phone").unwrap();
    let number = channel.publish(&mut phone, &item);
    channel.show(&mut bob, number);
    // Nobody has a session with the laptop. It cannot prove that the conversation is
    // encrypted, but clear text needs a click.
    let blocked = |laptop: &mut Device, number| {
        assert!(matches!(
            channel.show(laptop, number),
            Incoming::NotForThisDevice
        ));
        laptop.restart();
        laptop.privacy() == Privacy::Blocked
    };
    assert!(blocked(&mut laptop, number));
    laptop
        .secure
        .allow_clear(&self::channel(), &laptop.kind.clone())
        .unwrap();
    assert!(!blocked(&mut laptop, number), "the user already decided");
    let item = bob.send("newer").unwrap();
    let number = channel.publish(&mut bob, &item);
    assert!(matches!(
        channel.show(&mut laptop, number),
        Incoming::NotForThisDevice
    ));
    assert_eq!(laptop.privacy(), Privacy::Blocked);
    channel.show(&mut phone, number);

    let item = offer(&mut laptop, &bob);
    let number = channel.publish(&mut laptop, &item);
    assert!(matches!(
        channel.show(&mut phone, number),
        Incoming::OwnDevice
    ));
    // The phone has a session with the laptop now, so this message is a proof.
    let item = phone.send("for all devices").unwrap();
    let proof = channel.publish(&mut phone, &item);
    assert_eq!(channel.read(&mut laptop, proof), "for all devices");
    assert_eq!(laptop.state(), State::NeedsRekey);
    channel.show(&mut bob, number);
    channel.show(&mut bob, proof);
    assert_eq!(bob.state(), ENCRYPTED);
    let item = accept(&mut bob, number);
    let number = channel.publish(&mut bob, &item);
    assert!(matches!(
        channel.show(&mut phone, number),
        Incoming::NotForThisDevice
    ));
    channel.show(&mut laptop, number);
    let item = bob.send("to both").unwrap();
    let number = channel.publish(&mut bob, &item);
    for device in [&mut phone, &mut laptop] {
        assert_eq!(channel.read(device, number), "to both");
    }
}

/// Two installations of one account that drew the same device number. The number is random,
/// from 1 to 127, so about 14 installations are enough to find two.
fn installations_with_one_number(user: &Id) -> [(Engine, Vec<Change>); 2] {
    let account = AccountId {
        instance: HOST.parse().unwrap(),
        user: user.as_str().parse().unwrap(),
    };
    let mut made = BTreeMap::new();
    loop {
        let (mut engine, changes) = Engine::create(&account, NOW).unwrap();
        engine.commit();
        let number = engine.device_id().unwrap();
        if let Some(other) = made.insert(number, (engine, changes)) {
            return [other, made.remove(&number).unwrap()];
        }
    }
}

/// A new installation can draw the device number of the old one, and must not take the old
/// messages for its own.
#[test]
fn i3_a_new_installation_with_the_old_device_number_blocks_clear_text() {
    let (mut alice, mut bob, mut channel) = private_pair();
    let install = |device: &mut Device, (engine, changes): (Engine, Vec<Change>)| {
        (device._directory, device.database) = empty_database();
        device.secure = Secure::adopt(device.database.clone(), engine, &changes).unwrap();
    };
    let [old, new] = installations_with_one_number(&bob.user);
    install(&mut bob, old);
    connect(&mut alice, &mut bob, &mut channel);
    let (offered, accepted) = (0, 1);
    let item = bob.send("from the old installation").unwrap();
    let from_bob = channel.publish(&mut bob, &item);
    channel.show(&mut alice, from_bob);
    let item = alice.send("to the old installation").unwrap();
    let from_alice = channel.publish(&mut alice, &item);

    // Its own messages are no reason to block, also when it reads them again.
    assert!(matches!(
        channel.show(&mut bob, accepted),
        Incoming::OwnMessage(None)
    ));
    assert_eq!(bob.state(), ENCRYPTED);

    install(&mut bob, new);
    assert!(matches!(
        channel.show(&mut bob, offered),
        Incoming::Offer { .. }
    ));
    assert!(matches!(
        channel.show(&mut bob, accepted),
        Incoming::NotForThisDevice
    ));
    let used = bob.click(|secure, click| secure.accept_offer(click, &message_id(offered)));
    assert!(matches!(used, Err(SecureError::NoOffer)));
    // Each of them is enough, because a page does not always hold the oldest messages.
    let kind = bob.kind.clone();
    let allow = |bob: &mut Device| {
        assert_eq!(bob.privacy(), Privacy::Blocked);
        bob.secure.allow_clear(&self::channel(), &kind).unwrap();
        assert_eq!(bob.privacy(), Privacy::Clear);
    };
    allow(&mut bob);
    channel.show(&mut bob, from_bob);
    allow(&mut bob);
    channel.show(&mut bob, from_alice);
    allow(&mut bob);
}

/// Devices in the same group. Nobody activated the encryption.
fn group(names: &[&str]) -> (Vec<Device>, Channel) {
    let mut devices: Vec<_> = names
        .iter()
        .map(|name| Device::new(&id(name), Kind::Group))
        .collect();
    set_members(&mut devices);
    (devices, Channel::default())
}

fn set_members(devices: &mut [Device]) {
    let members: BTreeSet<_> = devices.iter().map(|d| d.user.clone()).collect();
    for device in devices {
        let now = device.now;
        device
            .secure
            .set_members(&channel(), &members, now)
            .unwrap();
    }
}

fn show_all(devices: &mut [Device], channel: &Channel, number: usize) {
    for device in devices {
        channel.show(device, number);
        device.restart();
    }
}

fn activate(devices: &mut [Device], who: usize, channel: &mut Channel) -> usize {
    let item = devices[who]
        .click(|secure, click| secure.offer_group(click))
        .unwrap();
    let number = channel.publish(&mut devices[who], &item);
    show_all(devices, channel, number);
    number
}

fn confirm(device: &mut Device) {
    let status = device.secure.group_status(&channel()).unwrap();
    let now = device.now;
    device
        .secure
        .confirm_members(&channel(), &status.members, now)
        .unwrap();
}

fn everybody_talks(devices: &mut [Device], channel: &mut Channel) {
    for i in 0..devices.len() {
        let item = devices[i].send("hello").unwrap();
        let number = channel.publish(&mut devices[i], &item);
        for (j, device) in devices.iter_mut().enumerate() {
            if i == j {
                continue;
            }
            match channel.show(device, number) {
                Incoming::Message { other_members, .. } => assert!(!other_members),
                other => panic!("{i} to {j}: {other:?}"),
            }
            device.restart();
        }
    }
}

fn encrypted_group(names: &[&str]) -> (Vec<Device>, Channel) {
    let (mut devices, mut channel) = group(names);
    for i in 0..devices.len() {
        activate(&mut devices, i, &mut channel);
    }
    devices.iter_mut().for_each(confirm);
    (devices, channel)
}

#[test]
fn a_group_is_encrypted_when_every_member_activated_it() {
    let (mut devices, mut channel) = group(&["A11CE", "B0B", "CAR01"]);
    for i in 0..3 {
        let status = devices[0].secure.group_status(&self::channel()).unwrap();
        assert_eq!(status.privacy, Privacy::Clear);
        assert_eq!(status.missing.len(), 3 - i.max(1));
        assert!(devices[0].send("x").is_err());
        activate(&mut devices, i, &mut channel);
    }
    for device in &mut devices {
        // Encrypted, but the user did not confirm the members.
        assert_eq!(device.state(), ENCRYPTED);
        assert_eq!(device.privacy(), Privacy::Blocked);
        assert!(device.send("x").is_err());
        let mut wrong = device
            .secure
            .group_status(&self::channel())
            .unwrap()
            .members;
        wrong[0].devices.clear();
        assert!(matches!(
            device.secure.confirm_members(&self::channel(), &wrong, NOW),
            Err(SecureError::Outdated)
        ));
        confirm(device);
        assert_eq!(device.privacy(), Privacy::Encrypted);
    }
    everybody_talks(&mut devices, &mut channel);
    everybody_talks(&mut devices, &mut channel);
}

#[test]
fn i6_a_new_member_blocks_the_group_until_the_confirmation() {
    let (mut devices, mut channel) = encrypted_group(&["A11CE", "B0B"]);
    everybody_talks(&mut devices, &mut channel);
    devices.push(Device::new(&id("CAR01"), Kind::Group));
    set_members(&mut devices);
    let status = devices[0].secure.group_status(&self::channel()).unwrap();
    assert_eq!(status.missing, [id("CAR01")]);
    assert_eq!(status.privacy, Privacy::Blocked, "never clear again");
    assert!(devices[0].send("x").is_err());

    // Carol joins: everybody publishes an offer, because hers comes later.
    for i in 0..3 {
        activate(&mut devices, i, &mut channel);
    }
    assert_eq!(devices[0].privacy(), Privacy::Blocked);
    devices.iter_mut().for_each(confirm);
    everybody_talks(&mut devices, &mut channel);

    // Carol leaves, and cannot read any more.
    let mut carol = devices.pop().unwrap();
    set_members(&mut devices);
    assert_eq!(devices[0].privacy(), Privacy::Encrypted);
    let item = devices[0].send("without Carol").unwrap();
    let number = channel.publish(&mut devices[0], &item);
    assert_eq!(channel.read(&mut devices[1], number), "without Carol");
    assert!(matches!(
        channel.show(&mut carol, number),
        Incoming::Unreadable(_)
    ));
}

#[test]
fn i6_different_member_lists_give_a_warning() {
    let (mut devices, mut channel) = encrypted_group(&["A11CE", "B0B", "CAR01"]);
    // The server hides Carol from Bob.
    let list = BTreeSet::from([id("A11CE"), id("B0B")]);
    devices[1]
        .secure
        .set_members(&self::channel(), &list, NOW)
        .unwrap();
    let item = devices[0].send("x").unwrap();
    let number = channel.publish(&mut devices[0], &item);
    let warned = |incoming: &Incoming| {
        matches!(
            incoming,
            Incoming::Message {
                other_members: true,
                ..
            }
        )
    };
    assert!(warned(&channel.show(&mut devices[1], number)));
    assert!(!warned(&channel.show(&mut devices[2], number)));
}

#[test]
fn a_member_that_lost_its_sessions_comes_back_with_an_offer() {
    let (mut devices, mut channel) = encrypted_group(&["A11CE", "B0B"]);
    everybody_talks(&mut devices, &mut channel);
    devices[1].lose_sessions();
    assert!(devices[1].send("x").is_err());
    assert_eq!(devices[1].state(), State::NeedsRekey);
    // Both sides know the devices, so there is no new confirmation.
    activate(&mut devices, 1, &mut channel);
    activate(&mut devices, 0, &mut channel);
    assert_eq!(devices[1].state(), ENCRYPTED);
    everybody_talks(&mut devices, &mut channel);
}

#[test]
fn i5_a_new_key_blocks_the_group_and_the_private_conversation() {
    let (mut devices, mut channel) = encrypted_group(&["A11CE", "B0B", "CAR01"]);
    everybody_talks(&mut devices, &mut channel);
    for device in &mut devices {
        device.now += 1;
    }
    let now = NOW + 1;
    devices[1].secure.reset_identity(now).unwrap();
    activate(&mut devices, 1, &mut channel);
    let bob = devices[1].user.clone();
    for i in [0, 2] {
        assert_eq!(devices[i].state(), State::KeyChanged);
        let status = devices[i].secure.group_status(&self::channel()).unwrap();
        assert_eq!(status.changed_keys, std::slice::from_ref(&bob));
        assert!(
            devices[i]
                .secure
                .confirm_members(&self::channel(), &status.members, now)
                .is_err()
        );
        let number = devices[i].secure.proposed_safety_number(&bob, now);
        let number = number.unwrap().unwrap();
        devices[i].secure.confirm_key(&bob, &number, now).unwrap();
        assert_eq!(devices[i].state(), State::NeedsRekey);
        confirm(&mut devices[i]);
        assert_eq!(devices[i].state(), ENCRYPTED);
    }
    // Bob needs new offers, because his sessions are gone.
    for i in [0, 2] {
        activate(&mut devices, i, &mut channel);
    }
    confirm(&mut devices[1]);
    assert_eq!(devices[1].state(), ENCRYPTED);
    everybody_talks(&mut devices, &mut channel);
}

#[test]
fn the_keys_belong_to_one_account_and_are_never_replaced() {
    let (alice, _, _) = private_pair();
    let open = |host, user: &Id| Secure::open(alice.database.clone(), host, user);
    assert!(open(HOST, &alice.user).is_ok());
    for (host, user) in [("other.test", &alice.user), (HOST, &id("B0B"))] {
        assert!(matches!(
            open(host, user),
            Err(SecureError::AnotherConversation)
        ));
    }
    assert!(Secure::create(alice.database.clone(), HOST, &alice.user, NOW).is_err());
}

#[test]
fn unreadable_messages_change_nothing() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let item = alice.send("x").unwrap();
    let envelope = item.envelope().unwrap().to_vec();
    let mut damaged = envelope.clone();
    *damaged.last_mut().unwrap() ^= 1;
    let mut newer = envelope.clone();
    newer[0] = 2;
    let mut show = |bytes: &[u8]| {
        bob.secure
            .receive(
                &self::channel(),
                &bob.kind,
                &alice.user,
                &message_id(70),
                bytes,
                NOW,
            )
            .unwrap()
    };
    assert!(matches!(show(&damaged), Incoming::Unreadable(_)));
    assert!(matches!(show(&[]), Incoming::Unreadable(_)));
    assert!(matches!(show(&newer), Incoming::UpdateNeeded));
    assert!(matches!(show(&envelope), Incoming::Message { .. }));
    assert_eq!(bob.state(), ENCRYPTED);
    assert!(Envelope::decode(&envelope).is_ok());
}

// Findings of the review at the end of phase 7.

/// A message ID of the year 10889.
fn far_id() -> Id {
    Id::parse("7ZZZZZZZZZ0000000000000000").unwrap()
}

#[test]
fn i6_another_person_behind_the_channel_gets_nothing() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    alice.kind = Kind::Private { peer: id("CAR01") };
    assert!(matches!(
        alice.send("for Carol"),
        Err(SecureError::AnotherConversation)
    ));
    let end = alice.click(|secure, click| secure.end_encryption(click));
    assert!(matches!(end, Err(SecureError::AnotherConversation)));
    assert!(alice.history().is_empty());
}

#[test]
fn i3_an_acceptance_read_after_the_expiry_encrypts_the_conversation() {
    let (mut alice, mut bob, mut channel) = private_pair();
    let item = offer(&mut alice, &bob);
    let number = channel.publish(&mut alice, &item);
    channel.show(&mut bob, number);
    bob.now += 6 * DAY;
    let item = accept(&mut bob, number);
    let answer = channel.publish(&mut bob, &item);
    alice.now += 8 * DAY;
    alice.secure.expire(alice.now).unwrap();
    assert_eq!(alice.state(), State::Plain);
    let shown = channel.show(&mut alice, answer);
    assert!(matches!(shown, Incoming::Accepted { .. }), "{shown:?}");
    assert_eq!(alice.state(), ENCRYPTED);
}

#[test]
fn i3_a_withdrawn_end_does_not_count_as_a_confirmation() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let end = |device: &mut Device| {
        let sent = device.click(|secure, click| secure.end_encryption(click));
        sent.unwrap().item
    };
    let item = end(&mut alice);
    alice.secure.give_up(&item.nonce, NOW).unwrap();
    assert_eq!(alice.state(), ENCRYPTED);
    let item = end(&mut bob);
    let number = channel.publish(&mut bob, &item);
    channel.show(&mut alice, number);
    let asked = State::Encrypted {
        end: Some(Side::Peer),
    };
    assert_eq!(alice.state(), asked);
    // The confirmation does not leave either: the conversation is still encrypted.
    let item = end(&mut alice);
    assert_eq!(alice.state(), State::Plain);
    alice.secure.give_up(&item.nonce, NOW).unwrap();
    assert_eq!(alice.state(), asked);
    let item = alice.send("still here").unwrap();
    let number = channel.publish(&mut alice, &item);
    assert_eq!(channel.read(&mut bob, number), "still here");
}

/// The server forges an offer of a person, so its key seems to change.
fn forge_offer(user: &Id, kind: &Kind, others: &BTreeSet<Id>, channel: &mut Channel) -> usize {
    let mut forger = Device::new(user, kind.clone());
    let item = match kind {
        Kind::Private { peer } => forger.click(|secure, click| secure.offer_private(click, peer)),
        Kind::Group => {
            forger
                .secure
                .set_members(&self::channel(), others, NOW)
                .unwrap();
            forger.click(|secure, click| secure.offer_group(click))
        }
    };
    channel.publish(&mut forger, &item.unwrap())
}

#[test]
fn a_member_who_leaves_with_a_changed_key_does_not_block_the_group() {
    let (mut devices, mut channel) = encrypted_group(&["A11CE", "B0B", "CAR01"]);
    let all: BTreeSet<Id> = devices.iter().map(|d| d.user.clone()).collect();
    let bob = devices[1].user.clone();
    let number = forge_offer(&bob, &Kind::Group, &all, &mut channel);
    let alice = &mut devices[0];
    channel.show(alice, number);
    assert_eq!(alice.state(), State::KeyChanged);
    let mut fewer = all.clone();
    fewer.remove(&bob);
    let set = |alice: &mut Device, members: &BTreeSet<Id>| {
        alice
            .secure
            .set_members(&self::channel(), members, NOW)
            .unwrap();
    };
    set(alice, &fewer);
    assert_eq!(alice.state(), ENCRYPTED);
    alice.send("without Bob").unwrap();
    // He comes back with the same undecided key (I5).
    set(alice, &all);
    assert_eq!(alice.state(), State::KeyChanged);
    // The decision while he is absent is enough too.
    set(alice, &fewer);
    alice.secure.refuse_key(&bob, NOW).unwrap();
    set(alice, &all);
    assert_ne!(alice.state(), State::KeyChanged);
    assert_eq!(alice.privacy(), Privacy::Blocked, "Bob is a new member");
}

/// Bob activated a group that Dave keeps in clear text. Then his key changes in
/// another conversation.
#[test]
fn a_key_change_in_a_clear_group_returns_to_clear_after_the_decision() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let group = id("GR0VP");
    let members = BTreeSet::from([alice.user.clone(), bob.user.clone(), id("DAVE")]);
    for device in [&mut alice, &mut bob] {
        device.secure.set_members(&group, &members, NOW).unwrap();
    }
    let item = bob
        .secure
        .offer_group(&Click {
            channel: &group,
            kind: &Kind::Group,
            after: None,
            replaces: None,
            action: &HumanAction::from_click(),
            now: NOW,
        })
        .unwrap();
    let envelope = item.envelope().unwrap();
    let shown = alice.secure.receive(
        &group,
        &Kind::Group,
        &bob.user,
        &message_id(50),
        envelope,
        NOW,
    );
    assert!(matches!(shown, Ok(Incoming::GroupOffer { .. })));
    assert_eq!(alice.secure.privacy(&group).unwrap(), Privacy::Clear);

    let kind = bob.kind.clone();
    let forged = forge_offer(&bob.user, &kind, &members, &mut channel);
    channel.show(&mut alice, forged);
    assert_eq!(alice.secure.privacy(&group).unwrap(), Privacy::Blocked);
    alice.secure.refuse_key(&bob.user, NOW).unwrap();
    assert_eq!(alice.secure.privacy(&group).unwrap(), Privacy::Clear);
    // The private conversation was encrypted, so it stays closed (I3).
    assert_eq!(alice.state(), State::NeedsRekey);
}

#[test]
fn a_key_change_after_the_end_keeps_the_offer_of_the_new_key() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    for by_alice in [true, false] {
        let (from, to) = match by_alice {
            true => (&mut alice, &mut bob),
            false => (&mut bob, &mut alice),
        };
        let item = from.click(|secure, click| secure.end_encryption(click));
        let number = channel.publish(from, &item.unwrap().item);
        channel.show(to, number);
    }
    assert_eq!(alice.state(), State::Plain);
    bob.now += 1;
    bob.secure.reset_identity(bob.now).unwrap();
    let item = offer(&mut bob, &alice);
    let number = channel.publish(&mut bob, &item);
    channel.show(&mut alice, number);
    assert_eq!(alice.state(), State::KeyChanged);
    let now = NOW + 1;
    alice.now = now;
    let seen = alice.secure.proposed_safety_number(&bob.user, now).unwrap();
    alice
        .secure
        .confirm_key(&bob.user, &seen.unwrap(), now)
        .unwrap();
    let offered = State::OfferReceived {
        offer: message_id(number),
    };
    assert_eq!(alice.state(), offered);
    accept(&mut alice, number);
    assert_eq!(alice.state(), ENCRYPTED);
}

#[test]
fn i6_a_message_id_from_the_future_moves_no_position() {
    let (mut alice, mut bob, mut channel) = private_pair();
    let kind = alice.kind.clone();
    let item = offer(&mut bob, &alice);
    let envelope = item.envelope().unwrap().to_vec();
    channel.publish(&mut bob, &item);
    let show = |alice: &mut Device, message: &Id, envelope: &[u8], author: &Id| {
        alice
            .secure
            .receive(&self::channel(), &kind, author, message, envelope, NOW)
            .unwrap()
    };
    show(&mut alice, &far_id(), &envelope, &bob.user);
    alice
        .secure
        .decline_offer(&self::channel(), &far_id())
        .unwrap();
    // A later offer still counts.
    bob.secure.cancel_offer(&self::channel(), NOW).unwrap();
    let item = offer(&mut bob, &alice);
    let envelope = item.envelope().unwrap().to_vec();
    let next = Id::first_at(NOW + 1);
    let shown = show(&mut alice, &next, &envelope, &bob.user);
    assert!(matches!(shown, Incoming::Offer { .. }), "{shown:?}");

    // The encryption does not start in the future.
    alice
        .click(|secure, click| secure.accept_offer(click, &next).map(|item| item.nonce))
        .map(|nonce| alice.secure.delivered(&nonce, &far_id(), NOW))
        .unwrap()
        .unwrap();
    let periods = alice.secure.periods(&self::channel()).unwrap();
    assert!(periods[0].start <= next, "{periods:?}");
}

#[test]
fn i6_the_server_cannot_choose_the_timer_or_the_edit() {
    let (mut alice, mut bob, mut channel) = private_pair();
    connect(&mut alice, &mut bob, &mut channel);
    let timer = |bob: &mut Device, channel: &mut Channel, seconds| {
        bob.now += 1_000;
        let item = bob
            .send_draft(Draft::new(Body::TimerChange(seconds)))
            .unwrap();
        channel.publish(bob, &item)
    };
    let old = timer(&mut bob, &mut channel, 3_600);
    let new = timer(&mut bob, &mut channel, 60);
    alice.now = bob.now;
    channel.show(&mut alice, new);
    channel.show(&mut alice, old);
    let conversation = alice.secure.conversation(&self::channel()).unwrap();
    assert_eq!(conversation.unwrap().timer_s, 60);

    let item = bob.send("one").unwrap();
    channel.publish(&mut bob, &item);
    let messages = bob.secure.messages(&self::channel()).unwrap();
    let original = messages.last().unwrap().clone();
    let edit = |text: &str, after: u64, stoat: usize| {
        let mut edit = original.clone();
        edit.stoat_id = Some(message_id(stoat));
        edit.content.logical_id.0[0] ^= u8::try_from(stoat).unwrap();
        edit.content.sent_ms += after;
        edit.content.body = Body::Edit {
            target: original.content.logical_id,
            text: text.into(),
        };
        edit
    };
    let shown = lines(&[original.clone(), edit("three", 2, 91), edit("two", 1, 92)]).unwrap();
    assert_eq!(shown[0].body, LineBody::Text("three".into()));
}
