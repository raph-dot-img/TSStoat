//! Private groups (SPEC 7.5).
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::*;
use tss_crypto::wire::{Body, Envelope};
use tss_crypto::{CryptoError, Draft, LinkRequest};

/// Every device publishes an offer, and the others use it.
fn group(names: &[&str]) -> Vec<TestDevice> {
    let mut devices: Vec<_> = names.iter().map(|n| TestDevice::new(n)).collect();
    exchange(&mut devices);
    devices
}

fn exchange(devices: &mut [TestDevice]) {
    let users: Vec<_> = devices.iter().map(|d| d.user.clone()).collect();
    let offers: Vec<_> = devices.iter_mut().map(|d| d.group_offer(&users)).collect();
    for (i, device) in devices.iter_mut().enumerate() {
        for (j, offer) in offers.iter().enumerate() {
            if i != j {
                device.use_offer(&users[j], offer).unwrap();
            }
        }
    }
}

fn members_of(devices: &[TestDevice]) -> Vec<tss_crypto::GroupMember> {
    members(&devices.iter().collect::<Vec<_>>())
}

/// Number of devices that get a new Sender Key in this envelope.
fn keys_in(envelope: &[u8]) -> usize {
    match Envelope::decode(envelope).unwrap() {
        Envelope::Group(sealed) => sealed.pairwise.len(),
        _ => panic!("not a group message"),
    }
}

/// Sends from each member, and checks that all the others can read it.
fn everybody_talks(devices: &mut [TestDevice]) {
    let list = members_of(devices);
    for i in 0..devices.len() {
        let user = devices[i].user.clone();
        let sent = devices[i].group_send(&list, "hello").unwrap();
        for (j, device) in devices.iter_mut().enumerate() {
            if i != j {
                assert_eq!(device.group_read(&user, &sent.envelope).unwrap(), "hello");
            }
        }
    }
}

#[test]
fn a_group_works_in_one_envelope_per_message() {
    let mut devices = group(&["ALICE", "BOB", "CAROL"]);
    everybody_talks(&mut devices);
    everybody_talks(&mut devices);
    devices.iter_mut().for_each(TestDevice::restart);
    let list = members_of(&devices);
    let alice = devices[0].user.clone();
    let sent = devices[0].group_send(&list, "again").unwrap();
    assert_eq!(keys_in(&sent.envelope), 0, "the key is sent only once");
    assert_eq!(
        devices[1].group_read(&alice, &sent.envelope).unwrap(),
        "again"
    );
    assert!(matches!(
        devices[1].group_read(&alice, &sent.envelope),
        Err(CryptoError::Duplicate)
    ));
}

#[test]
fn the_identity_document_is_in_the_group_message_only_once() {
    let mut devices = group(&["ALICE", "BOB", "CAROL"]);
    let list = members_of(&devices);
    let alice = devices[0].user.clone();
    let mut sizes = Vec::new();
    for expected in [true, false] {
        let sent = devices[0].group_send(&list, "x").unwrap().envelope;
        let received = devices[1].group_receive(&alice, &sent).unwrap();
        assert_eq!(received.content.identity_update.is_some(), expected);
        let Envelope::Group(sealed) = Envelope::decode(&sent).unwrap() else {
            panic!("not a group message");
        };
        sizes.extend(sealed.pairwise.iter().map(|c| c.ciphertext.len()));
    }
    // With 600 devices, all the keys must fit in one envelope.
    assert!(sizes.iter().all(|size| size * 600 < 2 << 20), "{sizes:?}");
}

#[test]
fn both_sides_compare_the_member_list() {
    let mut devices = group(&["ALICE", "BOB", "CAROL"]);
    let (all, alice) = (members_of(&devices), devices[0].user.clone());
    let sent = devices[0].group_send(&all, "x").unwrap().envelope;
    let seen = devices[1].group_receive(&alice, &sent).unwrap().roster_hash;
    let users: Vec<_> = all.iter().map(|m| m.user.clone()).collect();
    assert_eq!(seen, devices[1].engine.roster_hash(&users).unwrap());
    // The server hides Carol from Bob.
    assert_ne!(seen, devices[1].engine.roster_hash(&users[..2]).unwrap());
}

#[test]
fn every_message_shows_the_member_list_of_its_sender() {
    let mut devices = group(&["ALICE", "BOB"]);
    let list = members_of(&devices);
    let alice = devices[0].user.clone();
    let first = devices[0].group_send(&list, "1").unwrap().envelope;
    devices[1].group_receive(&alice, &first).unwrap();
    // The server shows Mallory to Alice only. Bob already has the key of Alice.
    let mut mallory = TestDevice::new("MALLORY");
    let offer = mallory.group_offer(&[]);
    devices[0].use_offer(&mallory.user, &offer).unwrap();
    let list = members(&[&devices[0], &devices[1], &mallory]);
    let second = devices[0].group_send(&list, "2").unwrap().envelope;
    let received = devices[1].group_receive(&alice, &second).unwrap();
    assert!(!received.new_key);
    let users = [alice, devices[1].user.clone()];
    let own = devices[1].engine.roster_hash(&users).unwrap();
    assert_ne!(received.roster_hash, own);
}

#[test]
fn a_new_offer_repairs_a_lost_sender_key() {
    for private in [false, true] {
        let mut devices = group(&["ALICE", "BOB"]);
        let list = members_of(&devices);
        let users: Vec<_> = devices.iter().map(|d| d.user.clone()).collect();
        let lost = devices[0].group_send(&list, "lost").unwrap().envelope;
        let next = devices[0].group_send(&list, "next").unwrap().envelope;
        assert!(matches!(
            devices[1].group_read(&users[0], &next),
            Err(CryptoError::NoSession)
        ));
        drop(lost);
        if private {
            let [alice, bob] = devices.as_mut_slice() else {
                panic!("two devices");
            };
            // The session is renewed from the other side.
            connect(alice, bob);
        } else {
            let offer = devices[1].group_offer(&users);
            devices[0].use_offer(&users[1], &offer).unwrap();
        }
        let sent = devices[0].group_send(&list, "again").unwrap().envelope;
        assert_eq!(keys_in(&sent), 1);
        assert_eq!(devices[1].group_read(&users[0], &sent).unwrap(), "again");
    }
}

#[test]
fn a_missed_identity_document_blocks_the_answer_until_it_comes() {
    let mut devices = group(&["ALICE", "BOB"]);
    everybody_talks(&mut devices);
    let list = members_of(&devices);
    let (alice, bob) = (devices[0].user.clone(), devices[1].user.clone());
    // Alice adds a device and removes it: the devices are the same as before.
    let request = LinkRequest::new();
    devices[0]
        .run(|e| e.link_device(&request.recipient(), b"", NOW + 1))
        .unwrap();
    let own = devices[0].id();
    let added = devices[0].engine.own_identity().unwrap().devices;
    let added = added.iter().find(|d| d.id != own).unwrap().id;
    devices[0].run(|e| e.remove_device(added, NOW + 2)).unwrap();

    // The server drops the message with the document.
    devices[0].group_send(&list, "dropped").unwrap();
    let mut answers = Vec::new();
    for _ in 0..16 {
        let sent = devices[0].group_send(&list, "x").unwrap().envelope;
        devices[1].group_read(&alice, &sent).unwrap();
        answers.push(match devices[1].group_send(&list, "answer") {
            Ok(_) => true,
            Err(CryptoError::OutdatedIdentity(user)) => {
                assert_eq!(user, alice);
                assert!(devices[1].seal(&alice, &text("private")).is_err());
                false
            }
            Err(other) => panic!("{other}"),
        });
    }
    assert!(!answers[0]);
    assert!(answers[15], "the document comes again");
    let known = devices[1].engine.contact(&alice).unwrap().unwrap();
    assert_eq!(known, devices[0].engine.own_identity().unwrap());
    assert_ne!(bob, alice);
}

#[test]
fn a_new_member_cannot_read_older_messages() {
    let mut devices = group(&["ALICE", "BOB"]);
    let list = members_of(&devices);
    let alice = devices[0].user.clone();
    let old = devices[0].group_send(&list, "before").unwrap().envelope;
    let hidden = devices[0].group_send(&list, "before too").unwrap().envelope;

    devices.push(TestDevice::new("CAROL"));
    let carol_offer = {
        let users: Vec<_> = devices.iter().map(|d| d.user.clone()).collect();
        devices[2].group_offer(&users)
    };
    let carol = devices[2].user.clone();
    // Carol uses the last-resort key of the old offers. Here, a new one.
    for i in 0..2 {
        let offer = devices[i].group_offer(&[]);
        let user = devices[i].user.clone();
        devices[2].use_offer(&user, &offer).unwrap();
        devices[i].use_offer(&carol, &carol_offer).unwrap();
    }
    let list = members_of(&devices);
    let new = devices[0].group_send(&list, "after").unwrap().envelope;
    assert_eq!(keys_in(&new), 1, "only the new member needs the key");
    for bad in [&old, &hidden] {
        assert!(devices[2].group_read(&alice, bad).is_err());
    }
    assert_eq!(devices[2].group_read(&alice, &new).unwrap(), "after");
    for bad in [&old, &hidden] {
        assert!(devices[2].group_read(&alice, bad).is_err());
    }
    // Bob reads everything, in any order that starts with the key.
    for (message, expected) in [(&old, "before"), (&new, "after"), (&hidden, "before too")] {
        assert_eq!(devices[1].group_read(&alice, message).unwrap(), expected);
    }
}

#[test]
fn the_key_changes_when_a_member_leaves() {
    let mut devices = group(&["ALICE", "BOB", "CAROL"]);
    everybody_talks(&mut devices);
    let (alice, two) = (devices[0].user.clone(), members_of(&devices[..2]));
    let sent = devices[0]
        .group_send(&two, "without Carol")
        .unwrap()
        .envelope;
    assert_eq!(keys_in(&sent), 1);
    assert!(devices[2].group_read(&alice, &sent).is_err());
    assert_eq!(
        devices[1].group_read(&alice, &sent).unwrap(),
        "without Carol"
    );
    // Carol comes back: she gets the current key.
    let all = members_of(&devices);
    let sent = devices[0].group_send(&all, "with Carol").unwrap().envelope;
    assert_eq!(keys_in(&sent), 1);
    assert_eq!(devices[2].group_read(&alice, &sent).unwrap(), "with Carol");
}

#[test]
fn the_key_changes_with_time_and_use() {
    let mut devices = group(&["ALICE", "BOB"]);
    let list = members_of(&devices);
    let alice = devices[0].user.clone();
    let mut rotations = Vec::new();
    for i in 0..1_001 {
        let sent = devices[0].group_send(&list, "x").unwrap().envelope;
        if keys_in(&sent) > 0 {
            rotations.push(i);
            devices[1].group_read(&alice, &sent).unwrap();
        }
    }
    assert_eq!(rotations, [0, 500, 1_000]);
    devices[0].now += 7 * DAY - 1;
    let sent = devices[0].group_send(&list, "x").unwrap().envelope;
    assert_eq!(keys_in(&sent), 0);
    devices[0].now += 1;
    let sent = devices[0].group_send(&list, "x").unwrap().envelope;
    assert_eq!(keys_in(&sent), 1);
}

#[test]
fn i6_a_phantom_member_or_device_blocks_the_message() {
    let mut devices = group(&["ALICE", "BOB", "CAROL"]);
    let mut list = members_of(&devices);
    // The server adds Mallory, whose keys are unknown.
    list.push(members(&[&TestDevice::new("MALLORY")]).remove(0));
    let error = devices[0].group_send(&list, "x").unwrap_err();
    assert!(matches!(error, CryptoError::MissingMember(m) if m == user("MALLORY")));
    list.pop();
    // The user did not confirm the device of Carol.
    let carol = devices[2].id();
    list[2].devices.clear();
    let error = devices[0].group_send(&list, "x").unwrap_err();
    assert!(matches!(
        error,
        CryptoError::UnconfirmedDevice { device, .. } if device == carol
    ));
}

#[test]
fn i6_a_group_message_moved_to_another_place_is_refused() {
    let mut devices = group(&["ALICE", "BOB", "CAROL"]);
    let list = members_of(&devices);
    let (alice, carol) = (devices[0].user.clone(), devices[2].user.clone());
    let first = devices[0].group_send(&list, "one").unwrap().envelope;
    let elsewhere = user("ELSEWHERE");
    assert!(matches!(
        devices[1].run(|e| e.receive(&alice, &elsewhere, &first, NOW)),
        Err(CryptoError::Context("channel"))
    ));
    devices[1].group_read(&alice, &first).unwrap();
    let second = devices[0].group_send(&list, "two").unwrap().envelope;
    assert!(matches!(
        devices[1].run(|e| e.receive(&alice, &elsewhere, &second, NOW)),
        Err(CryptoError::Context("Sender Key channel"))
    ));
    assert!(devices[1].group_read(&carol, &second).is_err());
    assert_eq!(devices[1].group_read(&alice, &second).unwrap(), "two");
}

#[test]
fn a_group_refuses_the_messages_of_a_private_conversation() {
    let mut devices = group(&["ALICE", "BOB"]);
    let list = members_of(&devices);
    for body in [
        Body::EndEncryption { confirm: false },
        Body::Acceptance {
            offer_id: [0; 16],
            offer_hash: [0; 32],
        },
    ] {
        let draft = Draft::new(body);
        assert!(matches!(
            devices[0].run(|e| e.encrypt_group(&channel(), &list, &draft, NOW)),
            Err(CryptoError::Context("message type"))
        ));
    }
    let envelope = devices[0].group_send(&list, "x").unwrap().envelope;
    let Envelope::Group(mut sealed) = Envelope::decode(&envelope).unwrap() else {
        panic!("not a group message");
    };
    sealed.group = None;
    let direct = Envelope::Direct(sealed).encode().unwrap();
    let alice = devices[0].user.clone();
    assert!(matches!(
        devices[1].receive(&alice, &direct),
        Err(CryptoError::Context("message type"))
    ));
}

#[test]
fn a_last_resort_key_refuses_a_second_use_of_the_same_message() {
    let mut alice = TestDevice::new("ALICE");
    let mut bob = TestDevice::new("BOB");
    // Alice does not know that Bob will join.
    let (from_alice, from_bob) = (alice.group_offer(&[]), bob.group_offer(&[]));
    alice.use_offer(&bob.user, &from_bob).unwrap();
    bob.use_offer(&alice.user, &from_alice).unwrap();
    let message = bob.send(&alice.user, "x");
    assert_eq!(alice.read(&bob.user, &message).unwrap(), "x");
    // Even without the session, the first message cannot make a new one.
    alice
        .store
        .retain(|(space, _), _| *space != "signal_session");
    alice.restart();
    assert!(matches!(
        alice.read(&bob.user, &message),
        Err(CryptoError::Duplicate)
    ));
}

#[test]
fn i5_a_key_change_in_a_group_stops_its_messages() {
    let mut devices = group(&["ALICE", "BOB", "CAROL"]);
    everybody_talks(&mut devices);
    devices[1].run(|e| e.reset_identity(NOW + 1)).unwrap();
    let bob = devices[1].user.clone();
    let users: Vec<_> = devices.iter().map(|d| d.user.clone()).collect();
    let offer = devices[1].group_offer(&users);
    let Err(CryptoError::KeyChanged(proposed)) = devices[0].use_offer(&bob, &offer) else {
        panic!("the key change is not detected");
    };
    devices[0]
        .run(|e| e.approve_key(&bob, &proposed, NOW + 1))
        .unwrap();
    let list = members_of(&devices);
    assert!(matches!(
        devices[0].group_send(&list, "x"),
        Err(CryptoError::MissingMember(m)) if m == bob
    ));
    devices[0].use_offer(&bob, &offer).unwrap();
    let sent = devices[0].group_send(&list, "x").unwrap();
    assert_eq!(keys_in(&sent.envelope), 2, "everybody gets a new key");
}
