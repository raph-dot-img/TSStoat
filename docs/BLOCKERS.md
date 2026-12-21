# Blockers

| Id | Point | Tried | State |
|---|---|---|---|
| B1 | Compare `keys/release.minisign2.pub` with `https://canevet.eu/assets/clefs/Raphael_CANEVET.minisign2.pub` | Refused by the network policy at first, then the maintainer allowed the host. `cmp` on 2026-12-21 | **closed: the two files are identical**, SHA-256 `6e1c4d97d013a0c77281421f832afacbf7e6b78890d6bb2cf8426d777432a7c6` |
| B2 | Read the terms of Stoat (basis of I9) and compare the frozen OpenAPI with the online copy | Refused by the network policy at first, then the maintainer allowed the hosts. Read on 2026-12-21 | **closed**: the terms confirm I9, and the frozen OpenAPI is the online copy (0.16.6). Details in `docs/research/stoat.md`, section 1 |
