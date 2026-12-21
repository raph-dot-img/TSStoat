# ADR 0021: outbox and privacy types

- **`PlaintextOutbound` has one constructor**, `State::permit_clear`. It needs a clear state, and the state that the interface showed to the user. `SealedOutbound` comes from `tss-crypto` only.
- **An outbox item is saved before the first network call**, in the same batch as the ratchet state. It never changes the bytes that it sends (I8).
- **`Unknown` is written before the send.** After a crash or a lost answer, the next try first looks for the nonce in the history. A search sends nothing.
- **`InvalidOperation` counts as `Unknown`**, because Stoat gives this error for a nonce that it already has.
- **A clear item is checked again at each try.** If the conversation is now encrypted or blocked, it is not sent (I3). If an earlier try reached Stoat, the search still finds it.
- **Limit:** a hostile server can hide our message, so a second copy of the same bytes can appear. The receiver refuses the replay.
