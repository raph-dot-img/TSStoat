//! Encryption of one record, and the pseudonyms that replace its identifiers.
//!
//! The layout is described in `docs/STORAGE.md`.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{Result, StoreError};

/// Version of the record layout. It is authenticated with each record.
pub(crate) const RECORD_VERSION: i64 = 1;
pub(crate) const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const MAC_LEN: usize = 32;
/// Largest value that a record can hold.
pub const MAX_VALUE_LEN: usize = 16 * 1024 * 1024;
const MAX_KEY_LEN: usize = 4 * 1024;

/// The 256-bit random key that the vault protects.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct MasterKey([u8; 32]);

impl MasterKey {
    pub(crate) fn generate() -> Result<Self> {
        let mut key = Self([0; 32]);
        getrandom::fill(&mut key.0)?;
        Ok(key)
    }

    pub(crate) fn from_slice(bytes: &[u8]) -> Option<Self> {
        let mut key = Self([0; 32]);
        if bytes.len() != key.0.len() {
            return None;
        }
        key.0.copy_from_slice(bytes);
        Some(key)
    }

    pub(crate) fn expose(&self) -> &[u8] {
        &self.0
    }

    fn derive(&self, usage: &str) -> Result<Zeroizing<[u8; 32]>> {
        let mut key = Zeroizing::new([0; 32]);
        Hkdf::<Sha256>::new(Some(b"TSStoat/v1/store"), &self.0)
            .expand(usage.as_bytes(), key.as_mut_slice())
            .map_err(|_| StoreError::Encryption)?;
        Ok(key)
    }
}

impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MasterKey(..)")
    }
}

/// Name of a logical table. Names are visible on the disk, so they are fixed
/// words of the program and never contain user data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Space(&'static str);

impl Space {
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        self.0
    }
}

pub(crate) type Pseudonym = [u8; MAC_LEN];

/// What the database file contains for one record.
pub(crate) struct SealedRecord {
    pub id: Pseudonym,
    pub group: Option<Pseudonym>,
    pub nonce: [u8; NONCE_LEN],
    pub body: Vec<u8>,
}

/// A decrypted record.
pub struct Entry {
    pub key: Zeroizing<Vec<u8>>,
    pub value: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Entry(..)")
    }
}

/// The keys derived from the master key, one for each use.
pub(crate) struct RecordKeys {
    cipher: XChaCha20Poly1305,
    index: Zeroizing<[u8; 32]>,
}

impl RecordKeys {
    pub fn new(master: &MasterKey) -> Result<Self> {
        let record_key = master.derive("record encryption")?;
        Ok(Self {
            cipher: XChaCha20Poly1305::new_from_slice(record_key.as_slice())
                .map_err(|_| StoreError::Encryption)?,
            index: master.derive("identifier pseudonyms")?,
        })
    }

    pub fn id(&self, space: Space, key: &[u8]) -> Result<Pseudonym> {
        self.pseudonym(b"id", space, key)
    }

    pub fn group(&self, space: Space, group: &[u8]) -> Result<Pseudonym> {
        self.pseudonym(b"group", space, group)
    }

    fn pseudonym(&self, kind: &[u8], space: Space, value: &[u8]) -> Result<Pseudonym> {
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(self.index.as_slice())
            .map_err(|_| StoreError::Encryption)?;
        for part in [kind, space.name().as_bytes(), value] {
            mac.update(&(part.len() as u64).to_be_bytes());
            mac.update(part);
        }
        Ok(mac.finalize().into_bytes().into())
    }

    pub fn seal(
        &self,
        space: Space,
        key: &[u8],
        group: Option<&[u8]>,
        value: &[u8],
    ) -> Result<SealedRecord> {
        let mut nonce = [0; NONCE_LEN];
        getrandom::fill(&mut nonce)?;
        self.seal_with_nonce(space, key, group, value, nonce)
    }

    fn seal_with_nonce(
        &self,
        space: Space,
        key: &[u8],
        group: Option<&[u8]>,
        value: &[u8],
        nonce: [u8; NONCE_LEN],
    ) -> Result<SealedRecord> {
        if key.len() > MAX_KEY_LEN || value.len() > MAX_VALUE_LEN {
            return Err(StoreError::RecordTooLarge);
        }
        let id = self.id(space, key)?;
        let group = group.map(|group| self.group(space, group)).transpose()?;

        let mut plain = Zeroizing::new(Vec::with_capacity(4 + key.len() + value.len()));
        let key_len = u32::try_from(key.len()).map_err(|_| StoreError::RecordTooLarge)?;
        plain.extend_from_slice(&key_len.to_be_bytes());
        plain.extend_from_slice(key);
        plain.extend_from_slice(value);

        let aad = associated_data(space, &id, group.as_ref(), RECORD_VERSION);
        let body = self
            .cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &plain,
                    aad: &aad,
                },
            )
            .map_err(|_| StoreError::Encryption)?;
        Ok(SealedRecord {
            id,
            group,
            nonce,
            body,
        })
    }

    pub fn open(&self, space: Space, version: i64, record: &SealedRecord) -> Result<Entry> {
        let damaged = || StoreError::DamagedRecord {
            space: space.name(),
        };
        if version != RECORD_VERSION
            || record.body.len() > 4 + MAX_KEY_LEN + MAX_VALUE_LEN + TAG_LEN
        {
            return Err(damaged());
        }
        let aad = associated_data(space, &record.id, record.group.as_ref(), version);
        let plain = self
            .cipher
            .decrypt(
                &XNonce::from(record.nonce),
                Payload {
                    msg: &record.body,
                    aad: &aad,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| damaged())?;

        let (len, rest) = plain.split_first_chunk::<4>().ok_or_else(damaged)?;
        let len = usize::try_from(u32::from_be_bytes(*len)).map_err(|_| damaged())?;
        let (key, value) = rest.split_at_checked(len).ok_or_else(damaged)?;
        Ok(Entry {
            key: Zeroizing::new(key.to_vec()),
            value: Zeroizing::new(value.to_vec()),
        })
    }
}

/// Binds a record to its table, its primary key, its group and its version.
fn associated_data(
    space: Space,
    id: &Pseudonym,
    group: Option<&Pseudonym>,
    version: i64,
) -> Vec<u8> {
    const CONTEXT: &[u8] = b"TSStoat/v1/record";
    let space = space.name().as_bytes();
    let mut aad = Vec::with_capacity(CONTEXT.len() + space.len() + 2 * MAC_LEN + 17);
    aad.extend_from_slice(CONTEXT);
    aad.extend_from_slice(&version.to_be_bytes());
    aad.extend_from_slice(&(space.len() as u64).to_be_bytes());
    aad.extend_from_slice(space);
    aad.extend_from_slice(id);
    match group {
        Some(group) => {
            aad.push(1);
            aad.extend_from_slice(group);
        }
        None => aad.push(0),
    }
    aad
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Space = Space::new("a");
    const B: Space = Space::new("b");

    fn keys() -> RecordKeys {
        RecordKeys::new(&MasterKey([7; 32])).unwrap()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// A change here means that existing databases become unreadable.
    #[test]
    fn frozen_vector() {
        let record = keys()
            .seal_with_nonce(A, b"key", Some(b"group"), b"value", [9; NONCE_LEN])
            .unwrap();
        assert_eq!(hex(&record.id), include_str!("../vectors/id.hex").trim());
        assert_eq!(
            hex(&record.group.unwrap()),
            include_str!("../vectors/group.hex").trim()
        );
        assert_eq!(
            hex(&record.body),
            include_str!("../vectors/body.hex").trim()
        );
    }

    #[test]
    fn round_trip() {
        let keys = keys();
        let record = keys.seal(A, b"key", None, b"value").unwrap();
        let entry = keys.open(A, RECORD_VERSION, &record).unwrap();
        assert_eq!(entry.key.as_slice(), b"key");
        assert_eq!(entry.value.as_slice(), b"value");
    }

    #[test]
    fn every_bound_field_is_checked() {
        let keys = keys();
        let seal = || keys.seal(A, b"key", Some(b"group"), b"value").unwrap();
        assert!(keys.open(A, RECORD_VERSION, &seal()).is_ok());
        assert!(keys.open(B, RECORD_VERSION, &seal()).is_err());
        assert!(keys.open(A, RECORD_VERSION + 1, &seal()).is_err());

        let mut other_row = seal();
        other_row.id[0] ^= 1;
        let mut other_group = seal();
        other_group.group = Some([0; 32]);
        let mut no_group = seal();
        no_group.group = None;
        let mut other_nonce = seal();
        other_nonce.nonce[0] ^= 1;
        let mut other_body = seal();
        other_body.body[0] ^= 1;
        let mut empty = seal();
        empty.body.clear();
        for record in [
            other_row,
            other_group,
            no_group,
            other_nonce,
            other_body,
            empty,
        ] {
            assert!(keys.open(A, RECORD_VERSION, &record).is_err());
        }
    }

    #[test]
    fn nonces_and_ciphertexts_differ_for_equal_values() {
        let keys = keys();
        let first = keys.seal(A, b"key", None, b"value").unwrap();
        let second = keys.seal(A, b"key", None, b"value").unwrap();
        assert_eq!(first.id, second.id);
        assert_ne!(first.nonce, second.nonce);
        assert_ne!(first.body, second.body);
    }

    #[test]
    fn pseudonyms_depend_on_space_and_kind() {
        let keys = keys();
        let id = keys.id(A, b"x").unwrap();
        assert_ne!(id, keys.id(B, b"x").unwrap());
        assert_ne!(id, keys.group(A, b"x").unwrap());
        assert_ne!(
            keys.id(Space::new("ab"), b"c").unwrap(),
            keys.id(A, b"bc").unwrap()
        );
    }

    #[test]
    fn oversized_records_are_refused() {
        let keys = keys();
        assert!(matches!(
            keys.seal(A, &vec![0; MAX_KEY_LEN + 1], None, b""),
            Err(StoreError::RecordTooLarge)
        ));
        assert!(matches!(
            keys.seal(A, b"", None, &vec![0; MAX_VALUE_LEN + 1]),
            Err(StoreError::RecordTooLarge)
        ));
    }

    #[test]
    fn i7_debug_output_hides_secrets() {
        assert_eq!(format!("{:?}", MasterKey([7; 32])), "MasterKey(..)");
        let entry = Entry {
            key: Zeroizing::new(b"k".to_vec()),
            value: Zeroizing::new(b"v".to_vec()),
        };
        assert_eq!(format!("{entry:?}"), "Entry(..)");
    }
}
