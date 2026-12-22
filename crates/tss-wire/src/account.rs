use std::collections::BTreeSet;

use prost::Message as _;

use crate::codec::{array, bounded, decode};
use crate::error::{Result, WireError};
use crate::ids::{AccountId, DeviceId};
use crate::limits::{
    EC_KEY, IDENTITY_SIGNATURE, MAX_DEVICES, MAX_IDENTITY, MAX_SIGNATURE, MINISIGN_KEY,
};
use crate::proto;

/// An identity document with its signature, exactly as received.
///
/// Verify `signature` over `document` with `minisign_key`, then call
/// [`IdentityDocument::decode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIdentity {
    pub document: Vec<u8>,
    pub signature: String,
    pub minisign_key: [u8; MINISIGN_KEY],
}

impl SignedIdentity {
    pub fn encode(&self) -> Vec<u8> {
        self.to_proto().encode_to_vec()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let max = MAX_IDENTITY + MAX_SIGNATURE + 64;
        Self::from_proto(decode(bytes, max, "signed identity")?)
    }

    pub(crate) fn to_proto(&self) -> proto::SignedIdentity {
        proto::SignedIdentity {
            document: self.document.clone(),
            signature: self.signature.clone(),
            minisign_key: self.minisign_key.to_vec(),
        }
    }

    pub(crate) fn from_proto(value: proto::SignedIdentity) -> Result<Self> {
        bounded(value.document.len(), MAX_IDENTITY, "identity document")?;
        bounded(value.signature.len(), MAX_SIGNATURE, "identity signature")?;
        Ok(Self {
            minisign_key: array(&value.minisign_key, "minisign key")?,
            document: value.document,
            signature: value.signature,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    pub registration_id: u32,
    pub added_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityDocument {
    pub account: AccountId,
    pub signal_identity: [u8; EC_KEY],
    pub minisign_key: [u8; MINISIGN_KEY],
    pub minisign_key_signature: [u8; IDENTITY_SIGNATURE],
    pub devices: Vec<Device>,
    pub counter: u64,
    pub created_ms: u64,
}

impl IdentityDocument {
    pub fn encode(&self) -> Vec<u8> {
        proto::IdentityDocument {
            instance: self.account.instance.to_string(),
            user_id: self.account.user.to_string(),
            signal_identity: self.signal_identity.to_vec(),
            minisign_key: self.minisign_key.to_vec(),
            minisign_key_signature: self.minisign_key_signature.to_vec(),
            devices: self
                .devices
                .iter()
                .map(|d| proto::Device {
                    device_id: d.id.into(),
                    registration_id: d.registration_id,
                    added_ms: d.added_ms,
                })
                .collect(),
            counter: self.counter,
            created_ms: self.created_ms,
        }
        .encode_to_vec()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let doc: proto::IdentityDocument = decode(bytes, MAX_IDENTITY, "identity document")?;
        bounded(doc.devices.len(), MAX_DEVICES, "device list")?;
        let devices = doc
            .devices
            .iter()
            .map(|d| {
                Ok(Device {
                    id: d.device_id.try_into()?,
                    registration_id: registration_id(d.registration_id)?,
                    added_ms: d.added_ms,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let unique: BTreeSet<_> = devices.iter().map(|d| d.id).collect();
        if unique.len() != devices.len() {
            return Err(WireError::Invalid("duplicate device"));
        }
        Ok(Self {
            account: AccountId {
                instance: doc.instance.parse()?,
                user: doc.user_id.parse()?,
            },
            signal_identity: array(&doc.signal_identity, "identity key")?,
            minisign_key: array(&doc.minisign_key, "minisign key")?,
            minisign_key_signature: array(&doc.minisign_key_signature, "minisign key signature")?,
            devices,
            counter: doc.counter,
            created_ms: doc.created_ms,
        })
    }

    pub fn device(&self, id: DeviceId) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }
}

fn registration_id(value: u32) -> Result<u32> {
    if (1..=16_380).contains(&value) {
        Ok(value)
    } else {
        Err(WireError::Invalid("registration ID"))
    }
}
