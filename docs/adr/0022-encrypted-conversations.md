# 0022: Encrypted conversations in tss-core

Status: accepted

## Context

`tss-crypto` gives changes to save, `tss-store` saves them in one transaction, and `conversation::State` says what a conversation may send. Something must join them so that a crash at any point loses no key and reuses no key (I8), and never sends clear text (I3).

## Decision

- `tss_core::secure::Secure` owns the `Engine`. It makes no network call. An operation of the user returns an outbox `Item`, which is in the same batch as the new keys, the decrypted copy and the state.
- The state follows what Stoat has. An offer changes the state only when it is published. If the program stops between the answer of Stoat and the database, the SHA-256 of the envelope lets it know its own message in the history.
- Groups use the same `State`. A group becomes `Encrypted` when each member of the list published an offer. It never goes back to clear text by itself. While a member or a device is not confirmed, its privacy is `Blocked`.
- The user confirms the exact list that the interface showed. If the list changed, the confirmation is refused.
- A new key of a contact blocks every conversation with this contact, private or group. The user confirms it, or refuses it. A refusal keeps the old key. If only a confirmation could end the block, a forged key would block for ever, or push the user to confirm it.
- An encrypted message that this device cannot read, while it writes in clear text, blocks clear text until a click. It does not change the state, because the server can forge it.
- Edits and reactions are stored as they arrive. `lines` applies them when the history is read, so an edit that comes before its target is not lost.
- Each channel keeps its encrypted periods, as Stoat message IDs. A clear message inside a period is suspect. An older clear message is normal.
- The records of the engine have the prefix `signal_`, because all the crates share one database.

## Consequences

- The interface must pass what it showed: the privacy, the safety number, the member list, the ID of the offer.
- `note_delivery` goes in the batch that completes a delivery, and `apply_deliveries` must follow, also at the start. `set_members` must come before the messages of a group. `expire` must run at the start and every hour.
- The server can make a user click before clear text. It cannot start clear text.
- The offers of a group do not expire from the member status: a member who activated the encryption once stays "activated", and a missing session shows later as `NeedsRekey`.
