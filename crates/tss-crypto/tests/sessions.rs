//! Private conversations: offers, sessions, contexts, key changes (SPEC 7.2 to 7.4).
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::*;
use tss_crypto::wire::{Body, Envelope, LogicalId, Offer};
use tss_crypto::{CryptoError, Draft, IdentityStatus, OfferScope, Received, TransactError};

#[test]
fn a_conversation_starts_with_an_offer_and_an_acceptance() {
    let (mut alice, mut bob) = (TestDevice::new("ALICE"), TestDevice::new("BOB"));
    let offer = alice.offer_to(&bob.user);
    let Received::Offer { info, .. } = bob.receive(&alice.user, &offer).unwrap() else {
        panic!("not an offer");
    };
    assert_eq!(info.identity, IdentityStatus::New);
    assert!(info.usable && !info.group);
    // Looking at an offer stores nothing.
    assert!(bob.engine.contact(&alice.user).unwrap().is_none());

    let acceptance = bob.accept(&alice.user, &offer).unwrap();
    let received = alice.receive(&bob.user, &acceptance).unwrap();
    assert!(matches!(
        received,
        Received::Accepted { identity: IdentityStatus::New, device, .. } if device == bob.id()
    ));
    for i in 0..5 {
        let message = alice.send(&bob.user, &format!("a{i}"));
        assert_eq!(bob.read(&alice.user, &message).unwrap(), format!("a{i}"));
        let message = bob.send(&alice.user, &format!("b{i}"));
        assert_eq!(alice.read(&bob.user, &message).unwrap(), format!("b{i}"));
        alice.restart();
        bob.restart();
    }
    let (a, b) = (
        alice.engine.safety_number(&bob.user).unwrap(),
        bob.engine.safety_number(&alice.user).unwrap(),
    );
    assert_eq!(a.digits, b.digits);
    assert_eq!(a.digits.len(), 60);
    assert!(a.matches(&b.qr).unwrap());
    assert!(a.matches(b"not a code").is_err());
}

#[test]
fn i3_never_sends_plaintext_in_encrypted_conversation() {
    let mut alice = TestDevice::new("ALICE");
    let bob = user("BOB");
    // Without keys there is an error, and nothing that could be sent.
    assert!(matches!(
        alice.seal(&bob, &text("secret")),
        Err(CryptoError::UnknownContact)
    ));
    alice.offer_to(&bob);
    assert!(alice.seal(&bob, &text("secret")).is_err());

    let (mut alice, bob) = pair();
    let secret = "a very recognisable sentence";
    let envelope = alice.send(&bob.user, secret);
    assert!(!envelope.windows(8).any(|w| w == &secret.as_bytes()[..8]));

    // The sessions are gone: an error again.
    alice.store.retain(|(space, _), _| *space != "session");
    alice.restart();
    assert!(matches!(
        alice.seal(&bob.user, &text("secret")),
        Err(CryptoError::NoSession)
    ));
}

#[test]
fn i8_a_failed_save_gives_no_message_and_a_replay_is_refused() {
    let (mut alice, mut bob) = pair();
    let result = alice.engine.transact(
        |e| e.encrypt_direct(&bob.user, &channel(), &text("lost"), NOW),
        |_, _| Err("disk full"),
    );
    assert!(matches!(result, Err(TransactError::Storage("disk full"))));
    let envelope = alice.send(&bob.user, "one");
    assert_eq!(bob.read(&alice.user, &envelope).unwrap(), "one");
    for _ in 0..2 {
        assert!(matches!(
            bob.read(&alice.user, &envelope),
            Err(CryptoError::Duplicate)
        ));
        bob.restart();
    }
}

#[test]
fn i8_the_engine_refuses_work_before_the_previous_result_is_saved() {
    let (mut alice, bob) = pair();
    let first = alice
        .engine
        .encrypt_direct(&bob.user, &channel(), &text("a"), NOW)
        .unwrap();
    assert!(!first.changes.is_empty());
    assert!(matches!(
        alice
            .engine
            .encrypt_direct(&bob.user, &channel(), &text("b"), NOW),
        Err(CryptoError::Pending)
    ));
    alice.engine.rollback();
    alice.send(&bob.user, "c");
}

#[test]
fn i6_a_message_moved_to_another_place_is_refused() {
    let (mut alice, mut bob) = pair();
    let envelope = alice.send(&bob.user, "hello");
    let elsewhere = user("ELSEWHERE");
    assert!(matches!(
        bob.run(|e| e.receive(&alice.user, &elsewhere, &envelope, NOW)),
        Err(CryptoError::Context("channel"))
    ));
    // Mallory publishes the message of Alice.
    let mut mallory = TestDevice::new("MALLORY");
    connect(&mut mallory, &mut bob);
    assert!(bob.read(&mallory.user, &envelope).is_err());
    // The errors changed nothing.
    assert_eq!(bob.read(&alice.user, &envelope).unwrap(), "hello");
    assert!(matches!(
        alice.read(&alice.user.clone(), &envelope),
        Err(CryptoError::OwnMessage)
    ));
    // A message for Bob says nothing to Mallory.
    let envelope = alice.send(&bob.user, "hello");
    assert!(matches!(
        mallory.read(&alice.user, &envelope),
        Err(CryptoError::NotForThisDevice)
    ));
}

#[test]
fn i6_every_modified_byte_is_refused() {
    let (mut alice, mut bob) = pair();
    let envelope = alice.send(&bob.user, "hello");
    for i in (0..envelope.len()).step_by(7) {
        let mut bad = envelope.clone();
        bad[i] ^= 1;
        assert!(bob.read(&alice.user, &bad).is_err(), "byte {i}");
    }
    assert_eq!(bob.read(&alice.user, &envelope).unwrap(), "hello");
}

#[test]
fn an_offer_is_valid_only_in_its_context() {
    let (mut alice, mut bob) = (TestDevice::new("ALICE"), TestDevice::new("BOB"));
    let mut carol = TestDevice::new("CAROL");
    let envelope = alice.offer_to(&bob.user);
    assert!(matches!(
        carol.accept(&alice.user, &envelope),
        Err(CryptoError::Context("offer recipient"))
    ));
    assert!(matches!(
        bob.accept(&carol.user, &envelope),
        Err(CryptoError::Context("identity owner"))
    ));
    let signed = signed_offer(&envelope);
    assert!(matches!(
        bob.run(|e| e.accept_offer(&alice.user, &user("OTHER"), &signed, NOW)),
        Err(CryptoError::Context("offer channel"))
    ));
    assert!(matches!(
        bob.run(|e| e.accept_offer(&alice.user, &channel(), &signed, NOW + 7 * DAY)),
        Err(CryptoError::OfferExpired)
    ));
    // The server changes the offer.
    let mut offer = Offer::decode(&signed.offer).unwrap();
    offer.expires_ms += 1;
    let mut forged = signed.clone();
    forged.offer = offer.encode();
    assert!(matches!(
        bob.run(|e| e.accept_offer(&alice.user, &channel(), &forged, NOW)),
        Err(CryptoError::Signature(_))
    ));
    // The user cannot accept a private offer without an answer to its author.
    assert!(bob.use_offer(&alice.user, &envelope).is_err());
    assert!(bob.accept(&alice.user, &envelope).is_ok());
}

#[test]
fn an_offer_works_once_and_not_after_its_cancellation() {
    let (mut alice, mut bob) = (TestDevice::new("ALICE"), TestDevice::new("BOB"));
    let offer = alice.offer_to(&bob.user);
    let first = bob.accept(&alice.user, &offer).unwrap();
    // The state of Bob goes back, and he accepts again with another session.
    bob.store.retain(|(space, _), _| *space != "session");
    bob.restart();
    let second = bob.accept(&alice.user, &offer).unwrap();
    alice.receive(&bob.user, &first).unwrap();
    assert!(matches!(
        alice.receive(&bob.user, &first),
        Err(CryptoError::Duplicate)
    ));
    assert!(matches!(
        alice.receive(&bob.user, &second),
        Err(CryptoError::UnknownOffer)
    ));

    let offer = alice.offer_to(&bob.user);
    let id = Offer::decode(&signed_offer(&offer).offer).unwrap().id;
    let acceptance = bob.accept(&alice.user, &offer).unwrap();
    alice.run(|e| e.cancel_offer(&id)).unwrap();
    assert!(matches!(
        alice.receive(&bob.user, &acceptance),
        Err(CryptoError::UnknownOffer)
    ));
}

#[test]
fn old_offers_are_purged_with_their_private_keys() {
    let mut alice = TestDevice::new("ALICE");
    let before = alice.store.len();
    alice.offer_to(&user("BOB"));
    alice.group_offer(&[user("BOB"), user("CAROL")]);
    assert!(alice.store.len() > before);
    alice.run(|e| e.purge(NOW + 21 * DAY)).unwrap();
    assert!(alice.store.len() > before, "still in the grace period");
    alice.run(|e| e.purge(NOW + 45 * DAY)).unwrap();
    assert_eq!(alice.store.len(), before);
}

#[test]
fn crossing_offers_converge() {
    let (mut alice, mut bob) = (TestDevice::new("ALICE"), TestDevice::new("BOB"));
    let (from_alice, from_bob) = (alice.offer_to(&bob.user), bob.offer_to(&alice.user));
    // Both people click "Accept" at the same time.
    let by_bob = bob.accept(&alice.user, &from_alice).unwrap();
    let by_alice = alice.accept(&bob.user, &from_bob).unwrap();
    alice.receive(&bob.user, &by_bob).unwrap();
    bob.receive(&alice.user, &by_alice).unwrap();
    let (a, b) = (alice.send(&bob.user, "a"), bob.send(&alice.user, "b"));
    assert_eq!(bob.read(&alice.user, &a).unwrap(), "a");
    assert_eq!(alice.read(&bob.user, &b).unwrap(), "b");
    for _ in 0..3 {
        let a = alice.send(&bob.user, "a");
        assert_eq!(bob.read(&alice.user, &a).unwrap(), "a");
        let b = bob.send(&alice.user, "b");
        assert_eq!(alice.read(&bob.user, &b).unwrap(), "b");
    }
}

#[test]
fn a_renewal_replaces_a_lost_session() {
    let (mut alice, mut bob) = pair();
    let late = alice.send(&bob.user, "late");
    alice.store.retain(|(space, _), _| *space != "session");
    alice.restart();
    connect(&mut alice, &mut bob);
    let new = alice.send(&bob.user, "new");
    assert_eq!(bob.read(&alice.user, &new).unwrap(), "new");
    // libsignal keeps the old session for messages on their way.
    assert_eq!(bob.read(&alice.user, &late).unwrap(), "late");
}

#[test]
fn i5_a_new_identity_key_blocks_until_the_user_confirms_it() {
    let (mut alice, mut bob) = pair();
    let old_number = alice.engine.safety_number(&bob.user).unwrap();
    let waiting = alice.send(&bob.user, "for the old key");
    bob.run(|e| e.reset_identity(NOW + 1)).unwrap();
    assert!(bob.read(&alice.user, &waiting).is_err());
    assert!(matches!(
        bob.seal(&alice.user, &text("x")),
        Err(CryptoError::NoSession)
    ));

    // Bob accepts an offer with the new key.
    let offer = alice.offer_to(&bob.user);
    let acceptance = bob.accept(&alice.user, &offer).unwrap();
    let Err(CryptoError::KeyChanged(proposed)) = alice.receive(&bob.user, &acceptance) else {
        panic!("the key change is not detected");
    };
    // The same error comes back, and the stored key stays, until the decision.
    alice.restart();
    assert!(matches!(
        alice.receive(&bob.user, &acceptance),
        Err(CryptoError::KeyChanged(_))
    ));
    assert_eq!(alice.engine.safety_number(&bob.user).unwrap(), old_number);
    let shown = alice
        .engine
        .proposed_safety_number(&bob.user, &proposed, NOW + 1)
        .unwrap();
    assert_ne!(shown, old_number);

    alice
        .run(|e| e.approve_key(&bob.user, &proposed, NOW + 1))
        .unwrap();
    assert_eq!(alice.engine.safety_number(&bob.user).unwrap(), shown);
    // The old session is gone.
    assert!(matches!(
        alice.seal(&bob.user, &text("x")),
        Err(CryptoError::NoSession)
    ));
    alice.receive(&bob.user, &acceptance).unwrap();
    let envelope = alice.send(&bob.user, "again");
    assert_eq!(bob.read(&alice.user, &envelope).unwrap(), "again");
}

#[test]
fn i5_an_offer_with_another_key_is_a_key_change() {
    let (_, mut bob) = pair();
    let mut impostor = TestDevice::new("ALICE");
    let offer = impostor.offer_to(&bob.user);
    let Received::Offer { info, .. } = bob.receive(&impostor.user, &offer).unwrap() else {
        panic!("not an offer");
    };
    assert_eq!(info.identity, IdentityStatus::KeyChanged);
    assert!(matches!(
        bob.accept(&impostor.user, &offer),
        Err(CryptoError::KeyChanged(_))
    ));
}

#[test]
fn the_type_of_a_message_must_fit_its_envelope() {
    let (mut alice, bob) = pair();
    let body = Body::Acceptance {
        offer_id: [1; 16],
        offer_hash: [2; 32],
    };
    assert!(matches!(
        alice.seal(&bob.user, &Draft::new(body)),
        Err(CryptoError::Context("message type"))
    ));
    let me = alice.user.clone();
    assert!(alice.seal(&me, &text("me")).is_err());
    let scope = OfferScope::Direct { recipient: me };
    assert!(
        alice
            .run(|e| e.create_offer(&scope, &channel(), NOW))
            .is_err()
    );
}

#[test]
fn a_direct_envelope_cannot_carry_an_acceptance() {
    let (mut alice, mut bob) = (TestDevice::new("ALICE"), TestDevice::new("BOB"));
    let offer = alice.offer_to(&bob.user);
    let acceptance = bob.accept(&alice.user, &offer).unwrap();
    let Envelope::Acceptance { sealed, .. } = Envelope::decode(&acceptance).unwrap() else {
        panic!("not an acceptance");
    };
    let direct = Envelope::Direct(sealed.clone()).encode().unwrap();
    assert!(matches!(
        alice.receive(&bob.user, &direct),
        Err(CryptoError::UnknownContact)
    ));
    let other = Envelope::Acceptance {
        offer_id: [9; 16],
        sealed,
    };
    assert!(matches!(
        alice.receive(&bob.user, &other.encode().unwrap()),
        Err(CryptoError::UnknownOffer)
    ));
}

#[test]
fn every_part_of_a_draft_arrives() {
    let (mut alice, mut bob) = pair();
    let draft = Draft {
        reply_to: Some(LogicalId([7; 16])),
        timer_s: 3_600,
        ..text("answer")
    };
    let sent = alice.seal(&bob.user, &draft).unwrap();
    let received = bob.direct(&alice.user, &sent.envelope).unwrap().content;
    assert_eq!(received.logical_id, sent.logical_id);
    assert_eq!(received.reply_to, draft.reply_to);
    assert_eq!(received.timer_s, 3_600);
    assert_eq!(received.sent_ms, NOW);
    assert_eq!(received.sender_device, alice.id());
}

#[test]
fn i7_debug_texts_hold_no_secret() {
    let (mut alice, mut bob) = pair();
    let staged = alice
        .engine
        .encrypt_direct(&bob.user, &channel(), &text("secret words"), NOW)
        .unwrap();
    let debug = format!("{staged:?}{:?}", text("secret words"));
    assert!(!debug.contains("secret words"));
    let envelope = staged.value.envelope;
    alice.engine.commit();
    let received = bob.receive(&alice.user, &envelope).unwrap();
    assert!(!format!("{received:?}").contains("secret words"));
    let error = bob.receive(&alice.user, &envelope).unwrap_err();
    assert!(!format!("{error:?} {error}").contains(alice.user.as_str()));
}

#[tokio::test]
async fn the_actor_runs_operations_and_reports_its_end() {
    let (alice, mut bob) = pair();
    let handle = tss_crypto::CryptoHandle::spawn(alice.engine).unwrap();
    let to = bob.user.clone();
    let envelope = handle
        .call(move |e| {
            e.transact(
                |e| e.encrypt_direct(&to, &channel(), &text("from a thread"), NOW),
                |_, _| Ok::<_, String>(()),
            )
        })
        .await
        .unwrap()
        .unwrap()
        .envelope;
    assert_eq!(bob.read(&alice.user, &envelope).unwrap(), "from a thread");
    let stopped = handle.call(|_| -> () { panic!("on purpose") }).await;
    assert_eq!(stopped, Err(tss_crypto::EngineStopped));
    assert_eq!(handle.call(|_| ()).await, Err(tss_crypto::EngineStopped));
}
