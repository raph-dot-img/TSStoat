use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Text form of a secret, in base 32.
pub(crate) fn secret(bytes: [u8; 20]) -> String {
    bytes
        .chunks(5)
        .flat_map(|chunk| {
            let value = chunk
                .iter()
                .fold(0u64, |acc, byte| (acc << 8) | u64::from(*byte));
            (0..8)
                .rev()
                .map(move |index| ALPHABET[(value >> (index * 5)) as usize & 31] as char)
        })
        .collect()
}

fn decode(secret: &str) -> Vec<u8> {
    let (mut bits, mut count, mut bytes) = (0u64, 0, Vec::new());
    for digit in secret
        .bytes()
        .filter_map(|byte| ALPHABET.iter().position(|c| *c == byte))
    {
        bits = (bits << 5) | digit as u64;
        count += 5;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    bytes
}

fn at(secret: &str, step: u64) -> String {
    let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(&decode(secret)) else {
        return String::new();
    };
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = usize::from(hash[19] & 15);
    let value = u32::from_be_bytes([
        hash[offset] & 0x7f,
        hash[offset + 1],
        hash[offset + 2],
        hash[offset + 3],
    ]);
    format!("{:06}", value % 1_000_000)
}

fn step() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 30
}

/// Current code of a secret (RFC 6238, 6 digits, 30 seconds, SHA-1).
pub fn code(secret: &str) -> String {
    at(secret, step())
}

/// Accepts the current code and the previous one, because a test can cross the limit.
pub(crate) fn check(secret: &str, code: &str) -> bool {
    let now = step();
    code == at(secret, now) || code == at(secret, now - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_match_rfc_6238() {
        let key = secret(*b"12345678901234567890");
        assert_eq!(key, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(at(&key, 59 / 30), "287082");
        assert_eq!(at(&key, 1_111_111_109 / 30), "081804");
    }
}
