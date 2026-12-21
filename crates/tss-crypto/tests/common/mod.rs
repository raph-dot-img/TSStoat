//! Devices that keep their records in memory, as a store would.
#![allow(clippy::unwrap_used, clippy::panic, dead_code)]

use std::collections::BTreeMap;
use std::convert::Infallible;

use tss_crypto::wire::{AccountId, Body, DeviceId, Envelope, SignedOffer, StoatId};
use tss_crypto::{
    Change, CryptoError, DirectReceived, Draft, Engine, GroupMember, GroupReceived, IdentityStatus,
    OfferScope, Received, Record, SealedOutbound, Staged, TransactError,
};
use zeroize::Zeroizing;

pub const NOW: u64 = 1_798_000_000_000;
pub const DAY: u64 = 86_400_000;

pub fn id(text: &str) -> StoatId {
    text.parse().unwrap()
}

/// A valid Stoat ID for a short name.
pub fn user(name: &str) -> StoatId {
    id(&format!("{:0>26}", name.to_uppercase()))
}

pub fn channel() -> StoatId {
    user("CHANNEL")
}

pub fn text(text: &str) -> Draft {
    Draft::new(Body::Text(text.to_owned()))
}

pub struct TestDevice {
    pub user: StoatId,
    pub engine: Engine,
    pub store: BTreeMap<(&'static str, Vec<u8>), Zeroizing<Vec<u8>>>,
    pub now: u64,
}

impl TestDevice {
    pub fn new(name: &str) -> Self {
        Self::new_at(name, NOW)
    }

    pub fn new_at(name: &str, now: u64) -> Self {
        let account = AccountId {
            instance: "stoat.test".parse().unwrap(),
            user: user(name),
        };
        let (engine, changes) = Engine::create(&account, now).unwrap();
        Self::from_first_save(engine, &changes)
    }

    pub fn from_first_save(mut engine: Engine, changes: &[Change]) -> Self {
        engine.commit();
        let mut device = Self {
            user: engine.own_identity().unwrap().account.user,
            engine,
            store: BTreeMap::new(),
            now: NOW,
        };
        device.save(changes);
        device
    }

    pub fn save(&mut self, changes: &[Change]) {
        for change in changes {
            let key = (change.space, change.key.clone());
            match &change.value {
                Some(value) => self.store.insert(key, value.clone()),
                None => self.store.remove(&key),
            };
        }
    }

    pub fn run<T>(
        &mut self,
        operation: impl FnOnce(&mut Engine) -> Result<Staged<T>, CryptoError>,
    ) -> Result<T, CryptoError> {
        let store = &mut self.store;
        self.engine
            .transact(operation, |_, changes| {
                for change in changes {
                    let key = (change.space, change.key.clone());
                    match &change.value {
                        Some(value) => store.insert(key, value.clone()),
                        None => store.remove(&key),
                    };
                }
                Ok::<_, Infallible>(())
            })
            .map_err(|error| match error {
                TransactError::Crypto(error) => error,
                TransactError::Storage(never) => match never {},
            })
    }

    /// The application stops, then starts again with what it saved.
    pub fn restart(&mut self) {
        let records = self.store.iter().map(|((space, key), value)| Record {
            space: (*space).to_owned(),
            key: key.clone(),
            value: value.clone(),
        });
        self.engine = Engine::open(records.collect::<Vec<_>>()).unwrap();
    }

    /// Loses the sessions, as after a damaged vault.
    pub fn lose_sessions(&mut self) {
        self.store
            .retain(|(space, _), _| *space != "signal_session");
        self.restart();
    }

    pub fn id(&self) -> DeviceId {
        self.engine.device_id().unwrap()
    }

    pub fn offer_to(&mut self, recipient: &StoatId) -> Vec<u8> {
        let scope = OfferScope::Direct {
            recipient: recipient.clone(),
        };
        let now = self.now;
        self.run(|e| e.create_offer(&scope, &channel(), now))
            .unwrap()
            .envelope
    }

    pub fn group_offer(&mut self, members: &[StoatId]) -> Vec<u8> {
        let scope = OfferScope::Group {
            members: members.to_vec(),
        };
        let now = self.now;
        self.run(|e| e.create_offer(&scope, &channel(), now))
            .unwrap()
            .envelope
    }

    pub fn accept(&mut self, from: &StoatId, envelope: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let (offer, now) = (signed_offer(envelope), self.now);
        self.run(|e| e.accept_offer(from, &channel(), &offer, now))
            .map(|sealed| sealed.envelope)
    }

    pub fn use_offer(
        &mut self,
        from: &StoatId,
        envelope: &[u8],
    ) -> Result<IdentityStatus, CryptoError> {
        let (offer, now) = (signed_offer(envelope), self.now);
        self.run(|e| e.use_offer(from, &channel(), &offer, now))
    }

    pub fn seal(&mut self, to: &StoatId, draft: &Draft) -> Result<SealedOutbound, CryptoError> {
        let now = self.now;
        self.run(|e| e.encrypt_direct(to, &channel(), draft, now))
    }

    pub fn send(&mut self, to: &StoatId, message: &str) -> Vec<u8> {
        self.seal(to, &text(message)).unwrap().envelope
    }

    pub fn receive(&mut self, from: &StoatId, envelope: &[u8]) -> Result<Received, CryptoError> {
        let now = self.now;
        self.run(|e| e.receive(from, &channel(), envelope, now))
    }

    pub fn direct(
        &mut self,
        from: &StoatId,
        envelope: &[u8],
    ) -> Result<DirectReceived, CryptoError> {
        match self.receive(from, envelope)? {
            Received::Direct(direct) => Ok(direct),
            other => panic!("not a private message: {other:?}"),
        }
    }

    pub fn read(&mut self, from: &StoatId, envelope: &[u8]) -> Result<String, CryptoError> {
        self.direct(from, envelope)
            .map(|d| text_of(&d.content.body))
    }

    pub fn group_send(
        &mut self,
        members: &[GroupMember],
        message: &str,
    ) -> Result<SealedOutbound, CryptoError> {
        let now = self.now;
        self.run(|e| e.encrypt_group(&channel(), members, &text(message), now))
    }

    pub fn group_receive(
        &mut self,
        from: &StoatId,
        envelope: &[u8],
    ) -> Result<GroupReceived, CryptoError> {
        match self.receive(from, envelope)? {
            Received::Group(group) => Ok(group),
            other => panic!("not a group message: {other:?}"),
        }
    }

    pub fn group_read(&mut self, from: &StoatId, envelope: &[u8]) -> Result<String, CryptoError> {
        let received = self.group_receive(from, envelope)?;
        Ok(text_of(&received.content.body))
    }
}

pub fn text_of(body: &Body) -> String {
    match body {
        Body::Text(text) => text.to_string(),
        other => panic!("not a text: {}", other.kind()),
    }
}

pub fn signed_offer(envelope: &[u8]) -> SignedOffer {
    match Envelope::decode(envelope).unwrap() {
        Envelope::Offer(offer) => offer,
        _ => panic!("not an offer"),
    }
}

/// Two people with an encrypted conversation.
pub fn pair() -> (TestDevice, TestDevice) {
    let (mut alice, mut bob) = (TestDevice::new("ALICE"), TestDevice::new("BOB"));
    connect(&mut alice, &mut bob);
    (alice, bob)
}

/// `from` makes an offer and `to` accepts it.
pub fn connect(from: &mut TestDevice, to: &mut TestDevice) {
    let offer = from.offer_to(&to.user);
    let acceptance = to.accept(&from.user, &offer).unwrap();
    let received = from.receive(&to.user, &acceptance).unwrap();
    assert!(matches!(received, Received::Accepted { .. }));
}

/// The members with all their devices, as the user confirms them.
pub fn members(devices: &[&TestDevice]) -> Vec<GroupMember> {
    devices
        .iter()
        .map(|d| GroupMember {
            user: d.user.clone(),
            devices: d
                .engine
                .own_identity()
                .unwrap()
                .devices
                .iter()
                .map(|d| d.id)
                .collect(),
        })
        .collect()
}
