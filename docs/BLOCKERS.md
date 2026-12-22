# Blockers

| Id | Point | Tried | State |
|---|---|---|---|
| B1 | Compare `keys/release.minisign2.pub` with `https://canevet.eu/assets/clefs/Raphael_CANEVET.minisign2.pub` | Refused by the network policy at first, then the maintainer allowed the host. `cmp` on 2026-12-21 | **closed: the two files are identical**, SHA-256 `6e1c4d97d013a0c77281421f832afacbf7e6b78890d6bb2cf8426d777432a7c6` |
| B2 | Read the terms of Stoat (basis of I9) and compare the frozen OpenAPI with the online copy | Refused by the network policy at first, then the maintainer allowed the hosts. Read on 2026-12-21 | **closed**: the terms confirm I9, and the frozen OpenAPI is the online copy (0.16.6). Details in `docs/research/stoat.md`, section 1 |
| B3 | Fix the address of the releases for `tsstoat update check` | The specification gives no address. The program uses the address of the repository, `https://github.com/raph-dot-img/TTStoat/releases`, in one constant (`RELEASES`, `crates/tsstoat/src/update.rs`). On 2026-12-21 the page answered "not found" to an anonymous visitor | **open, for the maintainer**: confirm the address and make the repository public before the first release. Until then the command says that no version is published |
| B4 | Run the release workflow | Nothing may be pushed, so GitHub never ran it. Only its syntax and the Linux commands were tested, on this machine | **open**: the first tag is the first real test. It makes a draft only |
