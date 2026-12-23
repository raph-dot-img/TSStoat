# Proofs of the invariants

This document lists, for each invariant of `SPEC.md` section 4, what proves it: a test, a tool rule, or a review. **Gap** marks what no proof covers. `cargo xtask verify` fails if a test named here does not exist, or if an invariant names no test.

A test proves the cases that it runs, not the absence of errors. There was no external audit.

## I1. No homemade cryptography

- Tool: `cargo xtask scan` lets only `tss-crypto` depend on libsignal, age and minisign. `cargo deny` refuses OpenSSL.
- Test: the official `age` and `minisign` tools read our files, and we read theirs: `i1_the_age_tool_reads_our_files`, `i1_we_read_the_files_of_the_age_tool`, `i1_the_minisign_tool_verifies_an_identity_document`, `i1_we_verify_a_release_signed_by_the_minisign_tool`, `i1_the_official_tools_open_a_backup`, `i1_the_official_tools_open_a_link_package`.
- Review: phase 3, on `tss-crypto` and `tss-wire`.
- **Gap**: a test cannot show that no primitive is written by hand. This needs a review of each release. The choices that combine the libraries (`docs/PROTOCOL.md`) are ours, and no external person read them.

## I2. The secrets stay in the program

- Test: `i2_no_reply_and_no_event_holds_a_key_or_a_session_state`, `i2_no_reply_and_no_file_holds_the_token`, `i2_the_token_is_never_in_an_address`, `i2_secret_input_is_absent_from_debug_output`, `i1_another_program_on_the_port_gets_no_passphrase`.
- Structure: `tss-ipc`, the only format between the program and the page, does not depend on `tss-crypto`.
- The page also shows the key of an authenticator application and the recovery codes: the user must copy them (ADR 0026).
- **Gap**: the search covers the usual commands and the usual ways to write bytes, not each command nor a transformed key.

## I3. No clear text when the encryption fails

- Test, states: `i3_protected_states_never_become_clear_alone`, `i3_clear_text_needs_a_clear_state_that_the_user_saw`.
- Test, engine and conversations: `i3_never_sends_plaintext_in_encrypted_conversation` (in `tss-crypto` and in `tss-core`), `a_second_device_never_falls_back_to_clear_text`, `i3_a_new_installation_with_the_old_device_number_blocks_clear_text`, `i8_a_restored_backup_uses_no_old_key`.
- Test, outbox: `i3_a_clear_item_is_not_sent_once_the_conversation_is_protected`.
- Test, whole programs: `i3_i4_two_people_write_and_the_server_reads_nothing`, `i3_a_clear_message_that_waits_for_the_rate_limit_does_not_leave_after_the_acceptance`, `i3_a_new_channel_with_the_same_person_asks_before_clear_text`, `i3_a_clear_message_that_arrives_while_the_program_is_closed_gets_a_warning`.
- Test, late or withdrawn steps: `i3_an_acceptance_read_after_the_expiry_encrypts_the_conversation`, `i3_a_withdrawn_end_does_not_count_as_a_confirmation`, `i3_an_unknown_state_never_permits_clear_text`.
- Test, interface: `i3_a_clear_message_cannot_be_retried_once_encrypted`, `i3_words_written_encrypted_do_not_leave_in_clear`, `i3_words_written_encrypted_need_a_decision_in_clear`.

## I4. The state is always visible

- Test: `i4_the_state_is_visible_and_i5_a_key_change_blocks`, `i4_i5_a_late_answer_never_hides_a_newer_event`, `i4_each_reason_to_block_is_shown_with_its_way_out` (it does not compile when a reason is absent), all in a real browser. `i4_an_opened_conversation_keeps_its_real_security`, `i4_a_message_for_another_privacy_does_not_leave` in the program.

## I5. A key change blocks sending

- Test, engine: `i5_a_new_identity_key_blocks_until_the_user_confirms_it`, `i5_an_offer_with_another_key_is_a_key_change`, `i5_a_key_change_in_a_group_stops_its_messages`.
- Test, conversations: `i5_a_key_change_blocks_until_confirmation_and_rekey`, `i5_a_new_key_blocks_until_the_user_decides`, `i5_a_new_key_blocks_the_group_and_the_private_conversation`, `i5_the_user_can_refuse_a_forged_key`.
- Test, devices: `i5_a_restored_backup_still_sees_a_key_change`, `i5_a_stolen_device_forces_a_new_identity`.
- Test, interface: `i5_a_decision_applies_only_to_the_key_that_was_shown`.
- **Gap**: a key that changed after a backup and before its restoration is not visible until the contact sends an offer. The first contact is trust on first use.

## I6. The Stoat server is hostile

- Test, moved, modified or forged messages: `i6_a_message_moved_to_another_place_is_refused`, `i6_a_group_message_moved_to_another_place_is_refused`, `i6_every_modified_byte_is_refused`, `i6_the_server_cannot_move_a_message`, `i6_forged_authors_and_channels_are_refused`, `i6_only_the_author_edits_a_text`, `i6_nobody_else_can_be_me`, `i6_ciphertext_and_forged_previews_are_not_shown`.
- Test, another person or a copied name: `i6_a_channel_that_changes_its_person_sends_nothing`, `i6_another_person_behind_the_channel_gets_nothing`, `i6_a_copied_logical_id_erases_only_its_own_line`, `i6_a_copied_file_name_does_not_replace_the_file`.
- Test, history: `i6_a_message_id_from_the_future_moves_no_position`, `i6_a_page_without_progress_ends_the_catch_up`, `i6_one_broken_file_does_not_hide_the_next_messages`, `i6_the_server_cannot_choose_the_timer_or_the_edit`.
- Test, members: `i6_a_phantom_member_or_device_blocks_the_message`, `i6_a_new_member_blocks_the_group_until_the_confirmation`, `i6_different_member_lists_give_a_warning`, `i6_an_added_member_is_visible`.
- Test, order: `i6_dropped_events_are_found_in_the_history`, `i6_replayed_and_reordered_events_are_visible_to_the_caller`, `i6_catch_up_ends_when_the_server_repeats_a_page`, `i6_any_order_of_events_keeps_the_state_consistent`.
- Test, size and format: `i6_giant_answers_are_cut`, `i6_nested_groups_are_bounded`, `i6_random_bytes_never_panic`, `i6_a_member_cannot_make_our_records_look_damaged`, `i6_arbitrary_events_do_not_stop_the_client`, `i6_no_text_makes_the_parser_panic`.
- Test, network: `i6_a_download_never_leaves_the_file_server`, `i6_a_redirect_cannot_leave_the_file_server`, `i6_a_public_instance_cannot_point_at_the_local_network`, `i6_private_addresses_are_recognised`, `i6_a_limited_authority_keeps_its_limits`.
- Fuzzing: envelope, received ciphertexts, identity document, passphrase file, backup, link package and archive data (`crates/tss-crypto/fuzz`, `crates/tss-core/fuzz`). Markdown (`crates/tss-ui/fuzz`). Commands of the page and raw requests to the local server, HTTP and WebSocket (`crates/tss-web/fuzz`). Stoat events (`crates/tss-stoat/fuzz`); this target also checks that an account outside a channel gets no permission in it. Each target ran for 10 minutes on 2026-12-22 without a crash.
- **Gap**: a server that deletes or delays messages is not always visible.

## I7. Nothing sensitive at rest in clear

- Test, disk: `i7_no_marker_reaches_the_disk`, `i7_every_file_is_private`, `i7_account_secrets_stay_out_of_files_and_events`, `i7_a_record_copied_to_another_row_is_refused`, `i7_core_dumps_are_disabled`.
- Test, logs and errors: `i7_errors_and_debug_output_hide_content`, `i7_errors_and_debug_output_hide_the_content`, `i7_debug_output_hides_the_content`, `i7_debug_output_hides_the_text`, `i7_debug_output_hides_secrets`, `i7_debug_output_has_no_secret`, `i7_debug_texts_hold_no_secret`, `i7_debug_hides_the_text`, `i7_a_secret_header_is_hidden`.
- Test, page: `i7_nothing_comes_back_after_the_lock`, `i7_the_page_empties_when_the_program_is_gone`.
- **Gap**: swap and hibernation, and the memory of the browser (`docs/THREAT_MODEL.md`, section 4).
- **Gap**: access rights on Windows were never tested on Windows.

## I8. A message key is used once

- Test, whole program: `i8_a_brutal_stop_loses_no_message_and_uses_no_key_twice`, `a_message_sent_again_much_later_is_readable`.
- Test, late sending: `i8_a_message_that_leaves_late_gets_a_new_key_and_keeps_its_name`.
- Test, engine: `i8_each_message_is_read_exactly_once`, `i8_a_failed_save_gives_no_message_and_a_replay_is_refused`, `i8_the_engine_refuses_work_before_the_previous_result_is_saved`.
- Test, database: `i8_ratchet_and_message_commit_together_or_not_at_all`, `i8_a_killed_process_keeps_ratchet_and_messages_together`, `i8_behaves_like_a_map`.
- Test, sending: `i8_each_try_sends_the_same_bytes`, `i8_a_lost_answer_does_not_make_a_second_message`, `i8_a_crash_after_the_send_is_repaired_at_the_next_start`, `i8_a_stop_between_stoat_and_the_database_is_repaired_by_the_history`, `i8_a_lost_answer_is_found_by_its_nonce`, `i8_i9_writes_are_never_repeated_after_a_doubt`, `i8_a_command_finishes_when_the_page_leaves`, `i8_a_second_try_after_a_lost_answer_is_the_same_message`.
- Test, copies: `i8_a_restored_backup_uses_no_old_key`, `a_linked_device_has_the_history_and_joins_the_conversation`.
- **Gap**: if somebody puts back an old copy of the whole profile directory (disk snapshot, file backup, cloned virtual machine), the old ratchet state comes back, and the next message can use a key again. The program does not detect it. The user must use the backup of TSStoat, not a copy of the directory.

## I9. A human action before each write

- Test: `i9_a_write_route_needs_a_human_action`, `i9_reading_and_receiving_write_nothing`, `i9_nothing_leaves_by_itself_after_a_restart`, `i8_i9_writes_are_never_repeated_after_a_doubt`.
- Structure: each write of `tss-stoat` takes a `HumanAction`. `Secure::receive` returns no message to send.
- **Gap**: any crate can make a `HumanAction`. The compiler does not prove that a click exists. Each call of `HumanAction::from_click` needs a review. The independent review of phase 7 read the ones of `tss-core`: receiving, reconnecting and restarting write nothing.

## I10. No telemetry

- Test: `i10_the_instance_configuration_is_checked`, `i10_link_images_go_through_the_proxy_of_the_instance`, `i6_a_download_never_leaves_the_file_server`.
- Test, the manual search for a new version: `i10_redirects_stay_at_github`.
- Test, proxy: `i10_all_the_traffic_goes_through_the_proxy`, `i10_behind_a_proxy_no_name_is_looked_up_here`, `i10_nothing_goes_around_the_proxy_from_the_first_connection`, `i10_a_sign_in_without_the_proxy_fails_and_stays_silent`, `i10_a_change_of_route_locks_the_vault`, `i10_the_search_goes_through_the_proxy_or_fails`, `i10_tor_is_chosen_before_the_first_connection`. The simulated server announces a port that is a trap, and only the proxy leads to the real one: `the_trap_sees_a_direct_connection` checks the trap itself.
- Structure: only `tss-stoat` opens connections to the outside, with one exception. `tsstoat update check` contacts GitHub (`crates/tsstoat/src/update.rs`), only when the user types this command. The interface never does.
- **Gap**: no test records all the connections of the release program.
- **Gap**: the behaviour behind a proxy was never tested on Windows or macOS, nor with the real Stoat instance.

## I11. No unsafe code

- Tool: `#![forbid(unsafe_code)]` is at the root of each crate. `cargo xtask scan` checks it, and `i11_crate_root_without_forbid_is_reported` checks the scan.
- The dependencies contain unsafe code, BoringSSL and SQLite included.

## I12. Honesty

- Test, interface: `i12_the_panel_tells_who_reads_the_next_message`.
- Test: `i12_a_backup_of_an_unknown_key_is_not_called_authentic`.
- Text: `docs/THREAT_MODEL.md`, section 4, and the page "Limits" of the interface say what is not protected, and that there was no external audit.
- Review: on 2026-12-22, all the texts of the interface were read against the real functions, and the false ones were corrected. The new texts of the panel "Who can read?" were read in the same way on 2026-12-23.
- **Gap**: a test cannot judge a text. Each new text needs a review.
