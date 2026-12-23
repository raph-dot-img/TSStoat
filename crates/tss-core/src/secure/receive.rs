use tss_crypto::{DirectReceived, GroupReceived, IdentityStatus, OfferInfo, Received};
use tss_wire::Envelope;

use super::*;

/// The result of [`Secure::receive`].
#[derive(Debug)]
pub enum Incoming {
    /// The peer proposes encryption, a renewal or a new device. The user decides.
    Offer { identity: IdentityStatus },
    /// A member activated the encryption of the group.
    GroupOffer { author: Id },
    /// Our private offer was accepted.
    Accepted { identity: IdentityStatus },
    /// A new message is in the history.
    Message {
        message: Box<SecureMessage>,
        identity: IdentityStatus,
        /// The sender sees other members than we do. Warn the user: the server can
        /// show different lists.
        other_members: bool,
    },
    /// The conversations with this contact are blocked until the user decides.
    KeyChanged { user: Id },
    /// Another device of this account replaced the identity key. This device cannot
    /// be used any more: link it again.
    OwnKeyChanged,
    /// Another device of this account sent an offer. It has a session now.
    OwnDevice,
    /// This device sent the message. With its line, if Stoat had not confirmed it.
    OwnMessage(Option<LogicalId>),
    /// This message was already processed.
    AlreadyKnown,
    /// The message is for other devices only.
    NotForThisDevice,
    /// The message has a newer format: the user must update TSStoat.
    UpdateNeeded,
    /// Nothing changed. Try again after the user confirms a member or a key.
    Unreadable(CryptoError),
}

impl Secure {
    /// Processes the envelope of a Stoat message. `author`, `channel` and `kind` are
    /// what Stoat says. What the message changes is saved with its text in one
    /// batch. Give the messages of a channel in their order.
    pub fn receive(
        &mut self,
        channel: &Id,
        kind: &Kind,
        author: &Id,
        message: &Id,
        envelope: &[u8],
        now: u64,
    ) -> Result<Incoming> {
        let stored = self.load_or_new(channel, kind)?;
        let decoded = match Envelope::decode(envelope) {
            Ok(decoded) => decoded,
            Err(WireError::UnsupportedVersion(_)) => return Ok(Incoming::UpdateNeeded),
            Err(error) => return Ok(Incoming::Unreadable(error.into())),
        };
        let is_known = match kind {
            Kind::Private { peer } => author == peer || author == &self.me,
            Kind::Group => author == &self.me || stored.group.members.contains(author),
        };
        if !is_known {
            return Ok(Incoming::Unreadable(CryptoError::Context("author")));
        }
        let fits = match &decoded {
            Envelope::Offer(_) => true,
            Envelope::Acceptance { .. } | Envelope::Direct(_) => kind != &Kind::Group,
            Envelope::Group(_) => kind == &Kind::Group,
        };
        if !fits {
            return Ok(Incoming::Unreadable(CryptoError::Context("message type")));
        }
        if author == &self.me
            && let Some(line) = self.is_own(message, envelope, now)?
        {
            return Ok(Incoming::OwnMessage(line));
        }
        let key = read_key(channel, author, envelope);
        let is_read = self.database.run(|db| Ok(db.get(READ, &key)?.is_some()))?;
        if is_read {
            return Ok(Incoming::AlreadyKnown);
        }
        // Each delivery of this installation is tracked, and `is_own` found the others.
        let not_sent_here = stored
            .latest
            .as_ref()
            .is_none_or(|latest| *latest < position(message, now));
        let result = self.receive_new(channel, stored, author, message, envelope, now);
        let error = match result {
            Err(SecureError::Crypto(error)) => error,
            other => return other,
        };
        Ok(match error {
            CryptoError::KeyChanged(_) if author == &self.me => Incoming::OwnKeyChanged,
            CryptoError::KeyChanged(proposed) => {
                self.key_changed(author, &proposed, |_| Ok(()))?;
                Incoming::KeyChanged {
                    user: author.clone(),
                }
            }
            CryptoError::Duplicate | CryptoError::OfferUsed => Incoming::AlreadyKnown,
            CryptoError::OwnMessage if !not_sent_here => Incoming::OwnMessage(None),
            // An earlier installation can have had the same random device number.
            CryptoError::OwnMessage | CryptoError::NotForThisDevice => {
                self.drop_used_offer(channel, author, message, &decoded)?;
                self.note_elsewhere(channel, kind, &position(message, now), &decoded)?;
                Incoming::NotForThisDevice
            }
            // A message to that earlier installation, from a peer without a key here.
            CryptoError::UnknownContact if matches!(decoded, Envelope::Direct(_)) => {
                self.note_elsewhere(channel, kind, &position(message, now), &decoded)?;
                Incoming::Unreadable(error)
            }
            CryptoError::NoReservedKey => Incoming::NotForThisDevice,
            // These are our problems, not a property of the message.
            CryptoError::Pending | CryptoError::Corrupt(_) | CryptoError::Library(_) => {
                return Err(error.into());
            }
            error => Incoming::Unreadable(error),
        })
    }

    /// Another installation of this account accepted the offer of the peer, so its
    /// keys are used: this device can no longer accept it.
    fn drop_used_offer(
        &mut self,
        channel: &Id,
        author: &Id,
        message: &Id,
        envelope: &Envelope,
    ) -> Result<()> {
        let accepted = author == &self.me && matches!(envelope, Envelope::Acceptance { .. });
        let used = self
            .offer_of_peer(channel)?
            .filter(|offer| accepted && offer.message < *message);
        match used {
            Some(offer) => self.decline_offer(channel, &offer.message),
            None => Ok(()),
        }
    }

    fn note_elsewhere(
        &mut self,
        channel: &Id,
        kind: &Kind,
        message: &Id,
        envelope: &Envelope,
    ) -> Result<()> {
        let mut stored = self.load_or_new(channel, kind)?;
        // After an agreed end, only an acceptance can start the encryption again.
        let late = stored.ended && !matches!(envelope, Envelope::Acceptance { .. });
        let known = stored
            .elsewhere
            .as_ref()
            .is_some_and(|elsewhere| elsewhere.message >= *message);
        if late || known || stored.state.privacy() != Privacy::Clear {
            return Ok(());
        }
        stored.elsewhere = Some(Elsewhere {
            message: message.clone(),
            allowed: false,
        });
        self.commit(|batch| put_conversation(batch, channel, &stored))
    }

    /// Finds a message of this device that came back in the history before
    /// [`Secure::delivered`] was called.
    fn is_own(
        &mut self,
        message: &Id,
        envelope: &[u8],
        now: u64,
    ) -> Result<Option<Option<LogicalId>>> {
        let hash: [u8; 32] = Sha256::digest(envelope).into();
        let entries = self.database.run(|db| Ok(db.scan(OUTGOING)?))?;
        for entry in entries {
            let outgoing: Outgoing = from_json(&entry?.value)?;
            if outgoing.hash == hash {
                return self.delivered(&outgoing.nonce, message, now).map(Some);
            }
        }
        Ok(None)
    }

    fn receive_new(
        &mut self,
        channel: &Id,
        mut stored: StoredConversation,
        author: &Id,
        message: &Id,
        envelope: &[u8],
        now: u64,
    ) -> Result<Incoming> {
        let (from, place) = (stoat_id(author)?, stoat_id(channel)?);
        let mut incoming = None;
        let me = self.me.clone();
        let database = SharedDatabase::clone(&self.database);
        let read = read_key(channel, author, envelope);
        let received = transact(
            &mut self.engine,
            &self.database,
            |engine| engine.receive(&from, &place, envelope, now),
            |received, batch| {
                if !matches!(received, Received::Offer { .. }) {
                    batch.put(READ, &read, &[]);
                }
                let (content, identity) = match received {
                    Received::Offer { .. } => return Ok(()),
                    Received::Accepted { identity, .. } => {
                        // The acceptance can arrive before the answer of the server
                        // about our offer.
                        if stored.own_offer.as_ref().is_some_and(|o| !o.published) {
                            stored.notice(Event::OfferPublished(message.clone()));
                        }
                        // A genuine acceptance proves that the peer encrypts, even if our
                        // offer expired here since (I3).
                        stored.notice(Event::EncryptedReceived);
                        stored.before = None;
                        stored.notice(Event::AcceptanceReceived);
                        stored.own_offer = None;
                        stored.ended = false;
                        stored.track(message, now);
                        incoming = Some(Incoming::Accepted {
                            identity: identity.clone(),
                        });
                        return put_conversation(batch, channel, &stored);
                    }
                    Received::Direct(DirectReceived { content, identity }) => (content, identity),
                    Received::Group(GroupReceived {
                        content, identity, ..
                    }) => (content, identity),
                };
                let key = message_key(channel, author, content.logical_id);
                // The same message can come twice, with other ciphertexts.
                if database.run(|db| Ok(db.get(MESSAGES, &key)?.is_some()))? {
                    incoming = Some(Incoming::AlreadyKnown);
                    return Ok(());
                }
                apply_content(&mut stored, content, author == &me, now);
                stored.track(message, now);
                put_conversation(batch, channel, &stored)?;
                // The identity document is large, and it is stored elsewhere.
                let mut content = content.clone();
                if !matches!(content.body, Body::Acceptance { .. }) {
                    content.identity_update = None;
                }
                let new = StoredMessage {
                    stoat_id: Some(message.clone()),
                    content: content.encode_padded()?,
                };
                put_message(batch, channel, &key, &new)?;
                incoming = Some(Incoming::Message {
                    message: Box::new(SecureMessage {
                        stoat_id: new.stoat_id,
                        content,
                    }),
                    identity: identity.clone(),
                    other_members: false,
                });
                Ok(())
            },
        )?;
        if let Received::Offer { info, offer } = received {
            let known = Offered {
                info,
                offer,
                message,
                author,
            };
            return self.receive_offer(channel, stored, known, now);
        }
        self.refresh(channel, now)?;
        let mut incoming = incoming.ok_or(SecureError::Damaged)?;
        if let (Received::Group(group), Incoming::Message { other_members, .. }) =
            (&received, &mut incoming)
        {
            *other_members = !self.same_members(channel, &group.roster_hash)?;
        }
        Ok(incoming)
    }

    fn same_members(&self, channel: &Id, theirs: &[u8; 32]) -> Result<bool> {
        let stored = self.load(channel)?.ok_or(SecureError::Damaged)?;
        let members = stored.group.members.iter().map(stoat_id);
        let members = members.collect::<Result<Vec<_>>>()?;
        match self.engine.roster_hash(&members) {
            Ok(ours) => Ok(&ours == theirs),
            // The user did not confirm somebody yet, so there is nothing to compare.
            Err(CryptoError::MissingMember(_)) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    fn receive_offer(
        &mut self,
        channel: &Id,
        mut stored: StoredConversation,
        offered: Offered<'_>,
        now: u64,
    ) -> Result<Incoming> {
        let Offered {
            info,
            offer,
            message,
            author,
        } = offered;
        let is_group = stored.kind == Kind::Group;
        if info.group != is_group {
            return Ok(Incoming::Unreadable(CryptoError::Context("offer type")));
        }
        if author == &self.me {
            return self.use_own_offer(channel, &info, &offer, now);
        }
        let new = StoredOffer {
            message: message.clone(),
            author: author.clone(),
            device: info.device.get(),
            expires_ms: info.expires_ms,
            offer: offer.encode(),
        };
        stored.track(message, now);
        let key = match is_group {
            true => group_offer_key(channel, author, new.device),
            false => private_offer_key(channel),
        };
        if is_group {
            let known = self.read::<StoredOffer>(OFFERS, &key)?;
            if known.is_some_and(|known| known.message >= *message) {
                return Ok(Incoming::AlreadyKnown);
            }
            stored.group.activated.insert(author.clone());
        } else {
            // The history can show an offer again, after the user declined it.
            if stored
                .last_offer
                .as_ref()
                .is_some_and(|last| last >= message)
            {
                return Ok(Incoming::AlreadyKnown);
            }
            stored.last_offer = Some(position(message, now));
        }
        if info.identity == IdentityStatus::KeyChanged {
            stored.notice(Event::IdentityChanged);
            self.key_changed(author, &offer.identity, |batch| {
                put_offer(batch, channel, &key, &new)?;
                put_conversation(batch, channel, &stored)
            })?;
            return Ok(Incoming::KeyChanged {
                user: author.clone(),
            });
        }
        if !info.usable {
            self.commit(|batch| put_conversation(batch, channel, &stored))?;
            self.refresh(channel, now)?;
            return Ok(Incoming::AlreadyKnown);
        }
        if !is_group {
            stored.notice(Event::OfferReceived(message.clone()));
            self.settle(channel, stored, now, |batch| {
                put_offer(batch, channel, &private_offer_key(channel), &new)
            })?;
            return Ok(Incoming::Offer {
                identity: info.identity,
            });
        }
        let confirmed = stored
            .group
            .confirmed
            .get(author)
            .is_some_and(|devices| devices.contains(&new.device));
        self.commit(|batch| {
            put_offer(batch, channel, &key, &new)?;
            put_conversation(batch, channel, &stored)
        })?;
        // The user already knows this device, so this is a renewal.
        if confirmed {
            self.use_group_offer(channel, &key, &new, now)?;
        }
        self.refresh(channel, now)?;
        Ok(Incoming::GroupOffer {
            author: author.clone(),
        })
    }

    /// Another device of this account has keys for this one in each of its offers.
    fn use_own_offer(
        &mut self,
        channel: &Id,
        info: &OfferInfo,
        offer: &SignedOffer,
        now: u64,
    ) -> Result<Incoming> {
        if info.device == self.device_id()? {
            return Ok(Incoming::OwnMessage(None));
        }
        let (me, place) = (stoat_id(&self.me)?, stoat_id(channel)?);
        transact(
            &mut self.engine,
            &self.database,
            |engine| engine.use_offer(&me, &place, offer, now),
            |_, _| Ok(()),
        )?;
        Ok(Incoming::OwnDevice)
    }
}

/// The same envelope in another place is another message, and it is refused.
fn read_key(channel: &Id, author: &Id, envelope: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in [channel.as_str(), author.as_str()] {
        hash.update(part);
        hash.update([0]);
    }
    hash.update(envelope);
    hash.finalize().into()
}

struct Offered<'a> {
    info: OfferInfo,
    offer: SignedOffer,
    message: &'a Id,
    author: &'a Id,
}

/// What a decrypted message changes in its conversation.
fn apply_content(stored: &mut StoredConversation, content: &Content, from_me: bool, now: u64) {
    if !stored.ended {
        stored.notice(Event::EncryptedReceived);
        stored.before = None;
        if !from_me && stored.kind != Kind::Group && stored.state == State::NeedsRekey {
            // The peer has a session with us.
            stored.notice(Event::AcceptanceReceived);
        }
    }
    match content.body {
        // The messages can arrive in another order than the one of their authors.
        Body::TimerChange(timer) if content.sent_ms >= stored.timer_ms => {
            stored.timer_s = timer;
            stored.timer_ms = content.sent_ms.min(now);
        }
        Body::EndEncryption { .. } if from_me => stored.notice(Event::EndRequestedByUser),
        Body::EndEncryption { .. } => stored.notice(Event::EndReceived),
        _ => {}
    }
    if stored.state == State::Plain {
        stored.set_ended();
    }
}
