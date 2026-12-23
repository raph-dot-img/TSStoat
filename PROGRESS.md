# PROGRESS

Read `SPEC.md` first: it is the authority. This file says where the work stands.

- **Current phase: 11.** Phases 0 to 10 are finished. The last independent review (phase 11) gave 7 findings (0 critical, 1 high), all corrected. The independent review of phase 7 gave 18 findings (0 critical, 4 high), all corrected with a test (`cargo test -p tss-core --test hostile --test secure`).
- **Next action:** the maintainer reads the final report, then follows `docs/RELEASING.md`. `cargo xtask verify` passed from a clean clone of `9155846`, on `d092a29` (SHA-512 checksums, ADR 0002), and with the dedicated release key (ADR 0003), on 2026-12-22.

| Phase | State | Evidence |
|---|---|---|
| 0 | done | `cargo run -p tss-crypto --example signal_prototype` ends with `PROTOTYPE: PASS`; `docs/research.md`; `docs/API_COVERAGE.md` |
| 1 | done | `cargo xtask verify` ends with `TSSTOAT VERIFY: PASS`; `docs/THREAT_MODEL.md`; `docs/PROTOCOL.md` |
| 2 | done | `cargo test -p tss-store`: `i7_no_marker_reaches_the_disk`, `i7_a_record_copied_to_another_row_is_refused`, `i8_a_killed_process_keeps_ratchet_and_messages_together`, `i8_ratchet_and_message_commit_together_or_not_at_all`. Line coverage 98 %. 50,000 records load in 0.16 s (`cargo run --release -p tss-store --example load`) |
| 3 | done | `cargo test -p tss-crypto -p tss-wire`. Line coverage 97 %. The independent review found 0 critical, 1 high, 6 medium and 8 low problems. All are corrected (commits `1e468d3`, `adcf9a7`), with regression tests. 500-device groups are checked by size only |
| 4 | done | `cargo test -p tss-stoat`: MFA login, synchronisation and clear sending against `tss-mock` |
| 5 | done | `cargo test -p tss-web`: 21 attack tests. The review and its corrections are merged (ADR 0204) |
| 6 | done | `cargo test -p tss-core`: session, messages, orders and views against `tss-mock`. `cargo test -p tsstoat --test daily`: a day in Chromium with the real program, from the creation of the vault to the return after a lock. `cargo test -p tss-web`: 33 scenarios on the demonstration backend |
| 7 | done | `cargo test -p tss-core --test encrypted`: two whole programs, no marker on the server (`i3_i4_two_people_write_and_the_server_reads_nothing`), key change, lost answers, timers, messages missed while closed. `cargo test -p tsstoat --test daily i2_`: the same in two Chromium windows |
| 8 | done | `three_people_encrypt_a_group` in the same file, with an addition and a departure, and `cargo test -p tss-core --test secure` |
| 9 | done | `cargo test -p tsstoat --test backup` (`backup export` and `backup import` in the terminal), `a_second_device_reads_and_writes_after_the_link`, `a_backup_gives_the_history_back`, `cargo test -p tss-core --test devices` |
| 10 | done | `docs/API_COVERAGE.md`: no function without a state. On 2026-12-22 the online API is version 0.16.6, and its description is identical to the frozen one. French and English, accessibility checks with axe-core, notifications (`cargo test -p tss-web --test browser`) |
| 11 | done, except what needs GitHub and other machines (see below). `cargo xtask verify` from a clean clone: `TSSTOAT VERIFY: PASS`. `i8_a_brutal_stop_loses_no_message_and_uses_no_key_twice`: 12 brutal stops during the sending and the receiving. 10 minutes of fuzzing for each target. Line coverage 92.8 % (without `tss-ui` and `xtask`). 50,000 local messages (`cargo run --release -p tss-core --example large_history`, 4 shared CPUs, simulated server in the same process): interface ready 0.7 s and history readable 1.4 s after the passphrase, 254 MB at rest. Goals of SPEC.md: 2 s and 300 MB | user guide and README, `docs/RELEASING.md`, `docs/BUILDING.md` |

## Version 0.2, in progress

- Test build: the branch has the three functions together, with the version number 0.1.99. This number is never released: `update check` then offers 0.2.0. Set 0.2.0 before the release.
- Proxy and Tor (ADR 0101): done on its branch. Evidence: `cargo test -p tss-stoat --test it proxy::`, `cargo test -p tss-core --test proxy`, `cargo test -p tsstoat --test daily i10_`. Still to try by hand: the real Stoat instance through Tor (sign-in, events, files), Tor Browser, Windows and macOS.

## Known limits

- Two error texts are not precise: a sixth device gives "the encryption failed", and a backup of another account gives "you do not have the permission".
- If the history cannot record that Stoat has an edit (a damaged database, for example), the deletion of its message is refused until the next start, because the edit could stay on the server.

## What verify does not cover yet

- The settings of the Stoat account (ADR 0026) were tried on the simulated server only.
- The end-to-end step on the release binary only tests its command line. The daily run uses the same code, built with the test feature that permits HTTP on 127.0.0.1.
- Only the CI runs the tests on Linux ARM, macOS and Windows: see the checks of pull request 1. Its first runs, on 2026-12-22, found two defects of the program, now corrected with a test each: a hole in the list of messages, and a deleted message that came back.
- The release workflow was never executed: it needs a tag. `Windows build` ran once on `develop` (`d092a29`): the native build, `version` and `doctor` passed on Windows Server 2025, then the upload failed because the artifact storage of the account was full. The release workflow also uses this storage.
- On 2026-12-22 the maintainer tested by hand on the real Stoat instance: a private encrypted conversation between a Windows and a Linux client, with text and one picture, and `doctor` without an error. Groups, a second device and the restore of a backup were never tried there. Nobody ever used the program on macOS.
- The corrections that followed the last independent review, among them the new encryption of a late message, have tests but no second independent reading.
