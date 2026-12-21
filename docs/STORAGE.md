# Local storage

Each account has one profile directory, `profile-<name>`:

| File | Content |
|---|---|
| `lock` | Empty. The program holds a lock on it: one instance per profile |
| `vault.age` | age file with a passphrase. It holds the master key |
| `store.db`, `store.db-wal` | SQLite database and its journal |

On Unix, directories have mode `0700` and files `0600`. On Windows, the ACL of the directory keeps only the current user. The Windows code is type-checked, but it has not run on a real Windows system yet.

## Vault

The content of `vault.age` is `TSStoat/v1/vault`, a zero byte, then 32 random bytes: the master key. The passphrase is first converted to Unicode NFC.

- The passphrase has at least 12 characters and a `zxcvbn` score of at least 3 out of 4. The generator gives 8 words out of 2,048, which is 88 random bits.
- The scrypt factor aims for about one second. The minimum is 2^17 (128 MiB).
- The file is replaced in one atomic step.
- **There is no recovery.** Without the passphrase, the data is lost.
- A new passphrase protects the same master key. An old copy of `vault.age` still opens with the old passphrase.
- A damaged file key looks like a wrong passphrase. The interface must name both causes.

## Keys

`HKDF-SHA256(salt = "TSStoat/v1/store", key = master key, info)` gives one key for each use:

| `info` | Use |
|---|---|
| `record encryption` | XChaCha20-Poly1305 |
| `identifier pseudonyms` | HMAC-SHA256 |

## Records

SQLite holds one physical table. `space` is the name of a logical table: a fixed word of the program, visible on the disk.

| Column | Content |
|---|---|
| `space` | Name of the logical table |
| `id` | `HMAC(lp("id"), lp(space), lp(key))`. With `space`, the primary key |
| `grp` | `HMAC(lp("group"), lp(space), lp(group))`, or NULL. Example: the channel of a message |
| `version` | Version of this layout: 1 |
| `nonce` | 24 random bytes |
| `body` | XChaCha20-Poly1305 of `u32(length of key), key, value` |

`lp(x)` is the length of `x` on 8 bytes, then `x`. All integers are big-endian.

Associated data: `"TSStoat/v1/record", i64(version), lp(space), id`, then `0x00`, or `0x01, grp`. So a body copied to another row, table, group or version is refused.

The table has no row number and no clear date. The order of insertion is not visible. The order of messages is made in memory, after decryption.

`crates/tss-store/vectors` holds frozen vectors. A separate Python script, with PyNaCl, made them from this description.

## Transactions (I8)

`Database::commit` applies a `Batch` completely or not at all, and returns after the data is synchronised to the disk (`synchronous = FULL`). The caller puts the new ratchet state and the message in the same batch, and sends on the network only after `Ok`.

A test kills the process with SIGKILL during commits, then checks that nothing confirmed is lost. It does not simulate a power cut: for that, we rely on SQLite and on a disk that respects `fsync`.

## Migrations

`user_version` holds the schema number. All steps run in one transaction. A newer schema is refused. Each released schema keeps a dump in `crates/tss-store/fixtures`, and a test opens it.

## Limits

- The disk shows the number of records per logical table, their exact size, and which records share a group.
- A person who can write to the disk can delete a record, or put back an older version of the same record. We do not detect it. If a ratchet state is put back, a message key could be used twice.
- `secure_delete` erases deleted records in the file, but an SSD or a file system can keep old blocks.
- Swap and hibernation can write the memory to the disk. Use full-disk encryption.
