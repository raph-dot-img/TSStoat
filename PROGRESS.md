# PROGRESS

Read `SPEC.md` first: it is the authority. This file says where the work stands.

- **Current phase: 9.** Phases 0 to 8 are finished. The independent review of phase 7 gave 18 findings (0 critical, 4 high), all corrected with a test (`cargo test -p tss-core --test hostile --test secure`).
- **Next action:** `mention_replied` and the changed-key notice in encrypted conversations, a whole-program test of a group with an addition and a departure (SPEC.md, section 15), merge of `web.bundle` and `stoat.bundle`, the coverage, and the second independent review at the end of phase 11.

| Phase | State | Evidence |
|---|---|---|
| 0 | done | `cargo run -p tss-crypto --example signal_prototype` ends with `PROTOTYPE: PASS`; `docs/research.md`; `docs/API_COVERAGE.md` |
| 1 | done | `cargo xtask verify` ends with `TSSTOAT VERIFY: PASS`; `docs/THREAT_MODEL.md`; `docs/PROTOCOL.md` |
| 2 | done | `cargo test -p tss-store`: `i7_no_marker_reaches_the_disk`, `i7_a_record_copied_to_another_row_is_refused`, `i8_a_killed_process_keeps_ratchet_and_messages_together`, `i8_ratchet_and_message_commit_together_or_not_at_all`. Line coverage 98 %. 50,000 records load in 0.16 s (`cargo run --release -p tss-store --example load`) |
| 3 | done | `cargo test -p tss-crypto -p tss-wire`. Line coverage 97 %. The independent review found 0 critical, 1 high, 6 medium and 8 low problems. All are corrected (commits `1e468d3`, `adcf9a7`), with regression tests. 500-device groups are checked by size only |
| 4 | done | `cargo test -p tss-stoat`: MFA login, synchronisation and clear sending against `tss-mock` |
| 5 | done | `cargo test -p tss-web`: 21 attack tests. The review and its corrections are merged (ADR 0204) |
| 6 | done for clear text | `cargo test -p tss-core`: session, messages, orders and views against `tss-mock`. `cargo test -p tsstoat --test daily`: a day in Chromium with the real program, from the creation of the vault to the return after a lock. `cargo test -p tss-web`: 25 scenarios on the demonstration backend |
| 7 | done | `cargo test -p tss-core --test encrypted`: two whole programs, no marker on the server (`i3_i4_two_people_write_and_the_server_reads_nothing`), key change, lost answers, timers, messages missed while closed. `cargo test -p tsstoat --test daily i2_`: the same in two Chromium windows |
| 8 | done | `three_people_encrypt_a_group` in the same file, and `cargo test -p tss-core --test secure` |
| 9 | connected, and `tsstoat backup export` and `backup import` in the terminal (`cargo test -p tsstoat --test backup`) | `a_second_device_reads_and_writes_after_the_link`, `a_backup_gives_the_history_back`, `cargo test -p tss-core --test devices` |
| 10, 11 | started. 50,000 local messages (`cargo run --release -p tss-core --example large_history`, 4 shared CPUs, simulated server in the same process): interface ready 0.7 s and history readable 1.4 s after the passphrase, 254 MB at rest. Goals of SPEC.md: 2 s and 300 MB | user guide and README in two languages, accessibility checks with axe-core |

## What verify does not cover yet

- The end-to-end step on the release binary only tests its command line. The daily run uses the same code, built with the test feature that permits HTTP on 127.0.0.1.
- The CI workflow was never executed, because nothing is pushed.
- The Windows access rights code is type-checked for `x86_64-pc-windows-gnu`, but it never ran.
