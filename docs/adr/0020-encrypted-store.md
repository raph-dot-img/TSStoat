# ADR 0020: one table, encrypted records, tss-crypto for the vault

- **One physical table** for all logical tables. The rules for encryption, binding and pseudonyms then exist in one place, and a new kind of record needs no schema change.
- **`tss-store` depends on `tss-crypto`** for `vault.age` only, because `tss-crypto` is the only crate that may use age. `tss-crypto` does not know `tss-store`: it returns lists of changed records, and `tss-core` commits them.
- **XChaCha20-Poly1305, HKDF and HMAC** come from the RustCrypto crates. They are not libsignal, age or minisign, so `tss-store` uses them directly.
- **WAL with `synchronous = FULL` and an exclusive lock.** A commit is durable before the network send, and no shared-memory file appears.
- **No clear sort key.** A date or a Stoat ID would tell when a person writes. We sort in memory after decryption.
- **Windows rights with `icacls.exe`.** The Windows API needs `unsafe`, which I11 forbids. SPEC.md refuses external commands for cryptography only.
