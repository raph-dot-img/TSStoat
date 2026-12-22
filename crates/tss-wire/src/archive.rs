use std::fmt;

use zeroize::{Zeroize as _, Zeroizing};

use crate::account::SignedIdentity;
use crate::codec::{array, bounded, decode};
use crate::error::{Result, WireError};
use crate::ids::DeviceId;
use crate::limits::{MAX_ARCHIVE, MAX_ENVELOPE, MAX_SIGNATURE, MINISIGN_KEY};
use crate::proto;

const VERSION: u32 = 1;

/// Plaintext of a backup or of a device link, exactly as received. Both have the
/// same shape. The signature context makes the difference.
#[derive(Clone, PartialEq, Eq)]
pub struct SignedArchive {
    pub payload: Zeroizing<Vec<u8>>,
    pub signature: String,
    pub minisign_key: [u8; MINISIGN_KEY],
}

/// Keys of an account, with the data that `tss-core` adds. `Debug` shows nothing.
#[derive(Clone, PartialEq, Eq)]
pub struct AccountArchive {
    pub created_ms: u64,
    pub signal_identity_pair: Zeroizing<Vec<u8>>,
    pub minisign_secret: Zeroizing<Vec<u8>>,
    pub identity: SignedIdentity,
    pub app_data: Zeroizing<Vec<u8>>,
    pub link: Option<LinkInfo>,
}

/// Only in a device link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkInfo {
    pub new_device: DeviceId,
    /// Encoded `SignedOffer` of the old device.
    pub offer: Vec<u8>,
}

impl fmt::Debug for SignedArchive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedArchive").finish_non_exhaustive()
    }
}

impl fmt::Debug for AccountArchive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountArchive").finish_non_exhaustive()
    }
}

impl Drop for proto::AccountArchive {
    fn drop(&mut self) {
        self.signal_identity_pair.zeroize();
        self.minisign_secret.zeroize();
        self.app_data.zeroize();
    }
}

impl Drop for proto::SignedArchive {
    fn drop(&mut self) {
        self.payload.zeroize();
    }
}

/// Encodes into a buffer that never grows, so no copy stays in freed memory.
fn encode(message: &impl prost::Message) -> Result<Zeroizing<Vec<u8>>> {
    let len = message.encoded_len();
    if len > MAX_ARCHIVE {
        return Err(WireError::TooLarge("archive"));
    }
    let mut out = Zeroizing::new(Vec::with_capacity(len));
    message
        .encode(&mut *out)
        .map_err(|_| WireError::TooLarge("archive"))?;
    Ok(out)
}

impl SignedArchive {
    pub fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        encode(&proto::SignedArchive {
            payload: self.payload.to_vec(),
            signature: self.signature.clone(),
            minisign_key: self.minisign_key.to_vec(),
        })
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut value: proto::SignedArchive = decode(bytes, MAX_ARCHIVE, "archive")?;
        bounded(value.signature.len(), MAX_SIGNATURE, "archive signature")?;
        Ok(Self {
            minisign_key: array(&value.minisign_key, "minisign key")?,
            payload: Zeroizing::new(std::mem::take(&mut value.payload)),
            signature: std::mem::take(&mut value.signature),
        })
    }
}

impl AccountArchive {
    pub fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        encode(&proto::AccountArchive {
            version: VERSION,
            created_ms: self.created_ms,
            signal_identity_pair: self.signal_identity_pair.to_vec(),
            minisign_secret: self.minisign_secret.to_vec(),
            identity: Some(self.identity.to_proto()),
            app_data: self.app_data.to_vec(),
            new_device_id: self.link.as_ref().map_or(0, |l| l.new_device.into()),
            link_offer: self
                .link
                .as_ref()
                .map(|l| l.offer.clone())
                .unwrap_or_default(),
        })
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut value: proto::AccountArchive = decode(bytes, MAX_ARCHIVE, "archive")?;
        if value.version != VERSION {
            let version = u8::try_from(value.version).unwrap_or(u8::MAX);
            return Err(WireError::UnsupportedVersion(version));
        }
        bounded(value.signal_identity_pair.len(), 256, "identity key pair")?;
        bounded(value.minisign_secret.len(), 512, "minisign secret key")?;
        let link = match (value.new_device_id, value.link_offer.len()) {
            (0, 0) => None,
            (id, len) => {
                bounded(len, MAX_ENVELOPE, "link offer")?;
                Some(LinkInfo {
                    new_device: id.try_into()?,
                    offer: std::mem::take(&mut value.link_offer),
                })
            }
        };
        let identity = value
            .identity
            .take()
            .ok_or(WireError::Missing("identity"))?;
        Ok(Self {
            created_ms: value.created_ms,
            signal_identity_pair: Zeroizing::new(std::mem::take(&mut value.signal_identity_pair)),
            minisign_secret: Zeroizing::new(std::mem::take(&mut value.minisign_secret)),
            identity: SignedIdentity::from_proto(identity)?,
            app_data: Zeroizing::new(std::mem::take(&mut value.app_data)),
            link,
        })
    }
}
