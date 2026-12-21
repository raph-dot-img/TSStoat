# Research: libsignal, age and minisign

Checked on 2026-12-21 by reading the source of each pinned version, not from memory.

## libsignal

| Item | Value |
|---|---|
| Repository | <https://github.com/signalapp/libsignal> |
| Tag / commit | `v0.110.0` / `8e12b1526f34313ca1d5a59dcea355e47caecde8` (2026-12-18) |
| Licence | AGPL-3.0-only |
| Rust | `rust-version` 1.93.1, `rust-toolchain` 1.98.1 |
| Post-quantum ratchet | `SparsePostQuantumRatchet` tag `v1.7.1` |
| Patches to copy | `boring`, `boring-sys` from `signalapp/boring`, tag `signal-v5.4.0` |
| Tools | Clang, libclang, CMake, protoc |

Public API that TSStoat uses, read in the tag:

- `process_prekey_bundle(remote, local, &mut session_store, &mut identity_store, &bundle, now, &mut rng)`. The **local address** is a parameter. Older examples do not have it.
- `message_encrypt(plaintext, remote, local, &mut session_store, &mut identity_store, now, &mut rng)`.
- `message_decrypt(ciphertext, remote, local, 5 stores, &mut rng)`.
- `create_sender_key_distribution_message`, `process_sender_key_distribution_message`, `group_encrypt`, `group_decrypt`.
- `Fingerprint::new(version, iterations, local_id, local_key, remote_id, remote_key)`.
- `SessionRecord::has_usable_sender_chain(now, SessionUsabilityRequirements)`, with `EstablishedWithPqxdh` and `Spqr`.

Facts that shape the protocol:

1. **PQXDH is mandatory upstream.** `PreKeyBundle::new` requires a Kyber prekey. An X3DH message is refused with "X3DH no longer supported".
2. **The post-quantum ratchet is mandatory upstream.** Both sides start SPQR with `min_version: V1`. TSStoat checks both properties again after each session change.
3. **Address binding needs service IDs.** libsignal authenticates the two addresses of a PreKey message only if both names parse as a service ID (a UUID). With another name it silently omits the check. It also detects the "same account" case only with a service ID. TSStoat therefore derives a UUID for each account.
4. **Store futures are not `Send`** (`#[async_trait(?Send)]`), as the specification expected.
5. The stores are called several times in one operation. Atomicity is the caller's job.
6. `mark_kyber_pre_key_used` must delete a one-time key. For a last-resort key, it must refuse a base key that it has already seen. The in-memory store of libsignal never deletes a Kyber key, so it is not usable in the product.
7. Device IDs go from 1 to 127. A session record keeps 3 archived sessions. A sender key record keeps 5 states. At most 2,000 skipped keys are kept, and a jump of more than 25,000 messages is refused.
8. A session that never got an answer cannot send after 30 days.
9. Identity signatures are XEdDSA on Curve25519. They are **not** post-quantum. A future quantum computer could forge an identity, but it could not read recorded traffic with that alone.
10. libsignal logs addresses and public keys with the `log` crate at `info`, `warn` and `error`. The binary must not route the `libsignal_protocol` target to a log file.

Measured with the prototype: a first message (PreKey) for a 6-byte text is 1,797 bytes. A later message for a 7-byte text is 72 to 105 bytes. A Sender Key message for 5 bytes is 109 bytes.

### Prototype (exit criterion of phase 0)

Command: `cargo run -p tss-crypto --example signal_prototype`

```text
ok   PQXDH: the first message carries a Kyber-1024 ciphertext
     PreKeySignalMessage: 1797 bytes
ok   PQXDH: Alice decrypts the acceptance
ok   PQXDH: the one-time prekey is consumed
ok   SPQR: present in every message, and its state advances
     SignalMessage for a 7-byte text: Some(72)..Some(105) bytes
ok   ratchet: out-of-order messages decrypt
ok   ratchet: a replay is refused as a duplicate
     SenderKeyMessage for 5 bytes: 109 bytes
ok   Sender Keys: Bob decrypts a group message
ok   Sender Keys: a replay is refused
PROTOTYPE: PASS
```

## age

| Item | Value |
|---|---|
| Crate | <https://crates.io/crates/age>, version 0.13.0 (2026-12-01), MSRV 1.87 |
| Repository | <https://github.com/str4d/rage> |
| Advisory | [RUSTSEC-2024-0433](https://rustsec.org/advisories/RUSTSEC-2024-0433.html): plugin names. Fixed since 0.11.1. TSStoat does not enable the `plugin` feature |

- 0.13.0 adds **native post-quantum recipients**: `age::pq::{Identity, Recipient}` (`mlkem768x25519`, X-Wing in HPKE).
- 0.13.0 **deprecates** `age::x25519::Identity::generate` and `age::x25519::Recipient`. The gate `clippy -D warnings` refuses them.
- Decision: use `age::pq`, not X25519. See ADR 0010.
- The Go tool reads this format. Checked with `age` v1.4.0.
- `scrypt::Identity` must get an explicit maximum work factor. If not, a hostile file can cost a lot of memory and time.

## minisign

| Item | Value |
|---|---|
| Crates | <https://crates.io/crates/minisign> 0.11.0 |
| Official tool | <https://github.com/jedisct1/minisign>, tag 2.0.1, built from source for the interoperability tests |
| Advisories | None in [RustSec advisory-db](https://github.com/RustSec/advisory-db) on 2026-12-21 |

What the code does:

- Algorithm tag `SL` is SLH-DSA-SHA2-128s. `Ed` and `ED` are Ed25519. `verify` refuses a key and a signature of different algorithms, but it accepts a pair that is **both** Ed25519. TSStoat checks the tag itself, for keys and for signatures.
- The signed message is `SHA-256(data) || trusted comment`, with the context `minisign`. So the trusted comment is authenticated.
- Signing is hedged, runs twice, compares, then verifies. This protects against faults. It is slow, so it runs on the cryptography thread.
- The crate carries NIST ACVP vectors for key generation, signature and verification.
- Secret keys are erased on drop. `SecretKeyBox` is a plain `String`, so TSStoat stores the raw bytes in a `Zeroizing` buffer instead.
- One crate is enough. `minisign-verify` would add a second implementation of the same check for no gain.
- **Risk:** the SLH-DSA code is new (2026), written for this crate, and has no published audit that I found.

## Not checked

- The comparison of the release key with `https://canevet.eu/assets/clefs/Raphael_CANEVET.minisign2.pub`: the network policy of this environment refuses that host.
