# PROGRESS

Read `SPEC.md` first: it is the authority. This file says where the work stands.

- **Current phase: 7.** Phases 0 to 6 are finished.
- **Next action:** merge `tss-core::secure`, and connect it to `tss-core::live` (offers, encrypted messages, key changes).

| Phase | State | Evidence |
|---|---|---|
| 0 | done | `cargo run -p tss-crypto --example signal_prototype` ends with `PROTOTYPE: PASS`; `docs/research.md`; `docs/API_COVERAGE.md` |
| 1 | done | `cargo xtask verify` ends with `TSSTOAT VERIFY: PASS`; `docs/THREAT_MODEL.md`; `docs/PROTOCOL.md` |
| 2 | done | `cargo test -p tss-store`: `i7_no_marker_reaches_the_disk`, `i7_a_record_copied_to_another_row_is_refused`, `i8_a_killed_process_keeps_ratchet_and_messages_together`, `i8_ratchet_and_message_commit_together_or_not_at_all`. Line coverage 98 %. 50,000 records load in 0.16 s (`cargo run --release -p tss-store --example load`) |
| 3 | done | `cargo test -p tss-crypto -p tss-wire`. Line coverage 97 %. The independent review found 0 critical, 1 high, 6 medium and 8 low problems. All are corrected (commits `1e468d3`, `adcf9a7`), with regression tests. 500-device groups are checked by size only |
| 4 | done | `cargo test -p tss-stoat`: MFA login, synchronisation and clear sending against `tss-mock` |
| 5 | done | `cargo test -p tss-web`: 21 attack tests. The review and its corrections are merged (ADR 0204) |
| 6 | done for clear text | `cargo test -p tss-core`: session, messages, orders and views against `tss-mock`. `cargo test -p tsstoat --test daily`: a day in Chromium with the real program, from the creation of the vault to the return after a lock. `cargo test -p tss-web`: 25 scenarios on the demonstration backend |
| 7, 8 | the encryption layer is written in another branch, not merged yet | |
| 9 to 11 | not started | |

## What verify does not cover yet

- The end-to-end step on the release binary only tests its command line. The daily run uses the same code, built with the test feature that permits HTTP on 127.0.0.1.
- The CI workflow was never executed, because nothing is pushed.
- The Windows access rights code is type-checked for `x86_64-pc-windows-gnu`, but it never ran.
