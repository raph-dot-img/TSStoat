//! Signature contexts of `docs/PROTOCOL.md`, section 1.3.

use crate::ids::AccountId;

pub const IDENTITY: &str = "TSStoat/v1/identity";
pub const BACKUP: &str = "TSStoat/v1/backup";
pub const DEVICE_LINK: &str = "TSStoat/v1/device-link";
pub const MINISIGN_KEY: &str = "TSStoat/v1/minisign-key";
pub const OFFER: &str = "TSStoat/v1/offer";
pub const ROSTER: &str = "TSStoat/v1/roster";

/// `context || 0x00 || data`.
pub fn message(context: &str, data: &[u8]) -> Vec<u8> {
    [context.as_bytes(), &[0], data].concat()
}

/// What the libsignal identity key signs to vouch for a minisign key.
pub fn minisign_key_message(account: &AccountId, minisign_key: &[u8]) -> Vec<u8> {
    let mut data = account.length_prefixed();
    data.extend_from_slice(minisign_key);
    message(MINISIGN_KEY, &data)
}
