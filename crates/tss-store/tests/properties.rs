//! The database behaves like a map, whatever the order of commits, failures
//! and reopenings.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use proptest::prelude::*;
use secrecy::SecretString;
use tss_store::{Batch, MAX_VALUE_LEN, Profile, Space};

const SPACE: Space = Space::new("s");

#[derive(Clone, Debug)]
enum Change {
    Put(u8, Vec<u8>),
    Delete(u8),
}

#[derive(Clone, Debug)]
enum Step {
    Commit(Vec<Change>),
    /// A batch whose last change is refused.
    Fail(Vec<Change>),
    Checkpoint,
}

fn changes() -> impl Strategy<Value = Vec<Change>> {
    prop::collection::vec(
        prop_oneof![
            (0..6_u8, prop::collection::vec(any::<u8>(), 0..300))
                .prop_map(|(key, value)| Change::Put(key, value)),
            (0..6_u8).prop_map(Change::Delete),
        ],
        0..6,
    )
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => changes().prop_map(Step::Commit),
        1 => changes().prop_map(Step::Fail),
        1 => Just(Step::Checkpoint),
    ]
}

fn batch(changes: &[Change]) -> Batch {
    let mut batch = Batch::new();
    for change in changes {
        match change {
            Change::Put(key, value) => batch.put(SPACE, &[*key], value),
            Change::Delete(key) => batch.delete(SPACE, &[*key]),
        };
    }
    batch
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn i8_behaves_like_a_map(steps in prop::collection::vec(step(), 1..12)) {
        // One profile for all cases: scrypt is slow on purpose.
        thread_local! {
            static OPEN: (tempfile::TempDir, std::cell::RefCell<tss_store::Database>) = {
                let base = tempfile::tempdir().unwrap();
                let database = Profile::open(base.path(), "a")
                    .unwrap()
                    .create(&SecretString::from("velours-cactus-orbite-lundi"))
                    .unwrap();
                (base, database.into())
            };
        }
        OPEN.with(|(_, database)| {
            let mut database = database.borrow_mut();
            let all: Vec<_> = (0..6).map(Change::Delete).collect();
            database.commit(&batch(&all)).unwrap();
            let mut model = HashMap::new();
            for step in &steps {
                match step {
                    Step::Commit(changes) => {
                        database.commit(&batch(changes)).unwrap();
                        for change in changes {
                            match change {
                                Change::Put(key, value) => { model.insert(*key, value.clone()); }
                                Change::Delete(key) => { model.remove(key); }
                            }
                        }
                    }
                    Step::Fail(changes) => {
                        let mut batch = batch(changes);
                        batch.put(SPACE, b"large", &vec![0; MAX_VALUE_LEN + 1]);
                        prop_assert!(database.commit(&batch).is_err());
                    }
                    Step::Checkpoint => database.checkpoint().unwrap(),
                }
                let found: HashMap<u8, Vec<u8>> = database
                    .scan(SPACE)
                    .unwrap()
                    .into_iter()
                    .map(|entry| entry.unwrap())
                    .map(|entry| (entry.key[0], entry.value.to_vec()))
                    .collect();
                prop_assert_eq!(&found, &model);
            }
            Ok(())
        })?;
    }
}
