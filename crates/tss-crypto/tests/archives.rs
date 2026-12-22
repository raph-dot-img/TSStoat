//! Backups and several devices (SPEC 7.8 and 7.9).
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::*;
use secrecy::SecretString;
use tss_crypto::passphrase::{PassphraseError, WorkFactor};
use tss_crypto::{
    BackupError, BackupTrust, CryptoError, IdentityStatus, LinkRequest, OpenedArchive, Received,
    open_backup,
};

fn passphrase() -> SecretString {
    SecretString::from("correct horse battery staple")
}

fn backup(device: &TestDevice, app_data: &[u8]) -> Vec<u8> {
    device
        .engine
        .export_backup(app_data, &passphrase(), WorkFactor::MIN, NOW)
        .unwrap()
}

/// Links a second device to the account of `old`.
fn link(old: &mut TestDevice) -> TestDevice {
    let request = LinkRequest::new();
    let now = old.now;
    let package = old
        .run(|e| e.link_device(&request.recipient(), b"contacts", now))
        .unwrap();
    let opened = request.open(&package, now).unwrap();
    assert_eq!(opened.app_data(), b"contacts");
    assert_eq!(
        opened.fingerprint().unwrap(),
        old.engine.account_fingerprint().unwrap()
    );
    let (engine, changes) = opened.link(now).unwrap();
    let mut device = TestDevice::from_first_save(engine, &changes);
    device.now = now;
    device.restart();
    device
}

#[test]
fn a_backup_restores_the_identity_but_no_session() {
    let (mut alice, mut bob) = pair();
    let file = backup(&alice, b"history");
    let own = alice.engine.own_identity().unwrap();

    let opened = open_backup(&file, &passphrase(), None, NOW).unwrap();
    assert_eq!(opened.trust, BackupTrust::SelfConsistentOnly);
    assert_eq!(opened.app_data(), b"history");
    assert_eq!(opened.account(), &own.account);
    assert_eq!(opened.created_ms(), NOW);
    assert!(!format!("{opened:?}").contains("history"));
    let (engine, changes) = opened.restore(false, NOW + 1).unwrap();
    let old_id = alice.id();
    alice = TestDevice::from_first_save(engine, &changes);
    alice.now = NOW + 1;
    alice.restart();

    let new = alice.engine.own_identity().unwrap();
    assert_eq!(new.signal_identity, own.signal_identity);
    assert_ne!(alice.id(), old_id);
    assert!(new.counter > own.counter);
    assert_eq!(new.devices.len(), 1);
    assert!(matches!(
        alice.seal(&bob.user, &text("x")),
        Err(CryptoError::UnknownContact)
    ));
    // Bob sees the same key and another device.
    let offer = alice.offer_to(&bob.user);
    let Received::Offer { info, .. } = bob.receive(&alice.user, &offer).unwrap() else {
        panic!("not an offer");
    };
    assert_eq!(
        info.identity,
        IdentityStatus::Updated {
            added: vec![alice.id()],
            removed: vec![old_id],
        }
    );
    let acceptance = bob.accept(&alice.user, &offer).unwrap();
    alice.receive(&bob.user, &acceptance).unwrap();
    let envelope = alice.send(&bob.user, "back");
    assert_eq!(bob.read(&alice.user, &envelope).unwrap(), "back");
}

#[test]
fn a_backup_is_checked_before_it_is_used() {
    let alice = TestDevice::new("ALICE");
    let file = backup(&alice, b"");
    let key = alice.engine.own_identity().unwrap().minisign_key;
    let other = TestDevice::new("ALICE").engine.own_identity().unwrap();

    let opened = open_backup(&file, &passphrase(), Some(&key), NOW).unwrap();
    assert_eq!(opened.trust, BackupTrust::KnownKey);
    assert!(matches!(opened.link(NOW), Err(CryptoError::Context(_))));
    assert!(matches!(
        open_backup(&file, &passphrase(), Some(&other.minisign_key), NOW),
        Err(BackupError::Content(CryptoError::Signature(_)))
    ));
    assert!(matches!(
        open_backup(&file, &SecretString::from("wrong"), None, NOW),
        Err(BackupError::Passphrase(PassphraseError::WrongPassphrase))
    ));
    let mut damaged = file.clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 1;
    assert!(open_backup(&damaged, &passphrase(), None, NOW).is_err());
}

#[test]
fn a_backup_can_keep_the_other_devices() {
    let mut alice = TestDevice::new("ALICE");
    let second = link(&mut alice);
    let restore = |keep| {
        let opened = open_backup(&backup(&alice, b""), &passphrase(), None, NOW).unwrap();
        let (engine, changes) = opened.restore(keep, NOW).unwrap();
        TestDevice::from_first_save(engine, &changes)
    };
    let kept = restore(true).engine.own_identity().unwrap();
    assert_eq!(kept.devices.len(), 3);
    assert!(kept.device(second.id()).is_some());
    assert_eq!(
        restore(false).engine.own_identity().unwrap().devices.len(),
        1
    );
}

#[test]
fn a_linked_device_joins_the_conversations() {
    let (mut phone, mut bob) = pair();
    let mut laptop = link(&mut phone);
    let alice = phone.user.clone();
    assert_ne!(laptop.id(), phone.id());

    // The laptop tells the phone that it is ready, with any message for Bob.
    let offer = laptop.offer_to(&bob.user);
    // The phone reads the offer too, and Bob learns the new device.
    assert_eq!(
        phone.use_offer(&alice, &offer).unwrap(),
        IdentityStatus::Unchanged
    );
    let sent = phone.seal(&bob.user, &text("I have a laptop")).unwrap();
    assert_eq!(sent.missing_devices, []);
    let received = bob.direct(&alice, &sent.envelope).unwrap();
    assert_eq!(
        received.identity,
        IdentityStatus::Updated {
            added: vec![laptop.id()],
            removed: vec![],
        }
    );
    assert_eq!(
        laptop.read(&alice, &sent.envelope).unwrap(),
        "I have a laptop"
    );
    // The document comes again until Bob answers.
    for answered in [false, true] {
        if answered {
            let answer = bob.send(&alice, "I see");
            phone.read(&bob.user, &answer).unwrap();
        }
        let again = phone.seal(&bob.user, &text("x")).unwrap();
        let again = bob.direct(&alice, &again.envelope).unwrap().content;
        assert_eq!(again.identity_update.is_none(), answered);
    }

    // Before the acceptance, Bob cannot reach the laptop, and he knows it.
    let sent = bob.seal(&alice, &text("only the phone")).unwrap();
    assert_eq!(sent.missing_devices, [(alice.clone(), laptop.id())]);
    assert!(matches!(
        laptop.read(&bob.user, &sent.envelope),
        Err(CryptoError::NotForThisDevice)
    ));
    let acceptance = bob.accept(&alice, &offer).unwrap();
    laptop.receive(&bob.user, &acceptance).unwrap();
    let sent = bob.seal(&alice, &text("everywhere")).unwrap();
    assert_eq!(sent.missing_devices, []);
    for device in [&mut phone, &mut laptop] {
        assert_eq!(
            device.read(&bob.user, &sent.envelope).unwrap(),
            "everywhere"
        );
    }
    let sent = laptop.seal(&bob.user, &text("from the laptop")).unwrap();
    assert_eq!(
        phone.read(&alice, &sent.envelope).unwrap(),
        "from the laptop"
    );
    assert_eq!(bob.read(&alice, &sent.envelope).unwrap(), "from the laptop");
}

#[test]
fn each_device_of_the_recipient_can_accept_the_same_offer() {
    let (mut alice, mut phone) = pair();
    let mut laptop = link(&mut phone);
    let bob = phone.user.clone();
    // Alice learns the laptop.
    let hello = phone.send(&alice.user, "hello");
    alice.direct(&bob, &hello).unwrap();
    let offer = alice.offer_to(&bob);
    for device in [&mut phone, &mut laptop] {
        let acceptance = device.accept(&alice.user, &offer).unwrap();
        alice.receive(&bob, &acceptance).unwrap();
    }
    let sent = alice.seal(&bob, &text("both")).unwrap();
    assert_eq!(sent.missing_devices, []);
    for device in [&mut phone, &mut laptop] {
        assert_eq!(device.read(&alice.user, &sent.envelope).unwrap(), "both");
    }
}

#[test]
fn a_removed_device_gets_no_more_messages() {
    let (mut phone, mut bob) = pair();
    let laptop = link(&mut phone);
    let alice = phone.user.clone();
    let hello = phone.send(&bob.user, "two devices");
    bob.direct(&alice, &hello).unwrap();
    let own = phone.id();
    assert!(phone.run(|e| e.remove_device(own, NOW)).is_err());
    phone.run(|e| e.remove_device(laptop.id(), NOW)).unwrap();
    let sent = phone.seal(&bob.user, &text("one device")).unwrap();
    let received = bob.direct(&alice, &sent.envelope).unwrap();
    assert_eq!(
        received.identity,
        IdentityStatus::Updated {
            added: vec![],
            removed: vec![laptop.id()],
        }
    );
    let sent = bob.seal(&alice, &text("x")).unwrap();
    assert_eq!(sent.missing_devices, []);
}

#[test]
fn an_account_has_at_most_five_devices() {
    let mut alice = TestDevice::new("ALICE");
    for _ in 0..4 {
        link(&mut alice);
    }
    let recipient = LinkRequest::new().recipient();
    assert!(matches!(
        alice.run(|e| e.link_device(&recipient, b"", NOW)),
        Err(CryptoError::TooManyDevices)
    ));
    let full = open_backup(&backup(&alice, b""), &passphrase(), None, NOW).unwrap();
    assert!(matches!(
        full.restore(true, NOW),
        Err(CryptoError::TooManyDevices)
    ));
}

#[test]
fn a_link_package_opens_only_on_its_device() {
    let mut alice = TestDevice::new("ALICE");
    let (request, other) = (LinkRequest::new(), LinkRequest::new());
    let package = alice
        .run(|e| e.link_device(&request.recipient(), b"", NOW))
        .unwrap();
    let fails = |r: Result<OpenedArchive, CryptoError>| {
        assert!(matches!(r, Err(CryptoError::Undecryptable)));
    };
    fails(other.open(&package, NOW));
    fails(request.open(&package[..package.len() - 1], NOW));
    let opened = request.open(&package, NOW).unwrap();
    assert!(matches!(
        opened.restore(false, NOW),
        Err(CryptoError::Context("archive type"))
    ));
    for bad in [
        "",
        "age1",
        "age1ql3z7hjy54pw3hyww5ayyfg7zqgvc7w3j2elw8zmrj2kg5sfn9aqmcac8p",
    ] {
        assert!(matches!(
            alice.run(|e| e.link_device(bad, b"", NOW)),
            Err(CryptoError::LinkRecipient)
        ));
    }
}

#[test]
fn a_group_reaches_every_device() {
    let (mut phone, mut bob) = pair();
    let mut laptop = link(&mut phone);
    let alice = phone.user.clone();
    let users = [alice.clone(), bob.user.clone()];
    let offers = [
        phone.group_offer(&users),
        laptop.group_offer(&users),
        bob.group_offer(&users),
    ];
    bob.use_offer(&alice, &offers[0]).unwrap();
    bob.use_offer(&alice, &offers[1]).unwrap();
    phone.use_offer(&alice, &offers[1]).unwrap();
    for device in [&mut phone, &mut laptop] {
        let user = bob.user.clone();
        device.use_offer(&user, &offers[2]).unwrap();
    }
    let list = members(&[&phone, &bob]);
    let sent = bob.group_send(&list, "to two devices").unwrap();
    assert_eq!(sent.missing_devices, []);
    for device in [&mut phone, &mut laptop] {
        let read = device.group_read(&bob.user, &sent.envelope).unwrap();
        assert_eq!(read, "to two devices");
    }
    let sent = laptop.group_send(&list, "from the second").unwrap();
    for device in [&mut phone, &mut bob] {
        let read = device.group_read(&alice, &sent.envelope).unwrap();
        assert_eq!(read, "from the second");
    }
    // The laptop is removed: the others learn it, and the key changes.
    phone.group_send(&list, "x").unwrap();
    phone.run(|e| e.remove_device(laptop.id(), NOW)).unwrap();
    let sent = phone.group_send(&list, "bye").unwrap();
    let received = bob.group_receive(&alice, &sent.envelope).unwrap();
    assert!(received.new_key);
    assert_eq!(
        received.identity,
        IdentityStatus::Updated {
            added: vec![],
            removed: vec![laptop.id()],
        }
    );
    assert!(laptop.group_read(&alice, &sent.envelope).is_err());
}

#[test]
fn a_lost_message_does_not_hide_a_removed_device() {
    let (mut phone, mut bob) = pair();
    let mut laptop = link(&mut phone);
    let alice = phone.user.clone();
    let offer = laptop.offer_to(&bob.user);
    let acceptance = bob.accept(&alice, &offer).unwrap();
    laptop.receive(&bob.user, &acceptance).unwrap();
    phone
        .run(|e| e.remove_device(laptop.id(), NOW + 1))
        .unwrap();
    phone.send(&bob.user, "dropped by the server");
    let message = phone.send(&bob.user, "delivered");
    let received = bob.direct(&alice, &message).unwrap();
    assert_eq!(
        received.identity,
        IdentityStatus::Updated {
            added: vec![],
            removed: vec![laptop.id()],
        }
    );
    let secret = bob.send(&alice, "not for the laptop");
    assert_eq!(
        phone.read(&bob.user, &secret).unwrap(),
        "not for the laptop"
    );
    assert!(matches!(
        laptop.read(&bob.user, &secret),
        Err(CryptoError::NotForThisDevice)
    ));
}

#[test]
fn two_new_devices_of_a_member_can_use_the_same_group_offer() {
    let mut alice = TestDevice::new("ALICE");
    let mut phone = TestDevice::new("CAROL");
    let mut laptop = link(&mut phone);
    let carol = phone.user.clone();
    let users = [alice.user.clone(), carol.clone()];
    let offer = alice.group_offer(&users);
    for device in [&mut phone, &mut laptop] {
        let own = device.group_offer(&users);
        alice.use_offer(&carol, &own).unwrap();
        device.use_offer(&users[0], &offer).unwrap();
    }
    let list = members(&[&alice, &phone]);
    for device in [&mut phone, &mut laptop] {
        let sent = device.group_send(&list, "x").unwrap().envelope;
        assert_eq!(alice.group_read(&carol, &sent).unwrap(), "x");
    }
}

#[test]
fn an_offer_stays_valid_when_the_account_gets_a_device() {
    let mut phone = TestDevice::new("ALICE");
    let (old, removed) = (phone.group_offer(&[]), phone.group_offer(&[]));
    let mut laptop = link(&mut phone);
    let new = laptop.group_offer(&[]);
    let mut carol = TestDevice::new("CAROL");
    carol.use_offer(&phone.user, &new).unwrap();
    assert_eq!(
        carol.use_offer(&phone.user, &old).unwrap(),
        IdentityStatus::Unchanged
    );
    let known = carol.engine.contact(&phone.user).unwrap().unwrap();
    assert_eq!(known, phone.engine.own_identity().unwrap());
    // It is not valid if the device is gone.
    laptop
        .run(|e| e.remove_device(phone.id(), NOW + 1))
        .unwrap();
    laptop.now += 1;
    let newest = laptop.group_offer(&[]);
    carol.now += 1;
    carol.use_offer(&phone.user, &newest).unwrap();
    assert!(matches!(
        carol.use_offer(&phone.user, &removed),
        Err(CryptoError::UnknownDevice)
    ));
}

#[test]
fn the_backup_passphrase_is_strong_and_normalized() {
    let alice = TestDevice::new("ALICE");
    let export = |words: &str| {
        let words = SecretString::from(words);
        alice
            .engine
            .export_backup(b"", &words, WorkFactor::MIN, NOW)
    };
    assert!(matches!(export("\u{e9}"), Err(BackupError::Weak(_))));
    let file = export("velours-cactus-\u{e9}toile-lundi").unwrap();
    // Another keyboard makes the same letter in two parts.
    let typed = SecretString::from("velours-cactus-e\u{301}toile-lundi");
    assert!(open_backup(&file, &typed, None, NOW).is_ok());
}

#[test]
fn a_new_installation_keeps_the_known_keys_and_refuses_an_old_document() {
    let (mut alice, mut bob) = pair();
    // Alice knows from a message that Bob has a newer document, but not its content.
    let laptop = link(&mut bob);
    bob.now += 1;
    bob.run(|e| e.remove_device(laptop.id(), NOW + 1)).unwrap();
    let mut contacts = alice.engine.contacts().unwrap();
    assert_eq!(contacts.len(), 1);
    contacts[0].announced = bob.engine.own_identity().unwrap().counter;

    let mut new = TestDevice::new("ALICE");
    assert!(!new.engine.has_made_offers().unwrap());
    new.run(|e| e.import_contacts(&contacts, NOW)).unwrap();
    new.restart();
    assert_eq!(
        new.engine.contact(&bob.user).unwrap(),
        alice.engine.contact(&bob.user).unwrap()
    );
    let again = new.engine.contacts().unwrap();
    assert_eq!(again[0].announced, contacts[0].announced);
    let ready = |device: &TestDevice| device.engine.ready_devices(&bob.user, NOW).unwrap();
    assert_eq!(ready(&alice), [bob.id()]);
    assert!(ready(&new).is_empty());
    let stranger = user("CAROL");
    assert!(new.engine.ready_devices(&stranger, NOW).unwrap().is_empty());

    // The removed laptop can still be in the document that we have.
    assert!(matches!(
        new.seal(&bob.user, &text("x")),
        Err(CryptoError::OutdatedIdentity(_) | CryptoError::NoSession)
    ));
    alice.offer_to(&bob.user);
    assert!(alice.engine.has_made_offers().unwrap());

    // Our own document is not a contact, and another key does not replace a known one.
    let own = signed_offer(&new.offer_to(&bob.user)).identity;
    let mut wrong = contacts.clone();
    wrong[0].identity = own;
    assert!(matches!(
        new.run(|e| e.import_contacts(&wrong, NOW)),
        Err(CryptoError::Context("contact"))
    ));
    let mut forger = TestDevice::new("BOB");
    wrong[0].identity = signed_offer(&forger.offer_to(&new.user)).identity;
    assert!(matches!(
        new.run(|e| e.import_contacts(&wrong, NOW)),
        Err(CryptoError::KeyChanged(_))
    ));
}
