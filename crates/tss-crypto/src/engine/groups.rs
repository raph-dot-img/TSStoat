use std::collections::{BTreeMap, BTreeSet};

use futures_executor::block_on;
use libsignal_protocol::{
    SenderKeyDistributionMessage, SenderKeyMessage, create_sender_key_distribution_message,
    group_decrypt, group_encrypt, process_sender_key_distribution_message,
};
use rand::{TryRngCore as _, rngs::OsRng};
use sha2::{Digest as _, Sha256};
use tss_wire::limits::DAY_MS;
use tss_wire::{AccountId, Body, DeviceId, Envelope, IdentityDocument, Sealed, StoatId, signing};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::messages::{
    Draft, GroupReceived, SealedOutbound, build_content, identity_update_for, known_counter,
    learn_from, open_content, require_listed, split_devices,
};
use super::{Engine, Staged, decrypt_from, encrypt_for, own_address, peer_id};
use crate::error::{CryptoError, Result};
use crate::identity::{self, Account};
use crate::records::{Tx, space};
use crate::stores::{Address, Stores, Trust};

const MAX_KEY_AGE_MS: u64 = 7 * DAY_MS;
const MAX_KEY_MESSAGES: u32 = 500;
/// Until every device proves that it has our identity document, one message out of
/// 16 contains it.
const IDENTITY_INTERVAL: u32 = 16;
/// Older Sender Keys of a device in a channel are deleted.
const KEPT_KEYS: usize = 5;

/// A member and its devices, as the user confirmed them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupMember {
    pub user: StoatId,
    pub devices: Vec<DeviceId>,
}

/// Our own Sender Key in a channel.
#[derive(Clone, PartialEq, prost::Message)]
struct StoredGroup {
    #[prost(bytes = "vec", tag = "1")]
    distribution: Vec<u8>,
    #[prost(uint64, tag = "2")]
    created_ms: u64,
    #[prost(uint32, tag = "3")]
    messages: u32,
    /// Devices that have the key: address, registration ID, identity key.
    #[prost(bytes = "vec", repeated, tag = "4")]
    holders: Vec<Vec<u8>>,
    /// Counter of the last identity document that a message contained.
    #[prost(uint64, tag = "5")]
    identity_counter: u64,
    /// Holders that need the key again. They stay in `holders`, because the key must
    /// still change when they leave.
    #[prost(bytes = "vec", repeated, tag = "6")]
    resend: Vec<Vec<u8>>,
}

/// Where a Sender Key that we received is valid.
#[derive(Clone, PartialEq, prost::Message)]
struct StoredSenderKeyInfo {
    #[prost(string, tag = "1")]
    channel: String,
    #[prost(uint64, tag = "2")]
    received_ms: u64,
}

fn holder(address: Address, document: &IdentityDocument) -> Vec<u8> {
    let registration = document
        .device(address.device)
        .map_or(0, |d| d.registration_id);
    [
        &address.key()[..],
        &registration.to_be_bytes(),
        &document.signal_identity,
    ]
    .concat()
}

/// Hash of the members and their identity keys (PROTOCOL.md, section 6.1).
fn roster_hash(members: &BTreeMap<[u8; 16], [u8; 33]>) -> [u8; 32] {
    let mut data = Vec::with_capacity(members.len() * 49);
    for (address, key) in members {
        data.extend_from_slice(address);
        data.extend_from_slice(key);
    }
    Sha256::digest(signing::message(signing::ROSTER, &data)).into()
}

fn roster(
    tx: &Tx<'_>,
    users: impl IntoIterator<Item = StoatId>,
) -> Result<BTreeMap<[u8; 16], IdentityDocument>> {
    let own = Account::load(tx)?.identity()?.1;
    let mut members = BTreeMap::from([(own.account.address().0, own)]);
    for user in users {
        let address = peer_id(tx, &user)?.address();
        let (_, document) =
            identity::pinned(tx, address)?.ok_or(CryptoError::MissingMember(user))?;
        members.insert(address.0, document);
    }
    Ok(members)
}

fn hash_of(members: &BTreeMap<[u8; 16], IdentityDocument>) -> [u8; 32] {
    roster_hash(
        &members
            .iter()
            .map(|(address, d)| (*address, d.signal_identity))
            .collect(),
    )
}

impl Engine {
    /// Encrypts a group message, and gives our Sender Key to the devices that need
    /// it. `members` is the list that the user confirmed. Our own account can be
    /// in it, and its devices need no confirmation.
    pub fn encrypt_group(
        &mut self,
        channel: &StoatId,
        members: &[GroupMember],
        draft: &Draft,
        now: u64,
    ) -> Result<Staged<SealedOutbound>> {
        self.stage(|tx| encrypt(tx, channel, members, draft, now))
    }

    /// The hash that [`GroupReceived::roster_hash`] must hold if both sides see the
    /// same members with the same keys.
    pub fn roster_hash(&self, members: &[StoatId]) -> Result<[u8; 32]> {
        self.view(|tx| Ok(hash_of(&roster(tx, members.iter().cloned())?)))
    }
}

fn encrypt(
    tx: &Tx<'_>,
    channel: &StoatId,
    members: &[GroupMember],
    draft: &Draft,
    now: u64,
) -> Result<SealedOutbound> {
    if matches!(
        draft.body,
        Body::GroupKey(_) | Body::Acceptance { .. } | Body::EndEncryption { .. }
    ) {
        return Err(CryptoError::Context("message type"));
    }
    let me = own_address(tx)?;
    let documents = roster(tx, members.iter().map(|m| m.user.clone()))?;
    let confirmed: BTreeMap<_, _> = members.iter().map(|m| (&m.user, &m.devices)).collect();

    let mut targets = BTreeMap::new();
    let mut missing_devices = Vec::new();
    for document in documents.values() {
        identity::require_current(tx, document)?;
        let user = &document.account.user;
        let is_me = document.account.address() == me.account;
        if !is_me {
            let allowed = confirmed.get(user);
            for device in &document.devices {
                if !allowed.is_some_and(|devices| devices.contains(&device.id)) {
                    return Err(CryptoError::UnconfirmedDevice {
                        user: user.clone(),
                        device: device.id,
                    });
                }
            }
        }
        let (ready, missing) = split_devices(tx, document, now)?;
        if ready.is_empty() && !is_me {
            return Err(CryptoError::MissingMember(user.clone()));
        }
        targets.extend(ready.into_iter().map(|a| (holder(a, document), a)));
        missing_devices.extend(missing.into_iter().map(|d| (user.clone(), d)));
    }

    let mut group = tx
        .get_message::<StoredGroup>(space::GROUP, channel.as_str().as_bytes())?
        .unwrap_or_default();
    if needs_new_key(&group, &targets, now) {
        if let Ok(old) = Uuid::from_slice(&group.distribution) {
            let key = [&me.key()[..], old.as_bytes()].concat();
            tx.delete(space::SENDER_KEY, &key);
        }
        group = StoredGroup {
            distribution: Uuid::new_v4().as_bytes().to_vec(),
            created_ms: now,
            messages: 0,
            holders: Vec::new(),
            identity_counter: 0,
            resend: Vec::new(),
        };
    }
    let distribution =
        Uuid::from_slice(&group.distribution).map_err(|_| CryptoError::Corrupt("group"))?;
    let signal_me = me.to_signal()?;
    let mut stores = Stores::new(tx);
    let mut rng = OsRng.unwrap_err();

    let mut pairwise = Vec::new();
    let new_holders: Vec<_> = targets
        .iter()
        .filter(|(holder, _)| !group.holders.contains(holder) || group.resend.contains(holder))
        .collect();
    if !new_holders.is_empty() || group.messages == 0 {
        // This also makes the Sender Key if it does not exist.
        let message = block_on(create_sender_key_distribution_message(
            &signal_me,
            distribution,
            &mut stores,
            &mut rng,
        ))?;
        let key = Draft::new(Body::GroupKey(Zeroizing::new(
            message.serialized().to_vec(),
        )));
        for (_, address) in &new_holders {
            let mut content = build_content(tx, &key, channel, now)?;
            content.known_counter = known_counter(tx, address.account)?;
            pairwise.push(encrypt_for(tx, **address, &content.encode_padded()?, now)?);
        }
    }
    let mut content = build_content(tx, draft, channel, now)?;
    // One copy for everybody: a copy in each pairwise message would be too large.
    if group.messages.is_multiple_of(IDENTITY_INTERVAL)
        || group.identity_counter != content.identity_counter
    {
        content.identity_update = identity_update_for(tx, targets.values().copied())?;
        group.identity_counter = content.identity_counter;
    }
    content.roster_hash = Some(hash_of(&documents));
    let message = block_on(group_encrypt(
        &mut stores,
        &signal_me,
        distribution,
        &content.encode_padded()?,
        &mut rng,
    ))?;
    group.messages += 1;
    group.holders = targets.into_keys().collect();
    group.resend.clear();
    tx.put_message(space::GROUP, channel.as_str().as_bytes(), &group);
    Ok(SealedOutbound {
        logical_id: content.logical_id,
        envelope: Envelope::Group(Sealed {
            sender_device: me.device,
            pairwise,
            group: Some(message.serialized().to_vec()),
        })
        .encode()?,
        missing_devices,
    })
}

fn needs_new_key(group: &StoredGroup, targets: &BTreeMap<Vec<u8>, Address>, now: u64) -> bool {
    let account = |holder: &Vec<u8>| holder.get(..16).map(<[u8]>::to_vec);
    let accounts: BTreeSet<_> = group.holders.iter().map(account).collect();
    // A holder is gone, or an account that has the key has a new device. A new
    // member does not need a new key: it cannot read what came before.
    let left = group.holders.iter().any(|h| !targets.contains_key(h));
    let changed = targets
        .keys()
        .any(|h| !group.holders.contains(h) && accounts.contains(&account(h)));
    group.distribution.is_empty()
        || left
        || changed
        || group.messages >= MAX_KEY_MESSAGES
        || now.saturating_sub(group.created_ms) >= MAX_KEY_AGE_MS
        // The clock went back a lot: the age is not reliable.
        || group.created_ms > now.saturating_add(DAY_MS)
}

pub(super) fn receive(
    tx: &Tx<'_>,
    author: &AccountId,
    channel: &StoatId,
    sealed: &Sealed,
    now: u64,
) -> Result<GroupReceived> {
    let me = own_address(tx)?;
    let sender = Address {
        account: author.address(),
        device: sealed.sender_device,
    };
    // The identity comes from the group offer of the sender.
    require_listed(tx, sender)?;
    let signal_sender = sender.to_signal()?;
    let mut stores = Stores::new(tx);

    let mut new_key = false;
    if let Some(ciphertext) = sealed.for_device(me.account, me.device) {
        let bytes = decrypt_from(tx, sender, ciphertext, Trust::Pinned, now)?;
        let content = open_content(&bytes, author, sender.device, channel)?;
        let Body::GroupKey(distribution) = &content.body else {
            return Err(CryptoError::Context("message type"));
        };
        let message = SenderKeyDistributionMessage::try_from(distribution.as_slice())
            .map_err(|_| CryptoError::Undecryptable)?;
        let key = [&sender.key()[..], message.distribution_id()?.as_bytes()].concat();
        if let Some(info) = tx.get_message::<StoredSenderKeyInfo>(space::SENDER_KEY_INFO, &key)?
            && info.channel != channel.as_str()
        {
            return Err(CryptoError::Context("Sender Key channel"));
        }
        block_on(process_sender_key_distribution_message(
            &signal_sender,
            &message,
            &mut stores,
        ))
        .map_err(CryptoError::from_received)?;
        let info = StoredSenderKeyInfo {
            channel: channel.to_string(),
            received_ms: now,
        };
        tx.put_message(space::SENDER_KEY_INFO, &key, &info);
        delete_old_keys(tx, sender, channel, &key)?;
        learn_from(tx, &content, author, now)?;
        new_key = true;
    }

    let ciphertext = sealed
        .group
        .as_ref()
        .ok_or(CryptoError::Context("group message"))?;
    let message = SenderKeyMessage::try_from(ciphertext.as_slice())
        .map_err(|_| CryptoError::Undecryptable)?;
    let key = [&sender.key()[..], message.distribution_id().as_bytes()].concat();
    let info: StoredSenderKeyInfo = tx
        .get_message(space::SENDER_KEY_INFO, &key)?
        .ok_or(CryptoError::NoSession)?;
    if info.channel != channel.as_str() {
        return Err(CryptoError::Context("Sender Key channel"));
    }
    let bytes = block_on(group_decrypt(ciphertext, &mut stores, &signal_sender))
        .map(Zeroizing::new)
        .map_err(CryptoError::from_received)?;
    let content = open_content(&bytes, author, sender.device, channel)?;
    if matches!(
        content.body,
        Body::GroupKey(_) | Body::Acceptance { .. } | Body::EndEncryption { .. }
    ) {
        return Err(CryptoError::Context("message type"));
    }
    let roster_hash = content
        .roster_hash
        .ok_or(CryptoError::Context("member list"))?;
    let identity = learn_from(tx, &content, author, now)?;
    require_listed(tx, sender)?;
    Ok(GroupReceived {
        new_key,
        roster_hash,
        content,
        identity,
    })
}

/// A device has a new session, so it may have lost our Sender Keys. The next
/// message in each group gives them again.
pub(super) fn resend_key_to(tx: &Tx<'_>, address: Address) -> Result<()> {
    for key in tx.keys(space::GROUP, b"") {
        if let Some(mut group) = tx.get_message::<StoredGroup>(space::GROUP, &key)? {
            let holders = group.holders.iter();
            let again: Vec<_> = holders
                .filter(|h| h.starts_with(&address.key()) && !group.resend.contains(h))
                .cloned()
                .collect();
            if !again.is_empty() {
                group.resend.extend(again);
                tx.put_message(space::GROUP, &key, &group);
            }
        }
    }
    Ok(())
}

fn delete_old_keys(tx: &Tx<'_>, sender: Address, channel: &StoatId, newest: &[u8]) -> Result<()> {
    let mut keys = Vec::new();
    for key in tx.keys(space::SENDER_KEY_INFO, &sender.key()) {
        if let Some(info) = tx.get_message::<StoredSenderKeyInfo>(space::SENDER_KEY_INFO, &key)?
            && info.channel == channel.as_str()
            && key != newest
        {
            keys.push((info.received_ms, key));
        }
    }
    keys.sort_by(|a, b| b.cmp(a));
    for (_, key) in keys.into_iter().skip(KEPT_KEYS - 1) {
        tx.delete(space::SENDER_KEY, &key);
        tx.delete(space::SENDER_KEY_INFO, &key);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use libsignal_protocol::KeyPair;

    use super::*;
    use crate::{Draft, OfferScope};

    const NOW: u64 = 1_798_000_000_000;

    fn stoat_id(text: &str) -> StoatId {
        format!("01{text:0>24}").parse().unwrap()
    }

    /// A member with another client can send any Sender Key. Here its chain is at the
    /// last position, and libsignal reports that as a damaged state.
    #[test]
    fn i6_a_member_cannot_make_our_records_look_damaged() {
        let channel = stoat_id("CHANNE1");
        let (mallory, bob) = (stoat_id("MA110RY"), stoat_id("B0B"));
        let mut engines = [&mallory, &bob].map(|user| {
            let instance = "stoat.test".parse().unwrap();
            let user = user.clone();
            let (mut engine, _) = Engine::create(&AccountId { instance, user }, NOW).unwrap();
            engine.commit();
            engine
        });
        let scope = OfferScope::Group {
            members: vec![mallory.clone(), bob.clone()],
        };
        let offers = [0, 1].map(|i| {
            let staged = engines[i].create_offer(&scope, &channel, NOW).unwrap();
            engines[i].commit();
            match Envelope::decode(&staged.value.envelope).unwrap() {
                Envelope::Offer(offer) => offer,
                _ => panic!("not an offer"),
            }
        });
        let [attacker, victim] = &mut engines;
        drop(attacker.use_offer(&bob, &channel, &offers[1], NOW).unwrap());
        attacker.commit();
        drop(
            victim
                .use_offer(&mallory, &channel, &offers[0], NOW)
                .unwrap(),
        );
        victim.commit();

        let forged = attacker.stage(|tx| {
            let mut rng = OsRng.unwrap_err();
            let (distribution, signing) = (Uuid::new_v4(), KeyPair::generate(&mut rng));
            let key = SenderKeyDistributionMessage::new(
                3,
                distribution,
                1,
                u32::MAX,
                vec![1; 32],
                signing.public_key,
            )?;
            let key = Draft::new(Body::GroupKey(Zeroizing::new(key.serialized().to_vec())));
            let content = build_content(tx, &key, &channel, NOW)?;
            let document = identity::pinned(tx, peer_id(tx, &bob)?.address())?;
            let address = Address {
                account: peer_id(tx, &bob)?.address(),
                device: document.unwrap().1.devices[0].id,
            };
            let message = SenderKeyMessage::new(
                3,
                distribution,
                1,
                u32::MAX,
                vec![0; 32].into(),
                &mut rng,
                &signing.private_key,
            )?;
            Envelope::Group(Sealed {
                sender_device: own_address(tx)?.device,
                pairwise: vec![encrypt_for(tx, address, &content.encode_padded()?, NOW)?],
                group: Some(message.serialized().to_vec()),
            })
            .encode()
            .map_err(Into::into)
        });
        let forged = forged.unwrap().value;
        let error = victim
            .receive(&mallory, &channel, &forged, NOW)
            .unwrap_err();
        assert!(matches!(error, CryptoError::Undecryptable), "{error:?}");
    }
}
