# ADR 0012: the engine works in memory and returns staged changes

`tss-crypto` does not depend on `tss-store`. Each operation runs on a copy of the changed records, and returns the list of changes. The engine then refuses every other operation until the caller says `commit` or `rollback`.

- `tss-core` writes the changes and the message in one transaction, then calls `commit` (I8, SPEC 8).
- If the write fails, `rollback` restores the state in memory. A ciphertext from a state that was not saved never leaves the engine as committed.
- An operation that fails changes nothing.

Store futures of libsignal are not `Send`. The engine runs them to the end inside a synchronous call, and `CryptoHandle` owns the engine on a dedicated thread.
