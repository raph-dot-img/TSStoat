use futures_executor::block_on;
use libsignal_protocol::{
    GenericSignedPreKey as _, IdentityKey, KeyPair, KyberPreKeyRecord, PreKeyBundle, PreKeyRecord,
    PublicKey, SignedPreKeyRecord, SignedPreKeyStore as _, Timestamp, kem, process_prekey_bundle,
};
use rand::{Rng as _, TryRngCore as _, rngs::OsRng};
use sha2::{Digest as _, Sha256};
use tss_wire::limits::{DIRECT_OFFER_MS, GROUP_OFFER_MS, MAX_CLOCK_SKEW_MS, PREKEY_GRACE_MS};
use tss_wire::{
    AccountId, Body, DeviceId, Envelope, IdentityDocument, KyberPreKey, Offer, OfferId,
    ReservedPreKeys, Sealed, SignedOffer, SignedPreKey, StoatId, signing,
};

use super::messages::{Draft, SealedOutbound, build_content};
use super::{Engine, IdentityStatus, Staged, encrypt_for, groups, own_id, peer_id, time};
use crate::error::{CryptoError, Result};
use crate::identity::{self, Account};
use crate::records::{Tx, space};
use crate::stores::{Address, StoredKyber, StoredPreKey, Stores};

/// Channel name in the offer of a device link, which is not a Stoat message.
pub(crate) const LINK_CHANNEL: &str = "TSSTOATDEVICELINK";

/// Who can use an offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OfferScope {
    Direct {
        recipient: StoatId,
    },
    /// All the known members. Our own account can be in the list.
    Group {
        members: Vec<StoatId>,
    },
}

/// A verified offer. Nothing is stored yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferInfo {
    pub id: OfferId,
    pub identity: IdentityStatus,
    pub device: DeviceId,
    pub group: bool,
    pub expires_ms: u64,
    /// `false` if the offer has no key that this device can use, or if this device
    /// already used it.
    pub usable: bool,
}

/// What this device must remember about its own offer.
#[derive(Clone, PartialEq, prost::Message)]
pub(super) struct StoredOffer {
    #[prost(uint64, tag = "1")]
    pub expires_ms: u64,
    #[prost(string, tag = "2")]
    pub channel: String,
    /// Empty for a group.
    #[prost(string, tag = "3")]
    pub recipient: String,
    #[prost(bytes = "vec", tag = "4")]
    pub hash: Vec<u8>,
    #[prost(uint32, tag = "5")]
    signed_prekey: u32,
    #[prost(uint32, repeated, tag = "6")]
    prekeys: Vec<u32>,
    #[prost(uint32, repeated, tag = "7")]
    kyber: Vec<u32>,
    /// Sessions with the known devices of the recipient, older than this offer.
    #[prost(bytes = "vec", repeated, tag = "8")]
    pub older_sessions: Vec<Vec<u8>>,
}

fn offer_hash(offer: &SignedOffer) -> [u8; 32] {
    Sha256::digest(offer.encode()).into()
}

fn fixed<const N: usize>(bytes: &[u8]) -> Result<[u8; N]> {
    bytes
        .try_into()
        .map_err(|_| CryptoError::Library("key length"))
}

/// Makes the prekeys and signs the offer.
pub(crate) fn make_offer(
    tx: &Tx<'_>,
    recipient: Option<StoatId>,
    targets: &[(StoatId, Option<DeviceId>)],
    channel: &StoatId,
    now: u64,
) -> Result<SignedOffer> {
    let mut rng = OsRng.unwrap_err();
    let mut account = Account::load(tx)?;
    let (signed_identity, document) = account.identity()?;
    let pair = account.identity_pair()?;
    let key = pair.private_key();
    let failed = |_| CryptoError::Library("prekey signature");

    // `owner` is `None` for the last-resort key.
    let new_kyber = |id: u32, owner: Option<&[u8]>| -> Result<KyberPreKey> {
        let record = KyberPreKeyRecord::generate(kem::KeyType::Kyber1024, id.into(), key)?;
        let stored = StoredKyber {
            record: record.serialize()?,
            last_resort: owner.is_none(),
            owner: owner.unwrap_or_default().to_vec(),
        };
        tx.put_message(space::KYBER_PREKEY, &id.to_be_bytes(), &stored);
        Ok(KyberPreKey {
            id,
            public_key: record.public_key()?.serialize().into_vec(),
            signature: fixed(&record.signature()?)?,
        })
    };

    let mut reserved = Vec::with_capacity(targets.len());
    for (user, device) in targets {
        let account_address = AccountId {
            instance: document.account.instance.clone(),
            user: user.clone(),
        }
        .address();
        let owner = match device {
            Some(device) => Address {
                account: account_address,
                device: *device,
            }
            .key(),
            None => account_address.0.to_vec(),
        };
        let prekey_id = account.next_prekey_id();
        let prekey = KeyPair::generate(&mut rng);
        let stored = StoredPreKey {
            record: PreKeyRecord::new(prekey_id.into(), &prekey).serialize()?,
            owner: owner.clone(),
        };
        tx.put_message(space::PREKEY, &prekey_id.to_be_bytes(), &stored);
        reserved.push(ReservedPreKeys {
            user: user.clone(),
            device: *device,
            prekey_id,
            prekey: fixed(&prekey.public_key.serialize())?,
            kyber: new_kyber(account.next_prekey_id(), Some(&owner))?,
        });
    }
    let is_group = recipient.is_none();
    let last_resort = is_group
        .then(|| new_kyber(account.next_prekey_id(), None))
        .transpose()?;

    let signed_id = account.next_prekey_id();
    let signed = KeyPair::generate(&mut rng);
    let signed_public = signed.public_key.serialize();
    let signature = key
        .calculate_signature(&signed_public, &mut rng)
        .map_err(failed)?;
    let record = SignedPreKeyRecord::new(
        signed_id.into(),
        Timestamp::from_epoch_millis(now),
        &signed,
        &signature,
    );
    block_on(Stores::new(tx).save_signed_pre_key(signed_id.into(), &record))?;

    let lifetime = if is_group {
        GROUP_OFFER_MS
    } else {
        DIRECT_OFFER_MS
    };
    let offer = Offer {
        id: rng.random(),
        instance: document.account.instance.clone(),
        channel: channel.clone(),
        recipient: recipient.clone(),
        created_ms: now,
        expires_ms: now.saturating_add(lifetime),
        device: account.device()?,
        signed_prekey: SignedPreKey {
            id: signed_id,
            public_key: fixed(&signed_public)?,
            signature: fixed(&signature)?,
        },
        reserved,
        last_resort,
    };
    let bytes = offer.encode();
    let signature = key
        .calculate_signature(&signing::message(signing::OFFER, &bytes), &mut rng)
        .map_err(failed)?;
    let signed_offer = SignedOffer {
        offer: bytes,
        signature: fixed(&signature)?,
        identity: signed_identity,
    };
    let last_resort_id = offer.last_resort.as_ref().map(|k| k.id);
    let mut older_sessions = Vec::new();
    if let Some(user) = &recipient {
        for (_, device) in targets.iter().filter(|(target, _)| target == user) {
            if let Some(device) = *device {
                let account = peer_id(tx, user)?.address();
                older_sessions.extend(super::active_base_key(tx, Address { account, device })?);
            }
        }
    }
    let stored = StoredOffer {
        older_sessions,
        expires_ms: offer.expires_ms,
        channel: channel.to_string(),
        recipient: recipient.map(|r| r.to_string()).unwrap_or_default(),
        hash: offer_hash(&signed_offer).to_vec(),
        signed_prekey: signed_id,
        prekeys: offer.reserved.iter().map(|r| r.prekey_id).collect(),
        kyber: offer
            .reserved
            .iter()
            .map(|r| r.kyber.id)
            .chain(last_resort_id)
            .collect(),
    };
    tx.put_message(space::OFFER, &offer.id, &stored);
    account.save(tx);
    Ok(signed_offer)
}

/// Deletes an own offer with its private keys.
fn delete_offer(tx: &Tx<'_>, id: &[u8]) -> Result<()> {
    let stored: StoredOffer = tx
        .get_message(space::OFFER, id)?
        .ok_or(CryptoError::UnknownOffer)?;
    tx.delete(space::SIGNED_PREKEY, &stored.signed_prekey.to_be_bytes());
    for id in &stored.prekeys {
        tx.delete(space::PREKEY, &id.to_be_bytes());
    }
    for id in &stored.kyber {
        tx.delete(space::KYBER_PREKEY, &id.to_be_bytes());
        tx.delete_prefix(space::KYBER_SEEN, &id.to_be_bytes());
    }
    tx.delete(space::OFFER, id);
    Ok(())
}

/// An offer that passed the checks.
struct Verified {
    offer: Offer,
    /// The current document of the author. It can be newer than the offer.
    document: IdentityDocument,
    status: IdentityStatus,
}

/// Remembers the offers that this device used, until they expire.
#[derive(Clone, PartialEq, prost::Message)]
struct UsedOffer {
    #[prost(uint64, tag = "1")]
    expires_ms: u64,
}

/// The ID alone is not enough: another author could choose the same.
fn used_key(address: Address, id: &OfferId) -> Vec<u8> {
    [&address.key()[..], id].concat()
}

/// The checks of PROTOCOL.md, section 4.1.
fn verify_offer(
    tx: &Tx<'_>,
    author: &AccountId,
    channel: &StoatId,
    signed: &SignedOffer,
    now: u64,
) -> Result<Verified> {
    let document = identity::verify(&signed.identity, author, now)?;
    let key = IdentityKey::decode(&document.signal_identity)
        .map_err(|_| CryptoError::Signature("identity key"))?;
    let message = signing::message(signing::OFFER, &signed.offer);
    if !key
        .public_key()
        .verify_signature(&message, &signed.signature)
    {
        return Err(CryptoError::Signature(signing::OFFER));
    }
    let offer = Offer::decode(&signed.offer)?;
    if offer.instance != author.instance {
        return Err(CryptoError::Context("offer instance"));
    }
    if &offer.channel != channel {
        return Err(CryptoError::Context("offer channel"));
    }
    // Another device of our account reads the offers that we sent.
    let me = own_id(tx)?;
    if author != &me && offer.recipient.as_ref().is_some_and(|r| r != &me.user) {
        return Err(CryptoError::Context("offer recipient"));
    }
    if offer.created_ms > now.saturating_add(MAX_CLOCK_SKEW_MS) {
        return Err(CryptoError::Context("offer date"));
    }
    if offer.expires_ms <= now {
        return Err(CryptoError::OfferExpired);
    }
    let device = document
        .device(offer.device)
        .ok_or(CryptoError::UnknownDevice)?;
    let (document, status) = match identity::compare(tx, &document) {
        // An offer lives longer than its identity document. It stays valid if its
        // device is still in the current document.
        Err(CryptoError::StaleIdentity) => {
            let (_, current) =
                identity::pinned(tx, author.address())?.ok_or(CryptoError::UnknownContact)?;
            let same = current
                .device(offer.device)
                .is_some_and(|d| d.registration_id == device.registration_id);
            if !same {
                return Err(CryptoError::UnknownDevice);
            }
            (current, IdentityStatus::Unchanged)
        }
        status => (document, status?),
    };
    Ok(Verified {
        offer,
        document,
        status,
    })
}

/// Stores the identity in an offer, if it is new.
fn learn_offer(tx: &Tx<'_>, signed: &SignedOffer, verified: &Verified) -> Result<()> {
    if verified.status != IdentityStatus::Unchanged {
        identity::learn(tx, &signed.identity, &verified.document)?;
    }
    Ok(())
}

/// The keys that this device can use: one-time keys, or the last-resort key.
fn usable_keys<'o>(
    tx: &Tx<'_>,
    offer: &'o Offer,
) -> Result<Option<(Option<&'o ReservedPreKeys>, &'o KyberPreKey)>> {
    let account = Account::load(tx)?;
    let reserved = offer.reserved_for(&account.identity()?.1.account, account.device()?);
    Ok(match (reserved, &offer.last_resort) {
        (Some(keys), _) => Some((Some(keys), &keys.kyber)),
        (None, Some(kyber)) => Some((None, kyber)),
        (None, None) => None,
    })
}

/// Runs PQXDH with the device that made the offer. Its identity is stored. An offer
/// works only once, so that a replay cannot replace a session.
fn establish(tx: &Tx<'_>, verified: &Verified, now: u64) -> Result<Address> {
    let (offer, document) = (&verified.offer, &verified.document);
    let address = Address {
        account: document.account.address(),
        device: offer.device,
    };
    let used = used_key(address, &offer.id);
    if tx.get(space::USED_OFFER, &used).is_some() {
        return Err(CryptoError::OfferUsed);
    }
    let (one_time, kyber) = usable_keys(tx, offer)?.ok_or(CryptoError::NoReservedKey)?;
    let device = document
        .device(offer.device)
        .ok_or(CryptoError::UnknownDevice)?;
    let invalid = |_| CryptoError::Signature("prekey");
    let public = |bytes: &[u8]| PublicKey::deserialize(bytes).map_err(invalid);
    let kyber_key = kem::PublicKey::deserialize(&kyber.public_key)?;
    if kyber_key.key_type() != kem::KeyType::Kyber1024 {
        return Err(CryptoError::NotPostQuantum);
    }
    let remote = address.to_signal()?;
    let bundle = PreKeyBundle::new(
        device.registration_id,
        remote.device_id(),
        one_time
            .map(|k| Ok::<_, CryptoError>((k.prekey_id.into(), public(&k.prekey)?)))
            .transpose()?,
        offer.signed_prekey.id.into(),
        public(&offer.signed_prekey.public_key)?,
        offer.signed_prekey.signature.to_vec(),
        kyber.id.into(),
        kyber_key,
        kyber.signature.to_vec(),
        IdentityKey::decode(&document.signal_identity)?,
    )?;
    let stores = Stores::new(tx);
    block_on(process_prekey_bundle(
        &remote,
        &super::own_address(tx)?.to_signal()?,
        &mut { stores },
        &mut { stores },
        &bundle,
        time(now),
        &mut OsRng.unwrap_err(),
    ))?;
    super::require_post_quantum(tx, address, now)?;
    let expires_ms = offer.expires_ms;
    tx.put_message(space::USED_OFFER, &used, &UsedOffer { expires_ms });
    groups::resend_key_to(tx, address)?;
    Ok(address)
}

impl Engine {
    /// Makes an offer. `value` is the envelope to publish.
    pub fn create_offer(
        &mut self,
        scope: &OfferScope,
        channel: &StoatId,
        now: u64,
    ) -> Result<Staged<SealedOffer>> {
        self.stage(|tx| {
            let account = Account::load(tx)?;
            let (_, document) = account.identity()?;
            let me = &document.account.user;
            let (recipient, users) = match scope {
                OfferScope::Direct { recipient } => (Some(recipient.clone()), vec![recipient]),
                OfferScope::Group { members } => (None, members.iter().collect()),
            };
            if recipient.as_ref() == Some(me) {
                return Err(CryptoError::Context("offer recipient"));
            }
            let mut targets = Vec::new();
            for user in users {
                if user == me {
                    continue;
                }
                let known = identity::pinned(tx, peer_id(tx, user)?.address())?;
                if let Some((_, peer)) = known {
                    targets.extend(peer.devices.iter().map(|d| (user.clone(), Some(d.id))));
                }
            }
            if let Some(user) = &recipient {
                // For a device that we do not know yet. A group has the last-resort
                // key for that.
                targets.push((user.clone(), None));
            }
            let own_device = account.device()?;
            targets.extend(
                document
                    .devices
                    .iter()
                    .filter(|d| d.id != own_device)
                    .map(|d| (me.clone(), Some(d.id))),
            );
            let offer = make_offer(tx, recipient, &targets, channel, now)?;
            Ok(SealedOffer {
                id: Offer::decode(&offer.offer)?.id,
                envelope: Envelope::Offer(offer).encode()?,
            })
        })
    }

    /// Verifies an offer without any change.
    pub fn inspect_offer(
        &self,
        author: &StoatId,
        channel: &StoatId,
        offer: &SignedOffer,
        now: u64,
    ) -> Result<OfferInfo> {
        self.view(|tx| offer_info(tx, author, channel, offer, now))
    }

    /// The user accepts a private offer. The result is the envelope to publish.
    pub fn accept_offer(
        &mut self,
        author: &StoatId,
        channel: &StoatId,
        signed: &SignedOffer,
        now: u64,
    ) -> Result<Staged<SealedOutbound>> {
        self.stage(|tx| {
            let author = peer_id(tx, author)?;
            let me = own_id(tx)?;
            let verified = verify_offer(tx, &author, channel, signed, now)?;
            let offer = &verified.offer;
            if author == me || offer.recipient.as_ref() != Some(&me.user) {
                return Err(CryptoError::Context("offer recipient"));
            }
            learn_offer(tx, signed, &verified)?;
            let address = establish(tx, &verified, now)?;
            let own = Account::load(tx)?.identity()?;
            let draft = Draft::new(Body::Acceptance {
                offer_id: offer.id,
                offer_hash: offer_hash(signed),
            });
            let mut content = build_content(tx, &draft, channel, now)?;
            content.identity_update = Some(own.0);
            content.known_counter = verified.document.counter;
            let ciphertext = encrypt_for(tx, address, &content.encode_padded()?, now)?;
            Ok(SealedOutbound {
                logical_id: content.logical_id,
                envelope: Envelope::Acceptance {
                    offer_id: offer.id,
                    sealed: Sealed {
                        sender_device: content.sender_device,
                        pairwise: vec![ciphertext],
                        group: None,
                    },
                }
                .encode()?,
                missing_devices: Vec::new(),
            })
        })
    }

    /// Uses an offer without an answer: the group offer of a member that the user
    /// confirmed, or any offer of another device of this account. The new session
    /// replaces the old one, so this also repairs a group in which the other device
    /// lost our key. Nothing has to be published.
    pub fn use_offer(
        &mut self,
        author: &StoatId,
        channel: &StoatId,
        signed: &SignedOffer,
        now: u64,
    ) -> Result<Staged<IdentityStatus>> {
        self.stage(|tx| {
            let author = peer_id(tx, author)?;
            let verified = verify_offer(tx, &author, channel, signed, now)?;
            let offer = &verified.offer;
            let own_device = author == own_id(tx)?;
            if own_device && offer.device == Account::load(tx)?.device()? {
                return Err(CryptoError::OwnMessage);
            }
            if !own_device && offer.recipient.is_some() {
                return Err(CryptoError::Context("offer recipient"));
            }
            learn_offer(tx, signed, &verified)?;
            establish(tx, &verified, now)?;
            Ok(verified.status)
        })
    }

    /// The user cancels an offer. Its private keys are deleted.
    pub fn cancel_offer(&mut self, id: &OfferId) -> Result<Staged<()>> {
        self.stage(|tx| delete_offer(tx, id))
    }

    /// Forgets the offers that expired some time ago, with their private keys.
    pub fn purge(&mut self, now: u64) -> Result<Staged<()>> {
        self.stage(|tx| {
            for id in tx.keys(space::OFFER, b"") {
                let stored: Option<StoredOffer> = tx.get_message(space::OFFER, &id)?;
                if stored.is_some_and(|o| o.expires_ms.saturating_add(PREKEY_GRACE_MS) < now) {
                    delete_offer(tx, &id)?;
                }
            }
            for key in tx.keys(space::USED_OFFER, b"") {
                let used: Option<UsedOffer> = tx.get_message(space::USED_OFFER, &key)?;
                if used.is_some_and(|o| o.expires_ms.saturating_add(PREKEY_GRACE_MS) < now) {
                    tx.delete(space::USED_OFFER, &key);
                }
            }
            Ok(())
        })
    }
}

pub(super) fn offer_info(
    tx: &Tx<'_>,
    author: &StoatId,
    channel: &StoatId,
    signed: &SignedOffer,
    now: u64,
) -> Result<OfferInfo> {
    let Verified {
        offer,
        document,
        status,
    } = verify_offer(tx, &peer_id(tx, author)?, channel, signed, now)?;
    let address = Address {
        account: document.account.address(),
        device: offer.device,
    };
    let used = tx.get(space::USED_OFFER, &used_key(address, &offer.id));
    Ok(OfferInfo {
        id: offer.id,
        identity: status,
        device: offer.device,
        group: offer.recipient.is_none(),
        expires_ms: offer.expires_ms,
        usable: used.is_none() && usable_keys(tx, &offer)?.is_some(),
    })
}

/// An offer to publish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedOffer {
    pub id: OfferId,
    pub envelope: Vec<u8>,
}
