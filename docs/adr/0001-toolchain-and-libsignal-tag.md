# ADR 0001: pin libsignal v0.110.0 and Rust 1.98.1

- libsignal is a git dependency pinned to tag `v0.110.0` (commit `8e12b1526f34313ca1d5a59dcea355e47caecde8`).
- Its `rust-toolchain` file names 1.98.1 and its `rust-version` is 1.93.1. We use 1.98.1.
- Its `[patch.crates-io]` entries for `boring` and `boring-sys` (`signal-v5.4.0`) are copied into our workspace, because patches do not propagate.
- Consequence: a libsignal upgrade changes the tag, the patches and the toolchain in one commit.
