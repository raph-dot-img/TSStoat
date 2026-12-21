//! Random order, loss, duplicates and crashes (SPEC 13).
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;

use common::*;
use proptest::prelude::*;
use tss_crypto::CryptoError;

#[derive(Clone, Debug)]
enum Step {
    Send {
        by_alice: bool,
    },
    /// Saves, or not, then stops before the network.
    Crash {
        by_alice: bool,
        saved: bool,
    },
    /// Delivers one of the messages that were sent, perhaps for the second time.
    Deliver(prop::sample::Index),
    Restart {
        alice: bool,
    },
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => any::<bool>().prop_map(|by_alice| Step::Send { by_alice }),
        1 => any::<(bool, bool)>().prop_map(|(by_alice, saved)| Step::Crash { by_alice, saved }),
        6 => any::<prop::sample::Index>().prop_map(Step::Deliver),
        1 => any::<bool>().prop_map(|alice| Step::Restart { alice }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn i8_each_message_is_read_exactly_once(steps in prop::collection::vec(step(), 1..60)) {
        let (mut alice, mut bob) = pair();
        let mut sent: Vec<(bool, String, Vec<u8>)> = Vec::new();
        let mut read: BTreeMap<usize, usize> = BTreeMap::new();
        let mut number = 0;
        for step in steps {
            match step {
                Step::Send { by_alice } => {
                    let (from, to) = if by_alice { (&mut alice, &bob) } else { (&mut bob, &alice) };
                    let words = format!("message {number}");
                    number += 1;
                    let envelope = from.send(&to.user, &words);
                    sent.push((by_alice, words, envelope));
                }
                Step::Crash { by_alice, saved } => {
                    let (from, to) = if by_alice { (&mut alice, &bob) } else { (&mut bob, &alice) };
                    let words = format!("message {number}");
                    number += 1;
                    let staged = from
                        .engine
                        .encrypt_direct(&to.user, &channel(), &text(&words), NOW)
                        .unwrap();
                    if saved {
                        // The message queue has the envelope: it is sent later.
                        from.save(&staged.changes);
                        sent.push((by_alice, words, staged.value.envelope));
                    }
                    from.restart();
                }
                Step::Deliver(index) if !sent.is_empty() => {
                    let i = index.index(sent.len());
                    let (by_alice, words, envelope) = &sent[i];
                    let (from, to) = if *by_alice { (&alice, &mut bob) } else { (&bob, &mut alice) };
                    let result = to.read(&from.user, envelope);
                    if read.contains_key(&i) {
                        prop_assert!(matches!(result, Err(CryptoError::Duplicate)), "{result:?}");
                    } else {
                        prop_assert_eq!(&result.unwrap(), words);
                        read.insert(i, 1);
                    }
                }
                Step::Deliver(_) => {}
                Step::Restart { alice: true } => alice.restart(),
                Step::Restart { alice: false } => bob.restart(),
            }
        }
        for (i, (by_alice, words, envelope)) in sent.iter().enumerate() {
            if !read.contains_key(&i) {
                let (from, to) = if *by_alice { (&alice, &mut bob) } else { (&bob, &mut alice) };
                prop_assert_eq!(&to.read(&from.user, envelope).unwrap(), words);
            }
        }
    }

    #[test]
    fn i6_random_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        let mut alice = TestDevice::new("ALICE");
        let versioned = [&[1], &bytes[..]].concat();
        prop_assert!(alice.receive(&user("BOB"), &bytes).is_err() || bytes.is_empty());
        prop_assert!(alice.receive(&user("BOB"), &versioned).is_err());
    }
}
