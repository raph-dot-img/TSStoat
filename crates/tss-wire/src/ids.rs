use std::fmt;
use std::str::FromStr;

use sha2::{Digest as _, Sha256};

use crate::error::{Result, WireError};

/// Host of a Stoat API, in lower case, with `:port` if it is not 443.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instance(String);

impl Instance {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Instance {
    type Err = WireError;

    fn from_str(value: &str) -> Result<Self> {
        let allowed = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || b".-:[]".contains(&c);
        if value.is_empty() || value.len() > 255 || !value.bytes().all(allowed) {
            return Err(WireError::Invalid("instance"));
        }
        Ok(Self(value.to_owned()))
    }
}

/// ID of a user or a channel: 1 to 64 ASCII letters or digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoatId(String);

impl StoatId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for StoatId {
    type Err = WireError;

    fn from_str(value: &str) -> Result<Self> {
        if value.is_empty() || value.len() > 64 || !value.bytes().all(|c| c.is_ascii_alphanumeric())
        {
            return Err(WireError::Invalid("Stoat ID"));
        }
        Ok(Self(value.to_owned()))
    }
}

impl fmt::Display for Instance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for StoatId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A user on an instance.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId {
    pub instance: Instance,
    pub user: StoatId,
}

impl AccountId {
    /// Name of this account in libsignal addresses (PROTOCOL.md, 1.2).
    pub fn address(&self) -> AccountAddress {
        let mut hash = Sha256::new();
        hash.update(b"TSStoat/v1/account-address\0");
        hash.update(self.length_prefixed());
        let mut id = [0u8; 16];
        id.copy_from_slice(&hash.finalize()[..16]);
        id[6] = (id[6] & 0x0f) | 0x80;
        id[8] = (id[8] & 0x3f) | 0x80;
        AccountAddress(id)
    }

    /// `lp(instance) || lp(user_id)`.
    pub(crate) fn length_prefixed(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for part in [self.instance.as_str(), self.user.as_str()] {
            // Both types are at most 255 bytes long.
            out.extend_from_slice(&[0, part.len() as u8]);
            out.extend_from_slice(part.as_bytes());
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountAddress(pub [u8; 16]);

/// 1 to 127, as in libsignal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(u8);

impl DeviceId {
    pub fn get(self) -> u8 {
        self.0
    }
}

impl TryFrom<u32> for DeviceId {
    type Error = WireError;

    fn try_from(value: u32) -> Result<Self> {
        match u8::try_from(value) {
            Ok(id @ 1..=127) => Ok(Self(id)),
            _ => Err(WireError::Invalid("device ID")),
        }
    }
}

impl From<DeviceId> for u32 {
    fn from(id: DeviceId) -> u32 {
        id.0.into()
    }
}
