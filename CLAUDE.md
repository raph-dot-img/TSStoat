# TSStoat

`SPEC.md` is the authority. `PROGRESS.md` says where the work stands. Read both after a resume.

## Commands
- `cargo xtask verify`: the single gate.
- System packages: clang, libclang, cmake, protoc.

- `cargo llvm-cov -p <crate> --summary-only`: line coverage (90 % for tss-crypto, tss-wire and tss-store).

## Rules that the code does not show
- Never push and never publish. Never contact `stoat.chat` from a test.
- Only `tss-crypto` may depend on libsignal, age or minisign. Never add OpenSSL or SQLCipher (BoringSSL symbol clashes).
- `tss-crypto` does not know Stoat, `tss-stoat` does not know cryptography, `tss-core` links them.
- Code, comments and commits are in English.
- A released migration, a fixture or a frozen vector never changes. Add a new one.
- `xtask scan` refuses secret-like text and unfinished-code markers in every tracked file, tests included.
