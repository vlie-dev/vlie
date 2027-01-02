// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Canonical file interning, editor overlays, encoding decode,
//! TextLoader / DiskReader, native watcher, and ChangePipeline
//! (SPC-0140).
//!
//! Provides a unified abstraction over file contents (disk, editor buffers, generated sources)
//! with snapshot-consistent views, content hashing, and a dual-channel change pipeline.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Sparse physical storage has one slot per retained source and none per view; all views share the same value. | a pure data structure or algorithm | REQ-1086 | `tests/crates/vlie-core-tests/tests/file_identity.rs::sparse_file_table_has_four_physical_slots_and_views_share_the_primary_slot` |
//! | Sparse snapshots preserve deterministic ascending order in `all_files` and `snapshot_for_scanner`. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs_identity_namespace_contract.rs::sparse_validated_snapshot_keeps_sparse_entry_storage_and_ascending_order` |
//! | Unreserved, invalid, and reserved preferred IDs never advance the VFS allocator. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs_identity_namespace_contract.rs::unreserved_and_reserved_preferred_ids_never_advance_allocator` |
//! | The VFS allocator issues `FileId::MAX` once and refuses allocation at the reserved boundary without wrapping. | an error path that no source file can reach | REQ-8253 | `tests/crates/vlie-core-tests/tests/file_identity.rs::allocator_issues_max_once_and_panics_at_reserved_boundary` |
//! | Preferred identities cannot reuse occupied primary or compilation-view IDs. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs_identity_namespace_contract.rs::allocator_refuses_occupied_preferred_primary_and_view_ids` |
//! | Preferred IDs never collide with existing compilation views. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::preferred_id_never_collides_with_an_existing_compilation_view` |
//! | Temporary VFS clones allocate disjoint valid IDs concurrently and reuse prior clone IDs safely. | concurrency or cancellation | REQ-8253 | `tests/it/vfs.rs::concurrent_clones_allocate_disjoint_valid_file_ids` |
//! | Sparse overlay edits reject unregistered, reserved, and gap IDs and suppress disk events on overlaid views. | an error path that no source file can reach | REQ-1085 | `tests/it/vfs.rs::sparse_overlay_rejects_unregistered_ids_and_ignores_disk_events` |
//! | A finite full disk channel drops each real event once and shares the count between all producers and receiver. | concurrency or cancellation | REQ-8256 | `tests/it/public_api/channel.rs::a_full_channel_counts_each_drop_across_senders` |
//! | A refused wake marker consumes no drop count. | concurrency or cancellation | REQ-1088 | `tests/it/vfs_disk_channel_contract.rs::a_refused_wake_marker_is_not_a_drop` |
//! | Overlay bursts share a wake slot and wake traffic cannot extend a receive deadline. | concurrency or cancellation | REQ-8255 | `tests/it/vfs_disk_channel_contract.rs::overlay_burst_coalesces_wakes_without_dropping_disk_events_or_overrunning_timeout` |
//! | Unrepresentably large receive deadlines wait for the next event and terminate on disconnection. | concurrency or cancellation | REQ-8256 | `tests/it/vfs_disk_channel_contract.rs::an_endless_timeout_waits_for_the_next_event` |
//! | An empty disk batch never has a due time. | a pure data structure or algorithm | REQ-8256 | `tests/it/public_api/debouncer.rs::an_empty_batch_never_closes` |
//! | The first event starts the debounce window. | a pure data structure or algorithm | REQ-8256 | `tests/it/public_api/debouncer.rs::a_batch_closes_one_window_after_its_first_event` |
//! | Bulk threshold extends the window and the hard cap limits that extension. | a pure data structure or algorithm | REQ-8256 | `tests/it/public_api/debouncer.rs::the_hard_deadline_caps_the_bulk_window` |
//! | An overflowing duration never forms a premature deadline. | an error path that no source file can reach | REQ-8256 | `tests/it/public_api/debouncer.rs::windows_too_long_to_add_never_close` |
//! | Coalescing retains one event per path. | a pure data structure or algorithm | REQ-8256 | `tests/it/public_api/debouncer.rs::coalesce_keeps_one_event_per_path` |
//! | The batcher emits coalesced batches and terminates after sender disconnection. | concurrency or cancellation | REQ-8256 | `tests/it/vfs_disk_batcher_contract.rs::the_batcher_emits_coalesced_batches_and_ends_with_its_senders` |
//! | An editor can interrupt a disk batch wait without losing buffered events. | concurrency or cancellation | REQ-1088 | `tests/it/pipeline_ordering.rs::an_overlay_interrupts_a_disk_batch_wait` |
//! | Continuous traffic on either channel cannot starve the disk batch. | concurrency or cancellation | REQ-8255 | `tests/it/pipeline_ordering.rs::queued_overlays_on_every_call_do_not_starve_disk_events` |
//! | A full pipeline channel counts refused disk events. | concurrency or cancellation | REQ-8256 | `tests/it/change_pipeline.rs::backpressure_drops_disk_events_and_increments_counter` |
//! | Pipeline metrics count applied events. | a pure data structure or algorithm | REQ-8256 | `tests/it/change_pipeline.rs::metrics_track_applied_events` |
//! | Invalid or unopened overlay clears produce no applied change and valid edits continue. | an error path that no source file can reach | REQ-1085 | `tests/it/public_api/pipeline.rs::clear_for_unopened_identity_is_counted_without_an_applied_change` |
//! | An abandoned snapshot request does not prevent subsequent replies. | concurrency or cancellation | REQ-1095 | `tests/it/public_api/pipeline.rs::a_disconnected_snapshot_reply_does_not_prevent_later_replies` |
//! | A long debounce window does not prevent snapshot responses. | concurrency or cancellation | REQ-1095 | `tests/it/pipeline_ordering.rs::a_snapshot_request_is_answered_during_a_long_disk_window` |
//! | Disk changes are ignored while the editor holds an overlay. | a pure data structure or algorithm | REQ-1085 | `tests/it/pipeline_ordering.rs::a_disk_event_for_a_file_overlaid_through_the_sender_is_ignored` |
//! | Unregistered overlay identity leaves state intact and valid edits continue. | an error path that no source file can reach | REQ-1085 | `tests/it/change_pipeline.rs::review_pipeline_ignores_unknown_overlay_identity` |
//! | Clearing an oversized overlay marks it deleted until the disk fits again. | an error path that no source file can reach | REQ-1089 | `tests/it/change_pipeline.rs::clearing_an_oversized_overlay_marks_vfs_deleted_and_recreates_when_shrunk` |
//! | Malformed UTF-8 bytes group as the Java decoder groups them. | a pure data structure or algorithm | REQ-1091 | `tests/it/public_api/encoding.rs::malformed_utf8_groups_as_the_java_decoder_does` |
//! | UTF-16 reports unpaired surrogates and a trailing odd byte. | a pure data structure or algorithm | REQ-1091 | `tests/it/public_api/encoding.rs::utf16_reports_unpaired_surrogates_and_odd_trailing_byte` |
//! | Shift JIS reports invalid leads, trails and truncated sequences. | a pure data structure or algorithm | REQ-1091 | `tests/it/public_api/encoding.rs::shift_jis_reports_invalid_lead_trail_and_eof_bytes` |
//! | Every reported undecodable sequence points to its actual replacement character. | a property over generated input | REQ-8269 | `tests/it/vfs_encoding_contract.rs::any_bytes_decode_with_each_sequence_at_a_replacement_character` |
//! | NUL detection is limited to the first eight KiB. | a pure data structure or algorithm | REQ-1092 | `tests/it/public_api/encoding.rs::a_nul_in_the_first_8_kib_marks_a_binary_file` |
//! | UTF-8 strips its byte order mark. | a pure data structure or algorithm | REQ-1093 | `tests/it/public_api/encoding.rs::a_utf8_byte_order_mark_is_stripped` |
//! | Edits preserve byte order marks and legacy source charsets. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::edits_preserve_byte_order_marks_and_legacy_charsets` |
//! | Lossless edits reject undecodable input and unrepresentable output. | an error path that no source file can reach | REQ-8254 | `tests/it/public_api/encoding.rs::edits_reject_lossy_input_and_output` |
//! | New file encoders refuse unsupported source encodings. | an error path that no source file can reach | REQ-8254 | `tests/it/public_api/encoding.rs::new_file_encoding_rejects_unsupported_charsets` |
//! | New file encoders preserve explicit UTF-16 byte order without adding a BOM. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::new_file_encoding_preserves_explicit_byte_order_without_inserting_bom` |
//! | New file encoders refuse binary and unrepresentable text. | an error path that no source file can reach | REQ-8254 | `tests/it/public_api/encoding.rs::new_file_encoding_rejects_unrepresentable_text_and_binary_output` |
//! | Exclusion patterns match complete components. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::directory_patterns_match_complete_components` |
//! | Source discovery honors the nearest ignore rule. | a pure data structure or algorithm | REQ-1090 | `tests/it/public_api/exclusion.rs::walk_unignored_sources_lets_the_nearest_ignore_rule_decide` |
//! | Generated source roots are admitted through excluded parents. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::generated_source_root_directory_itself_is_not_excluded` |
//! | A failed walk preserves the I/O error kind. | an error path that no source file can reach | REQ-1095 | `tests/it/public_api/exclusion.rs::walk_unignored_sources_preserves_error_kind` |
//! | Reader clones retain the registered roots from their own revision. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/reader.rs::review_reader_clones_keep_their_own_registered_roots` |
//! | Kotlin always decodes as UTF-8 beside a differently encoded Java source. | a pure data structure or algorithm | REQ-8270 | `tests/it/public_api/reader.rs::a_kotlin_file_decodes_as_utf8_under_a_root_with_a_javac_encoding` |
//! | Actual bytes read enforce the size limit even after a file grows. | an error path that no source file can reach | REQ-1089 | `tests/it/vfs_reader_limits.rs::review_source_reads_are_bounded_by_actual_bytes` |
//! | Only regular files are read, and files over the size limit are refused. | an error path that no source file can reach | REQ-1089 | `tests/it/public_api/reader.rs::a_read_refuses_what_is_no_regular_file_within_the_limit` |
//! | The first registration of a root decides its classification and component boundaries are respected. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/registry.rs::review_source_root_lookup_keeps_first_match_and_component_boundaries` |
//! | The nearest registered source root decides durability. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/registry.rs::classify_longest_prefix` |
//! | An unrelated path has no source-root classification. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/registry.rs::classify_no_match` |
//! | Known-file scanning distinguishes failure to read from absence. | an error path that no source file can reach | REQ-1095 | `tests/it/public_api/scanner.rs::known_scan_distinguishes_unreadable_sources_from_absence` |
//! | A scan catches a content edit despite unchanged modification time. | concurrency or cancellation | REQ-1095 | `tests/it/vfs_scanner_contract.rs::a_pass_reports_an_edit_that_kept_its_modification_time` |
//! | A trigger cannot block on a full scanner control channel. | concurrency or cancellation | REQ-1095 | `tests/it/vfs_scanner_contract.rs::scan_now_never_blocks_when_control_channel_is_full` |
//! | A dropped scanner handle terminates its waiting thread. | concurrency or cancellation | REQ-1095 | `tests/it/public_api/scanner.rs::dropping_scanner_handle_terminates_sleeping_thread_promptly` |
//! | A lazy text read verifies hash, encoding and undecodable bytes. | a pure data structure or algorithm | REQ-8269 | `tests/it/public_api/text_source.rs::load_verifies_hash_and_preserves_encoding_and_undecodable` |
//! | Lazy registration rejects unknown content hashes, missing files and disconnected senders. | an error path that no source file can reach | REQ-8304 | `tests/it/public_api/text_source.rs::registration_rejects_unknown_hash_missing_file_and_disconnected_sender` |
//! | Concurrent lazy readers report a mismatch once. | concurrency or cancellation | REQ-8304 | `tests/it/public_api/text_source.rs::load_reports_hash_mismatch_once_across_concurrent_callers` |
//! | A lazy reader retries after backpressure refuses its notification. | concurrency or cancellation | REQ-8304 | `tests/it/public_api/text_source.rs::load_retries_reporting_after_full_channel_drop` |
//! | Source extension lookup matches exact spelling and distinguishes script languages. | a pure data structure or algorithm | — | `tests/it/public_api/types.rs::extensions_select_the_language_by_exact_spelling` |
//! | Only the final extension decides the language. | a pure data structure or algorithm | — | `tests/it/public_api/types.rs::path_language_uses_only_the_final_extension` |
//! | A read stage captures only admitted and held paths. | a pure data structure or algorithm | REQ-1089 | `tests/it/vfs_disk_stage_admission.rs::staging_reads_only_admitted_or_held_paths` |
//! | An incomplete directory observation leaves unobserved members intact. | an error path that no source file can reach | REQ-1095 | `tests/it/vfs_disk_stage_admission.rs::an_incomplete_directory_stage_reports_unread_paths_without_deleting_members` |
//! | A staged failed read retires a source only on confirmed absence. | an error path that no source file can reach | REQ-8266 | `tests/it/vfs_disk_stage_admission.rs::a_read_failure_retires_a_file_only_for_confirmed_absence` |
//! | A missing source arrival never gets an identity. | an error path that no source file can reach | REQ-8266 | `tests/it/public_api/validation.rs::absent_new_source_never_acquires_an_identity` |
//! | A settled path in a delayed stage preserves newer content and arrivals. | a pure data structure or algorithm | REQ-1094 | `tests/it/public_api/validation.rs::a_stage_leaves_what_a_later_event_settled` |
//! | Authoritative undecodable bytes are compared even when a lazy text hash matches. | a pure data structure or algorithm | REQ-1094 | `tests/it/public_api/validation.rs::lazy_entry_forwards_first_authoritative_read_for_same_hash_encoding_edits` |
//! | A held file replaced by a directory reports unread without retiring its identity. | an error path that no source file can reach | REQ-8266 | `tests/it/public_api/validation.rs::held_file_replaced_by_directory_is_classified_unread_and_recovers` |
//! | An unadmitted path is excluded from rescans and direct source arrivals. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/validation.rs::an_excluded_path_is_never_interned` |
//! | A file that grows beyond the limit leaves until it shrinks. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/validation.rs::a_held_file_that_outgrows_the_limit_leaves_until_it_shrinks` |
//! | The live physical subtree index tracks deletions and overlay restoration. | a pure data structure or algorithm | REQ-1086 | `tests/it/public_api/overlay.rs::indexed_physical_subtrees_follow_live_membership` |
//! | Closing a buffer reloads disk content with the configured encoding. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/overlay.rs::remove_overlay_reloads_with_source_root_encoding_and_undecodable` |
//! | Closing a buffer on a nonregular path propagates the read error and preserves the identity. | an error path that no source file can reach | REQ-1085 | `tests/it/public_api/overlay.rs::remove_overlay_propagates_read_error_without_marking_deleted` |
//! | Canonicalization re-resolves symlink ancestors across nonexistent parent traversal. | a pure data structure or algorithm | REQ-1087 | `tests/it/public_api/canonical_path.rs::canonical_path_resolves_symlink_ancestor_across_nonexistent_parent_traversal` |
//! | Watcher recovery reports each registered root when an event requests a rescan. | an error path that no source file can reach | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::review_watcher_rescan_flag_recovers_registered_paths` |
//! | Only watch exhaustion chooses the polling fallback. | an error path that no source file can reach | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::only_running_out_of_watches_falls_back_to_polling` |
//! | Directory renames translate from, to and paired events. | a pure data structure or algorithm | REQ-8259 | `tests/it/vfs_watcher_event_contract.rs::rename_events_map_from_to_and_both_for_directory_renames` |
//! | A watched file survives recreation and recovers its registration. | concurrency or cancellation | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::a_watched_file_survives_recreation_and_recovers_as_a_file` |
//! | Native read and edit adapters enforce workspace and library grants. | a pure data structure or algorithm | REQ-1085 | `tests/confined_reader.rs::both_readers_enforce_workspace_and_library_grants` |
//! | Disk modified produces validated change. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::disk_modified_produces_validated_change` |
//! | Disk created interns and reads new file. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::disk_created_interns_and_reads_new_file` |
//! | Disk deleted produces empty content change. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::disk_deleted_produces_empty_content_change` |
//! | Disk deleted then recreated with same bytes reuses file id. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::disk_deleted_then_recreated_with_same_bytes_reuses_file_id` |
//! | Disk deleted then recreated via modified event emits created. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::disk_deleted_then_recreated_via_modified_event_emits_created` |
//! | No change when content identical. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::no_change_when_content_identical` |
//! | Overlay event has low durability. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::overlay_event_has_low_durability` |
//! | Disk event silenced when overlay active. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::disk_event_silenced_when_overlay_active` |
//! | Multiple disk events for same file deduplicated. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::multiple_disk_events_for_same_file_deduplicated` |
//! | High durability source root is classified correctly. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::high_durability_source_root_is_classified_correctly` |
//! | Native watcher detects file creation. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::native_watcher_detects_file_creation` |
//! | Native watcher excludes target directory. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::native_watcher_excludes_target_directory` |
//! | With debouncer applies custom debounce settings. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::with_debouncer_applies_custom_debounce_settings` |
//! | Process returns overlay immediately without waiting for disk batch. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::process_returns_overlay_immediately_without_waiting_for_disk_batch` |
//! | Background scanner detects unreported modify delete and create. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::background_scanner_detects_unreported_modify_delete_and_create` |
//! | A dropped disk event is repaired by the next scanner pass. | a pure data structure or algorithm | REQ-8259 | `tests/it/change_pipeline.rs::a_dropped_disk_event_is_repaired_by_the_next_scanner_pass` |
//! | Every overlay returns whenever its wake marker arrives. | concurrency or cancellation | REQ-8255 | `tests/it/pipeline_ordering.rs::every_overlay_returns_whenever_its_wake_marker_arrives` |
//! | Sustained disk traffic still closes each batch. | a pure data structure or algorithm | REQ-8255 | `tests/it/pipeline_ordering.rs::sustained_disk_traffic_still_closes_each_batch` |
//! | Clearing an overlay through the sender reverts to the disk. | a pure data structure or algorithm | REQ-8255 | `tests/it/pipeline_ordering.rs::clearing_an_overlay_through_the_sender_reverts_to_the_disk` |
//! | A reported deletion is validated exactly once. | a pure data structure or algorithm | REQ-8255 | `tests/it/pipeline_ordering.rs::a_reported_deletion_is_validated_exactly_once` |
//! | A directory event rescans its source files. | a pure data structure or algorithm | REQ-8255 | `tests/it/pipeline_ordering.rs::a_directory_event_rescans_its_source_files` |
//! | Zero capacity channel refuses events without a waiting receiver. | concurrency or cancellation | REQ-8255 | `tests/it/public_api/channel.rs::zero_capacity_channel_refuses_events_without_a_waiting_receiver` |
//! | Overlay sender does not wake when its receiver is gone. | concurrency or cancellation | REQ-8255 | `tests/it/public_api/channel.rs::overlay_sender_does_not_wake_when_its_receiver_is_gone` |
//! | Default matches with defaults and exposes accessors. | a pure data structure or algorithm | REQ-8256 | `tests/it/public_api/debouncer.rs::default_matches_with_defaults_and_exposes_accessors` |
//! | The bulk threshold extends the window. | a pure data structure or algorithm | REQ-8256 | `tests/it/public_api/debouncer.rs::the_bulk_threshold_extends_the_window` |
//! | Coalesced events cover every transition and reset between batches. | a pure data structure or algorithm | REQ-8256 | `tests/it/public_api/debouncer.rs::coalesced_events_cover_every_transition_and_reset_between_batches` |
//! | Zero window and first event bulk threshold close at exact boundary. | a pure data structure or algorithm | REQ-8256 | `tests/it/public_api/debouncer.rs::zero_window_and_first_event_bulk_threshold_close_at_exact_boundary` |
//! | Valid utf8 decodes with no sequence. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::valid_utf8_decodes_with_no_sequence` |
//! | Each bad byte is one sequence at its replacement character. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::each_bad_byte_is_one_sequence_at_its_replacement_character` |
//! | A sequence the end of the file cuts is one. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::a_sequence_the_end_of_the_file_cuts_is_one` |
//! | Us ascii reports every byte above 7f. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::us_ascii_reports_every_byte_above_7f` |
//! | Iso 8859 1 maps every byte. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::iso_8859_1_maps_every_byte` |
//! | Windows 1252 reports its five undefined bytes. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::windows_1252_reports_its_five_undefined_bytes` |
//! | Clean utf16 with and without bom reports nothing. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::clean_utf16_with_and_without_bom_reports_nothing` |
//! | An unknown or undecodable encoding decodes as utf8 and reports nothing. | an error path that no source file can reach | REQ-8254 | `tests/it/public_api/encoding.rs::an_unknown_or_undecodable_encoding_decodes_as_utf8_and_reports_nothing` |
//! | Utf16 reads only when the build states it. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::utf16_reads_only_when_the_build_states_it` |
//! | An empty file decodes to nothing. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::an_empty_file_decodes_to_nothing` |
//! | Fixed endian utf16 retains bom as text and round trips. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/encoding.rs::fixed_endian_utf16_retains_bom_as_text_and_round_trips` |
//! | Shift jis edit rejects standalone u0080 but preserves valid trail byte. | an error path that no source file can reach | REQ-8254 | `tests/it/public_api/encoding.rs::shift_jis_edit_rejects_standalone_u0080_but_preserves_valid_trail_byte` |
//! | Generated source build config is excluded with or without type. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::review_generated_source_build_config_is_excluded_with_or_without_type` |
//! | Builtins exclude directories. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::builtins_exclude_directories` |
//! | Builtins exclude target. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::builtins_exclude_target` |
//! | Not excluded regular file. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::not_excluded_regular_file` |
//! | Is build config java. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::is_build_config_java` |
//! | Is build config recognizes arbitrarily named precompiled script plugins. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::is_build_config_recognizes_arbitrarily_named_precompiled_script_plugins` |
//! | Is excluded treats build scripts as excluded. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::is_excluded_treats_build_scripts_as_excluded` |
//! | Glob match directory pattern. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::glob_match_directory_pattern` |
//! | Is excluded with type file. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::is_excluded_with_type_file` |
//! | Is excluded with type directory. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::is_excluded_with_type_directory` |
//! | Exclude jar files. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::exclude_jar_files` |
//! | Exclude class files. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::exclude_class_files` |
//! | Exclude gradle directory. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::exclude_gradle_directory` |
//! | Exclude idea directory. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::exclude_idea_directory` |
//! | Exclude git directory. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::exclude_git_directory` |
//! | Exclude vlie directory. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::exclude_vlie_directory` |
//! | Default exclusion set. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::default_exclusion_set` |
//! | Failed source walk logs completed count. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::failed_source_walk_logs_completed_count` |
//! | Walk unignored sources honors gitignore and builtins. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::walk_unignored_sources_honors_gitignore_and_builtins` |
//! | Nested generated source descendants remain walkable. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::nested_generated_source_descendants_remain_walkable` |
//! | Source walk does not follow file or directory symlinks. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::source_walk_does_not_follow_file_or_directory_symlinks` |
//! | Unreadable nested directory returns its io error when access is denied. | an error path that no source file can reach | REQ-1089 | `tests/it/public_api/exclusion.rs::unreadable_nested_directory_returns_its_io_error_when_access_is_denied` |
//! | Windows path components apply exclusions and generated exceptions. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/exclusion.rs::windows_path_components_apply_exclusions_and_generated_exceptions` |
//! | Oversized entry drops old disk stamp. | an error path that no source file can reach | REQ-1085 | `tests/it/public_api/overlay.rs::review_oversized_entry_drops_old_disk_stamp` |
//! | Vfs with max file size. | a pure data structure or algorithm | REQ-1085 | `tests/it/public_api/overlay.rs::vfs_with_max_file_size` |
//! | Remove overlay reloads modified disk file. | a pure data structure or algorithm | REQ-1085 | `tests/it/public_api/overlay.rs::remove_overlay_reloads_modified_disk_file` |
//! | Remove overlay marks deleted when file missing on disk. | an error path that no source file can reach | REQ-1085 | `tests/it/public_api/overlay.rs::remove_overlay_marks_deleted_when_file_missing_on_disk` |
//! | Remove overlay propagates permission errors without marking deleted. | an error path that no source file can reach | REQ-1085 | `tests/it/public_api/overlay.rs::remove_overlay_propagates_permission_errors_without_marking_deleted` |
//! | Deleted file keeps id and recovers on reload or overlay. | a pure data structure or algorithm | REQ-1085 | `tests/it/public_api/overlay.rs::deleted_file_keeps_id_and_recovers_on_reload_or_overlay` |
//! | Notify disk change deleted defers state mutation to pipeline. | a pure data structure or algorithm | REQ-1085 | `tests/it/public_api/overlay.rs::notify_disk_change_deleted_defers_state_mutation_to_pipeline` |
//! | Lazy interning reuses identity and keeps editor text authoritative. | a pure data structure or algorithm | REQ-1085 | `tests/it/public_api/overlay.rs::lazy_interning_reuses_identity_and_keeps_editor_text_authoritative` |
//! | Removing overlay through secondary view restores shared disk content. | a pure data structure or algorithm | REQ-1085 | `tests/it/public_api/overlay.rs::removing_overlay_through_secondary_view_restores_shared_disk_content` |
//! | Edit reads reject binary and lossy input but allow explicit large text. | an error path that no source file can reach | REQ-1085 | `tests/it/public_api/overlay.rs::edit_reads_reject_binary_and_lossy_input_but_allow_explicit_large_text` |
//! | Pipeline view overlay targets primary and unread clear does not delete. | an error path that no source file can reach | REQ-8259 | `tests/it/public_api/pipeline.rs::pipeline_view_overlay_targets_primary_and_unread_clear_does_not_delete` |
//! | Endless disk window does not prevent overlay delivery. | a pure data structure or algorithm | REQ-8259 | `tests/it/public_api/pipeline.rs::endless_disk_window_does_not_prevent_overlay_delivery` |
//! | Edit reader rejects non regular paths. | an error path that no source file can reach | REQ-1089 | `tests/it/public_api/reader.rs::review_edit_reader_rejects_non_regular_paths` |
//! | Exclusions hold except under trusted roots. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/reader.rs::exclusions_hold_except_under_trusted_roots` |
//! | A watcher passes on what validation admits. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/reader.rs::a_watcher_passes_on_what_validation_admits` |
//! | Raw bytes come from regular files only. | a pure data structure or algorithm | REQ-1089 | `tests/it/public_api/reader.rs::raw_bytes_come_from_regular_files_only` |
//! | Source root itself and ancestor registration are classified. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/registry.rs::source_root_itself_and_ancestor_registration_are_classified` |
//! | Registry accepts both a symlinked root and its canonical spelling. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/registry.rs::registry_accepts_both_a_symlinked_root_and_its_canonical_spelling` |
//! | Stop signals and joins sleeping thread promptly. | concurrency or cancellation | REQ-1095 | `tests/it/public_api/scanner.rs::stop_signals_and_joins_sleeping_thread_promptly` |
//! | A triggered scanner runs one pass per trigger and stops with its handle. | concurrency or cancellation | REQ-1095 | `tests/it/public_api/scanner.rs::a_triggered_scanner_runs_one_pass_per_trigger_and_stops_with_its_handle` |
//! | Disconnected snapshot channel terminates scanner loop. | concurrency or cancellation | REQ-1095 | `tests/it/public_api/scanner.rs::disconnected_snapshot_channel_terminates_scanner_loop` |
//! | Scan known files reports directory replacement even with changed mtime. | a pure data structure or algorithm | REQ-1095 | `tests/it/public_api/scanner.rs::scan_known_files_reports_directory_replacement_even_with_changed_mtime` |
//! | Scanner skips open overlay and reports oversized closed file. | an error path that no source file can reach | REQ-1095 | `tests/it/public_api/scanner.rs::scanner_skips_open_overlay_and_reports_oversized_closed_file` |
//! | Scanner reports lazy unverified undecodable bytes even with matching hash. | a pure data structure or algorithm | REQ-1095 | `tests/it/public_api/scanner.rs::scanner_reports_lazy_unverified_undecodable_bytes_even_with_matching_hash` |
//! | Source names canonicalize symlink ancestors and vanished paths. | a pure data structure or algorithm | REQ-1095 | `tests/it/public_api/scanner.rs::source_names_canonicalize_symlink_ancestors_and_vanished_paths` |
//! | Load maps missing and too large files onto pipeline events. | an error path that no source file can reach | REQ-8304 | `tests/it/public_api/text_source.rs::load_maps_missing_and_too_large_files_onto_pipeline_events` |
//! | Load reports unreadable file without deleting. | an error path that no source file can reach | REQ-8304 | `tests/it/public_api/text_source.rs::load_reports_unreadable_file_without_deleting` |
//! | Invalid expected hash requests a single modified event without reading. | an error path that no source file can reach | REQ-8304 | `tests/it/public_api/text_source.rs::invalid_expected_hash_requests_a_single_modified_event_without_reading` |
//! | Tombstone text source reports absence and mid lifetime disconnect is safe. | a pure data structure or algorithm | REQ-8304 | `tests/it/public_api/text_source.rs::tombstone_text_source_reports_absence_and_mid_lifetime_disconnect_is_safe` |
//! | Empty and binary lazy files decode to empty without events. | a pure data structure or algorithm | REQ-8304 | `tests/it/public_api/text_source.rs::empty_and_binary_lazy_files_decode_to_empty_without_events` |
//! | Lazy errors have distinct actionable messages. | an error path that no source file can reach | REQ-8304 | `tests/it/public_api/text_source.rs::lazy_errors_have_distinct_actionable_messages` |
//! | Non utf8 extensions are unknown but non utf8 stems are allowed. | an error path that no source file can reach | — | `tests/it/public_api/types.rs::non_utf8_extensions_are_unknown_but_non_utf8_stems_are_allowed` |
//! | Rescan does not infer deletion of unadmitted held paths. | a pure data structure or algorithm | REQ-1094 | `tests/it/public_api/validation.rs::rescan_does_not_infer_deletion_of_unadmitted_held_paths` |
//! | Validation reports unreadable source and recovers without deletion. | an error path that no source file can reach | REQ-1094 | `tests/it/public_api/validation.rs::validation_reports_unreadable_source_and_recovers_without_deletion` |
//! | Validation reports unreadable directory and recovers without deletion. | an error path that no source file can reach | REQ-1094 | `tests/it/public_api/validation.rs::validation_reports_unreadable_directory_and_recovers_without_deletion` |
//! | A rescan reports new changed and missing files. | an error path that no source file can reach | REQ-1094 | `tests/it/public_api/validation.rs::a_rescan_reports_new_changed_and_missing_files` |
//! | An overlay set after the stage was read keeps its file. | a pure data structure or algorithm | REQ-1094 | `tests/it/public_api/validation.rs::an_overlay_set_after_the_stage_was_read_keeps_its_file` |
//! | A file in a builtin excluded dir is never interned. | a pure data structure or algorithm | REQ-1094 | `tests/it/public_api/validation.rs::a_file_in_a_builtin_excluded_dir_is_never_interned` |
//! | A file over the size limit is never interned. | a pure data structure or algorithm | REQ-1094 | `tests/it/public_api/validation.rs::a_file_over_the_size_limit_is_never_interned` |
//! | A trusted root admits an excluded path. | a pure data structure or algorithm | REQ-1094 | `tests/it/public_api/validation.rs::a_trusted_root_admits_an_excluded_path` |
//! | A rename chain validates each path once. | a pure data structure or algorithm | REQ-1094 | `tests/it/public_api/validation.rs::a_rename_chain_validates_each_path_once` |
//! | Created directory replacing held file reports unread. | an error path that no source file can reach | REQ-1094 | `tests/it/public_api/validation.rs::created_directory_replacing_held_file_reports_unread` |
//! | Interning and looking up the same path yield one file identity. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_intern_and_lookup` |
//! | A deleted file is found through a symlinked directory. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::a_deleted_file_is_found_through_a_symlinked_directory` |
//! | Two file symlinks to one target share one file id. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::two_file_symlinks_to_one_target_share_one_file_id` |
//! | A file symlink interned before its target shares the targets file id. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::a_file_symlink_interned_before_its_target_shares_the_targets_file_id` |
//! | An unloaded file gains editor content and an active overlay when opened. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_overlay` |
//! | Clearing an overlay from an unloaded file reloads disk content. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_remove_overlay` |
//! | Distinct paths retain distinct file identities and independent contents. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_multiple_files` |
//! | Loading a registered source makes its file text available. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_load_file` |
//! | Loading a source whose path is absent returns an I/O failure. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_load_file_nonexistent` |
//! | Loading a file sets a known content hash. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_content_hash` |
//! | A registered file retains its declared language. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_language` |
//! | Vfs overlay takes precedence over disk. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_overlay_takes_precedence_over_disk` |
//! | Vfs remove overlay reverts to disk. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_remove_overlay_reverts_to_disk` |
//! | Vfs notify disk change modified. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_notify_disk_change_modified` |
//! | Vfs notify disk change deleted. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_notify_disk_change_deleted` |
//! | Vfs notify disk change unknown path. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs.rs::vfs_notify_disk_change_unknown_path` |
//! | Vfs notify disk change ignored when overlay active. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_notify_disk_change_ignored_when_overlay_active` |
//! | The file iterator yields all live registered physical files. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_all_files_iterator` |
//! | File identity maps back to its canonical path. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_file_path` |
//! | A snapshot captures registered source identities, paths and hashes. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::vfs_snapshot_for_scanner` |
//! | An unregistered identity returns empty content. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs.rs::vfs_content_unknown_file` |
//! | An unregistered identity returns unknown language. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs.rs::vfs_language_unknown_file` |
//! | An unregistered identity returns an unknown content hash. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs.rs::vfs_hash_unknown_file` |
//! | A view shares its files path content and overlay. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::a_view_shares_its_files_path_content_and_overlay` |
//! | Remove overlay revives deleted entry to live lazy on reload error. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs.rs::remove_overlay_revives_deleted_entry_to_live_lazy_on_reload_error` |
//! | Remove overlay too large clears hash and recovers when shrunk. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::remove_overlay_too_large_clears_hash_and_recovers_when_shrunk` |
//! | A temporary clone never reuses ids of the live vfs. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::a_temporary_clone_never_reuses_ids_of_the_live_vfs` |
//! | Batcher stops when consumer refuses a batch. | concurrency or cancellation | REQ-8253 | `tests/it/vfs_disk_batcher_contract.rs::batcher_stops_when_consumer_refuses_a_batch` |
//! | Rescan applies captured file admission without rechecking path type. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs_disk_stage_admission.rs::rescan_applies_captured_file_admission_without_rechecking_path_type` |
//! | Staging leaves unadmitted paths interned after planning. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs_disk_stage_admission.rs::staging_leaves_unadmitted_paths_interned_after_planning` |
//! | Created pruned excluded directory is not walked or reported unread. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs_disk_stage_admission.rs::created_pruned_excluded_directory_is_not_walked_or_reported_unread` |
//! | Duplicate created dir events deduplicate unread. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs_disk_stage_admission.rs::duplicate_created_dir_events_deduplicate_unread` |
//! | The in-memory staging source and native reader agree on discovery, file type, limits and read failures. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8253 | `tests/it/vfs_disk_stage_admission.rs::disk_stage_source_mock_and_disk_reader_obey_same_contract` |
//! | A source deleted between walk and read is not interned. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs_disk_stage_admission.rs::a_source_deleted_between_walk_and_read_is_not_interned` |
//! | Settled directories filter old unread observations by component. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs_disk_stage_admission.rs::settled_directories_filter_old_unread_observations_by_component` |
//! | Empty disk stage has no reads or changes. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs_disk_stage_admission.rs::empty_disk_stage_has_no_reads_or_changes` |
//! | Rescans ignore symlinked source files and direct broken links are absent. | an error path that no source file can reach | REQ-8253 | `tests/it/vfs_disk_stage_admission.rs::rescans_ignore_symlinked_source_files_and_direct_broken_links_are_absent` |
//! | Encoding rs charsets report unmappable bytes. | a pure data structure or algorithm | REQ-8254 | `tests/it/vfs_encoding_contract.rs::encoding_rs_charsets_report_unmappable_bytes` |
//! | Malformed multibyte input keeps all replacements when output grows. | a pure data structure or algorithm | REQ-8254 | `tests/it/vfs_encoding_contract.rs::malformed_multibyte_input_keeps_all_replacements_when_output_grows` |
//! | Unregistered identity has no views and cannot create one. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs_identity_namespace_contract.rs::unregistered_identity_has_no_views_and_cannot_create_one` |
//! | Canonical tombstone keeps identity and subtree walk uses components. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs_identity_namespace_contract.rs::canonical_tombstone_keeps_identity_and_subtree_walk_uses_components` |
//! | Reserving a smaller snapshot namespace cannot rewind live allocations. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs_identity_namespace_contract.rs::reserving_a_smaller_snapshot_namespace_cannot_rewind_live_allocations` |
//! | A batch of source roots registers each once. | a pure data structure or algorithm | REQ-1089 | `tests/it/vfs_reader_limits.rs::a_batch_of_source_roots_registers_each_once` |
//! | Decoder size boundary is inclusive and unlimited does not wrap. | a pure data structure or algorithm | REQ-1089 | `tests/it/vfs_reader_limits.rs::decoder_size_boundary_is_inclusive_and_unlimited_does_not_wrap` |
//! | Absence classification distinguishes unreadable files. | an error path that no source file can reach | REQ-1089 | `tests/it/vfs_reader_limits.rs::absence_classification_distinguishes_unreadable_files` |
//! | Trusted roots do not unprune sibling prefixes. | a pure data structure or algorithm | REQ-1089 | `tests/it/vfs_reader_limits.rs::trusted_roots_do_not_unprune_sibling_prefixes` |
//! | Walk every n cycles clamps zero to one. | a pure data structure or algorithm | REQ-1095 | `tests/it/vfs_scanner_contract.rs::walk_every_n_cycles_clamps_zero_to_one` |
//! | Watch file inside recursive root keeps recursive mode and unwatch cleans missing. | an error path that no source file can reach | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::watch_file_inside_recursive_root_keeps_recursive_mode_and_unwatch_cleans_missing` |
//! | A children watch recovers as the parent directory. | a pure data structure or algorithm | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::a_children_watch_recovers_as_the_parent_directory` |
//! | The polling watcher reports changes and an error as a walk. | concurrency or cancellation | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::the_polling_watcher_reports_changes_and_an_error_as_a_walk` |
//! | Polling fallback forgets vanished roots and preserves surviving modes. | a pure data structure or algorithm | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::polling_fallback_forgets_vanished_roots_and_preserves_surviving_modes` |
//! | File watches in one parent recover each file once. | a pure data structure or algorithm | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::file_watches_in_one_parent_recover_each_file_once` |
//! | The in-memory and native polling adapters support recursive and nonrecursive registration and removal. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::mock_and_polling_backend_share_registration_contract` |
//! | Scanner discovery tracing records both roots and the number of discovered files. | a pure data structure or algorithm | REQ-8875 | `tests/scanner_trace.rs::background_walk_logs_roots_and_discovered_count` |
//! | A held created source requires one directory type observation and one source read. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-1094 | `tests/it/vfs_disk_stage_admission.rs::a_held_created_file_requires_only_one_directory_observation` |
//! | Unpaired rename notifications infer file presence while additional paths honor filtering. | a pure data structure or algorithm | REQ-8259 | `tests/it/vfs_watcher_event_contract.rs::rename_both_single_and_extra_paths_use_presence_and_filtering` |
//! | A recursive watch upgrades existing file and directory registrations without duplicate recovery. | a pure data structure or algorithm | REQ-1095 | `tests/it/vfs_watcher_event_contract.rs::adding_recursive_watch_upgrades_existing_child_registrations` |
//! | A full request queue and unanswered reply skip scanner cycles without delaying later requests. | concurrency or cancellation | REQ-1095 | `tests/scanner_requests.rs::full_snapshot_queue_and_unanswered_request_do_not_advance_scan_cycle` |
//! | Filesystem-resolved case and Unicode aliases share identity, and an exact deleted canonical name retains it. | a pure data structure or algorithm | REQ-1087 | `tests/it/public_api/canonical_path.rs::case_and_unicode_aliases_follow_filesystem_identity_and_deleted_names_stay_interned` |
//! | Empty and filesystem-root registrations classify relative and rooted paths independently. | a pure data structure or algorithm | REQ-8254 | `tests/it/public_api/registry.rs::empty_and_filesystem_root_registrations_respect_relative_path_boundaries` |
//!
//! The staging and watcher decision tests use shared filesystem and
//! backend substitutes, checked against the native adapters. The native
//! filesystem and watcher adapter cases use real temporary
//! files and OS notifications. The concurrent sender and shutdown cases
//! require actual scheduling; a fixed source fixture cannot reproduce
//! those contracts. The live allocator is shared with the core file
//! identity namespace, and its monotonic range guard is exercised at
//! that boundary. Snapshot reservation cannot rewind the live allocator.
//! Deleted-path case and Unicode normalization depend on the mounted
//! filesystem's behavior and are covered by canonical ancestor resolution
//! on existing paths. A missing path has no filesystem name to query.
//! The scanner reply timeout and control-channel saturation use the
//! public thread handle and observe the actual timeout diagnostics.
//! Thread spawn and backend creation failures depend on OS resource
//! exhaustion; watcher startup fallback is covered by the backend port.

mod channel;
mod debouncer;
mod encoding;
mod exclusion;
mod pipeline;
mod reader;
mod registry;
mod scanner;
mod text_source;
mod types;
/// Validate operations.
pub mod validate;
mod vfs;
/// Watcher operations.
pub mod watcher;

pub use channel::{DiskReceiver, DiskSender, OverlaySender, disk_channel};
pub use debouncer::{CoalescedEvents, Debouncer, DiskBatch, coalesce, spawn_disk_batcher};
pub use encoding::{Decoded, EditableSource, SourceEncoding};
pub use exclusion::{ExclusionSet, walk_unignored_sources};
pub use pipeline::{ChangePipeline, DISK_EVENT_CHANNEL_CAPACITY, PipelineMetrics, PipelineSenders};
pub use reader::{DiskRead, DiskReader, is_confirmed_absent, read_bytes};
pub use registry::{FileDurability, SourceRootId, SourceRootRegistry};
pub use scanner::{
    BackgroundScanner, Discover, KnownFile, KnownFileScan, ScanSnapshot, ScanTrigger,
    ScannerHandle, SnapshotRequest, scan_known_files_with_errors, scan_source_names,
};
pub use text_source::{DiskTextSource, LazyTextError, TextLoad};
pub use types::{ChangeEvent, ChangeKind, FileLanguage, OverlayEdit, RawFileEvent};
pub use validate::{DiskStage, DiskStagePlan, DiskValidation, ValidatedChange};
pub use vfs::{OverlayRemoval, Vfs};
pub use vlie_core::{ContentHash, FileId, SnapshotIdentityError, SnapshotIdentityNamespace};
pub use watcher::NativeWatcher;
