# TSStoat: specification and mission

## 1. Mission

Develop **TSStoat** ("Truly Safe Stoat") from A to Z, in this repository, autonomously.

TSStoat is an unofficial client for Stoat (formerly Revolt). It is a single binary, written in Rust. The user starts the binary. The binary opens a protected local web interface. The interface sends orders. The binary does all the actions: network, cryptography, storage.

TSStoat adds end-to-end encryption (E2EE) with three tools:

- **libsignal** for messages;
- **age** for files, the local vault and backups;
- **minisign** for the signatures of identities, backups and releases.

TSStoat also talks in clear with people who use another Stoat client.

Be ambitious: I want a complete client for daily use, not a demo. Security comes before functions. Functions come before looks.

## 2. Working method

1. Read this file in full. It is the authority.
2. Do phase 0 (section 14) before you write product code.
3. Create `PROGRESS.md`. Record the current phase, the validated criteria with their proof, and the next action. Update it at each commit. Read `SPEC.md` and `PROGRESS.md` again after each resume or compaction.
4. Create a short `CLAUDE.md`: verification commands, traps, decisions that the code does not show.
5. Go phase by phase. Do not start a phase if `cargo xtask verify` fails.
6. Make one local commit per logical unit. Push nothing. Publish nothing.
7. Record each architecture decision in `docs/adr/`.
8. At the end of phases 3, 5, 7 and 11, have the code reviewed by a subagent that did not see it being written. Give it this spec and the diff. Ask only for the deviations that affect security or correctness. Fix them, with a regression test.

### Autonomy

- Do not ask me a question if a reasonable choice exists. Choose, write an ADR, continue.
- If a real API contradicts this spec, the real API wins for technical details. The invariants of section 4 always win.
- If a point is blocked, write it in `docs/BLOCKERS.md` with what you tried. Continue with the rest.
- If an invariant is impossible to hold, disable the function concerned. Never weaken the invariant silently.

### Forbidden during development

- No `todo!()`, `unimplemented!()`, button without effect or fake answer in the delivered code.
- No test deleted, ignored or weakened to get a green result.
- No test against the production instance `stoat.chat`. Do not create any account. Use the simulated server (section 12) or a local self-hosted instance. Reading the public documentation and the source code is permitted.
- No real key, token or password in the repository.
- No "it works" claim without the command and its output.

## 3. Verified facts and points to verify again

These facts date from late 2026. Verify them again in phase 0. Write the result in `docs/research.md`, with the links and the exact versions or commits.

### Stoat

- API: `https://api.stoat.chat`. Events: `wss://events.stoat.chat`. Documentation: `https://developers.stoat.chat`.
- `GET /` at the root of the API gives the configuration of the instance (WebSocket, files, proxy, limits). Use this discovery. Do not hard-code any service URL, except the default API.
- OpenAPI spec: probably `https://stoat.chat/api/openapi.json`. Server code: `github.com/stoatchat/stoatchat`. In case of doubt, the server code is authoritative. Freeze a copy of the spec in the repository.
- User token: `X-Session-Token` header. Login can ask for MFA.
- WebSocket: `version=1`, `json` or `msgpack` format, Ping every 10 to 30 s. Send the token in the `Authenticate` frame, never in the URL.
- Observed limits: 2,000 characters per message, 5 attachments, 20 MB per attachment, 100 members per group. Always read the real limits of the instance.
- Rate limiting: fixed window of 10 s, `X-RateLimit-*` headers, 429 answer with `retry_after` in milliseconds.
- Stoat has no E2EE and no key server. TSStoat must therefore carry the keys in normal messages.
- **The acceptable use policy forbids automated activity of a user account without explicit, manual action by its holder.** This rule shapes the protocol (invariant I9).
- The policy also forbids abusive use of the server's resources. Stay sparing with requests and files.

### libsignal

- Repository: `github.com/signalapp/libsignal`. Crate: `libsignal-protocol`. Licence: AGPL-3.0-only.
- Signal does not support external use. The API changes without notice. Pin an exact tag, and isolate libsignal in a single crate.
- The crate is not a normal crates.io dependency. Use a git dependency with `tag`. Copy the necessary `[patch.crates-io]` sections (BoringSSL). A patch in the upstream workspace does not propagate.
- Build tools: Clang, libclang, CMake, protoc. The tag sets a minimum Rust version: align `rust-toolchain.toml`.
- Expected items: `process_prekey_bundle`, `message_encrypt`, `message_decrypt`, `group_encrypt`, `group_decrypt`, `SenderKeyDistributionMessage`, `Fingerprint`, the store traits, PQXDH with Kyber, and the post-quantum ratchet (SPQR). Read their signatures in the chosen tag. Do not guess them.
- **Probable trap**: the futures of the stores are not `Send`. Put all the cryptography in a dedicated actor, on a thread with a `current_thread` runtime.
- **Probable trap**: libsignal links BoringSSL. A second statically linked libssl (OpenSSL through SQLCipher, libwebrtc) can create symbol conflicts. Add neither OpenSSL nor SQLCipher.

### age and minisign

- `age`: crate by str4d (rage project). Check the latest version, its security advisories, and the state of native post-quantum support. Do not use a fork.
- `minisign`: crate by jedisct1, to sign and verify. `minisign-verify` is enough to verify only.
- **Use minisign 2 with SLH-DSA-SHA2-128s (post-quantum) everywhere**: accounts, backups and releases. Versions observed in December 2026: `minisign` 0.11.0 and `minisign-verify` 0.3.2. These versions are recent: read their code and their security advisories in phase 0.
- Refuse the Ed25519 keys and signatures of minisign. No silent fallback to that algorithm.
- Signatures have the `.minisig2` extension. The official `minisign` tool, 2.0 or later, must verify them. Versions 0.12 and earlier cannot.
- An SLH-DSA signature weighs about 8 KB. It does not fit in a Stoat message: use the long format. Sign outside the asynchronous thread, because it is slower than Ed25519.
- Use these libraries in the process. Do not run external commands.

## 4. Security invariants

These rules have no exception. Each one has at least one test named with its number (for example `i3_never_sends_plaintext_in_encrypted_conversation`).

- **I1. No home-made cryptography.** Compose existing libraries. Write no primitive, no ratchet, no key exchange.
- **I2. Secrets stay in the binary.** The browser never receives a private key, a session state or the Stoat token. Only exception: the passphrase that the user types in the interface.
- **I3. No fallback to clear text.** An encrypted conversation stays encrypted. If encryption fails, sending fails. No code path then sends clear text.
- **I4. The state is always visible.** The interface shows, near the input area, whether the next message leaves encrypted or in clear.
- **I5. A key change blocks sending.** Sending resumes after an explicit confirmation.
- **I6. The Stoat server is hostile.** Validate everything it sends: author, channel, members, order, size, type.
- **I7. Nothing sensitive at rest in clear.** This includes the database, temporary files, logs and error reports.
- **I8. A message key is used only once.** Save the ratchet state before the network send. A retry sends the same ciphertext again, never a new encryption with an old state.
- **I9. A human action precedes each write on Stoat.** Key offer, acceptance, renewal, reaction: each publication starts from a click. The binary can receive, decrypt, reconnect and finish a requested send. It never answers on its own.
- **I10. No telemetry.** The binary contacts only the chosen Stoat instance. Only exception: the manual check for updates.
- **I11. `#![forbid(unsafe_code)]`** in all our crates.
- **I12. Honesty.** The interface and the documentation announce no protection that does not exist.

## 5. Threat model

Write `docs/THREAT_MODEL.md` in phase 1.

**Adversaries covered:**

- the Stoat instance, passive or active (reading, modification, replay, deletion, fake members);
- an observer of the network, even one who stores the traffic for a future quantum attack;
- a malicious website open in the same browser;
- another user of the same machine;
- a thief of the disk, with the machine off or the vault locked;
- a correspondent who sends malformed or hostile data.

**Limits to write clearly, in the documentation and in the help of the interface:**

- Stoat always sees the metadata: who talks to whom, when, approximate size, members of groups.
- First contact is of the TOFU type. An active instance can stand in the middle as long as the people have not compared their safety number through another channel. A minisign signature received through Stoat does not solve this problem alone.
- A compromised machine, a malicious browser extension or a correspondent who copies the messages are not covered.
- Server channels and conversations in clear are not protected.
- The software has had no external audit.

## 6. Architecture

Cargo workspace:

| Crate | Role |
|---|---|
| `tsstoat` | Binary, CLI, life cycle, assembly |
| `tss-core` | Business logic, state machines, outbox, synchronisation |
| `tss-crypto` | Only crate that depends on libsignal, age and minisign |
| `tss-wire` | Versioned Protobuf formats, strict and bounded parsing |
| `tss-store` | Vault and encrypted local database |
| `tss-stoat` | REST, WebSocket and file client for Stoat |
| `tss-web` | Local HTTP server, internal API, embedded files |
| `tss-ui` | Interface in Rust, compiled to WebAssembly |
| `tss-ipc` | Types shared between `tss-web` and `tss-ui` |
| `tss-mock` | Simulated Stoat server, for tests only |
| `xtask` | Build, verification, release |

Default choices. You can change them with a reasoned ADR:

- Asynchronous: `tokio`. Local server: `axum`. HTTP client: `reqwest` with `rustls`, without OpenSSL.
- Interface: **Leptos with client-side rendering (CSR)**. The whole application stays in Rust, without npm in the product. The files are embedded in the binary.
- Database: SQLite (`rusqlite`, bundled version), with application-level encryption of the records.
- Stoat client: in-house code, typed from OpenAPI. First evaluate the community Rust libraries. Keep one only if it is maintained, covers user accounts and passes the dependency audit.
- Errors: `thiserror` in the libraries. No `unwrap()` or `expect()` on external data.

Dependency rule: `tss-crypto` does not know Stoat. `tss-stoat` does not know cryptography. `tss-core` links them.

Make the confidentiality state impossible to confuse in the types. For example, `PlaintextOutbound` and `SealedOutbound` are two distinct types. Only the conversation policy of `tss-core` can produce a `PlaintextOutbound`.

## 7. Cryptographic protocol

Write `docs/PROTOCOL.md` before the code. The document must permit an independent implementation.

### 7.1 Keys of an account

- One **libsignal identity key**, common to the devices of the account. This is Signal's model.
- One **minisign 2 signing key (SLH-DSA)**, specific to the account and created by TSStoat. It is distinct from the maintainer's release key.
- One **device identifier** per installation, with its prekeys and its sessions.

The **identity document** contains: version, host of the instance, Stoat user ID, libsignal identity key, minisign public key, list of devices, increasing counter, date.

- The minisign key signs the document.
- The libsignal identity key signs the minisign public key.
- The link is therefore mutual. The verification of the safety number then covers both keys.
- Refuse a document if the host or the user ID does not match the Stoat author. Refuse a counter that goes down.

Prefix all signed data with a unique context (`TSStoat/v1/identity`, `TSStoat/v1/backup`, etc.). Verify the signature on the received bytes, before you decode them. Do not serialise again to verify.

### 7.2 Key exchange in a private message

Stoat has no key server. The keys therefore travel in the conversation:

1. Alice clicks "Enable encryption". TSStoat publishes an **offer**: identity document and prekey bundle reserved for Bob. The bundle contains a signed prekey, a one-time prekey and a one-time Kyber prekey.
2. The Stoat message contains a sentence that is readable in a normal client. Example: "🔒 I propose an encrypted conversation with TSStoat (unofficial client)." Do not add a link.
3. Bob's TSStoat verifies the offer and shows an "Accept" button.
4. Bob clicks. His client runs PQXDH and publishes the **acceptance** in a `PreKeySignalMessage`. The encrypted content carries his identity document.
5. Alice's client verifies the acceptance, deletes the used prekeys and moves the conversation to encrypted mode.

Rules:

- The offer is bound to the instance, the channel, the recipient and an expiry date (7 days by default).
- If two offers cross, a deterministic rule chooses the offer with the smallest Stoat message ID.
- As long as the acceptance has not arrived, the conversation stays in clear and the interface says so.
- PQXDH and the post-quantum ratchet are mandatory. Refuse a session without them. Write a test that proves that they are active.
- The user can cancel an offer or refuse it.

States: `Plain`, `OfferSent`, `OfferReceived`, `Encrypted`, `KeyChanged`, `NeedsRekey`. Write the complete table of transitions. Test each transition, permitted or forbidden.

### 7.3 Private messages

- Each message is encrypted for each active device of the recipient and for the other devices of the sender.
- The encrypted content carries: version, type, random logical ID, instance, channel, sender, date, body, reply-to, timer, attachments, padding.
- After decryption, compare the instance, the channel and the sender with the real Stoat context. Reject any difference. This blocks the transfer of a message to another channel.
- Pad the content in size steps. Document the steps.
- Minimum types: text, edit, reaction, reaction removal, group control, timer change, end of encryption.
- The replies, mentions and reactions of an encrypted conversation go in the encrypted content, not in the native fields of Stoat.
- An edit replaces the Stoat message with a new self-contained ciphertext. Accept it only if the author is the same. Do not allow the edit of a control message.

### 7.4 Private groups

- Use the Sender Keys of libsignal. Distribute them through the pairwise sessions.
- Activation requires a click from each member. The group bundle contains a one-time prekey and a Kyber prekey for **each known member**. It also contains a last-resort Kyber prekey for a member added later. Detect and refuse the reuse of a base key with the last-resort key.
- Put the distribution messages for all the members in a single attachment. Do not publish one message per member.
- A group becomes encrypted when all its members have activated TSStoat. Show the list of missing members. Before that, it stays in clear. There is no mixed mode in one group.
- The list of members comes from the server, so it is not trustworthy. At each new member or device, block sending until the user confirms.
- Change the Sender Key after a departure, a device change, 7 days or 500 messages. Do the rotation at the next send that the user requests.
- Document that Sender Keys offer less recovery after a compromise than pairwise sessions.

### 7.5 Transport on Stoat

- Short format: `🔒 TSStoat · encrypted message` then `TSS1:<base64url>`. Use it if the whole message fits in the limit of the instance.
- Long format: the same sentence, with an attachment `message.tss`. The offer, the acceptance and the group distribution generally use this format.
- The envelope carries a version, a type and a list of ciphertexts per recipient and device.
- Treat all input as hostile. Set strict bounds for size, number and depth. An unknown version gives "Update TSStoat", without a crash.

### 7.6 Files with age

1. Create a new age X25519 identity for each file.
2. Remove the metadata of images (EXIF, GPS) by default. Permit keeping them through an explicit choice. If the format is not supported, warn before sending.
3. Pad the content, then encrypt it as a stream with age.
4. Send the file under a random name and a generic type.
5. Put in the Signal message: the age identity, the SHA-256 of the ciphertext, the sizes, the real name and the real type.

Never publish the recipient (public key) of this identity, not even in a log. It is part of the secret against a future quantum attack. Verify the SHA-256 before decryption. Take the padding and the age header into account in the 20 MB limit. Show a clear error if the file is too large.

### 7.7 Verification and key change

- Show the libsignal safety number (60 digits) and its QR code. Permit comparison by importing an image of a QR code. The camera is optional.
- States of a contact: `Not verified`, `Verified`, `Key changed`.
- A key change removes the verified state, blocks sending and explains the possible causes. It does not propose "Continue" as the default choice.
- A clear message received in an encrypted conversation carries a red alert.
- The end of encryption is requested in an encrypted message. The server cannot cause it. Each side confirms.

### 7.8 Devices, backups and failures

- **Adding a device**: the new device shows a temporary age recipient. The old one encrypts a link package for it. The user carries this package themselves. It does not go through Stoat. Limit: 5 devices.
- A stolen device knows the identity key. Revocation therefore proposes a new identity and warns the contacts at the next message.
- **Backup**: age file protected by a passphrase, with a minisign signature. It contains the identities, the verified contacts, the settings and the history. **It contains no sessions, no prekeys and no Sender Keys**, because restoring them would reuse keys. After a restore, the installation takes a new device ID and does its exchanges again.
- The signature of a backup is checked after its decryption, with the public key of the account if it is known. Say clearly when this key is not known yet.
- **Unreadable message**: show a clear state and a "Renew the session" button. Send nothing automatically.

## 8. Local storage

- `vault.age`: age file with a passphrase. It contains a random 256-bit master key. Set the scrypt factor to aim for about one second, with a documented minimum.
- Derive distinct subkeys per use with HKDF.
- Encrypt each SQLite record with XChaCha20-Poly1305 and a random nonce. Bind the table, the primary key and the version as associated data. A copy of a record to another row must fail.
- Replace sensitive indexed identifiers with an HMAC.
- Write the new ratchet state and the decrypted message in **a single transaction**. A crash between the two would lose the message.
- Keep the text of sent messages. Their author cannot decrypt them from Stoat.
- Do the search with an in-memory index, built after the unlock.
- Passphrase: 12 characters minimum, strength estimate, and passphrase generator. No hidden recovery method. Warn the user.
- Manual lock, and automatic lock after 15 minutes of inactivity by default. Then erase the keys from memory, close the WebSocket and empty the interface.
- Rights: `0700` for directories and `0600` for files on Unix. ACL limited to the user on Windows. Atomic writes. Only one instance per profile.
- Use `zeroize` and `secrecy`. Disable core dumps if a safe API exists. Document the limit of swap and hibernation.
- Provide schema migrations, with a test from each old version.

## 9. Local web interface

### Access

- Listen only on `127.0.0.1`, random port by default. Offer no option to listen on another address.
- At launch, create a 256-bit bootstrap token, for a single use, valid for 60 seconds. **Do not pass it in the arguments of the browser**, because the other users can see the list of processes. Write a local redirect file in `0600`, open it, then delete it. The token is in the fragment of the URL. Erase the fragment after reading it.
- The interface exchanges this token for a session token. Send it in the `Authorization` header, and in the first frame of the local WebSocket. **Do not use a cookie**: cookies are not isolated by port on localhost. Keep the token in `sessionStorage`.
- Then ask for the passphrase. The token alone gives access to no data. Limit the attempts with an increasing delay.

### Protection

- Check `Host` exactly, against DNS rebinding. Check `Origin` on the WebSocket and on each write. Do not enable CORS.
- CSP: `default-src 'none'`, then only what is strictly necessary in `'self'`. WebAssembly requires `'wasm-unsafe-eval'`. Use neither `'unsafe-inline'` nor `'unsafe-eval'`. Beware of the inline script that Trunk can generate: put it in a file or use its hash.
- Add Trusted Types if compatible, `frame-ancestors 'none'`, `nosniff`, `Referrer-Policy: no-referrer`, COOP, CORP, `Cache-Control: no-store` and a minimal `Permissions-Policy`.
- No external resource. The binary relays the avatars, emojis and images of the instance. The relay accepts only the hosts announced by the instance. Block private addresses, redirects to another host and answers that are too large.
- In an encrypted conversation, generate no link preview.
- Parse Markdown into typed nodes. Never inject HTML (`inner_html` forbidden). Permit only `http`, `https` and `mailto` links. Show the real address before opening an external link.
- Display inline only raster images, audio and video from a permitted list. SVG, HTML and PDF are downloads.
- Flag misleading bidirectional and invisible characters in names.
- System notifications hide the content by default.

### Ergonomics

- Familiar layout: servers, channels, messages, members. Create a visual identity of its own. Do not copy the Stoat logo.
- A permanent badge shows "Encrypted and verified", "Encrypted, not verified" or "Not encrypted". Use an icon and a text, not only a colour.
- French and English, light and dark themes, keyboard navigation, WCAG 2.2 AA, adaptation to small screens.
- Handle the empty, loading, offline, error and rate limit states.
- The first-launch assistant creates the vault, explains the limits, then connects the account.

## 10. Functions of the Stoat client

The client must cover:

- login by e-mail and password, MFA (TOTP and recovery code), import of a token, logout, list and revocation of sessions;
- official or self-hosted instance, over HTTPS. HTTP is permitted only for a loopback host, in a test build;
- several accounts, with an isolated profile and vault for each;
- friends: requests, acceptance, removal, blocking;
- private messages, groups, servers, categories, channels, roles and permissions;
- sending, editing, deletion, reply, mention, reaction, pinning, search, Markdown and emojis;
- multiple attachments, with progress and cancellation;
- unread messages, Stoat read receipt, typing indicator, status and presence;
- profiles, avatars, invitations;
- server management and moderation, according to the real permissions;
- reporting of content with the Stoat API. Before the report of an encrypted message, say exactly what will be revealed;
- disappearing messages, with local erasure. Say that this timer does not erase the encrypted copy on the server;
- reconnection with an increasing and random delay, catch-up of the history and removal of duplicates.

The typing indicator is off by default in encrypted conversations.

In phase 0, establish an "API endpoint → function → test" matrix in `docs/API_COVERAGE.md`. Mark each point: done, out of scope with a reason, or blocked.

**Out of scope for v1:**

- audio and video calls: they require LiveKit and a separate E2EE study. Show a message that points to the official client;
- E2EE in server channels: membership changes too fast and depends on the server. They stay in clear, with the badge;
- account creation and CAPTCHA: point to the official client. Bypass nothing;
- mobile applications.

## 11. Command line and distribution

Commands: `tsstoat` (starts everything), `--no-open`, `--profile`, `backup export`, `backup import`, `verify-release <file>`, `update check`, `doctor`, `version`. No secret as an argument: read them at the terminal without echo, or on standard input.

- Targets: Linux x86_64 and aarch64, macOS aarch64 and x86_64, Windows x86_64. Build natively in CI, because BoringSSL complicates cross-compilation.
- Write the GitHub Actions workflows. Pin each action by SHA. Give minimal permissions.
- A release contains: binaries, `SHA512SUMS`, `SHA512SUMS.minisig2`, SBOM and provenance attestation.
- **Release public key** (dedicated to TSStoat, SLH-DSA-SHA2-128s, ID `762B919321B25F50`):

  ```text
  untrusted comment: minisign2 public key 762B919321B25F50
  U0xQX7Ihk5Erdq9FTPTvCdBSWq1VrvV8ODvzq41kKRRXVlRT7ez0rwF7
  ```

  Put it in `keys/release.minisign2.pub` and embed it in the binary. Source: `https://canevet.eu/assets/clefs/TSStoat.minisign2.pub`. Compare the key above with this source. If they differ, do not choose one: record a blocker.
- The binary never downloads this key. It uses only the embedded copy.
- **The secret key stays with me, offline.** Do not ask for it, do not look for it on the machine and do not put it in the CI secrets. The CI builds a draft release. I download `SHA512SUMS`, I check it, I sign it locally, then I add the signature and I publish. Write this exact procedure in `docs/RELEASING.md`.
- This key signs only TSStoat. A valid signature is still not enough, because it does not say which version it covers. The trusted comment must contain `product=TSStoat version=<x.y.z>`. The verifier requires this product and this version, then checks the SHA-512 of each file.
- For the tests, create a disposable key pair. A production build must never accept the test key.
- Write the replacement procedure of the release key, in case of loss or theft.
- `update check` is manual. It verifies the signature, the product name, the platform and the version. It refuses a rollback. It never replaces the binary without confirmation.
- Aim for reproducible builds. Document the remaining differences.

## 12. Tests and checks

`cargo xtask verify` is the single gate. It returns 0 only if everything passes. It ends with `TSSTOAT VERIFY: PASS`. It runs:

1. `cargo fmt --check` and `clippy` on the whole workspace, with `-D warnings`;
2. the unit, integration and property tests;
3. `cargo deny` (licences, advisories, permitted git sources) and `cargo audit`;
4. the compilation of the interface and of the release binary;
5. the end-to-end tests;
6. the search for secrets and forbidden markers in the delivered code.

Required tests:

- **Simulated server**: REST, WebSocket, files, MFA, rate limits, disconnections. Give it a hostile mode: replay, reordering, deletion, fake author, ghost member, giant answer. Base its answers on the frozen spec and the server code, not on what the client expects.
- **End to end**: two or three real TSStoat binaries and a "normal" client in clear, on the simulated server. Drive the interface with a real browser. Playwright is permitted for the tests, never in the product.
- **Proof of E2EE**: place unique markers in the messages, names and files. Search for them in everything the server received, in the data directory and in the logs. The result must be empty.
- **Properties** (`proptest`): random order, losses, duplicates and crashes between each write step.
- **Fuzzing** (`cargo-fuzz`): envelope, identity document, Stoat events, Markdown and backup import. Run at least 10 minutes per target in phase 11.
- **Interoperability**: the `age` tool opens our backups. The `minisign` tool, 2.0 or later, verifies our `.minisig2` signatures.
- **Local interface**: wrong `Host`, wrong `Origin`, missing or reused token, iframe, malicious HTML and SVG.
- **Frozen vectors** for each format of the protocol, to guarantee compatibility.
- Line coverage: 90 % minimum for `tss-crypto`, `tss-wire` and `tss-store`, 75 % for everything except the interface. Do not write empty tests to reach this number.

If Docker is available, add an optional test against a self-hosted Stoat instance.

## 13. Licence, name and documentation

- Licence: **AGPL-3.0-only**, imposed by the use of libsignal. Add the notices of the dependencies. The interface gives access to the source code.
- Show wherever it is useful: "Unofficial client, not affiliated with Stoat or Signal". The Stoat documentation asks a custom client to warn of the risks: do it at the first launch.
- Full name: "Truly Safe Stoat". Keep the name in a single constant.
- Documents to provide: `README.md`, `SECURITY.md`, `docs/THREAT_MODEL.md`, `docs/PROTOCOL.md`, `docs/ARCHITECTURE.md`, `docs/USER_GUIDE.md`, `docs/BUILDING.md`, `docs/RELEASING.md`, `docs/API_COVERAGE.md`, `CHANGELOG.md`.
- Code, comments, commits and documentation in English only. Interface and terminal texts in French and in English.

## 14. Phases

| Phase | Content | Exit criterion |
|---|---|---|
| 0 | Research. libsignal prototype: PQXDH, post-quantum ratchet and Sender Keys in a small binary | `docs/research.md` and `docs/API_COVERAGE.md` complete. The prototype compiles and passes |
| 1 | Workspace, `xtask`, CI, threat model, written protocol | `cargo xtask verify` passes |
| 2 | Vault and encrypted database | Tests of I7, I8, record swapping and crash pass |
| 3 | `tss-wire` and `tss-crypto` complete | Session, group, file and signature tests pass. Review done |
| 4 | Stoat client and simulated server | MFA login, synchronisation and sending in clear pass |
| 5 | Local web server and protections | Attack tests of the local interface pass. Review done |
| 6 | Complete interface in clear | A complete daily journey passes in the browser |
| 7 | E2EE in private messages, files, verification | Proof of E2EE and hostile server tests pass. Review done |
| 8 | E2EE in groups | Addition, departure, ghost member and rotation pass with 3 clients |
| 9 | Devices and backups | Linking, revocation and restore pass without key reuse |
| 10 | Rest of the API, translations, accessibility, notifications | The matrix has no point left without a status |
| 11 | Hardening, fuzzing, performance, documentation, release | All the criteria of section 15 pass. Review done |

Performance goals: interface ready in less than 2 s after the unlock with 50,000 local messages, and less than 300 MB of memory at rest. Measure these values. Record the deviations without hiding them.

## 15. Definition of "done"

- [ ] `cargo xtask verify` passes from a clean clone.
- [ ] Each invariant I1 to I12 has a proof listed in `docs/INVARIANTS.md`: test, tool rule or review.
- [ ] Two TSStoat clients exchange encrypted messages and files. The server sees no clear marker.
- [ ] Three TSStoat clients use an encrypted group, with an addition and a departure.
- [ ] A TSStoat client and a normal client talk in clear, without hindrance and with the right badge.
- [ ] A brutal stop during sending or receiving loses no message and reuses no key.
- [ ] All the phases are checked in `PROGRESS.md`, with their proof.
- [ ] No critical or high deviation from the reviews remains.
- [ ] The limits and the blockers are written, without euphemism.

When everything is done, give me a short report: what works, what does not work, the deviations from this spec, the remaining risks, the final output of `cargo xtask verify`, and the steps that I must do myself. Recommend an external audit before any use at risk.

Start with phase 0.
