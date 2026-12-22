use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize};

/// An identifier with a form that is not the expected one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("malformed {0}")]
pub struct InvalidId(pub(crate) &'static str);

macro_rules! checked_string {
    ($(#[$doc:meta])* $name:ident, $label:literal, $check:expr) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: impl Into<String>) -> Result<Self, InvalidId> {
                let value = value.into();
                let check: fn(&str) -> bool = $check;
                if check(&value) { Ok(Self(value)) } else { Err(InvalidId($label)) }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Self::parse(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.0)
            }
        }

        impl std::str::FromStr for $name {
            type Err = InvalidId;
            fn from_str(value: &str) -> Result<Self, InvalidId> {
                Self::parse(value)
            }
        }
    };
}

fn url_safe(value: &str, max: usize) -> bool {
    (1..=max).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Crockford base 32 alphabet of a ULID, upper case.
const ULID_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

checked_string!(
    /// A ULID: user, channel, server, message, role, session, webhook or custom emoji.
    ///
    /// The order of two identifiers is the order of their creation dates.
    Id, "identifier",
    |v| v.len() == 26
        && v.as_bytes()[0] <= b'7'
        && v.bytes().all(|b| ULID_ALPHABET.contains(&b))
);
checked_string!(
    /// Identifier of a file on the file server.
    FileId, "file identifier", |v| url_safe(v, 128)
);
checked_string!(
    /// Code of an invite. For a public server, the code is the server identifier.
    InviteCode, "invite code", |v| url_safe(v, 64)
);
checked_string!(
    /// The emoji of a reaction: a custom emoji identifier or a Unicode emoji.
    EmojiRef, "emoji",
    |v| (1..=64).contains(&v.len())
        && v != "." && v != ".."
        && !v.chars().any(|c| c.is_control() || c == '/' || c == '\\')
);

impl Id {
    /// Author of system messages.
    pub fn system() -> Self {
        Self("0".repeat(26))
    }

    /// The first identifier of a millisecond, for comparisons.
    pub fn first_at(millis: u64) -> Self {
        let date = (0..10).rev().map(|place| {
            let digit = (millis.min((1 << 48) - 1) >> (5 * place)) & 31;
            char::from(ULID_ALPHABET[usize::try_from(digit).unwrap_or_default()])
        });
        Self(date.chain(std::iter::repeat_n('0', 16)).collect())
    }

    /// Creation date that the identifier carries. The server chooses it, so it is a hint.
    pub fn created_at(&self) -> SystemTime {
        let millis = self.0.bytes().take(10).fold(0u64, |acc, byte| {
            let digit = ULID_ALPHABET.iter().position(|c| *c == byte).unwrap_or(0);
            (acc << 5) | digit as u64
        });
        UNIX_EPOCH + Duration::from_millis(millis)
    }
}

impl From<Id> for EmojiRef {
    fn from(id: Id) -> Self {
        Self(id.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_strict() {
        assert!(Id::parse("01M4RAYY7V89HXNNNNJNN7003C").is_ok());
        for bad in [
            "",
            "01M4RAYY7V89HXNNNNJNN7003",
            "01M4RAYY7V89HXNNNNJNN7003U",
            "../../../../../../../../ab",
            "81M4RAYY7V89HXNNNNJNN7003C",
        ] {
            assert!(Id::parse(bad).is_err(), "{bad}");
        }
        assert!(FileId::parse("aZ_-9").is_ok());
        assert!(FileId::parse("a/b").is_err());
        assert!(EmojiRef::parse("👍").is_ok());
        for bad in ["", ".", "..", "a/b", "a\nb"] {
            assert!(EmojiRef::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn identifier_carries_its_date() {
        // Example of the ULID specification: 01ARZ3NDEK is 1469922850259 ms.
        let id = Id::parse("01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        assert_eq!(
            id.created_at(),
            UNIX_EPOCH + Duration::from_millis(1_469_922_850_259)
        );
        let first = Id::first_at(1_469_922_850_259);
        assert_eq!(first.as_str(), "01ARZ3NDEK0000000000000000");
        assert!(first < id);
        assert!(Id::parse(Id::first_at(u64::MAX).as_str()).is_ok());
    }
}
