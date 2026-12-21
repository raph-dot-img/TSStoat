# ADR 0001: pin libsignal v0.110.0 and Rust 1.98.1

- libsignal is a git dependency pinned to tag `v0.110.0` (commit `8e12b1526f34313ca1d5a59dcea355e47caecde8`).
- Its `rust-toolchain` file names 1.98.1 and its `rust-version` is 1.93.1. We use 1.98.1.
- Its `[patch.crates-io]` entries for `boring` and `boring-sys` are **not** copied. `libsignal-protocol` alone does not depend on BoringSSL in this tag, so Cargo reports them as unused.
- Consequence: a libsignal upgrade changes the tag and the toolchain, and checks the patches again in one commit.
