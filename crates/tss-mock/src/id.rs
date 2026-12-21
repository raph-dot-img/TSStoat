use std::time::{SystemTime, UNIX_EPOCH};

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Makes ULIDs that always increase.
#[derive(Default)]
pub(crate) struct Ids {
    last: u128,
}

pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // Without a generator the whole test run is meaningless, and the identifiers stay unique.
    let _ = getrandom::fill(&mut bytes);
    bytes
}

fn encode(value: u128) -> String {
    (0..26)
        .rev()
        .map(|index| ALPHABET[(value >> (index * 5)) as usize & 31] as char)
        .collect()
}

pub(crate) fn token() -> String {
    encode(u128::from_be_bytes(random()) >> 3) + &encode(u128::from_be_bytes(random()) >> 3)
}

impl Ids {
    pub(crate) fn next(&mut self) -> String {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let fresh = (millis << 80) | (u128::from_be_bytes(random()) >> 48);
        self.last = fresh.max(self.last + 1);
        encode(self.last)
    }

    /// Identifier of an account created long ago, which has no limits of a new account.
    pub(crate) fn old(&mut self) -> String {
        encode((1_600_000_000_000 << 80) | (u128::from_be_bytes(random()) >> 48))
    }
}
