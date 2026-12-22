#![no_main]

use std::cell::RefCell;

use libfuzzer_sys::fuzz_target;
use tss_crypto::wire::{AccountId, DeviceCiphertext, DeviceId, Envelope, Sealed, StoatId};
use tss_crypto::{CryptoError, Draft, Engine, GroupMember, OfferScope};

const NOW: u64 = 1_798_000_000_000;

struct Victim {
    engine: Engine,
    me: DeviceCiphertext,
    contact: StoatId,
    device: DeviceId,
    channel: StoatId,
}

fn id(text: &str) -> StoatId {
    format!("01{text:0>24}").parse().unwrap()
}

/// An account with a private session and a Sender Key of a contact.
fn victim() -> Victim {
    let (contact, me, channel) = (id("A11CE"), id("B0B"), id("CHANNE1"));
    let engine = |user: &StoatId| {
        let account = AccountId {
            instance: "stoat.test".parse().unwrap(),
            user: user.clone(),
        };
        let (mut engine, _) = Engine::create(&account, NOW).unwrap();
        engine.commit();
        engine
    };
    let (mut alice, mut bob) = (engine(&contact), engine(&me));
    let scope = OfferScope::Group {
        members: vec![contact.clone(), me.clone()],
    };
    for (from, to, author) in [(0, 1, &contact), (1, 0, &me)] {
        let both = [&mut alice, &mut bob];
        let offer = both[from].create_offer(&scope, &channel, NOW).unwrap();
        both[from].commit();
        let Envelope::Offer(offer) = Envelope::decode(&offer.value.envelope).unwrap() else {
            unreachable!()
        };
        let used = both[to].use_offer(author, &channel, &offer, NOW).unwrap();
        both[to].commit();
        drop(used);
    }
    let member = GroupMember {
        user: me.clone(),
        devices: [bob.device_id().unwrap()].into(),
    };
    let draft = Draft::new(tss_crypto::wire::Body::Text("x".into()));
    let sent = alice
        .encrypt_group(&channel, &[member], &draft, NOW)
        .unwrap();
    alice.commit();
    let received = bob
        .receive(&contact, &channel, &sent.value.envelope, NOW)
        .unwrap();
    bob.commit();
    drop(received);
    let Envelope::Group(sealed) = Envelope::decode(&sent.value.envelope).unwrap() else {
        unreachable!()
    };
    Victim {
        engine: bob,
        me: sealed.pairwise[0].clone(),
        contact,
        device: sealed.sender_device,
        channel,
    }
}

thread_local! {
    static VICTIM: RefCell<Victim> = RefCell::new(victim());
}

// What a contact or the server can put in the encrypted parts of a message. It is never
// a reason to say that our own records are damaged.
fuzz_target!(|data: &[u8]| {
    let Some((&kind, data)) = data.split_first() else {
        return;
    };
    VICTIM.with_borrow_mut(|victim| {
        let part = DeviceCiphertext {
            prekey: kind & 1 == 0,
            ciphertext: data.to_vec(),
            ..victim.me.clone()
        };
        let sealed = |pairwise, group| Sealed {
            sender_device: victim.device,
            pairwise,
            group,
        };
        let envelope = match kind >> 1 & 1 {
            0 => Envelope::Direct(sealed(vec![part], None)),
            _ => Envelope::Group(sealed(Vec::new(), Some(data.to_vec()))),
        };
        let Ok(envelope) = envelope.encode() else {
            return;
        };
        match victim
            .engine
            .receive(&victim.contact, &victim.channel, &envelope, NOW)
        {
            Err(CryptoError::Corrupt(_) | CryptoError::Library(_) | CryptoError::Pending) => {
                panic!("a message made an internal error")
            }
            Err(_) => {}
            Ok(_) => panic!("a forged message was accepted"),
        }
    });
});
