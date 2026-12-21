//! Phase 0 prototype: PQXDH, the post-quantum (triple) ratchet and Sender Keys,
//! driven through the public API of libsignal v0.110.0 only.
//!
//! Run it with `cargo run -p tss-crypto --example signal_prototype`.

#![forbid(unsafe_code)]

use std::error::Error;
use std::time::SystemTime;

use futures_executor::block_on;
use libsignal_protocol::{
    CiphertextMessage, DeviceId, GenericSignedPreKey, IdentityKeyPair, IdentityKeyStore,
    InMemSignalProtocolStore, KeyPair, KyberPreKeyRecord, KyberPreKeyStore, PreKeyBundle,
    PreKeyRecord, PreKeySignalMessage, PreKeyStore, ProtocolAddress, SessionStore,
    SessionUsabilityRequirements, SignalMessage, SignalProtocolError, SignedPreKeyRecord,
    SignedPreKeyStore, Timestamp, create_sender_key_distribution_message, group_decrypt,
    group_encrypt, kem, message_decrypt, message_encrypt, process_prekey_bundle,
    process_sender_key_distribution_message,
};
use rand::{TryRngCore as _, rngs::OsRng};
use uuid::Uuid;

type Fallible<T> = Result<T, Box<dyn Error>>;

struct Party {
    address: ProtocolAddress,
    store: InMemSignalProtocolStore,
}

impl Party {
    fn new() -> Fallible<Self> {
        let mut rng = OsRng.unwrap_err();
        // A service-id shaped name makes libsignal bind both addresses into the MAC.
        let address = ProtocolAddress::new(Uuid::new_v4().to_string(), DeviceId::new(1)?);
        let identity = IdentityKeyPair::generate(&mut rng);
        let store = InMemSignalProtocolStore::new(identity, 1)?;
        Ok(Self { address, store })
    }

    async fn bundle(&mut self) -> Fallible<PreKeyBundle> {
        let mut rng = OsRng.unwrap_err();
        let identity = self.store.get_identity_key_pair().await?;
        let one_time = KeyPair::generate(&mut rng);
        let signed = KeyPair::generate(&mut rng);
        let signed_sig = identity
            .private_key()
            .calculate_signature(&signed.public_key.serialize(), &mut rng)?;
        let kyber =
            KyberPreKeyRecord::generate(kem::KeyType::Kyber1024, 1.into(), identity.private_key())?;
        let bundle = PreKeyBundle::new(
            1,
            self.address.device_id(),
            Some((1.into(), one_time.public_key)),
            1.into(),
            signed.public_key,
            signed_sig.to_vec(),
            1.into(),
            kyber.public_key()?,
            kyber.signature()?,
            *identity.identity_key(),
        )?;
        self.store
            .save_pre_key(1.into(), &PreKeyRecord::new(1.into(), &one_time))
            .await?;
        self.store
            .save_signed_pre_key(
                1.into(),
                &SignedPreKeyRecord::new(
                    1.into(),
                    Timestamp::from_epoch_millis(0),
                    &signed,
                    &signed_sig,
                ),
            )
            .await?;
        self.store.save_kyber_pre_key(1.into(), &kyber).await?;
        Ok(bundle)
    }

    async fn encrypt(&mut self, to: &ProtocolAddress, text: &[u8]) -> Fallible<CiphertextMessage> {
        Ok(message_encrypt(
            text,
            to,
            &self.address,
            &mut self.store.session_store,
            &mut self.store.identity_store,
            SystemTime::now(),
            &mut OsRng.unwrap_err(),
        )
        .await?)
    }

    async fn decrypt(
        &mut self,
        from: &ProtocolAddress,
        message: &CiphertextMessage,
    ) -> Result<Vec<u8>, SignalProtocolError> {
        message_decrypt(
            message,
            from,
            &self.address,
            &mut self.store.session_store,
            &mut self.store.identity_store,
            &mut self.store.pre_key_store,
            &self.store.signed_pre_key_store,
            &mut self.store.kyber_pre_key_store,
            &mut OsRng.unwrap_err(),
        )
        .await
    }

    async fn pq_state(&self, peer: &ProtocolAddress) -> Fallible<Vec<u8>> {
        let record = self
            .store
            .load_session(peer)
            .await?
            .ok_or("missing session")?;
        let required =
            SessionUsabilityRequirements::EstablishedWithPqxdh | SessionUsabilityRequirements::Spqr;
        if !record.has_usable_sender_chain(SystemTime::now(), required)? {
            return Err("session is not PQXDH + SPQR".into());
        }
        Ok(record.current_pq_state().ok_or("no PQ state")?.clone())
    }
}

fn ensure(condition: bool, what: &str) -> Fallible<()> {
    if condition {
        println!("ok   {what}");
        Ok(())
    } else {
        Err(format!("FAILED: {what}").into())
    }
}

async fn run() -> Fallible<()> {
    let mut alice = Party::new()?;
    let mut bob = Party::new()?;
    let (alice_addr, bob_addr) = (alice.address.clone(), bob.address.clone());

    // PQXDH, initiated by Bob from Alice's bundle, as in SPEC 7.2.
    let bundle = alice.bundle().await?;
    process_prekey_bundle(
        &alice_addr,
        &bob_addr,
        &mut bob.store.session_store,
        &mut bob.store.identity_store,
        &bundle,
        SystemTime::now(),
        &mut OsRng.unwrap_err(),
    )
    .await?;
    let first = bob.encrypt(&alice_addr, b"accept").await?;
    let CiphertextMessage::PreKeySignalMessage(prekey) = &first else {
        return Err("first message is not a PreKeySignalMessage".into());
    };
    ensure(
        prekey.kyber_pre_key_id().is_some()
            && prekey.kyber_ciphertext().is_some_and(|c| c.len() == 1569),
        "PQXDH: the first message carries a Kyber-1024 ciphertext",
    )?;
    println!(
        "     PreKeySignalMessage: {} bytes",
        prekey.serialized().len()
    );
    let parsed =
        CiphertextMessage::PreKeySignalMessage(PreKeySignalMessage::try_from(prekey.serialized())?);
    ensure(
        alice.decrypt(&bob_addr, &parsed).await? == b"accept",
        "PQXDH: Alice decrypts the acceptance",
    )?;
    ensure(
        alice.store.get_pre_key(1.into()).await.is_err(),
        "PQXDH: the one-time prekey is consumed",
    )?;

    // Post-quantum ratchet.
    let before = alice.pq_state(&bob_addr).await?;
    let mut sizes = Vec::new();
    for round in 0..60u32 {
        let text = format!("ping {round}");
        let m = alice.encrypt(&bob_addr, text.as_bytes()).await?;
        let CiphertextMessage::SignalMessage(signal) = &m else {
            return Err("expected a SignalMessage".into());
        };
        if signal.pq_ratchet().is_empty() {
            return Err("a message has no SPQR payload".into());
        }
        sizes.push(signal.serialized().len());
        let m = CiphertextMessage::SignalMessage(SignalMessage::try_from(signal.serialized())?);
        if bob.decrypt(&alice_addr, &m).await? != text.as_bytes() {
            return Err("wrong plaintext".into());
        }
        let m = bob.encrypt(&alice_addr, b"pong").await?;
        alice.decrypt(&bob_addr, &m).await?;
    }
    ensure(
        before != alice.pq_state(&bob_addr).await?,
        "SPQR: present in every message, and its state advances",
    )?;
    println!(
        "     SignalMessage for a 7-byte text: {:?}..{:?} bytes",
        sizes.iter().min(),
        sizes.iter().max()
    );

    // Out of order and replay.
    let m1 = alice.encrypt(&bob_addr, b"one").await?;
    let m2 = alice.encrypt(&bob_addr, b"two").await?;
    ensure(
        bob.decrypt(&alice_addr, &m2).await? == b"two"
            && bob.decrypt(&alice_addr, &m1).await? == b"one",
        "ratchet: out-of-order messages decrypt",
    )?;
    ensure(
        matches!(
            bob.decrypt(&alice_addr, &m1).await,
            Err(SignalProtocolError::DuplicatedMessage(..))
        ),
        "ratchet: a replay is refused as a duplicate",
    )?;

    // Sender Keys.
    let distribution = Uuid::new_v4();
    let mut rng = OsRng.unwrap_err();
    let skdm = create_sender_key_distribution_message(
        &alice_addr,
        distribution,
        &mut alice.store,
        &mut rng,
    )
    .await?;
    // The distribution message travels through the pairwise session.
    let wrapped = alice.encrypt(&bob_addr, skdm.serialized()).await?;
    let skdm = bob.decrypt(&alice_addr, &wrapped).await?;
    process_sender_key_distribution_message(
        &alice_addr,
        &skdm.as_slice().try_into()?,
        &mut bob.store,
    )
    .await?;
    let m = group_encrypt(
        &mut alice.store,
        &alice_addr,
        distribution,
        b"group",
        &mut rng,
    )
    .await?;
    println!(
        "     SenderKeyMessage for 5 bytes: {} bytes",
        m.serialized().len()
    );
    ensure(
        group_decrypt(m.serialized(), &mut bob.store, &alice_addr).await? == b"group",
        "Sender Keys: Bob decrypts a group message",
    )?;
    ensure(
        group_decrypt(m.serialized(), &mut bob.store, &alice_addr)
            .await
            .is_err(),
        "Sender Keys: a replay is refused",
    )?;
    Ok(())
}

fn main() -> Fallible<()> {
    block_on(run())?;
    println!("PROTOTYPE: PASS");
    Ok(())
}
