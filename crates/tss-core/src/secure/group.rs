use tss_crypto::{Draft, GroupMember, OfferScope};

use super::private::{Sent, seal};
use super::*;

/// A member with the devices that the user must confirm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub user: Id,
    pub devices: BTreeSet<DeviceId>,
}

/// What the interface shows about the members of a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupStatus {
    pub privacy: Privacy,
    /// Members who did not publish an offer yet. Until everybody did, the group is
    /// in clear text, and later a new member blocks it.
    pub missing: Vec<Id>,
    /// All the other members who published an offer, to show in the confirmation.
    pub members: Vec<Member>,
    /// Members with something that the user did not confirm yet.
    pub unconfirmed: Vec<Id>,
    /// Members whose identity key changed.
    pub changed_keys: Vec<Id>,
}

impl Secure {
    /// Stores the member list that the server gives. Call it before the messages of
    /// the group, and at each change. A new member blocks an encrypted group.
    pub fn set_members(
        &mut self,
        channel: &Id,
        members: &BTreeSet<Id>,
        now: u64,
    ) -> Result<GroupStatus> {
        let mut stored = self.load_or_new(channel, &Kind::Group)?;
        stored.group.members = members.iter().filter(|m| **m != self.me).cloned().collect();
        // A member who comes back needs a new confirmation.
        stored
            .group
            .confirmed
            .retain(|user, _| members.contains(user));
        if self.has_changed_key(&stored, None)? {
            stored.notice(Event::IdentityChanged);
        }
        self.commit(|batch| put_conversation(batch, channel, &stored))?;
        self.refresh(channel, now)?;
        self.group_status(channel)
    }

    pub fn group_status(&self, channel: &Id) -> Result<GroupStatus> {
        let stored = self.load(channel)?.ok_or(SecureError::NoOffer)?;
        stored.require_group()?;
        let mut status = GroupStatus {
            privacy: self.privacy_of(&stored)?,
            missing: Vec::new(),
            members: Vec::new(),
            unconfirmed: self.unconfirmed(&stored)?,
            changed_keys: Vec::new(),
        };
        let offers = self.offers(channel)?;
        for user in &stored.group.members {
            if self.proposed_key(user)?.is_some() {
                status.changed_keys.push(user.clone());
            }
            if stored.group.activated.contains(user) {
                status.members.push(Member {
                    user: user.clone(),
                    devices: self.devices_of(user, &offers)?,
                });
            } else {
                status.missing.push(user.clone());
            }
        }
        Ok(status)
    }

    /// The devices of a contact: the stored identity document, or a newer one with
    /// the same key in an offer.
    fn devices_of(
        &self,
        user: &Id,
        offers: &[(Vec<u8>, StoredOffer)],
    ) -> Result<BTreeSet<DeviceId>> {
        let known = self.engine.contact(&stoat_id(user)?)?;
        let key = known.as_ref().map(|document| document.signal_identity);
        let mut newest = known;
        for (_, offer) in offers.iter().filter(|(_, offer)| &offer.author == user) {
            let document = document_of(offer)?;
            if key.is_some_and(|key| key != document.signal_identity) {
                continue;
            }
            if newest.as_ref().is_none_or(|n| n.counter < document.counter) {
                newest = Some(document);
            }
        }
        Ok(newest
            .map(|document| document.devices.iter().map(|d| d.id).collect())
            .unwrap_or_default())
    }

    /// The members that block an encrypted group.
    pub(super) fn unconfirmed(&self, stored: &StoredConversation) -> Result<Vec<Id>> {
        let mut unconfirmed = Vec::new();
        for user in &stored.group.members {
            let known = self.engine.contact(&stoat_id(user)?)?;
            let confirmed = stored.group.confirmed.get(user);
            let complete = matches!((&known, confirmed), (Some(known), Some(confirmed))
                if known.devices.iter().all(|d| confirmed.contains(&d.id.get())));
            if !complete {
                unconfirmed.push(user.clone());
            }
        }
        Ok(unconfirmed)
    }

    /// The user activates the encryption of a group, or renews its sessions. The
    /// group is encrypted when every member did it.
    pub fn offer_group(&mut self, click: &Click<'_>) -> Result<Item> {
        let stored = self.load(click.channel)?.ok_or(SecureError::NoOffer)?;
        stored.require_group()?;
        let members = stored.group.members.iter().map(stoat_id);
        let members = members.collect::<Result<_>>()?;
        self.offer(click, stored, &OfferScope::Group { members })
    }

    /// The user confirms the members `seen`, with their devices. This makes the
    /// sessions with their offers. Nothing is sent.
    pub fn confirm_members(
        &mut self,
        channel: &Id,
        seen: &[Member],
        now: u64,
    ) -> Result<GroupStatus> {
        let status = self.group_status(channel)?;
        let same = status.members.len() == seen.len()
            && status.members.iter().all(|member| seen.contains(member));
        if !same || !status.changed_keys.is_empty() {
            return Err(SecureError::Outdated);
        }
        for (key, offer) in self.offers(channel)? {
            self.use_group_offer(channel, &key, &offer, now)?;
        }
        let mut stored = self.load(channel)?.ok_or(SecureError::Damaged)?;
        stored.group.confirmed = seen
            .iter()
            .map(|m| (m.user.clone(), m.devices.iter().map(|d| d.get()).collect()))
            .collect();
        self.commit(|batch| put_conversation(batch, channel, &stored))?;
        self.refresh(channel, now)?;
        self.group_status(channel)
    }

    /// Makes a session with a confirmed member, and deletes the offer. After a crash
    /// or a replay, the offer was already used: that is not a problem.
    pub(super) fn use_group_offer(
        &mut self,
        channel: &Id,
        key: &[u8],
        offer: &StoredOffer,
        now: u64,
    ) -> Result<()> {
        let signed = decode_offer(offer)?;
        let (author, place) = (stoat_id(&offer.author)?, stoat_id(channel)?);
        let result = transact(
            &mut self.engine,
            &self.database,
            |engine| engine.use_offer(&author, &place, &signed, now),
            |_, batch| {
                batch.delete(OFFERS, key);
                Ok(())
            },
        );
        match result {
            Ok(_) => Ok(()),
            Err(SecureError::Crypto(
                CryptoError::OfferUsed | CryptoError::OfferExpired | CryptoError::UnknownDevice,
            )) => self.commit(|batch| {
                batch.delete(OFFERS, key);
                Ok(())
            }),
            Err(error) => Err(error),
        }
    }

    /// Encrypts a message for a group. See [`Secure::send_private`].
    pub fn send_group(
        &mut self,
        click: &Click<'_>,
        seen: Privacy,
        draft: Draft,
        files: Vec<FileSlot>,
    ) -> Result<Sent> {
        let mut stored = self.load(click.channel)?.ok_or(NotAllowed)?;
        stored.require_group()?;
        if seen != Privacy::Encrypted || self.privacy_of(&stored)? != Privacy::Encrypted {
            return Err(NotAllowed.into());
        }
        let draft = self.prepare(click, &mut stored, draft)?;
        let members = confirmed_members(&stored)?;
        let channel = stoat_id(click.channel)?;
        let result = seal(
            &mut self.engine,
            &self.database,
            &self.me,
            click,
            &draft,
            files,
            &stored,
            |engine| engine.encrypt_group(&channel, &members, &draft, click.now),
        );
        if let Err(SecureError::Crypto(CryptoError::MissingMember(_))) = &result {
            self.session_lost(click.channel)?;
        }
        result
    }

    /// A group changes its state when the last member is ready. This depends only on
    /// what is stored, so it can run again after a crash.
    pub(super) fn refresh(&mut self, channel: &Id, now: u64) -> Result<()> {
        let Some(mut stored) = self.load(channel)? else {
            return Ok(());
        };
        if stored.kind != Kind::Group {
            return Ok(());
        }
        // The member with the changed key can leave before the decision of the user.
        if stored.state == State::KeyChanged && !self.has_changed_key(&stored, None)? {
            stored.key_decided(Event::NewKeyRefused, None);
            self.commit(|batch| put_conversation(batch, channel, &stored))?;
        }
        let group = &stored.group;
        if group.members.is_empty() {
            return Ok(());
        }
        let event = match stored.state {
            State::OfferSent { .. } if group.members.is_subset(&group.activated) => {
                Event::AcceptanceReceived
            }
            State::NeedsRekey if self.unconfirmed(&stored)?.is_empty() => {
                for user in &group.members {
                    if self.engine.ready_devices(&stoat_id(user)?, now)?.is_empty() {
                        return Ok(());
                    }
                }
                Event::OfferAccepted
            }
            _ => return Ok(()),
        };
        stored.apply(event)?;
        stored.start_period();
        self.commit(|batch| put_conversation(batch, channel, &stored))
    }
}

pub(super) fn confirmed_members(stored: &StoredConversation) -> Result<Vec<GroupMember>> {
    let mut members = Vec::new();
    for user in &stored.group.members {
        let confirmed = stored.group.confirmed.get(user).ok_or(NotAllowed)?;
        members.push(GroupMember {
            user: stoat_id(user)?,
            devices: confirmed
                .iter()
                .map(|id| u32::from(*id).try_into())
                .collect::<std::result::Result<_, _>>()?,
        });
    }
    Ok(members)
}
