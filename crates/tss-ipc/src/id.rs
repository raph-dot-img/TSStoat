use serde::{Deserialize, Deserializer, Serialize};

/// Longest identifier that we accept. Stoat uses 26-character ULIDs.
pub const MAX_ID_LEN: usize = 64;

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Accepts 1 to [`MAX_ID_LEN`] ASCII letters, digits, `-` and `_`.
            /// This keeps identifiers safe in a URL path.
            pub fn new(value: impl Into<String>) -> Option<Self> {
                let value = value.into();
                let ok = !value.is_empty()
                    && value.len() <= MAX_ID_LEN
                    && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
                ok.then_some(Self(value))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                Self::new(String::deserialize(d)?)
                    .ok_or_else(|| serde::de::Error::custom("invalid identifier"))
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}

ids! {
    UserId,
    ServerId,
    ChannelId,
    /// Identifier of a message in the local program. It stays the same from
    /// the click on "send" until the message is confirmed by Stoat.
    MessageId,
    RoleId,
    CategoryId,
    EmojiId,
    InviteCode,
    /// A session of the Stoat account, as shown in the list of sessions.
    AccountSessionId,
    /// A TSStoat installation linked to the account.
    DeviceId,
    UploadId,
    /// Opaque handle of a media. Only the program knows what it points to.
    MediaRef,
    MfaTicketRef,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_safe_in_a_path() {
        assert!(ChannelId::new("01HZX2N8R7Q8Z3V8T0WJ2M4K5P").is_some());
        for bad in ["", "../x", "a/b", "a?b", "é", "a b", &"x".repeat(65)] {
            assert!(ChannelId::new(bad).is_none(), "{bad:?}");
        }
    }
}
