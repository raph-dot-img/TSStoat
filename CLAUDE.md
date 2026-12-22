# TSStoat

`SPEC.md` is the authority. `PROGRESS.md` says where the work stands. Read both after a resume.

## Commands
- `cargo xtask verify`: the single gate.
- `cargo xtask tools`: once per clone, before verify. Builds the official age and minisign tools.
- System packages: clang, libclang, cmake, protoc, libsodium, Go.

- `cargo llvm-cov -p <crate> --summary-only`: line coverage (90 % for tss-crypto, tss-wire and tss-store).

## Rules that the code does not show
- Never push and never publish. Never contact `stoat.chat` from a test.
- Only `tss-crypto` may depend on libsignal, age or minisign. Never add OpenSSL or SQLCipher (SPEC.md, section 3).
- `tss-crypto` does not know Stoat, `tss-stoat` does not know cryptography, `tss-core` links them.
- Code, comments, commits and documentation are in English only. The interface and the terminal are in French and English.
- A released migration, a fixture or a frozen vector never changes. Add a new one.
- `xtask scan` refuses secret-like text and unfinished-code markers in every tracked file, tests included.
