# ADR 0010: post-quantum age identities for files and device links

SPEC 7.6 asks for a new age **X25519** identity per file. TSStoat uses the native post-quantum type of age 0.13 (`mlkem768x25519`) instead.

- `age` 0.13.0 deprecates `x25519::Identity::generate` and `x25519::Recipient`. With `clippy -D warnings`, X25519 encryption does not pass our gate.
- The hybrid type still contains X25519, so it is not weaker than the specification.
- SPEC 5 covers an observer who stores traffic for a future quantum attack. With X25519, a file is safe only while its recipient stays secret. The new type does not depend on that.
- We still never publish or log the recipient.

Cost: about 1.6 KB more per file. The age tool must be version 1.3 or later to open such a file. Backups use a passphrase, so every version opens them.
