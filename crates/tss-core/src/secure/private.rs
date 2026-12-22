use tss_crypto::{Draft, OfferScope, SealedOutbound};
use tss_wire::limits::{DIRECT_OFFER_MS, GROUP_OFFER_MS};
use tss_wire::{NOTICE_MESSAGE, NOTICE_OFFER};

use super::*;

/// A sealed message in the outbox.
#[derive(Debug)]
pub struct Sent {
    pub item: Item,
    /// The new record of the history.
    pub message: SecureMessage,
    /// Devices that cannot read the message, because they have no session.
    pub missing_devices: Vec<(Id, DeviceId)>,
}

impl Secure {
    /// The user proposes encryption in a private conversation, renews a session, or
    /// adds this device. The state changes when Stoat has the offer.
    pub fn offer_private(&mut self, click: &Click<'_>, peer: &Id) -> Result<Item> {
        let kind = Kind::Private { peer: peer.clone() };
        let stored = self.load_or_new(click.channel, &kind)?;
        if stored.own_offer.is_some() || matches!(stored.state, State::OfferReceived { .. }) {
            return Err(NotAllowed.into());
        }
        let recipient = stoat_id(peer)?;
        self.offer(click, stored, &OfferScope::Direct { recipient })
    }

    pub(super) fn offer(
        &mut self,
        click: &Click<'_>,
        mut stored: StoredConversation,
        scope: &OfferScope,
    ) -> Result<Item> {
        if stored.state == State::KeyChanged {
            return Err(NotAllowed.into());
        }
        let lifetime = match scope {
            OfferScope::Direct { .. } => DIRECT_OFFER_MS,
            OfferScope::Group { .. } => GROUP_OFFER_MS,
        };
        let channel = stoat_id(click.channel)?;
        let mut made = None;
        transact(
            &mut self.engine,
            &self.database,
            |engine| engine.create_offer(scope, &channel, click.now),
            |offer, batch| {
                let item = new_item(click, &offer.envelope, NOTICE_OFFER, Vec::new())?;
                stored.own_offer = Some(OwnOffer {
                    id: offer.id,
                    nonce: item.nonce.clone(),
                    published: false,
                    expires_ms: click.now.saturating_add(lifetime),
                });
                put_outgoing(batch, &item, &offer.envelope, Sealed::Offer)?;
                put_conversation(batch, click.channel, &stored)?;
                made = Some(item);
                Ok(())
            },
        )?;
        made.ok_or(SecureError::Damaged)
    }

    /// The user cancels the offer of this device. If Stoat already has the message,
    /// the caller can delete it, but an acceptance no longer works.
    pub fn cancel_offer(&mut self, channel: &Id, now: u64) -> Result<()> {
        let mut stored = self.load(channel)?.ok_or(SecureError::NoOffer)?;
        let offer = stored.own_offer.take().ok_or(SecureError::NoOffer)?;
        if matches!(stored.state, State::OfferSent { .. }) {
            stored.apply(Event::OfferDropped)?;
        }
        let item = match self.database.run(|db| outbox::load(db, &offer.nonce)) {
            Ok(item) => Some(item),
            Err(OutboxError::Missing) => None,
            Err(error) => return Err(error.into()),
        };
        self.save_and_cancel(channel, &stored, Some(&offer), |batch| {
            if let Some(item) = &item {
                item.remove(batch);
            }
            batch.delete(OUTGOING, offer.nonce.as_str().as_bytes());
            Ok(())
        })?;
        self.refresh(channel, now)
    }

    /// The offer of the peer that the user can accept or decline.
    pub(super) fn offer_of_peer(&self, channel: &Id) -> Result<Option<StoredOffer>> {
        self.read(OFFERS, &private_offer_key(channel))
    }

    fn seen_offer(&self, channel: &Id, seen: &Id) -> Result<StoredOffer> {
        self.offer_of_peer(channel)?
            .filter(|offer| &offer.message == seen)
            .ok_or(SecureError::NoOffer)
    }

    /// The user accepts the offer in the Stoat message `seen`. The conversation is
    /// encrypted from now on.
    pub fn accept_offer(&mut self, click: &Click<'_>, seen: &Id) -> Result<Item> {
        let mut stored = self.load(click.channel)?.ok_or(SecureError::NoOffer)?;
        stored.require_kind(click.kind)?;
        let offer = self.seen_offer(click.channel, seen)?;
        let peer = stoat_id(stored.peer()?)?;
        stored.apply(Event::OfferAccepted)?;
        stored.ended = false;
        let signed = decode_offer(&offer)?;
        let channel = stoat_id(click.channel)?;
        let mut made = None;
        let result = transact(
            &mut self.engine,
            &self.database,
            |engine| engine.accept_offer(&peer, &channel, &signed, click.now),
            |sealed, batch| {
                let item = new_item(click, &sealed.envelope, NOTICE_MESSAGE, Vec::new())?;
                put_outgoing(batch, &item, &sealed.envelope, Sealed::Acceptance)?;
                batch.delete(OFFERS, &private_offer_key(click.channel));
                put_conversation(batch, click.channel, &stored)?;
                made = Some(item);
                Ok(())
            },
        );
        if let Err(SecureError::Crypto(CryptoError::KeyChanged(proposed))) = &result {
            self.key_changed(&offer.author, proposed, |_| Ok(()))?;
        }
        result?;
        made.ok_or(SecureError::Damaged)
    }

    /// The user declines the offer in the Stoat message `seen`. Nothing is sent.
    pub fn decline_offer(&mut self, channel: &Id, seen: &Id) -> Result<()> {
        let mut stored = self.load(channel)?.ok_or(SecureError::NoOffer)?;
        self.seen_offer(channel, seen)?;
        if matches!(stored.state, State::OfferReceived { .. }) {
            stored.apply(Event::OfferDropped)?;
        }
        self.commit(|batch| {
            batch.delete(OFFERS, &private_offer_key(channel));
            put_conversation(batch, channel, &stored)
        })
    }

    /// Encrypts a message in a private conversation. `seen` is what the interface
    /// showed when the user pressed "send". `files` are the encrypted files that
    /// `draft` describes.
    pub fn send_private(
        &mut self,
        click: &Click<'_>,
        seen: Privacy,
        draft: Draft,
        files: Vec<FileSlot>,
    ) -> Result<Sent> {
        if matches!(draft.body, Body::EndEncryption { .. }) {
            return Err(NotAllowed.into());
        }
        let stored = self.load(click.channel)?.ok_or(NotAllowed)?;
        self.seal_private(click, seen, stored, draft, files)
    }

    /// The user asks to end the encryption, or confirms the request of the peer. The
    /// message is itself encrypted.
    pub fn end_encryption(&mut self, click: &Click<'_>) -> Result<Sent> {
        let mut stored = self.load(click.channel)?.ok_or(NotAllowed)?;
        let confirm = matches!(
            stored.state,
            State::Encrypted {
                end: Some(Side::Peer)
            }
        );
        let seen = stored.state.privacy();
        if seen != Privacy::Encrypted {
            return Err(NotAllowed.into());
        }
        stored.apply(Event::EndRequestedByUser)?;
        if stored.state == State::Plain {
            stored.set_ended();
        }
        let draft = Draft::new(Body::EndEncryption { confirm });
        self.seal_private(click, seen, stored, draft, Vec::new())
    }

    fn seal_private(
        &mut self,
        click: &Click<'_>,
        seen: Privacy,
        mut stored: StoredConversation,
        draft: Draft,
        files: Vec<FileSlot>,
    ) -> Result<Sent> {
        stored.require_kind(click.kind)?;
        let peer = stored.peer()?.clone();
        // An accepted end is already in `stored`, so the check uses the database.
        if seen != Privacy::Encrypted || self.privacy(click.channel)? != Privacy::Encrypted {
            return Err(NotAllowed.into());
        }
        let draft = self.prepare(click, &mut stored, draft)?;
        let (recipient, channel) = (stoat_id(&peer)?, stoat_id(click.channel)?);
        let result = seal(
            &mut self.engine,
            &self.database,
            &self.me,
            click,
            &draft,
            files,
            &stored,
            |engine| engine.encrypt_direct(&recipient, &channel, &draft, click.now),
        );
        if let Err(SecureError::Crypto(CryptoError::NoSession)) = &result {
            self.session_lost(click.channel)?;
        }
        result
    }

    /// The user sends again a message that is certainly not on Stoat. The peer may no
    /// longer have the key of the first encryption, so there is a new one.
    pub fn seal_again(&mut self, nonce: &Nonce, now: u64) -> Result<()> {
        let item = self.database.run(|db| outbox::load(db, nonce))?;
        let record = nonce.as_str().as_bytes();
        let outgoing = self.read::<Outgoing>(OUTGOING, record)?;
        let Some(Outgoing {
            what: Sealed::Message { key },
            ..
        }) = &outgoing
        else {
            // An offer and an acceptance have their own keys.
            return Ok(());
        };
        let message = self.read::<StoredMessage>(MESSAGES, key)?;
        let content = open_message(&message.ok_or(SecureError::Damaged)?)?.content;
        let stored = self.load(&item.channel)?.ok_or(NotAllowed)?;
        if self.privacy_of(&stored)? != Privacy::Encrypted {
            return Err(NotAllowed.into());
        }
        let draft = Draft::again(&content);
        let channel = stoat_id(&item.channel)?;
        let (peer, members) = match &stored.kind {
            Kind::Private { peer } => (Some(stoat_id(peer)?), Vec::new()),
            Kind::Group => (None, super::group::confirmed_members(&stored)?),
        };
        let result = transact(
            &mut self.engine,
            &self.database,
            |engine| match &peer {
                Some(peer) => engine.encrypt_direct(peer, &channel, &draft, now),
                None => engine.encrypt_group(&channel, &members, &draft, now),
            },
            |sealed, batch| {
                let item = item.clone().sealed_again(sealed.envelope.clone());
                let what = Sealed::Message { key: key.clone() };
                put_outgoing(batch, &item, &sealed.envelope, what)
            },
        );
        if let Err(SecureError::Crypto(CryptoError::NoSession | CryptoError::MissingMember(_))) =
            &result
        {
            self.session_lost(&item.channel)?;
        }
        result.map(|_| ())
    }

    /// No device can read us. Nothing is sent until a new key exchange.
    pub(super) fn session_lost(&mut self, channel: &Id) -> Result<()> {
        let mut stored = self.load(channel)?.ok_or(SecureError::Damaged)?;
        stored.notice(Event::NoUsableSession);
        self.commit(|batch| put_conversation(batch, channel, &stored))
    }

    /// Applies the timer of the conversation, and checks an edit.
    pub(super) fn prepare(
        &self,
        click: &Click<'_>,
        stored: &mut StoredConversation,
        mut draft: Draft,
    ) -> Result<Draft> {
        match &draft.body {
            Body::Text(_) => draft.timer_s = stored.timer_s,
            Body::Edit { target, .. } => {
                let key = message_key(click.channel, &self.me, *target);
                let target = self.read::<StoredMessage>(MESSAGES, &key)?;
                let target = target.ok_or(SecureError::NotEditable)?;
                if !matches!(open_message(&target)?.content.body, Body::Text(_)) {
                    return Err(SecureError::NotEditable);
                }
                draft.timer_s = stored.timer_s;
            }
            Body::TimerChange(timer) => {
                stored.timer_s = *timer;
                stored.timer_ms = click.now;
            }
            _ => {}
        }
        Ok(draft)
    }
}

/// Encrypts a message, and saves in one batch the new keys, the message, the
/// conversation and the outbox item (I8).
#[allow(clippy::too_many_arguments)]
pub(super) fn seal(
    engine: &mut Engine,
    database: &SharedDatabase,
    me: &Id,
    click: &Click<'_>,
    draft: &Draft,
    files: Vec<FileSlot>,
    stored: &StoredConversation,
    encrypt: impl FnOnce(&mut Engine) -> std::result::Result<Staged<SealedOutbound>, CryptoError>,
) -> Result<Sent> {
    let sender = engine.own_identity()?;
    let sender_device = engine.device_id()?;
    let mut made = None;
    let sealed = transact(engine, database, encrypt, |sealed, batch| {
        let item = new_item(click, &sealed.envelope, NOTICE_MESSAGE, files)?;
        let content = Content {
            logical_id: sealed.logical_id,
            sender: sender.account,
            sender_device,
            channel: stoat_id(click.channel)?,
            sent_ms: click.now,
            reply_to: draft.reply_to,
            timer_s: draft.timer_s,
            attachments: draft.attachments.clone(),
            identity_update: None,
            identity_counter: sender.counter,
            known_counter: 0,
            roster_hash: None,
            body: draft.body.clone(),
        };
        let message = StoredMessage {
            stoat_id: None,
            content: content.encode_padded()?,
        };
        let shown = SecureMessage {
            stoat_id: None,
            content,
        };
        let key = message_key(click.channel, me, sealed.logical_id);
        put_message(batch, click.channel, &key, &message)?;
        put_outgoing(batch, &item, &sealed.envelope, Sealed::Message { key })?;
        put_conversation(batch, click.channel, stored)?;
        made = Some((item, shown));
        Ok(())
    })?;
    let (item, message) = made.ok_or(SecureError::Damaged)?;
    Ok(Sent {
        item,
        message,
        missing_devices: sealed
            .missing_devices
            .iter()
            .map(|(user, device)| Ok((local_id(user)?, *device)))
            .collect::<Result<_>>()?,
    })
}

fn new_item(
    click: &Click<'_>,
    envelope: &[u8],
    notice: &str,
    files: Vec<FileSlot>,
) -> Result<Item> {
    Ok(Item::sealed(
        click.channel.clone(),
        envelope.to_vec(),
        notice,
        files,
        click.after.cloned(),
        click.action,
    )?
    .replacing(click.replaces.cloned()))
}
