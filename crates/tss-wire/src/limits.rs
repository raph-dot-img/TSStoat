//! Limits of `docs/PROTOCOL.md`, section 1.1.

pub const MAX_ENVELOPE: usize = 2 * 1024 * 1024;
pub const MAX_FIELDS: usize = 1_200;
pub const MAX_PAIRWISE: usize = 600;
pub const MAX_CIPHERTEXT: usize = 320 * 1024;
pub const MIN_CONTENT: usize = 256;
pub const MAX_CONTENT: usize = 256 * 1024;
pub const MAX_RESERVED: usize = 600;
pub const MAX_IDENTITY: usize = 4 * 1024;
pub const MAX_SIGNATURE: usize = 12 * 1024;
pub const MAX_DEVICES: usize = 5;
pub const MAX_TEXT: usize = 64 * 1024;
pub const MAX_ATTACHMENTS: usize = 5;
pub const MAX_EMOJI: usize = 64;
pub const MAX_FILE_NAME: usize = 255;
pub const MAX_MEDIA_TYPE: usize = 127;
pub const MAX_REMOTE_NAME: usize = 64;
pub const MAX_AGE_IDENTITY: usize = 128;
pub const MAX_GROUP_KEY: usize = 1_024;
pub const MAX_TIMER_S: u32 = 365 * 24 * 3600;
/// Backups and link packages, which only the account owner makes.
pub const MAX_ARCHIVE: usize = 512 * 1024 * 1024;

pub const DAY_MS: u64 = 24 * 3600 * 1000;
pub const DIRECT_OFFER_MS: u64 = 7 * DAY_MS;
pub const GROUP_OFFER_MS: u64 = 30 * DAY_MS;
pub const MAX_OFFER_MS: u64 = 31 * DAY_MS;
/// Private prekeys are kept this long after an offer expires.
pub const PREKEY_GRACE_MS: u64 = 14 * DAY_MS;
/// Tolerated clock difference for a date in the future.
pub const MAX_CLOCK_SKEW_MS: u64 = DAY_MS;

pub const EC_KEY: usize = 33;
pub const KYBER_KEY: usize = 1_569;
pub const MINISIGN_KEY: usize = 42;
pub const IDENTITY_SIGNATURE: usize = 64;
