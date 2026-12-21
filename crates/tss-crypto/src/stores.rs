//! The storage traits of libsignal, on top of a [`Tx`].

use async_trait::async_trait;
use libsignal_protocol::{
    Direction, GenericSignedPreKey as _, IdentityChange, IdentityKey, IdentityKeyPair,
    IdentityKeyStore, KyberPreKeyId, KyberPreKeyRecord, KyberPreKeyStore, PreKeyId, PreKeyRecord,
    PreKeyStore, ProtocolAddress, PublicKey, SenderKeyRecord, SenderKeyStore, SessionRecord,
    SessionStore, SignalProtocolError, SignedPreKeyId, SignedPreKeyRecord, SignedPreKeyStore,
};
use tss_wire::{AccountAddress, DeviceId};
use uuid::Uuid;

use crate::error::{CryptoError, Result};
use crate::identity::{Account, pinned};
use crate::records::{Tx, space};

type SignalResult<T> = std::result::Result<T, SignalProtocolError>;

/// One device of one account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Address {
    pub account: AccountAddress,
    pub device: DeviceId,
}

impl Address {
    pub(crate) fn key(self) -> Vec<u8> {
        [&self.account.0[..], &[self.device.get()]].concat()
    }

    pub(crate) fn to_signal(self) -> Result<ProtocolAddress> {
        // A UUID is a service ID, so libsignal binds the addresses (ADR 0011).
        let name = Uuid::from_bytes(self.account.0).to_string();
        let device = libsignal_protocol::DeviceId::new(self.device.get())
            .map_err(|_| CryptoError::Library("device ID"))?;
        Ok(ProtocolAddress::new(name, device))
    }

    fn from_signal(address: &ProtocolAddress) -> SignalResult<Self> {
        let invalid = || SignalProtocolError::InvalidArgument("address".into());
        Ok(Self {
            account: AccountAddress(
                *Uuid::parse_str(address.name())
                    .map_err(|_| invalid())?
                    .as_bytes(),
            ),
            device: u32::from(address.device_id())
                .try_into()
                .map_err(|_| invalid())?,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trust {
    /// Only the stored identity of the account.
    Pinned,
    /// Any identity. The caller MUST then compare it with the stored one.
    CheckedByCaller,
}

#[derive(Clone, Copy)]
pub(crate) struct Stores<'t, 'r> {
    pub tx: &'t Tx<'r>,
    pub trust: Trust,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct StoredKyber {
    #[prost(bytes = "vec", tag = "1")]
    pub record: Vec<u8>,
    #[prost(bool, tag = "2")]
    pub last_resort: bool,
}

fn corrupt<E>(_: E) -> SignalProtocolError {
    SignalProtocolError::InvalidState("store", "damaged record".into())
}

fn sender_key_id(sender: &ProtocolAddress, distribution: Uuid) -> SignalResult<Vec<u8>> {
    let mut key = Address::from_signal(sender)?.key();
    key.extend_from_slice(distribution.as_bytes());
    Ok(key)
}

#[async_trait(?Send)]
impl IdentityKeyStore for Stores<'_, '_> {
    async fn get_identity_key_pair(&self) -> SignalResult<IdentityKeyPair> {
        Account::load(self.tx)
            .and_then(|a| a.identity_pair())
            .map_err(corrupt)
    }

    async fn get_local_registration_id(&self) -> SignalResult<u32> {
        Account::load(self.tx)
            .map(|a| a.registration_id)
            .map_err(corrupt)
    }

    async fn save_identity(
        &mut self,
        _: &ProtocolAddress,
        _: &IdentityKey,
    ) -> SignalResult<IdentityChange> {
        // The engine stores identities itself, with their signed document.
        Ok(IdentityChange::NewOrUnchanged)
    }

    async fn is_trusted_identity(
        &self,
        address: &ProtocolAddress,
        identity: &IdentityKey,
        _: Direction,
    ) -> SignalResult<bool> {
        if self.trust == Trust::CheckedByCaller {
            return Ok(true);
        }
        Ok(self.get_identity(address).await?.as_ref() == Some(identity))
    }

    async fn get_identity(&self, address: &ProtocolAddress) -> SignalResult<Option<IdentityKey>> {
        let account = Address::from_signal(address)?.account;
        pinned(self.tx, account)
            .map_err(corrupt)?
            .map(|(_, document)| IdentityKey::decode(&document.signal_identity))
            .transpose()
    }
}

#[async_trait(?Send)]
impl PreKeyStore for Stores<'_, '_> {
    async fn get_pre_key(&self, id: PreKeyId) -> SignalResult<PreKeyRecord> {
        let bytes = self
            .tx
            .get(space::PREKEY, &u32::from(id).to_be_bytes())
            .ok_or(SignalProtocolError::InvalidPreKeyId)?;
        PreKeyRecord::deserialize(&bytes)
    }

    async fn save_pre_key(&mut self, id: PreKeyId, record: &PreKeyRecord) -> SignalResult<()> {
        self.tx.put(
            space::PREKEY,
            &u32::from(id).to_be_bytes(),
            record.serialize()?,
        );
        Ok(())
    }

    async fn remove_pre_key(&mut self, id: PreKeyId) -> SignalResult<()> {
        self.tx.delete(space::PREKEY, &u32::from(id).to_be_bytes());
        Ok(())
    }
}

#[async_trait(?Send)]
impl SignedPreKeyStore for Stores<'_, '_> {
    async fn get_signed_pre_key(&self, id: SignedPreKeyId) -> SignalResult<SignedPreKeyRecord> {
        let bytes = self
            .tx
            .get(space::SIGNED_PREKEY, &u32::from(id).to_be_bytes())
            .ok_or(SignalProtocolError::InvalidSignedPreKeyId)?;
        SignedPreKeyRecord::deserialize(&bytes)
    }

    async fn save_signed_pre_key(
        &mut self,
        id: SignedPreKeyId,
        record: &SignedPreKeyRecord,
    ) -> SignalResult<()> {
        self.tx.put(
            space::SIGNED_PREKEY,
            &u32::from(id).to_be_bytes(),
            record.serialize()?,
        );
        Ok(())
    }
}

impl Stores<'_, '_> {
    fn kyber(&self, id: KyberPreKeyId) -> SignalResult<StoredKyber> {
        self.tx
            .get_message(space::KYBER_PREKEY, &u32::from(id).to_be_bytes())
            .map_err(corrupt)?
            .ok_or(SignalProtocolError::InvalidKyberPreKeyId)
    }
}

#[async_trait(?Send)]
impl KyberPreKeyStore for Stores<'_, '_> {
    async fn get_kyber_pre_key(&self, id: KyberPreKeyId) -> SignalResult<KyberPreKeyRecord> {
        KyberPreKeyRecord::deserialize(&self.kyber(id)?.record)
    }

    /// Saves a one-time key. The engine saves the last-resort key itself.
    async fn save_kyber_pre_key(
        &mut self,
        id: KyberPreKeyId,
        record: &KyberPreKeyRecord,
    ) -> SignalResult<()> {
        let stored = StoredKyber {
            record: record.serialize()?,
            last_resort: false,
        };
        self.tx
            .put_message(space::KYBER_PREKEY, &u32::from(id).to_be_bytes(), &stored);
        Ok(())
    }

    async fn mark_kyber_pre_key_used(
        &mut self,
        id: KyberPreKeyId,
        signed_id: SignedPreKeyId,
        base_key: &PublicKey,
    ) -> SignalResult<()> {
        let key = u32::from(id).to_be_bytes();
        if !self.kyber(id)?.last_resort {
            self.tx.delete(space::KYBER_PREKEY, &key);
            return Ok(());
        }
        let seen = [
            &key[..],
            &u32::from(signed_id).to_be_bytes(),
            &base_key.serialize(),
        ]
        .concat();
        if self.tx.get(space::KYBER_SEEN, &seen).is_some() {
            return Err(SignalProtocolError::DuplicatedMessage(0, 0));
        }
        self.tx.put(space::KYBER_SEEN, &seen, vec![1]);
        Ok(())
    }
}

#[async_trait(?Send)]
impl SessionStore for Stores<'_, '_> {
    async fn load_session(&self, address: &ProtocolAddress) -> SignalResult<Option<SessionRecord>> {
        self.tx
            .get(space::SESSION, &Address::from_signal(address)?.key())
            .map(|bytes| SessionRecord::deserialize(&bytes))
            .transpose()
    }

    async fn store_session(
        &mut self,
        address: &ProtocolAddress,
        record: &SessionRecord,
    ) -> SignalResult<()> {
        self.tx.put(
            space::SESSION,
            &Address::from_signal(address)?.key(),
            record.serialize()?,
        );
        Ok(())
    }
}

#[async_trait(?Send)]
impl SenderKeyStore for Stores<'_, '_> {
    async fn store_sender_key(
        &mut self,
        sender: &ProtocolAddress,
        distribution: Uuid,
        record: &SenderKeyRecord,
    ) -> SignalResult<()> {
        let key = sender_key_id(sender, distribution)?;
        self.tx.put(space::SENDER_KEY, &key, record.serialize()?);
        Ok(())
    }

    async fn load_sender_key(
        &mut self,
        sender: &ProtocolAddress,
        distribution: Uuid,
    ) -> SignalResult<Option<SenderKeyRecord>> {
        self.tx
            .get(space::SENDER_KEY, &sender_key_id(sender, distribution)?)
            .map(|bytes| SenderKeyRecord::deserialize(&bytes))
            .transpose()
    }
}
