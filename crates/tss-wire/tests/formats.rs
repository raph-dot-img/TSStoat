//! Fixed vectors, strict decoding and hostile input for every format.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use proptest::prelude::*;
use tss_wire::*;
use zeroize::Zeroizing;

fn account(user: &str) -> AccountId {
    AccountId {
        instance: "api.stoat.chat".parse().unwrap(),
        user: user.parse().unwrap(),
    }
}

fn device(id: u32) -> DeviceId {
    id.try_into().unwrap()
}

fn identity() -> SignedIdentity {
    SignedIdentity {
        document: document().encode(),
        signature: "untrusted comment: test\nAAAA\ntrusted comment: test\n".into(),
        minisign_key: [2; 42],
    }
}

fn document() -> IdentityDocument {
    IdentityDocument {
        account: account("01HALICE"),
        signal_identity: [5; 33],
        minisign_key: [2; 42],
        minisign_key_signature: [3; 64],
        devices: vec![
            Device {
                id: device(1),
                registration_id: 77,
                added_ms: 1_700_000_000_000,
            },
            Device {
                id: device(127),
                registration_id: 16_380,
                added_ms: 1_700_000_000_001,
            },
        ],
        counter: 9,
        created_ms: 1_700_000_000_002,
    }
}

fn kyber(id: u32) -> KyberPreKey {
    KyberPreKey {
        id,
        public_key: vec![8; 1_569],
        signature: [4; 64],
    }
}

fn offer(group: bool) -> Offer {
    Offer {
        id: [6; 16],
        instance: "api.stoat.chat".parse().unwrap(),
        channel: "01HCHANNEL".parse().unwrap(),
        recipient: (!group).then(|| "01HBOB".parse().unwrap()),
        created_ms: 1_700_000_000_000,
        expires_ms: 1_700_604_800_000,
        device: device(1),
        signed_prekey: SignedPreKey {
            id: 1,
            public_key: [5; 33],
            signature: [4; 64],
        },
        reserved: vec![
            ReservedPreKeys {
                user: "01HBOB".parse().unwrap(),
                device: group.then(|| device(3)),
                prekey_id: 2,
                prekey: [5; 33],
                kyber: kyber(3),
            },
            ReservedPreKeys {
                user: "01HBOB".parse().unwrap(),
                device: Some(device(4)),
                prekey_id: 5,
                prekey: [5; 33],
                kyber: kyber(6),
            },
        ],
        last_resort: group.then(|| kyber(7)),
    }
}

fn sealed(pairwise: usize, group: bool) -> Sealed {
    Sealed {
        sender_device: device(1),
        pairwise: (1..=pairwise)
            .map(|i| DeviceCiphertext {
                account: AccountAddress([7; 16]),
                device: device(i as u32),
                prekey: i == 1,
                ciphertext: vec![i as u8; 20],
            })
            .collect(),
        group: group.then(|| vec![9; 30]),
    }
}

fn content(body: Body) -> Content {
    Content {
        logical_id: LogicalId([1; 16]),
        sender: account("01HALICE"),
        sender_device: device(1),
        channel: "01HCHANNEL".parse().unwrap(),
        sent_ms: 1_700_000_000_000,
        reply_to: None,
        timer_s: 0,
        attachments: vec![],
        identity_update: None,
        identity_counter: 5,
        known_counter: 4,
        roster_hash: None,
        body,
    }
}

fn attachment() -> Attachment {
    Attachment {
        remote_name: "00ff.bin".into(),
        name: "photo é.png".into(),
        media_type: "image/png".into(),
        age_identity: Zeroizing::new("AGE-SECRET-KEY-PQ-1TEST".into()),
        ciphertext_sha256: [9; 32],
        ciphertext_size: 3_000,
        plaintext_size: 1_000,
    }
}

fn bodies() -> Vec<Content> {
    let target = LogicalId([2; 16]);
    let emoji = "👍".to_owned();
    let mut with_file = content(Body::Text(String::new()));
    with_file.attachments = vec![attachment()];
    with_file.reply_to = Some(target);
    with_file.timer_s = 3_600;
    with_file.known_counter = 0;
    with_file.roster_hash = Some([3; 32]);
    let mut acceptance = content(Body::Acceptance {
        offer_id: [6; 16],
        offer_hash: [7; 32],
    });
    acceptance.identity_update = Some(identity());
    vec![
        content(Body::Text("Salut".into())),
        with_file,
        content(Body::Edit {
            target,
            text: "Re".into(),
        }),
        content(Body::Reaction {
            target,
            emoji: emoji.clone(),
        }),
        content(Body::ReactionRemoval { target, emoji }),
        content(Body::GroupKey(Zeroizing::new(vec![1; 80]))),
        content(Body::TimerChange(60)),
        content(Body::EndEncryption { confirm: true }),
        acceptance,
    ]
}

fn archive(link: bool) -> AccountArchive {
    AccountArchive {
        created_ms: 1_700_000_000_000,
        signal_identity_pair: Zeroizing::new(vec![1; 69]),
        minisign_secret: Zeroizing::new(vec![2; 158]),
        identity: identity(),
        app_data: Zeroizing::new(b"data".to_vec()),
        link: link.then(|| LinkInfo {
            new_device: device(3),
            offer: vec![1, 2, 3],
        }),
    }
}

fn signed_offer(group: bool) -> SignedOffer {
    SignedOffer {
        offer: offer(group).encode(),
        signature: [4; 64],
        identity: identity(),
    }
}

fn envelopes() -> Vec<Envelope> {
    vec![
        Envelope::Offer(signed_offer(false)),
        Envelope::Acceptance {
            offer_id: [6; 16],
            sealed: sealed(1, false),
        },
        Envelope::Direct(sealed(2, false)),
        Envelope::Group(sealed(2, true)),
        Envelope::Group(sealed(0, true)),
    ]
}

/// Compares `bytes` with the stored vector. A difference breaks compatibility
/// with released versions, so never update a vector of a released format.
fn check_vector(name: &str, bytes: &[u8]) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(format!("{name}.hex"));
    let hex = data_encoding::HEXLOWER.encode(bytes);
    if std::env::var_os("TSS_WRITE_VECTORS").is_some() {
        std::fs::write(&path, format!("{hex}\n")).unwrap();
    }
    let expected = std::fs::read_to_string(&path).unwrap();
    assert_eq!(hex, expected.trim_end(), "vector {name}");
}

#[test]
fn fixed_vectors_and_round_trips() {
    check_vector("identity_document", &document().encode());
    assert_eq!(
        IdentityDocument::decode(&document().encode()).unwrap(),
        document()
    );
    check_vector("signed_identity", &identity().encode());
    assert_eq!(
        SignedIdentity::decode(&identity().encode()).unwrap(),
        identity()
    );
    for (name, group) in [("offer_direct", false), ("offer_group", true)] {
        let bytes = offer(group).encode();
        check_vector(name, &bytes);
        assert_eq!(Offer::decode(&bytes).unwrap(), offer(group));
    }
    assert_eq!(
        SignedOffer::decode(&signed_offer(true).encode()).unwrap(),
        signed_offer(true)
    );
    for (i, envelope) in envelopes().iter().enumerate() {
        let bytes = envelope.encode().unwrap();
        check_vector(&format!("envelope_{i}"), &bytes);
        assert_eq!(&Envelope::decode(&bytes).unwrap(), envelope);
    }
    for (i, content) in bodies().iter().enumerate() {
        let bytes = content.encode_padded().unwrap();
        check_vector(&format!("content_{i}_{}", content.body.kind()), &bytes);
        assert_eq!(&Content::decode_padded(&bytes).unwrap(), content);
    }
    for (name, link) in [("archive_backup", false), ("archive_link", true)] {
        let bytes = archive(link).encode().unwrap();
        check_vector(name, &bytes);
        assert_eq!(AccountArchive::decode(&bytes).unwrap(), archive(link));
        let signed = SignedArchive {
            payload: bytes,
            signature: "sig".into(),
            minisign_key: [2; 42],
        };
        let bytes = signed.encode().unwrap();
        assert_eq!(SignedArchive::decode(&bytes).unwrap(), signed);
    }
}

#[test]
fn fixed_account_address_and_signed_messages() {
    let address = account("01HALICE").address().0;
    check_vector("account_address", &address);
    assert_eq!((address[6] >> 4, address[8] >> 6), (8, 2));
    assert_ne!(address, account("01HBOB").address().0);
    // The length prefix separates two pairs whose concatenation is the same.
    let id = |instance: &str, user: &str| AccountId {
        instance: instance.parse().unwrap(),
        user: user.parse().unwrap(),
    };
    assert_ne!(id("ab", "c").address(), id("a", "bc").address());
    check_vector(
        "minisign_key_message",
        &signing::minisign_key_message(&account("01HALICE"), &[2; 42]),
    );
    assert_eq!(signing::message("ctx", b"data"), b"ctx\0data");
}

#[test]
fn refuses_other_versions() {
    for version in [0u8, 2, 255] {
        let mut bytes = envelopes()[2].encode().unwrap();
        bytes[0] = version;
        assert_eq!(
            Envelope::decode(&bytes),
            Err(WireError::UnsupportedVersion(version))
        );
        // Even if the rest is unknown.
        assert_eq!(
            Envelope::decode(&[version, 0xff]),
            Err(WireError::UnsupportedVersion(version))
        );
    }
}

#[test]
fn refuses_non_canonical_encodings() {
    let doc = document().encode();
    // Unknown field 100, then a repeated `counter`, then an explicit default.
    for extra in [&[0xa0, 0x06, 0x01][..], &[0x38, 0x09], &[0x40, 0x00]] {
        let bytes = [&doc, extra].concat();
        assert_eq!(
            IdentityDocument::decode(&bytes),
            Err(WireError::NotCanonical)
        );
    }
    assert_eq!(
        IdentityDocument::decode(&doc[..doc.len() - 1]),
        Err(WireError::Malformed)
    );
    let envelope = envelopes()[2].encode().unwrap();
    let twice = [&envelope[..], &envelope[1..]].concat();
    assert_eq!(Envelope::decode(&twice), Err(WireError::Malformed));
}

#[test]
fn refuses_many_empty_fields_before_decoding() {
    // 2 bytes each: 1,000,000 empty recipients in 2 MB.
    let body = [0x1a, 0x00].repeat(1_000_000);
    let mut bytes = vec![1, 0x1a];
    prost::encoding::encode_varint(body.len() as u64, &mut bytes);
    bytes.extend(body);
    assert_eq!(
        Envelope::decode(&bytes),
        Err(WireError::TooLarge("nested message"))
    );
    assert_eq!(
        Envelope::decode(&vec![1; limits::MAX_ENVELOPE + 1]),
        Err(WireError::TooLarge("envelope"))
    );
}

#[test]
fn refuses_wrong_envelope_shapes() {
    let duplicate = {
        let mut s = sealed(2, false);
        s.pairwise[1].device = s.pairwise[0].device;
        s
    };
    let acceptance = |sealed| Envelope::Acceptance {
        offer_id: [6; 16],
        sealed,
    };
    let mut empty = sealed(1, false);
    empty.pairwise[0].ciphertext.clear();
    for envelope in [
        Envelope::Direct(sealed(0, false)),
        Envelope::Direct(sealed(1, true)),
        Envelope::Direct(duplicate),
        Envelope::Direct(empty),
        Envelope::Group(sealed(0, false)),
        acceptance(sealed(2, false)),
        acceptance(sealed(1, true)),
        Envelope::Offer(SignedOffer {
            offer: vec![],
            signature: [0; 64],
            identity: identity(),
        }),
    ] {
        let bytes = envelope.encode().unwrap();
        assert!(Envelope::decode(&bytes).is_err(), "{envelope:?}");
    }
    assert_eq!(Envelope::decode(&[]), Err(WireError::Empty));
    assert!(Envelope::decode(&[1]).is_err());
    let mut large = sealed(1, false);
    large.pairwise[0].ciphertext = vec![1; limits::MAX_ENVELOPE];
    assert!(Envelope::Direct(large).encode().is_err());
}

#[test]
fn refuses_wrong_offers() {
    let cases: [fn(&mut Offer); 5] = [
        |o| o.last_resort = Some(kyber(7)),
        |o| o.expires_ms = o.created_ms,
        |o| o.expires_ms = o.created_ms + limits::MAX_OFFER_MS + 1,
        |o| o.reserved[1].device = None,
        |o| o.reserved[0].kyber.public_key.truncate(10),
    ];
    for change in cases {
        let mut bad = offer(false);
        change(&mut bad);
        assert!(Offer::decode(&bad.encode()).is_err());
    }
    let mut open_entry = offer(true);
    assert!(Offer::decode(&open_entry.encode()).is_ok());
    open_entry.reserved[0].device = None;
    assert!(Offer::decode(&open_entry.encode()).is_err());
    let mut unsigned = signed_offer(false);
    unsigned.identity.signature.clear();
    assert!(SignedOffer::decode(&unsigned.encode()).is_err());
}

#[test]
fn reserved_prekeys_prefer_the_exact_device() {
    let offer = offer(false);
    let id = |user, dev| {
        offer
            .reserved_for(&account(user), device(dev))
            .map(|r| r.prekey_id)
    };
    assert_eq!(id("01HBOB", 4), Some(5));
    assert_eq!(id("01HBOB", 1), Some(2));
    assert_eq!(id("01HEVE", 4), None);
    let mut elsewhere = account("01HBOB");
    elsewhere.instance = "other.example".parse().unwrap();
    assert_eq!(offer.reserved_for(&elsewhere, device(4)), None);
}

#[test]
fn refuses_wrong_documents() {
    let cases: [fn(&mut IdentityDocument); 4] = [
        |d| d.devices.clear(),
        |d| d.devices[1].id = d.devices[0].id,
        |d| d.devices[0].registration_id = 0,
        |d| d.devices = vec![d.devices[0]; 6],
    ];
    for change in cases {
        let mut bad = document();
        change(&mut bad);
        assert!(IdentityDocument::decode(&bad.encode()).is_err());
    }
}

#[test]
fn refuses_wrong_contents() {
    let text = || content(Body::Text("a".into()));
    let file = |change: fn(&mut Attachment)| {
        let mut c = text();
        c.attachments = vec![attachment()];
        change(&mut c.attachments[0]);
        c
    };
    let mut reaction_with_reply = content(Body::TimerChange(1));
    reaction_with_reply.reply_to = Some(LogicalId([1; 16]));
    let mut long_timer = text();
    long_timer.timer_s = limits::MAX_TIMER_S + 1;
    let mut six_files = text();
    six_files.attachments = vec![attachment(); 6];
    let cases = [
        content(Body::Text(String::new())),
        content(Body::Text("a".repeat(limits::MAX_TEXT + 1))),
        content(Body::Reaction {
            target: LogicalId([1; 16]),
            emoji: String::new(),
        }),
        content(Body::GroupKey(Zeroizing::new(vec![
            1;
            limits::MAX_GROUP_KEY
                + 1
        ]))),
        content(Body::TimerChange(limits::MAX_TIMER_S + 1)),
        content(Body::Acceptance {
            offer_id: [0; 16],
            offer_hash: [0; 32],
        }),
        reaction_with_reply,
        long_timer,
        six_files,
        file(|a| a.name = "../../etc/passwd".into()),
        file(|a| a.name = "a\u{0}b".into()),
        file(|a| a.name = ".".into()),
        file(|a| a.name = "..".into()),
        file(|a| a.remote_name = "a/b".into()),
        file(|a| a.media_type = "a b".into()),
        file(|a| a.plaintext_size = a.ciphertext_size + 1),
        file(|a| a.age_identity.clear()),
    ];
    for (i, bad) in cases.iter().enumerate() {
        assert!(bad.encode_padded().is_err(), "case {i}");
    }
}

#[test]
fn refuses_wrong_ids() {
    for bad in ["", "API.stoat.chat", "a/b", "a b", &"a".repeat(256)] {
        assert!(bad.parse::<Instance>().is_err());
    }
    for bad in ["", "a.b", "é", &"a".repeat(65)] {
        assert!(bad.parse::<StoatId>().is_err());
    }
    for bad in [0, 128, 256, u32::MAX] {
        assert!(DeviceId::try_from(bad).is_err());
    }
    assert_eq!(device(127).get(), 127);
}

#[test]
fn i7_debug_output_has_no_secret() {
    let shown = format!(
        "{:?} {:?} {:?} {:?}",
        bodies(),
        attachment(),
        archive(true),
        SignedArchive {
            payload: Zeroizing::new(b"payload-secret".to_vec()),
            signature: String::new(),
            minisign_key: [0; 42]
        }
    );
    for secret in ["Salut", "AGE-SECRET", "photo", "secret", "[1, 1"] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
    }
}

fn decode_all(bytes: &[u8]) {
    // Whatever decodes must encode to the same bytes.
    if let Ok(v) = Envelope::decode(bytes) {
        assert_eq!(v.encode().unwrap(), bytes);
    }
    if let Ok(v) = Offer::decode(bytes) {
        assert_eq!(v.encode(), bytes);
    }
    if let Ok(v) = IdentityDocument::decode(bytes) {
        assert_eq!(v.encode(), bytes);
    }
    if let Ok(v) = Content::decode_padded(bytes) {
        assert_eq!(v.encode_padded().unwrap().as_slice(), bytes);
    }
    if let Ok(v) = AccountArchive::decode(bytes) {
        assert_eq!(v.encode().unwrap().as_slice(), bytes);
    }
    let _ = SignedArchive::decode(bytes);
    let _ = SignedIdentity::decode(bytes);
    let _ = SignedOffer::decode(bytes);
}

proptest! {
    #[test]
    fn random_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        decode_all(&bytes);
    }

    #[test]
    fn mutated_messages_never_panic(
        which in 0usize..20,
        at in any::<prop::sample::Index>(),
        value in any::<u8>(),
        cut in any::<prop::sample::Index>(),
    ) {
        let mut all: Vec<Vec<u8>> = envelopes().iter().map(|e| e.encode().unwrap()).collect();
        all.extend(bodies().iter().map(|c| c.encode_padded().unwrap().to_vec()));
        all.extend([document().encode(), offer(true).encode(), offer(false).encode()]);
        all.push(archive(true).encode().unwrap().to_vec());
        let mut bytes = all[which % all.len()].clone();
        let at = at.index(bytes.len());
        bytes[at] = value;
        decode_all(&bytes);
        bytes.truncate(cut.index(bytes.len()));
        decode_all(&bytes);
    }

    #[test]
    fn text_round_trip(text in ".{1,300}", reply in any::<Option<[u8; 16]>>()) {
        let mut message = content(Body::Text(text));
        message.reply_to = reply.map(LogicalId);
        let bytes = message.encode_padded().unwrap();
        prop_assert!(bytes.len().is_power_of_two());
        prop_assert_eq!(Content::decode_padded(&bytes).unwrap(), message);
    }

    #[test]
    fn any_text_is_safe_to_read(text in "(.{0,10}\n)?(TSS[0-9]{0,4}:)?.{0,60}") {
        let _ = decode_text(&text);
    }
}
