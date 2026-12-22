use std::fmt;

use rand::{Rng as _, TryRngCore as _, rngs::OsRng};
use tss_wire::{
    AccountAddress, AccountId, Attachment, Body, Content, DeviceId, Envelope, IdentityDocument,
    LogicalId, OfferId, Sealed, SignedIdentity, SignedOffer, StoatId,
};

use super::offers::{StoredOffer, offer_info};
use super::{
    Engine, IdentityStatus, OfferInfo, Staged, decrypt_from, encrypt_for, groups, has_session,
    own_address, own_id, peer_id,
};
use crate::error::{CryptoError, Result};
use crate::identity::{self, Account};
use crate::records::{Tx, space};
use crate::stores::{Address, Trust};

/// What the user wants to send. The engine adds the rest of the content.
#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    pub body: Body,
    pub reply_to: Option<LogicalId>,
    pub timer_s: u32,
    pub attachments: Vec<Attachment>,
    /// Logical ID and date of the first encryption of this message.
    first: Option<(LogicalId, u64)>,
}

impl Draft {
    pub fn new(body: Body) -> Self {
        Self {
            body,
            reply_to: None,
            timer_s: 0,
            attachments: Vec::new(),
            first: None,
        }
    }

    /// Encrypts the same message again, with new keys. A receiver keeps the keys of an
    /// old message only for a few turns of the ratchet, so one that left too late would
    /// be unreadable. If both arrive, the logical ID shows that they are the same.
    pub fn again(content: &Content) -> Self {
        Self {
            body: content.body.clone(),
            reply_to: content.reply_to,
            timer_s: content.timer_s,
            attachments: content.attachments.clone(),
            first: Some((content.logical_id, content.sent_ms)),
        }
    }
}

impl fmt::Debug for Draft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draft")
            .field("body", &self.body)
            .finish_non_exhaustive()
    }
}

/// An envelope that is ready to publish. Save it with the changes, and send these
/// same bytes again after a network error (I8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedOutbound {
    pub logical_id: LogicalId,
    pub envelope: Vec<u8>,
    /// Devices in the identity documents that have no session yet.
    pub missing_devices: Vec<(StoatId, DeviceId)>,
}

/// A verified incoming envelope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Received {
    /// Nothing is stored. The user decides.
    Offer {
        info: OfferInfo,
        offer: SignedOffer,
    },
    /// Our offer was accepted, so the conversation is now encrypted.
    Accepted {
        offer_id: OfferId,
        identity: IdentityStatus,
        device: DeviceId,
    },
    Direct(DirectReceived),
    Group(GroupReceived),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectReceived {
    pub content: Content,
    /// Not `Unchanged` if the message carried a newer identity document.
    pub identity: IdentityStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupReceived {
    /// The sender gave this device a Sender Key.
    pub new_key: bool,
    /// The member list of the sender. If it differs from [`Engine::roster_hash`],
    /// warn the user: the server may show different lists.
    pub roster_hash: [u8; 32],
    pub content: Content,
    /// Not `Unchanged` if the message carried a newer identity document.
    pub identity: IdentityStatus,
}

pub(super) fn build_content(
    tx: &Tx<'_>,
    draft: &Draft,
    channel: &StoatId,
    now: u64,
) -> Result<Content> {
    let account = Account::load(tx)?;
    let document = account.identity()?.1;
    let new = || (LogicalId(OsRng.unwrap_err().random()), now);
    let (logical_id, sent_ms) = draft.first.unwrap_or_else(new);
    Ok(Content {
        logical_id,
        sender: document.account,
        sender_device: account.device()?,
        channel: channel.clone(),
        sent_ms,
        reply_to: draft.reply_to,
        timer_s: draft.timer_s,
        attachments: draft.attachments.clone(),
        identity_update: None,
        identity_counter: document.counter,
        known_counter: 0,
        roster_hash: None,
        body: draft.body.clone(),
    })
}

/// Decodes a content and compares it with its real context.
pub(super) fn open_content(
    bytes: &[u8],
    author: &AccountId,
    device: DeviceId,
    channel: &StoatId,
) -> Result<Content> {
    let content = Content::decode_padded(bytes)?;
    if content.sender.instance != author.instance {
        return Err(CryptoError::Context("instance"));
    }
    if content.sender.user != author.user || content.sender_device != device {
        return Err(CryptoError::Context("sender"));
    }
    if &content.channel != channel {
        return Err(CryptoError::Context("channel"));
    }
    Ok(content)
}

/// The devices of `document` with a session, and those without. Skips our own.
pub(super) fn split_devices(
    tx: &Tx<'_>,
    document: &IdentityDocument,
    now: u64,
) -> Result<(Vec<Address>, Vec<DeviceId>)> {
    let own = own_address(tx)?;
    let (mut ready, mut missing) = (Vec::new(), Vec::new());
    for device in &document.devices {
        let address = Address {
            account: document.account.address(),
            device: device.id,
        };
        if address == own {
            continue;
        }
        if has_session(tx, address, now)? {
            ready.push(address);
        } else {
            missing.push(device.id);
        }
    }
    Ok((ready, missing))
}

/// The identity document of this account, if one of the devices did not prove that
/// it has it. A lost message must not hide the removal of a device.
pub(super) fn identity_update_for(
    tx: &Tx<'_>,
    devices: impl IntoIterator<Item = Address>,
) -> Result<Option<SignedIdentity>> {
    let (signed, document) = Account::load(tx)?.identity()?;
    for address in devices {
        if identity::told(tx, address)? < document.counter {
            return Ok(Some(signed));
        }
    }
    Ok(None)
}

/// Counter of the identity document that we have for an account.
pub(super) fn known_counter(tx: &Tx<'_>, account: AccountAddress) -> Result<u64> {
    Ok(identity::pinned(tx, account)?.map_or(0, |(_, document)| document.counter))
}

/// Processes the identity document in a decrypted content, if there is one, and
/// the counters.
pub(super) fn learn_from(
    tx: &Tx<'_>,
    content: &Content,
    author: &AccountId,
    now: u64,
) -> Result<IdentityStatus> {
    let mut status = IdentityStatus::Unchanged;
    if let Some(signed) = &content.identity_update {
        let document = identity::verify(signed, author, now)?;
        if document.counter != content.identity_counter {
            return Err(CryptoError::Context("identity counter"));
        }
        match identity::learn(tx, signed, &document) {
            // Messages can arrive in another order.
            Err(CryptoError::StaleIdentity) => {}
            other => status = other?,
        }
    }
    let sender = Address {
        account: author.address(),
        device: content.sender_device,
    };
    let (known, announced) = (content.known_counter, content.identity_counter);
    identity::note_counters(tx, sender, known, announced, now)?;
    Ok(status)
}

fn check_direct_body(body: &Body) -> Result<()> {
    match body {
        Body::GroupKey(_) | Body::Acceptance { .. } => Err(CryptoError::Context("message type")),
        _ => Ok(()),
    }
}

impl Engine {
    /// Encrypts a private message for each ready device of the recipient and of
    /// this account.
    pub fn encrypt_direct(
        &mut self,
        recipient: &StoatId,
        channel: &StoatId,
        draft: &Draft,
        now: u64,
    ) -> Result<Staged<SealedOutbound>> {
        self.stage(|tx| {
            check_direct_body(&draft.body)?;
            let (_, own) = Account::load(tx)?.identity()?;
            if recipient == &own.account.user {
                return Err(CryptoError::Context("recipient"));
            }
            let peer = peer_id(tx, recipient)?;
            let (_, document) =
                identity::pinned(tx, peer.address())?.ok_or(CryptoError::UnknownContact)?;
            identity::require_current(tx, &document)?;
            identity::require_current(tx, &own)?;
            let (mut ready, missing) = split_devices(tx, &document, now)?;
            if ready.is_empty() {
                return Err(CryptoError::NoSession);
            }
            let (own_ready, own_missing) = split_devices(tx, &own, now)?;
            ready.extend(own_ready);

            let mut content = build_content(tx, draft, channel, now)?;
            let mut pairwise = Vec::with_capacity(ready.len());
            for address in ready {
                content.identity_update = identity_update_for(tx, [address])?;
                content.known_counter = known_counter(tx, address.account)?;
                pairwise.push(encrypt_for(tx, address, &content.encode_padded()?, now)?);
            }
            let named = |user: &StoatId, devices: Vec<DeviceId>| {
                let user = user.clone();
                devices.into_iter().map(move |d| (user.clone(), d))
            };
            Ok(SealedOutbound {
                logical_id: content.logical_id,
                envelope: Envelope::Direct(Sealed {
                    sender_device: content.sender_device,
                    pairwise,
                    group: None,
                })
                .encode()?,
                missing_devices: named(recipient, missing)
                    .chain(named(&own.account.user, own_missing))
                    .collect(),
            })
        })
    }

    /// Processes an envelope. `author` and `channel` are what Stoat says about the
    /// message, and a difference with the encrypted content is an error.
    pub fn receive(
        &mut self,
        author: &StoatId,
        channel: &StoatId,
        envelope: &[u8],
        now: u64,
    ) -> Result<Staged<Received>> {
        self.stage(|tx| {
            let author = peer_id(tx, author)?;
            match Envelope::decode(envelope)? {
                Envelope::Offer(offer) => Ok(Received::Offer {
                    info: offer_info(tx, &author.user, channel, &offer, now)?,
                    offer,
                }),
                Envelope::Acceptance { offer_id, sealed } => {
                    receive_acceptance(tx, &author, channel, &offer_id, &sealed, now)
                }
                Envelope::Direct(sealed) => {
                    receive_direct(tx, &author, channel, &sealed, now).map(Received::Direct)
                }
                Envelope::Group(sealed) => {
                    check_not_own(tx, &author, &sealed)?;
                    groups::receive(tx, &author, channel, &sealed, now).map(Received::Group)
                }
            }
        })
    }
}

fn check_not_own(tx: &Tx<'_>, author: &AccountId, sealed: &Sealed) -> Result<Address> {
    let sender = Address {
        account: author.address(),
        device: sealed.sender_device,
    };
    if sender == own_address(tx)? {
        return Err(CryptoError::OwnMessage);
    }
    Ok(sender)
}

fn receive_direct(
    tx: &Tx<'_>,
    author: &AccountId,
    channel: &StoatId,
    sealed: &Sealed,
    now: u64,
) -> Result<DirectReceived> {
    let sender = check_not_own(tx, author, sealed)?;
    let me = own_address(tx)?;
    let ciphertext = sealed
        .for_device(me.account, me.device)
        .ok_or(CryptoError::NotForThisDevice)?;
    if identity::pinned(tx, sender.account)?.is_none() {
        return Err(CryptoError::UnknownContact);
    }
    let bytes = decrypt_from(tx, sender, ciphertext, Trust::Pinned, now)?;
    let content = open_content(&bytes, author, sender.device, channel)?;
    check_direct_body(&content.body)?;
    let status = learn_from(tx, &content, author, now)?;
    require_listed(tx, sender)?;
    Ok(DirectReceived {
        content,
        identity: status,
    })
}

/// The sending device must be in the stored identity document.
pub(super) fn require_listed(tx: &Tx<'_>, sender: Address) -> Result<()> {
    let (_, document) = identity::pinned(tx, sender.account)?.ok_or(CryptoError::UnknownContact)?;
    match document.device(sender.device) {
        Some(_) => Ok(()),
        None => Err(CryptoError::UnknownDevice),
    }
}

fn receive_acceptance(
    tx: &Tx<'_>,
    author: &AccountId,
    channel: &StoatId,
    offer_id: &OfferId,
    sealed: &Sealed,
    now: u64,
) -> Result<Received> {
    let sender = check_not_own(tx, author, sealed)?;
    let me = own_address(tx)?;
    let ciphertext = sealed
        .for_device(me.account, me.device)
        .ok_or(CryptoError::NotForThisDevice)?;
    let stored: StoredOffer = tx
        .get_message(space::OFFER, offer_id)?
        .ok_or(CryptoError::UnknownOffer)?;
    if stored.recipient != author.user.as_str() || stored.channel != channel.as_str() {
        return Err(CryptoError::Context("offer"));
    }
    if author == &own_id(tx)? || !ciphertext.prekey {
        return Err(CryptoError::Context("acceptance"));
    }
    // The identity of the peer can be new. It comes with the content, and the
    // checks below replace the check of the store.
    let session_identity =
        libsignal_protocol::PreKeySignalMessage::try_from(ciphertext.ciphertext.as_slice())
            .map_err(|_| CryptoError::Undecryptable)?
            .identity_key()
            .serialize();
    // The peer answers our offer, so its new session replaces the one that we had when
    // we made the offer. If that one had no answer yet, libsignal would choose between
    // them by their IDs, and we could keep a session that the peer lost. A session that
    // is newer than the offer means crossed offers: then libsignal must choose.
    super::archive_session(tx, sender, &stored.older_sessions)?;
    let bytes = decrypt_from(tx, sender, ciphertext, Trust::CheckedByCaller, now)?;
    let content = open_content(&bytes, author, sender.device, channel)?;
    let (
        Body::Acceptance {
            offer_id: accepted,
            offer_hash,
        },
        Some(signed),
    ) = (&content.body, &content.identity_update)
    else {
        return Err(CryptoError::Context("acceptance"));
    };
    if accepted != offer_id || offer_hash[..] != stored.hash {
        return Err(CryptoError::Context("offer"));
    }
    if content.sent_ms > stored.expires_ms {
        return Err(CryptoError::OfferExpired);
    }
    let document = identity::verify(signed, author, now)?;
    if document.signal_identity[..] != session_identity[..] {
        return Err(CryptoError::Signature("session identity"));
    }
    let status = learn_from(tx, &content, author, now)?;
    require_listed(tx, sender)?;
    // The offer stays until it expires: other devices have their own keys in it.
    // libsignal deleted the one-time keys that this acceptance used.
    Ok(Received::Accepted {
        offer_id: *offer_id,
        identity: status,
        device: sender.device,
    })
}
