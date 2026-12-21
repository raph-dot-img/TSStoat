# PROGRESS

Read `SPEC.md` first: it is the authority. This file says where the work stands.

- **Current phase: 1.** PROTOCOL.md is still missing.
- **Next action:** merge `docs/PROTOCOL.md`, then the vault and database (phase 2).

| Phase | State | Evidence |
|---|---|---|
| 0 | done, with two open points (B1, B2 in `docs/BLOCKERS.md`) | `cargo run -p tss-crypto --example signal_prototype` ends with `PROTOTYPE: PASS`; `docs/research.md`; `docs/API_COVERAGE.md` |
| 1 | in progress | `cargo xtask verify` passes; `docs/THREAT_MODEL.md` written; `docs/PROTOCOL.md` missing |
| 2 | not started | |
| 3 to 11 | not started in `main`. Parallel branches prepare 3 (crypto), 4 (stoat) and 5 (web) | |

## What verify does not cover yet

- The end-to-end step only tests the command line of the binary.
- The interface step compiles `tss-ui`. It does not bundle it yet.
- The CI workflow was never executed, because nothing is pushed.
