use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;

use prost::Message;
use zeroize::Zeroizing;

use crate::error::{CryptoError, Result};

/// Names of the record groups. They are part of the storage format. The prefix keeps
/// them apart from the records of other crates.
pub(crate) mod space {
    pub const ACCOUNT: &str = "signal_account";
    pub const PEER: &str = "signal_peer";
    pub const SESSION: &str = "signal_session";
    pub const PREKEY: &str = "signal_prekey";
    pub const SIGNED_PREKEY: &str = "signal_signed_prekey";
    pub const KYBER_PREKEY: &str = "signal_kyber_prekey";
    pub const KYBER_SEEN: &str = "signal_kyber_seen";
    pub const OFFER: &str = "signal_offer";
    pub const USED_OFFER: &str = "signal_used_offer";
    pub const GROUP: &str = "signal_group";
    pub const SENDER_KEY: &str = "signal_sender_key";
    pub const SENDER_KEY_INFO: &str = "signal_sender_key_info";

    pub const ALL: [&str; 12] = [
        ACCOUNT,
        PEER,
        SESSION,
        PREKEY,
        SIGNED_PREKEY,
        KYBER_PREKEY,
        KYBER_SEEN,
        OFFER,
        USED_OFFER,
        GROUP,
        SENDER_KEY,
        SENDER_KEY_INFO,
    ];
}

type Key = (&'static str, Vec<u8>);
type Value = Zeroizing<Vec<u8>>;

/// A record to load when the engine opens.
pub struct Record {
    pub space: String,
    pub key: Vec<u8>,
    pub value: Value,
}

/// A record to write (`Some`) or to delete (`None`). The value is secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Change {
    pub space: &'static str,
    pub key: Vec<u8>,
    pub value: Option<Value>,
}

impl fmt::Debug for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Change")
            .field("space", &self.space)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
pub(crate) struct Records(BTreeMap<Key, Value>);

pub(crate) type Changes = BTreeMap<Key, Option<Value>>;

impl Records {
    pub(crate) fn load(records: impl IntoIterator<Item = Record>) -> Result<Self> {
        records
            .into_iter()
            .map(|r| {
                let space = space::ALL
                    .into_iter()
                    .find(|s| *s == r.space)
                    .ok_or(CryptoError::Corrupt("record group"))?;
                Ok(((space, r.key), r.value))
            })
            .collect::<Result<_>>()
            .map(Self)
    }

    pub(crate) fn into_changes(self) -> Changes {
        self.0.into_iter().map(|(k, v)| (k, Some(v))).collect()
    }

    pub(crate) fn apply(&mut self, changes: Changes) {
        for (key, value) in changes {
            match value {
                Some(value) => self.0.insert(key, value),
                None => self.0.remove(&key),
            };
        }
    }
}

/// One operation: reads see the records and the changes made so far.
///
/// The interior mutability lets the five libsignal stores share one `Tx`.
pub(crate) struct Tx<'a> {
    base: &'a Records,
    changes: RefCell<Changes>,
}

impl<'a> Tx<'a> {
    pub(crate) fn new(base: &'a Records) -> Self {
        Self {
            base,
            changes: RefCell::default(),
        }
    }

    pub(crate) fn into_changes(self) -> Changes {
        self.changes.into_inner()
    }

    pub(crate) fn get(&self, space: &'static str, key: &[u8]) -> Option<Value> {
        let key = (space, key.to_vec());
        match self.changes.borrow().get(&key) {
            Some(change) => change.clone(),
            None => self.base.0.get(&key).cloned(),
        }
    }

    pub(crate) fn put(&self, space: &'static str, key: &[u8], value: Vec<u8>) {
        self.changes
            .borrow_mut()
            .insert((space, key.to_vec()), Some(Zeroizing::new(value)));
    }

    pub(crate) fn delete(&self, space: &'static str, key: &[u8]) {
        self.changes
            .borrow_mut()
            .insert((space, key.to_vec()), None);
    }

    pub(crate) fn keys(&self, space: &'static str, prefix: &[u8]) -> Vec<Vec<u8>> {
        let start = (space, prefix.to_vec());
        let inside = |key: &Key| key.0 == space && key.1.starts_with(prefix);
        let changes = self.changes.borrow();
        let mut keys: Vec<_> = self
            .base
            .0
            .range(start.clone()..)
            .map(|(key, _)| key)
            .take_while(|key| inside(key))
            .filter(|key| !changes.contains_key(*key))
            .map(|key| key.1.clone())
            .collect();
        keys.extend(
            changes
                .range(start..)
                .take_while(|(key, _)| inside(key))
                .filter(|(_, value)| value.is_some())
                .map(|(key, _)| key.1.clone()),
        );
        keys
    }

    pub(crate) fn delete_prefix(&self, space: &'static str, prefix: &[u8]) {
        for key in self.keys(space, prefix) {
            self.delete(space, &key);
        }
    }

    pub(crate) fn get_message<M: Message + Default>(
        &self,
        space: &'static str,
        key: &[u8],
    ) -> Result<Option<M>> {
        self.get(space, key)
            .map(|bytes| M::decode(bytes.as_slice()).map_err(|_| CryptoError::Corrupt(space)))
            .transpose()
    }

    pub(crate) fn put_message(&self, space: &'static str, key: &[u8], message: &impl Message) {
        self.put(space, key, message.encode_to_vec());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transaction_sees_its_own_changes() {
        let record = |key: u8| Record {
            space: space::PEER.into(),
            key: vec![1, key],
            value: Zeroizing::new(vec![key]),
        };
        let mut records = Records::load([record(1), record(2), record(3)]).unwrap();
        let tx = Tx::new(&records);
        tx.delete(space::PEER, &[1, 2]);
        tx.put(space::PEER, &[1, 3], vec![9]);
        tx.put(space::PEER, &[1, 4], vec![4]);
        tx.put(space::PEER, &[2, 0], vec![5]);
        tx.put(space::SESSION, &[1, 5], vec![5]);
        assert_eq!(tx.get(space::PEER, &[1, 2]), None);
        assert_eq!(tx.get(space::PEER, &[1, 3]).unwrap().as_slice(), [9]);
        let mut keys = tx.keys(space::PEER, &[1]);
        keys.sort();
        assert_eq!(keys, [[1, 1], [1, 3], [1, 4]]);
        tx.delete_prefix(space::PEER, &[1]);
        assert!(tx.keys(space::PEER, &[1]).is_empty());
        let changes = tx.into_changes();
        records.apply(changes);
        assert_eq!(records.0.len(), 2);
    }

    #[test]
    fn refuses_an_unknown_group() {
        let record = Record {
            space: "other".into(),
            key: vec![],
            value: Zeroizing::default(),
        };
        assert!(Records::load([record]).is_err());
    }
}
