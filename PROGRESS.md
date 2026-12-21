# PROGRESS

Read `SPEC.md` first: it is the authority. This file says where the work stands.

- **Current phase: 2 finished.** Phases 3 (crypto), 4 (stoat) and 5 (web) are prepared in parallel branches.
- **Next action:** merge the pairwise and group parts of `tss-crypto`, then the phase 3 review.

| Phase | State | Evidence |
|---|---|---|
| 0 | done, with one open point (B2 in `docs/BLOCKERS.md`) | `cargo run -p tss-crypto --example signal_prototype` ends with `PROTOTYPE: PASS`; `docs/research.md`; `docs/API_COVERAGE.md` |
| 1 | done | `cargo xtask verify` ends with `TSSTOAT VERIFY: PASS`; `docs/THREAT_MODEL.md`; `docs/PROTOCOL.md` |
| 2 | done | `cargo test -p tss-store`: `i7_no_marker_reaches_the_disk`, `i7_a_record_copied_to_another_row_is_refused`, `i8_a_killed_process_keeps_ratchet_and_messages_together`, `i8_ratchet_and_message_commit_together_or_not_at_all`. Line coverage 98 %. 50,000 records load in 0.16 s (`cargo run --release -p tss-store --example load`) |
| 3 | in progress | `tss-wire` merged. Sessions, groups, files and signatures, then the review, are missing |
| 4 | code merged before phase 3 is closed, because threads work in parallel | `cargo test -p tss-stoat`: MFA login, synchronisation and clear sending against `tss-mock` |
| 5 | in progress | `tss-web` and its attack tests merged. The review is missing |
| 6 to 11 | not started in `main` | |

## What verify does not cover yet

- The end-to-end step only tests the command line of the binary.
- The interface step compiles `tss-ui`. It does not bundle it yet.
- The CI workflow was never executed, because nothing is pushed.
- The Windows access rights code is type-checked for `x86_64-pc-windows-gnu`, but it never ran.
