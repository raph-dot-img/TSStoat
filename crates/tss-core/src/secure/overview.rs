use tss_ipc::{self as ipc, EncryptionState, SendBlock, Trust};

use super::*;
use crate::views::{handle, id};

/// Everything that the interface and the sending of messages need to know about a
/// conversation, at one moment.
#[derive(Clone, Debug)]
pub struct Overview {
    /// The person or the group that the keys are for.
    pub kind: Kind,
    pub state: State,
    pub privacy: Privacy,
    pub security: ipc::ConversationSecurity,
    /// Stoat message with an offer that the user can accept.
    pub offer: Option<Id>,
    pub own_offer: bool,
    /// The user, or both sides, chose clear text here.
    pub clear_chosen: bool,
    pub periods: Vec<Period>,
}

/// What a sealed item of the outbox is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealedKind {
    Offer,
    Acceptance,
    Message(LogicalId),
}

impl Sealed {
    pub(super) fn kind(&self) -> SealedKind {
        match self {
            Self::Offer => SealedKind::Offer,
            Self::Acceptance => SealedKind::Acceptance,
            // A message key ends with the logical ID.
            Self::Message { key } => SealedKind::Message(LogicalId(
                key.last_chunk::<16>().copied().unwrap_or_default(),
            )),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn time(ms: u64) -> ipc::TimestampMs {
    ipc::TimestampMs::try_from(ms).unwrap_or(ipc::TimestampMs::MAX)
}

fn of(trust: ContactTrust) -> Trust {
    match trust {
        ContactTrust::Unverified => Trust::Unverified,
        ContactTrust::Verified => Trust::Verified,
        ContactTrust::KeyChanged => Trust::KeyChanged,
    }
}

impl Secure {
    /// What a sealed item of the outbox is, until Stoat has it.
    pub fn sealed_kind(&self, nonce: &Nonce) -> Result<Option<SealedKind>> {
        let outgoing = self.read::<Outgoing>(OUTGOING, nonce.as_str().as_bytes())?;
        Ok(outgoing.map(|outgoing| outgoing.what.kind()))
    }

    /// The channels that had some encryption, with their state.
    pub fn overviews(&self) -> Result<BTreeMap<Id, Overview>> {
        self.load_all()?
            .into_iter()
            .map(|(channel, stored)| {
                let overview = self.look(&channel, stored)?;
                Ok((channel, overview))
            })
            .collect()
    }

    /// `None` if there was never any encryption in this channel.
    pub fn overview(&self, channel: &Id) -> Result<Option<Overview>> {
        self.load(channel)?
            .map(|stored| self.look(channel, stored))
            .transpose()
    }

    fn look(&self, channel: &Id, stored: StoredConversation) -> Result<Overview> {
        let privacy = self.privacy_of(&stored)?;
        let people: Vec<Id> = match &stored.kind {
            Kind::Private { peer } => vec![peer.clone()],
            Kind::Group => stored.group.members.iter().cloned().collect(),
        };
        let mut trust = Trust::Verified;
        let mut changes = Vec::new();
        for user in &people {
            let theirs = self.trust(user)?;
            trust = match (trust, theirs) {
                (Trust::KeyChanged, _) | (_, Trust::KeyChanged) => Trust::KeyChanged,
                (Trust::Verified, Trust::Verified) => Trust::Verified,
                _ => Trust::Unverified,
            };
            if let Some(key) = self.key_ref(user)?.filter(|_| theirs == Trust::KeyChanged) {
                changes.push(ipc::KeyChange {
                    user: id(user),
                    key,
                });
            }
        }
        if people.is_empty() {
            trust = Trust::Unverified;
        }

        let offer = match stored.kind {
            Kind::Private { .. } => self.offer_of_peer(channel)?,
            Kind::Group => None,
        };
        let mut missing = Vec::new();
        let block = if stored.state == State::KeyChanged {
            Some(SendBlock::KeyChanged { changes })
        } else if stored.encrypted_elsewhere() {
            Some(SendBlock::EncryptedElsewhere)
        } else if stored.state == State::NeedsRekey {
            Some(SendBlock::NeedsRekey)
        } else if privacy == Privacy::Blocked {
            let status = self.group_status(channel)?;
            Some(SendBlock::NewMembers {
                users: status.unconfirmed.iter().map(id).collect(),
                list: members_ref(&status),
            })
        } else {
            None
        };
        if stored.kind == Kind::Group {
            let group = &stored.group;
            missing.extend(group.members.difference(&group.activated).map(id));
            let nobody = group.activated.is_empty() && stored.own_offer.is_none();
            if nobody {
                missing.clear();
            } else if stored.own_offer.is_none() && stored.state == State::Plain {
                missing.push(id(&self.me));
            }
        }
        let own_expiry = stored.own_offer.as_ref().map(|offer| offer.expires_ms);
        let state = match &stored.state {
            // Stoat does not have our offer yet.
            State::Plain if stored.own_offer.is_some() => EncryptionState::OfferSent,
            State::Plain => EncryptionState::Plain,
            State::OfferSent { .. } => EncryptionState::OfferSent,
            State::OfferReceived { .. } => EncryptionState::OfferReceived,
            State::Encrypted { .. } => EncryptionState::Encrypted,
            State::KeyChanged => EncryptionState::KeyChanged,
            State::NeedsRekey => EncryptionState::NeedsRekey,
        };
        let expires = match state {
            EncryptionState::OfferSent => own_expiry,
            _ => offer.as_ref().map(|offer| offer.expires_ms).or(own_expiry),
        };
        let security = ipc::ConversationSecurity {
            state,
            trust,
            block,
            missing_members: missing,
            offer_expires_at: expires.map(time),
            end_requested_by: match (&stored.state, &stored.kind) {
                (
                    State::Encrypted {
                        end: Some(Side::Local),
                    },
                    _,
                ) => Some(id(&self.me)),
                (
                    State::Encrypted {
                        end: Some(Side::Peer),
                    },
                    Kind::Private { peer },
                ) => Some(id(peer)),
                _ => None,
            },
            timer_seconds: Some(stored.timer_s).filter(|timer| *timer > 0),
            renewal_offered: offer.is_some() && state != EncryptionState::OfferReceived,
            renewal_sent: stored.own_offer.is_some() && state != EncryptionState::OfferSent,
            members_differ: false,
        };
        Ok(Overview {
            clear_chosen: stored.ended || stored.elsewhere.as_ref().is_some_and(|e| e.allowed),
            kind: stored.kind,
            state: stored.state,
            privacy,
            security,
            offer: offer.map(|offer| offer.message),
            own_offer: stored.own_offer.is_some(),
            periods: stored.periods,
        })
    }

    /// Names the key that a safety number covers: the new one, if it changed.
    pub fn key_ref(&self, user: &Id) -> Result<Option<ipc::KeyRef>> {
        let key = match self.proposed_key(user)? {
            Some(proposed) => {
                tss_crypto::wire::IdentityDocument::decode(&proposed.document)
                    .map_err(|_| SecureError::Damaged)?
                    .signal_identity
            }
            None => match self.engine.contact(&stoat_id(user)?)? {
                Some(document) => document.signal_identity,
                None => return Ok(None),
            },
        };
        // A digest is short enough for a handle, and it still names one key.
        Ok(Some(handle(hex(&Sha256::digest(key)))))
    }

    pub fn trust(&self, user: &Id) -> Result<Trust> {
        self.contact_trust(user).map(of)
    }

    /// The number to compare with a contact: with the new key, if it changed.
    pub fn shown_safety_number(&self, user: &Id, now: u64) -> Result<SafetyNumber> {
        match self.proposed_safety_number(user, now)? {
            Some(number) => Ok(number),
            None => self.safety_number(user),
        }
    }
}

/// Names the exact list of members and devices that the user saw.
pub fn members_ref(status: &GroupStatus) -> ipc::MembersRef {
    let mut hash = Sha256::new();
    for member in &status.members {
        hash.update(member.user.as_str());
        hash.update([0]);
        for device in &member.devices {
            hash.update([device.get()]);
        }
        hash.update([0]);
    }
    handle(hex(&hash.finalize()))
}
