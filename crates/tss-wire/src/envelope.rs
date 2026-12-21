use std::collections::BTreeSet;

use prost::Message as _;

use crate::account::SignedIdentity;
use crate::codec::{array, bounded, decode};
use crate::error::{Result, WireError};
use crate::ids::{AccountAddress, AccountId, DeviceId, StoatId};
use crate::limits::{
    EC_KEY, IDENTITY_SIGNATURE, KYBER_KEY, MAX_CIPHERTEXT, MAX_ENVELOPE, MAX_OFFER_MS,
    MAX_PAIRWISE, MAX_RESERVED,
};
use crate::proto::{self, envelope::Body as ProtoBody};

const VERSION: u8 = 1;

pub type OfferId = [u8; 16];

/// What the server sees of a TSStoat message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Envelope {
    Offer(SignedOffer),
    Acceptance { offer_id: OfferId, sealed: Sealed },
    Direct(Sealed),
    Group(Sealed),
}

/// One device's ciphertexts for one or more devices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    pub sender_device: DeviceId,
    pub pairwise: Vec<DeviceCiphertext>,
    /// Only in a group message.
    pub group: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceCiphertext {
    pub account: AccountAddress,
    pub device: DeviceId,
    /// `true` for a PreKeySignalMessage, `false` for a SignalMessage.
    pub prekey: bool,
    pub ciphertext: Vec<u8>,
}

impl Envelope {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let body = match self {
            Self::Offer(offer) => ProtoBody::Offer(offer.to_proto()),
            Self::Acceptance { offer_id, sealed } => {
                ProtoBody::Acceptance(sealed.to_proto(offer_id.to_vec()))
            }
            Self::Direct(sealed) => ProtoBody::Direct(sealed.to_proto(Vec::new())),
            Self::Group(sealed) => ProtoBody::Group(sealed.to_proto(Vec::new())),
        };
        let mut out = vec![VERSION];
        out.extend(proto::Envelope { body: Some(body) }.encode_to_vec());
        if out.len() > MAX_ENVELOPE {
            return Err(WireError::TooLarge("envelope"));
        }
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let (&version, rest) = bytes.split_first().ok_or(WireError::Empty)?;
        if version != VERSION {
            return Err(WireError::UnsupportedVersion(version));
        }
        // The body is one field, so its own fields are counted separately.
        let body = sole_field(rest)?;
        crate::codec::decode_check_fields(body)?;
        let envelope: proto::Envelope = decode(rest, MAX_ENVELOPE - 1, "envelope")?;
        match envelope.body.ok_or(WireError::Missing("envelope body"))? {
            ProtoBody::Offer(offer) => Ok(Self::Offer(SignedOffer::from_proto(offer)?)),
            ProtoBody::Acceptance(sealed) => {
                let offer_id = array(&sealed.offer_id, "offer ID")?;
                let sealed = Sealed::from_proto(sealed)?;
                if sealed.pairwise.len() != 1 || sealed.group.is_some() {
                    return Err(WireError::Invalid("acceptance"));
                }
                Ok(Self::Acceptance { offer_id, sealed })
            }
            ProtoBody::Direct(sealed) => {
                let sealed = Sealed::without_offer(sealed)?;
                if sealed.pairwise.is_empty() || sealed.group.is_some() {
                    return Err(WireError::Invalid("private message"));
                }
                Ok(Self::Direct(sealed))
            }
            ProtoBody::Group(sealed) => {
                let sealed = Sealed::without_offer(sealed)?;
                if sealed.pairwise.is_empty() && sealed.group.is_none() {
                    return Err(WireError::Invalid("group message"));
                }
                Ok(Self::Group(sealed))
            }
        }
    }
}

/// Returns the content of the only length-delimited field of `bytes`.
fn sole_field(mut bytes: &[u8]) -> Result<&[u8]> {
    use prost::encoding::{WireType, decode_key, decode_varint};
    if bytes.len() >= MAX_ENVELOPE {
        return Err(WireError::TooLarge("envelope"));
    }
    if bytes.is_empty() {
        return Err(WireError::Missing("envelope body"));
    }
    let (_, wire_type) = decode_key(&mut bytes).map_err(|_| WireError::Malformed)?;
    if wire_type != WireType::LengthDelimited {
        return Err(WireError::Malformed);
    }
    let len = decode_varint(&mut bytes).map_err(|_| WireError::Malformed)?;
    if len != bytes.len() as u64 {
        return Err(WireError::Malformed);
    }
    Ok(bytes)
}

impl Sealed {
    fn to_proto(&self, offer_id: Vec<u8>) -> proto::Sealed {
        proto::Sealed {
            sender_device: self.sender_device.into(),
            offer_id,
            pairwise: self
                .pairwise
                .iter()
                .map(|c| proto::DeviceCiphertext {
                    account: c.account.0.to_vec(),
                    device: c.device.into(),
                    prekey: c.prekey,
                    ciphertext: c.ciphertext.clone(),
                })
                .collect(),
            group_ciphertext: self.group.clone().unwrap_or_default(),
        }
    }

    fn without_offer(value: proto::Sealed) -> Result<Self> {
        if !value.offer_id.is_empty() {
            return Err(WireError::Invalid("offer ID"));
        }
        Self::from_proto(value)
    }

    fn from_proto(value: proto::Sealed) -> Result<Self> {
        if value.pairwise.len() > MAX_PAIRWISE {
            return Err(WireError::TooLarge("recipient list"));
        }
        if value.group_ciphertext.len() > MAX_CIPHERTEXT {
            return Err(WireError::TooLarge("group ciphertext"));
        }
        let mut seen = BTreeSet::new();
        let pairwise = value
            .pairwise
            .into_iter()
            .map(|c| {
                bounded(c.ciphertext.len(), MAX_CIPHERTEXT, "ciphertext")?;
                let account = AccountAddress(array(&c.account, "account address")?);
                let device = DeviceId::try_from(c.device)?;
                if !seen.insert((account, device)) {
                    return Err(WireError::Invalid("duplicate recipient"));
                }
                Ok(DeviceCiphertext {
                    account,
                    device,
                    prekey: c.prekey,
                    ciphertext: c.ciphertext,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            sender_device: value.sender_device.try_into()?,
            pairwise,
            group: Some(value.group_ciphertext).filter(|g| !g.is_empty()),
        })
    }

    pub fn for_device(
        &self,
        account: AccountAddress,
        device: DeviceId,
    ) -> Option<&DeviceCiphertext> {
        self.pairwise
            .iter()
            .find(|c| c.account == account && c.device == device)
    }
}

/// An offer with its signature, exactly as received.
///
/// Verify `identity`, then `signature` over `offer` with its libsignal key, then
/// call [`Offer::decode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedOffer {
    pub offer: Vec<u8>,
    pub signature: [u8; IDENTITY_SIGNATURE],
    pub identity: SignedIdentity,
}

impl SignedOffer {
    pub fn encode(&self) -> Vec<u8> {
        self.to_proto().encode_to_vec()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        Self::from_proto(decode(bytes, MAX_ENVELOPE, "offer")?)
    }

    fn to_proto(&self) -> proto::SignedOffer {
        proto::SignedOffer {
            offer: self.offer.clone(),
            signature: self.signature.to_vec(),
            identity: Some(self.identity.to_proto()),
        }
    }

    fn from_proto(value: proto::SignedOffer) -> Result<Self> {
        bounded(value.offer.len(), MAX_ENVELOPE, "offer")?;
        Ok(Self {
            signature: array(&value.signature, "offer signature")?,
            identity: SignedIdentity::from_proto(
                value.identity.ok_or(WireError::Missing("identity"))?,
            )?,
            offer: value.offer,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub id: OfferId,
    pub instance: crate::ids::Instance,
    pub channel: StoatId,
    /// `None` in a group offer.
    pub recipient: Option<StoatId>,
    pub created_ms: u64,
    pub expires_ms: u64,
    pub device: DeviceId,
    pub signed_prekey: SignedPreKey,
    pub reserved: Vec<ReservedPreKeys>,
    /// Only in a group offer.
    pub last_resort: Option<KyberPreKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedPreKey {
    pub id: u32,
    pub public_key: [u8; EC_KEY],
    pub signature: [u8; IDENTITY_SIGNATURE],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KyberPreKey {
    pub id: u32,
    pub public_key: Vec<u8>,
    pub signature: [u8; IDENTITY_SIGNATURE],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReservedPreKeys {
    pub user: StoatId,
    /// `None`: the first device of the account that accepts. Only in a private
    /// offer.
    pub device: Option<DeviceId>,
    pub prekey_id: u32,
    pub prekey: [u8; EC_KEY],
    pub kyber: KyberPreKey,
}

impl KyberPreKey {
    fn to_proto(&self) -> proto::KyberPreKey {
        proto::KyberPreKey {
            id: self.id,
            public_key: self.public_key.clone(),
            signature: self.signature.to_vec(),
        }
    }

    fn from_proto(value: proto::KyberPreKey) -> Result<Self> {
        if value.public_key.len() != KYBER_KEY {
            return Err(WireError::Invalid("Kyber prekey"));
        }
        Ok(Self {
            id: value.id,
            public_key: value.public_key,
            signature: array(&value.signature, "Kyber prekey signature")?,
        })
    }
}

impl Offer {
    pub fn encode(&self) -> Vec<u8> {
        proto::Offer {
            offer_id: self.id.to_vec(),
            instance: self.instance.to_string(),
            channel_id: self.channel.to_string(),
            recipient_id: self
                .recipient
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            created_ms: self.created_ms,
            expires_ms: self.expires_ms,
            device_id: self.device.into(),
            signed_prekey: Some(proto::SignedPreKey {
                id: self.signed_prekey.id,
                public_key: self.signed_prekey.public_key.to_vec(),
                signature: self.signed_prekey.signature.to_vec(),
            }),
            reserved: self
                .reserved
                .iter()
                .map(|r| proto::ReservedPreKeys {
                    user_id: r.user.to_string(),
                    device_id: r.device.map_or(0, Into::into),
                    prekey_id: r.prekey_id,
                    prekey: r.prekey.to_vec(),
                    kyber: Some(r.kyber.to_proto()),
                })
                .collect(),
            last_resort: self.last_resort.as_ref().map(KyberPreKey::to_proto),
        }
        .encode_to_vec()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let offer: proto::Offer = decode(bytes, MAX_ENVELOPE, "offer")?;
        if offer.reserved.len() > MAX_RESERVED {
            return Err(WireError::TooLarge("reserved prekeys"));
        }
        let recipient = match offer.recipient_id.as_str() {
            "" => None,
            id => Some(id.parse()?),
        };
        if recipient.is_some() && offer.last_resort.is_some() {
            return Err(WireError::Invalid("last-resort key in a private offer"));
        }
        let lifetime = offer.expires_ms.checked_sub(offer.created_ms);
        if !lifetime.is_some_and(|ms| (1..=MAX_OFFER_MS).contains(&ms)) {
            return Err(WireError::Invalid("offer lifetime"));
        }
        let signed = offer
            .signed_prekey
            .ok_or(WireError::Missing("signed prekey"))?;
        let mut seen = BTreeSet::new();
        let reserved = offer
            .reserved
            .into_iter()
            .map(|r| {
                let user: StoatId = r.user_id.parse()?;
                let device = match r.device_id {
                    0 => None,
                    id => Some(DeviceId::try_from(id)?),
                };
                if device.is_none() && recipient.is_none() {
                    // Two devices would take the same keys. They have the
                    // last-resort key.
                    return Err(WireError::Invalid("open prekeys in a group offer"));
                }
                if !seen.insert((user.clone(), device)) {
                    return Err(WireError::Invalid("duplicate reserved prekeys"));
                }
                Ok(ReservedPreKeys {
                    user,
                    device,
                    prekey_id: r.prekey_id,
                    prekey: array(&r.prekey, "one-time prekey")?,
                    kyber: KyberPreKey::from_proto(
                        r.kyber.ok_or(WireError::Missing("Kyber prekey"))?,
                    )?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            id: array(&offer.offer_id, "offer ID")?,
            instance: offer.instance.parse()?,
            channel: offer.channel_id.parse()?,
            recipient,
            created_ms: offer.created_ms,
            expires_ms: offer.expires_ms,
            device: offer.device_id.try_into()?,
            signed_prekey: SignedPreKey {
                id: signed.id,
                public_key: array(&signed.public_key, "signed prekey")?,
                signature: array(&signed.signature, "signed prekey signature")?,
            },
            reserved,
            last_resort: offer.last_resort.map(KyberPreKey::from_proto).transpose()?,
        })
    }

    /// The prekeys that `account` must use on `device`: the entry for that
    /// device, else the entry for any device.
    pub fn reserved_for(&self, account: &AccountId, device: DeviceId) -> Option<&ReservedPreKeys> {
        if account.instance != self.instance {
            return None;
        }
        let find = |wanted: Option<DeviceId>| {
            self.reserved
                .iter()
                .find(|r| r.user == account.user && r.device == wanted)
        };
        find(Some(device)).or_else(|| find(None))
    }
}
