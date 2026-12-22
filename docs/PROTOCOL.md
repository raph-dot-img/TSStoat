# TSStoat protocol, version 1

This document is enough to write an independent implementation.
The Protobuf schema is [`crates/tss-wire/proto/tss_v1.proto`](../crates/tss-wire/proto/tss_v1.proto).
The words MUST and MAY have their usual meaning (RFC 2119).

TSStoat writes no cryptographic primitive (I1). It composes:

| Need | Library | Algorithms |
|---|---|---|
| Messages | libsignal v0.110.0 | PQXDH (X25519 + Kyber-1024), Double Ratchet + SPQR, Sender Keys |
| Files, vault, backups | age 0.13 | X-Wing (ML-KEM-768 + X25519), scrypt, ChaCha20-Poly1305 |
| Account and backup signatures | minisign 0.11 | SLH-DSA-SHA2-128s |

## 1. Conventions

- **Integers in byte strings** are big-endian. `u16(x)` is two bytes, `u32(x)` is four bytes.
- **`lp(x)`** is `u16(length of x) || x`.
- **Instance** is the host of the Stoat API in lower case, with `:port` if the port is not 443. Example: `api.stoat.chat`. Allowed characters: `a-z 0-9 . - : [ ]`. At most 255 bytes.
- **IDs of Stoat** (user, channel) are 1 to 64 ASCII letters or digits.
- **Times** are milliseconds since the Unix epoch.
- **Device ID** is 1 to 127. **Registration ID** is 1 to 16380.

### 1.1 Strict decoding

A decoder MUST refuse a Protobuf message if encoding the decoded value again does not give the same bytes. Fields are encoded in the order of their numbers. So there is exactly one valid encoding for each value, and an unknown field is an error. A new field therefore needs a new version.

A decoder MUST check the total size, then the number of top-level fields, before it builds the message.

| Limit | Value |
|---|---|
| Envelope | 2 MiB |
| Top-level fields of any message | 1,200 |
| Pairwise ciphertexts in an envelope | 600 |
| One pairwise ciphertext | 320 KiB |
| Group ciphertext | 320 KiB |
| Padded content | 256 KiB |
| Reserved prekeys in an offer | 600 |
| Identity document | 4 KiB |
| `.minisig2` text | 12 KiB |
| Devices of an account | 5 |
| Text or edit body | 64 KiB |
| Attachments of a message | 5 |
| Emoji | 64 bytes |
| File name / media type / remote name | 255 / 127 / 64 bytes |

### 1.2 Account address

libsignal authenticates the sender and recipient addresses only if their names are service IDs (UUIDs). TSStoat derives one:

```text
h = SHA-256("TSStoat/v1/account-address" || 0x00 || lp(instance) || lp(user_id))
a = first 16 bytes of h
a[6] = (a[6] & 0x0f) | 0x80      (UUID version 8)
a[8] = (a[8] & 0x3f) | 0x80      (RFC 9562 variant)
```

The libsignal address of a device is the lower-case hyphenated UUID, with the device ID. This value is not secret and is not a key.

### 1.3 Signature contexts

Every signed byte string starts with a context and a zero byte. The verifier checks the bytes that it received, **before** it decodes them. It never encodes a value again to check a signature.

| Context | Signer | Signed bytes after `context || 0x00` |
|---|---|---|
| `TSStoat/v1/identity` | minisign | `SignedIdentity.document` |
| `TSStoat/v1/backup` | minisign | `SignedArchive.payload` of a backup |
| `TSStoat/v1/device-link` | minisign | `SignedArchive.payload` of a link package |
| `TSStoat/v1/minisign-key` | libsignal identity | `lp(instance) || lp(user_id) || minisign_key` |
| `TSStoat/v1/offer` | libsignal identity | `SignedOffer.offer` |

The trusted comment of a minisign signature is exactly the context. A verifier MUST check it.
Release signatures are different: section 11.

**minisign signatures** MUST be SLH-DSA-SHA2-128s (tag `SL`). A verifier MUST refuse Ed25519 keys and signatures (tags `Ed` and `ED`). The signature is the text of a `.minisig2` file. `minisign` 2.0 can verify it: write `context || 0x00 || bytes` to a file.

**libsignal identity signatures** are XEdDSA. They are not post-quantum. The same key also signs the libsignal prekeys: those signed messages start with a key type byte (`0x05` or `0x08`), never with `T`, so they cannot be confused with a context.

## 2. Keys and identity document

An account has:

- one **libsignal identity key**, shared by its devices;
- one **minisign key** (SLH-DSA), created by TSStoat, shared by its devices;
- one to five **devices**. Each device has its own sessions, prekeys and Sender Keys. Those never leave the device.

The `IdentityDocument` ties them together. The minisign key signs the document, and the libsignal identity key signs the minisign key. A safety number covers the libsignal key, so it covers both.

To accept a document, a receiver MUST check, in this order:

1. The size limits. Then the minisign signature on the received bytes, with `SignedIdentity.minisign_key`.
2. The strict decoding and the format of each field. `minisign_key` in the document equals the one in `SignedIdentity`.
3. `minisign_key_signature`, with `signal_identity`.
4. `instance` and `user_id` equal the instance in use and the real Stoat author.
5. The device IDs are unique. There are 1 to 5 devices.
6. `counter` is not more than 24 hours in the future.
7. Against the document already stored for that account, if there is one:
   - same bytes: nothing to do;
   - a different `signal_identity` or `minisign_key`: **key change** (section 8);
   - a smaller counter: refuse;
   - the same counter with other bytes: refuse;
   - a larger counter: replace the stored document.

Step 1 uses a key that arrives with the document. It proves that the document is consistent, not who wrote it. Trust comes from the stored key and from the safety number.

**Counter.** The new value is `max(previous + 1, current time in ms)`. So an account restored from an old backup still produces an accepted value. A new identity key starts again from the current time.

## 3. Envelope and transport

An envelope is one version byte, `0x01`, then a Protobuf `Envelope`. A receiver reads the version byte first. For another value it answers "update TSStoat" and stops. It MUST NOT crash.

| Body | Use |
|---|---|
| `offer` | Section 4 |
| `acceptance` | Section 4 |
| `direct` | Section 5 |
| `group` | Section 6 |

**Short form.** The Stoat message text is the notice, a line feed, `TSS1:`, then the envelope in base64url without padding:

```text
🔒 TSStoat · encrypted message
TSS1:AQ…
```

The digit after `TSS` is the version. Stoat counts **UTF-8 bytes** for its limit, which depends on the account. The short form is allowed only if the whole text fits. With a limit of 2,000 bytes, an envelope can have 1,470 bytes.

**Long form.** The Stoat message text is the notice alone. The envelope is the attachment `message.tss`, of type `application/octet-stream`. This uses one of the attachment slots of the instance.

A receiver looks for `TSS1:` only at the start of the second line. It ignores the notice text, which can be in any language: the first test builds wrote it in French. If both forms are present, it refuses the message.

An offer uses this notice instead: `🔒 I propose an encrypted conversation with TSStoat (unofficial client).` It contains no link.

## 4. Key exchange

Stoat has no key server. Keys travel in the conversation, and a human click starts each publication (I9).

### 4.1 Offer

The offer of a device contains one signed prekey, and reserved one-time prekeys. A new signed prekey is made for each offer. All keys come from libsignal, and all Kyber keys are Kyber-1024. The identity document is next to the offer in `SignedOffer`, so that a receiver can check the signature before it decodes the offer.

`reserved` contains:

- in a private conversation, one entry per known device of the recipient, and one entry with `device_id = 0` for a device that is not known yet;
- in a group, one entry per known device of **each known member**. `device_id = 0` is refused there, because two devices would take the same entry: a device without its own entry uses `last_resort`;
- one entry for each other device of the sender's own account.

A group offer also has `last_resort`, a Kyber key for members and devices that the author does not know. A private offer MUST NOT have it, and `recipient_id` MUST be set. In a group offer, `recipient_id` is empty.

The offer is valid for 7 days in a private conversation, and 30 days in a group. The maximum that a receiver accepts is 31 days. The sender keeps the private prekeys for 14 more days, for a device that was offline. Then it deletes them.

The receiver MUST check:

1. the limits and the decoding of `SignedOffer`, but not of `offer`;
2. `identity` (section 2), then `signature` over the received `offer` bytes with `signal_identity`, then the decoding of `offer`;
3. `instance` and `channel_id` equal the real context, and `recipient_id` is the local user or is empty for a group;
4. `created_ms < expires_ms`, the offer is not expired, and it was not created more than 24 hours in the future;
5. `device_id` is in the identity document. An offer can be older than the stored document of its author, because it lives longer. It stays valid if its device is in the stored document with the same registration ID. The stored document does not change;
6. this device did not use the offer before. It keeps the IDs of the offers that it used, per author device, until 14 days after they expire. A replayed offer would replace a working session.

The author ties each reserved prekey to its account, and to its device if there is one. It refuses a first message from another device that uses this prekey.

### 4.2 Acceptance

1. The user clicks "Accept". The device takes the entry reserved for its device ID, else the entry with `device_id = 0`, else `last_resort`. With `last_resort` there is no one-time EC prekey.
2. It calls `process_prekey_bundle`, then checks that the session uses PQXDH and SPQR. If not, it deletes the session and fails.
3. It encrypts a `Content` with the body `Acceptance`. `identity_update` MUST hold its identity document. `offer_hash` is the SHA-256 of the encoded `SignedOffer`, and binds the acceptance to it.
4. It publishes a `Sealed` in `acceptance`, with one ciphertext, for the device that made the offer, and `offer_id` in clear so that other devices know that the offer is used.

The offerer decrypts, checks the content (section 5.2), the identity document, `offer_id` and `offer_hash`. libsignal deletes the one-time keys when it uses them, so an acceptance works only once. The rest of the offer stays until the end of its life, because the other devices of both accounts have their own keys in it.

In a group there is no acceptance message. Each member publishes an offer. A device uses the offers of the other members after the user confirms them, and MUST do it before it reads their group messages, because the offers hold their identity documents.

An entry with `device_id = 0` works for one device only. In a private conversation, a second new device needs a new offer.

An offer can also **renew** a session: the procedure is the same, and the new session replaces the old one. In a group, a member that cannot read a sender any more publishes a new offer. When a device has a new session with another device, it gives it its Sender Keys again with its next group messages.

Two devices can disagree about the active session. libsignal then archives it after some messages. The messages on the older session stay readable, and the device must renew the session before it can send.

### 4.3 Last-resort key

The device records each `(kyber id, signed prekey id, base key)` that used its last-resort key. It MUST refuse a base key that it has already seen. It keeps the records as long as the key.

### 4.4 Several devices

Each device publishes its own offer. A device in an identity document that has no session is shown as "not ready". Messages do not reach it. The devices of one account get their sessions with each other from the link package (section 9) and from the entries reserved for them in each offer.

### 4.5 States of a private conversation

`Plain`, `OfferSent` and `OfferReceived` send **clear text**, and the interface says so. `Encrypted` sends encrypted messages. `KeyChanged` and `NeedsRekey` send **nothing**.

| State | Event | New state |
|---|---|---|
| `Plain` | user sends an offer | `OfferSent` |
| `Plain` | valid offer received | `OfferReceived` |
| `OfferSent` | user cancels, or the offer expires | `Plain` |
| `OfferSent` | valid acceptance received | `Encrypted` |
| `OfferSent` | offer received with a **smaller** Stoat message ID | `OfferReceived`, own offer cancelled |
| `OfferSent` | offer received with a larger Stoat message ID | `OfferSent`, offer ignored |
| `OfferReceived` | user accepts | `Encrypted` |
| `OfferReceived` | user declines, or the offer expires | `Plain` |
| `OfferReceived` | newer valid offer received | `OfferReceived`, with the newer offer |
| `Encrypted` | valid offer received (new device or renewal) | `Encrypted`, offer shown |
| `Encrypted` | user accepts that offer, or an acceptance is received | `Encrypted`, and an older request to end does not count any more |
| `Encrypted` | the message that asks to end, or that confirms it, never left, and the user discards it | `Encrypted`, as before this message |
| `Encrypted` | no usable session is left | `NeedsRekey` |
| `Encrypted` | the peer asks to end, and the user confirms | `Plain` |
| `Encrypted` | the user asked to end, and the confirmation (or a crossed request) arrives | `Plain` |
| `NeedsRekey` | user sends a renewal offer | `NeedsRekey` |
| `NeedsRekey` | valid acceptance received, or user accepts an offer | `Encrypted` |
| any | identity key differs from the stored key | `KeyChanged` |
| `KeyChanged` | user confirms the new key, or refuses it and keeps the old one | `NeedsRekey`, or the clear state of before the key change |
| `KeyChanged` (group) | no member with a changed key is left | the same |
| `Plain`, `OfferSent`, `OfferReceived` | a genuine encrypted message arrives | `NeedsRekey` |
| `Plain`, `OfferReceived` | a valid acceptance of our offer arrives, for example after its local expiry | `Encrypted` |

A conversation that sent clear text before the key change returns there after the decision. If not, one forged offer would block it for ever. If a genuine encrypted message arrived, it does not return there.

The keys belong to a person, not to a channel. If the server shows another person in the channel, nothing can be sent. If it makes a new channel with the same person, clear text waits for an explicit action of the user.

The server chooses the message IDs. A client that stores an ID to compare it with later ones replaces an ID from the future (more than 10 minutes) by the present time.

The line about the genuine encrypted message protects a device whose account uses encryption on another device. It does not apply to late messages after both sides ended the encryption, until a new offer is accepted. If the message came from the peer, there is a session, so the state then becomes `Encrypted`.

A device can also see an encrypted message or an acceptance that has no part for it, while its own state sends clear text. Nothing proves that this message is genuine, so the state does not change. But the device blocks clear text until the user offers encryption, or chooses clear text with an explicit action. That choice is valid until a newer message of this type arrives.

Every other pair is refused and changes nothing. In particular:

- a clear message received in `Encrypted`, `KeyChanged` or `NeedsRekey` changes nothing and gets a red warning;
- no server event leads from `Encrypted`, `KeyChanged` or `NeedsRekey` to `Plain`;
- a message that cannot be decrypted does not change the state. It is shown as unreadable, with a "Renew the session" button. If not, a hostile server could block a conversation with random bytes.

## 5. Private messages

### 5.1 Sending

1. Build the `Content` and pad it (section 5.3).
2. Encrypt it with `message_encrypt` for each device of the recipient that has a session, and for each other device of the sender's account that has a session. At least one recipient device is necessary.
3. Before each encryption, check that the session uses PQXDH and SPQR.
4. `identity_counter` is the counter of the sender's current identity document. `known_counter` is the counter of the recipient's document that the sender has. A device remembers the highest `known_counter` from each other device. Until this proves that the other device has the current document, `identity_update` contains the document. So a lost message cannot hide the removal of a device.
5. If an account announced a higher `identity_counter` than the one of its stored document, encrypt nothing for this account until its new document arrives.
6. Save the new ratchet states, the message and the envelope in **one transaction**. Then send. A new attempt sends the same bytes (I8).

### 5.2 Receiving

1. Take the author, the channel and the instance from Stoat. The libsignal address comes from the author and `sender_device`.
2. Take the only ciphertext for this account and device. Two of them is an error.
3. Decrypt. The session identity MUST equal the stored identity of the author. If not: key change.
4. Remove the padding, decode, then check that `instance`, `channel_id`, `sender_id` and `sender_device` equal the context of step 1. Any difference is an error. This stops the transfer of a message to another channel.
5. Process `identity_update`, if present (section 2). Its counter MUST equal `identity_counter`. An older document is ignored here, because messages can arrive in another order. Then store the two counters. An `identity_counter` more than 24 hours in the future is an error.
6. `sender_device` MUST be in the identity document of the author.
7. Save the new state and the message in one transaction. On any error, save nothing.

The receiver removes duplicates by `logical_id`, per author. The Stoat message ID and nonce are not reliable for this.

### 5.3 Padding

The padded content is `content || 0x80 || 0x00…`. Its size is a power of two from 256 bytes to 256 KiB. The receiver MUST refuse another size, and MUST refuse a content that would fit in a smaller tier.

With one recipient device, a content of up to 1,023 bytes fits in the short form.

### 5.4 Content

`version` is 1. `reply_to` and the targets are logical IDs. Replies, mentions and reactions are inside the content, never in the native fields of Stoat.

| Body | Allowed in | Notes |
|---|---|---|
| `text` | direct, group | The text can be empty only if there is an attachment |
| `edit` | direct, group | See below |
| `reaction`, `reaction_removal` | direct, group | |
| `group_key` | pairwise part of a group message | Section 6 |
| `timer_change` | direct, group | 0 stops the timer. Maximum 1 year |
| `end_encryption` | direct | Request, then confirmation |
| `acceptance` | acceptance | Section 4.2 |

Attachments and `reply_to` are allowed only with `text` and `edit`.

**Late sending.** The outbox sends the same bytes again while the result of a send is not known. When the user sends again a message that is certainly not on Stoat, the client encrypts it again with new keys and keeps its logical ID and its date. A receiver keeps the keys of only a few old ratchet turns, so the first envelope could be unreadable. If the two envelopes arrive, the logical ID shows that they are the same message.

**Edit.** An edit is a complete, separate message: new text, attachments and reply. A receiver accepts it only if the target has the same author and the type `text`. If the envelope fits in the short form and the original Stoat message was also short, the client replaces the content of that Stoat message. Stoat cannot replace an attachment, so in any other case the client publishes a new Stoat message.

If a receiver never read the target, the edit takes its place, because it is complete. When there are several edits, or several timer changes, the one with the latest `sent_ms` wins, not the last to arrive. When the user deletes a message, the client also deletes the Stoat messages of its edits.

**End of encryption.** One side sends `confirm = false`. The other side sends `confirm = true` after a click, and goes back to clear text. The server cannot cause this. If it hides the confirmation, the first side stays encrypted.

## 6. Private groups

A group is encrypted when **each** member has published a valid group offer. There is no mixed mode. Before that, the group is in clear text, and the interface lists the missing members.

### 6.1 Sender Keys

- Each device has its own Sender Key per group. A new key has a new random distribution ID (UUID v4).
- `group_key` carries the distribution message, through the pairwise sessions. One envelope holds all these pairwise ciphertexts and one group message. A client MUST NOT publish one Stoat message per member.
- Each group message contains `roster_hash` = `SHA-256("TSStoat/v1/roster" || 0x00 || for each member, sorted by account address: address || signal_identity)`. The sender is a member. If the hash differs from the receiver's own value, the receiver shows a warning: the server may show different member lists.
- In a group, `known_counter` is only in the pairwise parts, and `identity_update` only in the group message. Until every device proves that it has the current identity document, the first message with a new key or a new document contains it, then one message out of 16.
- The receiver ties a distribution ID to the channel, the author and the device that sent it. A group message for another channel is refused. It keeps the five newest keys of a device in a channel.

A device makes a new Sender Key, at the next message that the user sends, if:

- a member left, or the devices of a member changed;
- an identity key changed;
- the key is 7 days old, or has encrypted 500 messages.

A new member gets the current key, at its current position. It cannot read earlier messages.

### 6.2 Members

The server supplies the member list, so the list is not trusted. When a member or a device appears, the client blocks sending until the user confirms it. The device refuses to encrypt for a device that is not in the confirmed list.

### 6.3 Limit

Sender Keys recover less well after a compromise than pairwise sessions. A person who steals a Sender Key reads the messages of that sender until the next rotation.

## 7. Files

1. Make a new `age` identity for the file. TSStoat uses the native post-quantum type (`AGE-SECRET-KEY-PQ-1…`). See ADR 0010.
2. Pad the file with zero bytes to `P(L)`, then encrypt it with age as a stream.
3. Upload it under a random name (`remote_name`: 32 hexadecimal digits and `.bin`), with the type `application/octet-stream`.
4. Put an `Attachment` in the content.

`P(L)` is the Padmé function, with a minimum of 1,024 bytes:

```text
E = floor(log2(L)),  S = floor(log2(E)) + 1,  m = 2^(E - S) - 1
P(L) = (L + m) & ~m
```

It adds at most 12 %. If the encrypted file is then over the limit of the instance, the sender pads only up to that limit.

The receiver MUST check `ciphertext_size`, then `ciphertext_sha256`, before it decrypts. After that it keeps `plaintext_size` bytes, and refuses the file if the rest is not zero.

The recipient (public key) of the identity MUST NOT be published or logged.

## 8. Verification and key change

The safety number is the libsignal fingerprint: version 2, 5,200 iterations, stable ID `instance || "/" || user_id`. It has 60 digits. The QR code holds the bytes of the scannable fingerprint.

A contact is `Unverified`, `Verified` or `KeyChanged`. A key change removes the verified state and blocks sending. Only an explicit confirmation of the **new key** by the user continues. It stores the new document and deletes the old sessions with that account.

The first contact is trust on first use. An active server can put itself in the middle until the two people compare the number in another way. A minisign signature received through Stoat does not solve this.

## 9. Devices and backups

**Link.** The new device shows a temporary age recipient (post-quantum type). The old device builds an `AccountArchive`, signs it, and encrypts the `SignedArchive` for that recipient. The user carries the file. It does not pass through Stoat. The archive holds the identity keys, the new identity document (which already lists the new device), and an offer of the old device reserved for the new one. Both devices show the same 30-digit account fingerprint: the user compares it, because anybody who sees the recipient can make a package.

**Loss of a device.** A stolen device knows the identity key. Revocation therefore makes a new identity key and a new minisign key, and deletes all sessions. The contacts see a key change. A device that is lost but not stolen can be removed from the identity document without that.

**Backup.** A `SignedArchive`, encrypted by age with a passphrase. It contains no session, prekey or Sender Key. The passphrase is put in Unicode form NFC. A new one needs 12 characters and a `zxcvbn` score of 3 or more. The restored installation takes a new device ID that is not in the old document, a new registration ID and a new counter, and it exchanges keys again. The other devices of the old document are removed, unless the user says that they still exist. The signature is checked after decryption. If the reader does not already know the key of the account, it MUST say that the signature proves only that the file is consistent.

**Passphrase files.** The scrypt work factor is `2^N`. The writer aims for about one second, with `N` from 17 to 20 (128 MiB to 1 GiB of memory). The reader refuses `N > 20`.

## 10. What the server learns

The server sees who writes to whom, when, the approximate size, the members of the groups, the identity documents in the offers (public keys, number of devices, creation times), the sending device, the devices that receive a message, and which messages are offers, acceptances, private or group messages.

## 11. Release signatures

A release file `SHA512SUMS` is signed directly, without a context, by the release key embedded in the binary. The trusted comment MUST contain the words `product=TSStoat` and `version=<x.y.z>`, each exactly once. The verifier checks the algorithm, the signature, the product and the version, then the SHA-512 of each file.
