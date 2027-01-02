// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release packaging and PGO orchestration.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The public CLI exposes every release and PGO workflow command | command-line parsing | — | `tests/release_contracts/cli.rs::release_and_pgo_expose_every_workflow_step_through_their_public_cli` |
//! | Archive, bundle, and smoke commands require the documented arguments | command-line parsing | — | `tests/release_contracts/cli.rs::archive_and_bundle_commands_accept_their_required_arguments` |
//! | Mixed or invalid training and release modes are refused | command-line parsing | — | `tests/release_contracts/cli.rs::cli_rejects_mixed_modes_and_invalid_training_filters` |
//! | Absolute file URIs escape path punctuation | pure algorithm | — | `tests/release_contracts/cli.rs::file_uris_escape_the_absolute_path_and_refuse_relative_paths` |
//! | The BOLT ELF probe distinguishes ELF from other binaries | port contract | — | `tests/release_contracts/bolt.rs::an_elf_file_is_known_by_its_first_bytes` |
//! | The engine replacement preserves permissions | port contract | — | `tests/release_contracts/bolt.rs::an_engine_is_replaced_whole_and_keeps_its_permissions` |
//! | The shortest run of each engine determines the comparison | pure algorithm | — | `tests/release_contracts/compare.rs::the_best_runs_are_compared` |
//! | Both engines must have completed the same number of rounds | error path | — | `tests/release_contracts/compare.rs::a_comparison_requires_one_result_from_each_engine_in_every_round` |
//! | Process family membership survives a parent exiting | pure algorithm | — | `tests/release_contracts/family.rs::a_member_stays_known_after_its_parent_ended` |
//! | A reused process ID does not imply membership | pure algorithm | — | `tests/release_contracts/family.rs::a_reused_id_makes_no_relative` |
//! | Process start tolerance is bounded at timestamp extremes | pure algorithm | — | `tests/release_contracts/family.rs::process_start_tolerance_does_not_overflow_at_timestamp_limit` |
//! | Unix and Windows process lists reject malformed rows and omit zombies | configuration parsing | — | `tests/release_contracts/family.rs::process_listing_refuses_incomplete_or_malformed_rows_and_skips_zombies` |
//! | Training project preparation tries each failed project three times | error path | — | `tests/release_contracts/prepare.rs::a_project_gets_three_attempts_and_every_failure_is_named` |
//! | Profile weights round without overflow and cannot weight a zero count | pure algorithm | — | `tests/release_contracts/profile.rs::weights_round_at_half_without_overflow_and_refuse_zero_counts` |
//! | LLVM counts must be present and fit an unsigned integer | configuration parsing | — | `tests/release_contracts/profile.rs::a_profile_summary_requires_a_single_valid_count_value` |
//! | Release acceptance requires trust, sync, and exactly the expected diagnostic | port contract | — | `tests/release_contracts/acceptance.rs::cli_requires_trust_sync_model_and_exact_diagnostic` |
//! | Archive targets identify only files directly under the archive root | error path | — | `tests/release_contracts/archive.rs::archive_targets_must_be_named_root_files` |
//! | Identical files yield identical archive bytes | port contract | — | `tests/release_contracts/archive.rs::an_archive_depends_only_on_the_content_of_its_files` |
//! | A failed archive write leaves no archive | error path | — | `tests/release_contracts/archive.rs::an_interrupted_archive_leaves_no_file` |
//! | Each system uses its own signing status | pure algorithm | — | `tests/release_contracts/archive.rs::each_system_has_its_own_word_for_signed` |
//! | Checksum records are unique lower-case SHA-256 digests of root files | configuration parsing | — | `tests/release_contracts/checksums.rs::checksum_records_only_name_a_single_root_file` |
//! | First use diagnostics preserve the syntax, sync, and semantic order | pure algorithm | — | `tests/release_contracts/first_use.rs::first_use_checks_require_installation_trust_and_diagnostic_order` |
//! | First use checks the cached diagnostic budget | pure algorithm | — | `tests/release_contracts/first_use.rs::first_use_gate_checks_cached_budget_and_syntax_order` |
//! | Installer smoke selects the explicitly named repository before defaults | configuration parsing | — | `tests/release_contracts/installer_smoke.rs::installers_smoke_repository_prefers_the_argument_then_the_workflow` |
//! | Linux dependencies and glibc versions fit the declared package contract | configuration parsing | — | `tests/release_contracts/linux.rs::a_binary_needs_only_what_the_packages_declare` |
//! | Unknown package architectures and malformed versions are refused | error path | — | `tests/release_contracts/linux.rs::packaging_rejects_unknown_architectures_and_versions` |
//! | The macOS signing secrets form an all-or-none set | configuration parsing | — | `tests/release_contracts/macos.rs::the_secrets_are_all_set_or_none_is` |
//! | A macOS signature has runtime, identity, and timestamp | configuration parsing | — | `tests/release_contracts/macos.rs::a_signature_needs_the_runtime_the_identity_and_a_timestamp` |
//! | Release notes match the literal full version and refuse an empty section | configuration parsing | — | `tests/release_contracts/notes.rs::changelog_headings_must_match_the_complete_literal_version` |
//! | The stable npm release alone uses the latest dist-tag | pure algorithm | — | `tests/release_contracts/npm.rs::only_a_stable_release_is_the_latest` |
//! | A registry check stops on success or at the tenth failure | error path | — | `tests/release_contracts/npm.rs::a_check_is_repeated_ten_times` |
//! | The client build ID must be a nonempty string | configuration parsing | REQ-9962 | `tests/release_contracts/pair.rs::a_build_id_is_a_string_that_is_not_empty` |
//! | An interpreter or shared library makes an executable dynamic | configuration parsing | — | `tests/release_contracts/pair.rs::an_interpreter_or_a_library_makes_a_binary_dynamic` |
//! | The optimization switches govern the selected workflow matrix row | pure algorithm | — | `tests/release_contracts/passes.rs::the_switches_and_elf_row_control_the_workflow_expression` |
//! | A publishing run has neither optimization pass | pure algorithm | — | `tests/release_contracts/passes.rs::a_run_that_publishes_has_no_pass` |
//! | Training filters intersect without changing the order of the projects | pure algorithm | — | `tests/release_contracts/pgo_train.rs::training_filters_intersect_without_reordering_the_projects` |
//! | A training request may accept a refusal only for a rename | port contract | — | `tests/release_contracts/pgo_train.rs::only_a_rename_may_be_refused` |
//! | Training chooses UTF-16 identifier positions and skips comments | pure algorithm | — | `tests/release_contracts/sources.rs::words_skips_comments_imports_and_keywords_and_counts_utf16` |
//! | Selecting zero identifier positions returns an empty list | pure algorithm | — | `tests/release_contracts/sources.rs::a_request_for_zero_identifier_positions_returns_an_empty_selection` |
//! | Release platforms determine every package and inventory name | pure algorithm | — | `tests/release_contracts/platforms.rs::asset_names_match_the_target_platform_and_architecture` |
//! | A release is published only when remote assets match the run | pure algorithm | — | `tests/release_contracts/publish.rs::a_release_is_public_only_with_the_assets_of_the_run` |
//! | Only a successful preparation of the correct commit unlocks a tag | pure algorithm | — | `tests/release_contracts/readiness.rs::only_a_passed_preparation_of_the_commit_unlocks_a_tag` |
//! | A successful run that skipped the Rust gate does not count | pure algorithm | — | `tests/release_contracts/readiness.rs::a_run_that_skipped_the_rust_gate_is_not_full` |
//! | The server SBOM lists only the linked dependency closure | pure algorithm | — | `tests/release_contracts/sbom.rs::server_lists_only_linked_dependency_closure` |
//! | The extension inventory refuses malformed npm locks and stale server versions | error path | — | `tests/release_contracts/sbom.rs::extension_inventory_rejects_a_mismatching_server_version_or_invalid_npm_lock` |
//! | The log tail reads a bounded suffix as lossy UTF-8 | pure algorithm | — | `tests/release_contracts/server.rs::log_tails_keep_only_the_final_bytes_even_when_utf8_is_split` |
//! | JSON-RPC cancels a request after twenty retryable cancellations | port contract | — | `tests/release_contracts/server.rs::request_fails_after_twenty_retryable_cancellations` |
//! | Every release job can install its pinned tools | configuration parsing | — | `tests/release_contracts/tools.rs::each_release_job_of_this_repository_can_install_its_tools` |
//! | A numeric release version cannot be reused under another stage | configuration parsing | — | `tests/release_contracts/version.rs::release_numbers_cannot_be_reused_across_stages_or_invalid_release_tags` |
//! | A release requires one closed milestone with no open issues | configuration parsing | — | `tests/release_contracts/version.rs::only_the_matching_completed_milestone_is_accepted` |
//! | ZIP writes deflated entries at the archive root | port contract | — | `tests/release_contracts/zip_archive.rs::writes_deflated_entries_at_archive_root` |
//! | ZIP refuses parent traversal and missing files | error path | — | `tests/release_contracts/zip_archive.rs::rejects_parent_traversal_and_missing_files` |
//! | Counts of archive, package, inventory, and signing assets must match the release matrix | pure algorithm | — | `tests/release_contracts/platforms.rs::each_stage_requires_exactly_the_assets_of_its_kind` |
//! | The assembled release has every checksum and signing status | port contract | — | `tests/crates/vlie-xtask-tests/tests/it/release/bundle_public.rs::a_bundle_has_the_checksums_of_every_download_and_one_signing_record` |
//! | A release VSIX includes nonempty notices and the executable pair | port contract | — | `tests/release_contracts/zip_archive.rs::embedded_server_files_are_nonempty_and_executable_where_required` |
//! | Release preparation refuses noncanonical skill frontmatter | configuration parsing | — | `tests/release_contracts/notes.rs::skill_versions_require_a_canonical_single_top_level_entry` |
//! | Every versioned manifest and release note matches the release version | port contract | — | `tests/release_contracts/notes.rs::every_versioned_manifest_and_its_release_notes_must_agree` |
//! | Tracked source ranking breaks ties deterministically and skips unreadable files | port contract | — | `tests/release_contracts/sources.rs::sources_ranks_competing_files_with_tie_break_filters_and_line_endings` |
//! | Every source line ending form produces the same identifier positions | pure algorithm | — | `tests/release_contracts/sources.rs::normalize_newlines_handles_lf_crlf_and_lone_cr` |
//! | The publication asset set includes the performance snapshot | port contract | — | `tests/release_contracts/publish.rs::the_performance_figures_are_an_asset_of_the_release` |
//! | Release notes render build identity, signing status, evidence, and links | pure algorithm | — | `tests/release_contracts/publish.rs::the_notes_name_the_build_the_signatures_and_the_evidence` |
//! | Both JSON-RPC framings transmit complete UTF-8 messages | pure algorithm | — | `tests/release_contracts/server.rs::both_framings_round_trip_multiple_messages_and_end_at_eof` |
//! | Smoke and training share a framing decoder that rejects invalid lengths | error path | — | `tests/release_contracts/server.rs::a_content_length_frame_accepts_optional_headers_and_rejects_bad_lengths` |
//! | Cleanup rechecks only known descendants and refuses reused process IDs | port contract | — | `tests/release_contracts/family.rs::cleanup_rechecks_descendants_and_never_ends_reused_or_unrelated_ids` |
//! | Cleanup stops at its deadline | port contract | — | `tests/release_contracts/family.rs::cleanup_deadline_exhaustion_never_issues_another_kill` |
//! | A JSON-RPC session retries with fresh IDs under one deadline and answers server requests | port contract | — | `tests/release_contracts/server.rs::content_length_framing_handles_retries_server_requests_and_wait_for` |
//! | A JSON-RPC transport failure stops the request | error path | — | `tests/release_contracts/server.rs::connection_failure_ends_the_protocol_operation_without_an_extra_request` |
//! | First-use observation uses the first sync completion and the exact diagnostic for its project | port contract | REQ-2043 | `tests/release_contracts/first_use.rs::first_use_session_observes_only_its_project_and_the_expected_diagnostics` |
//! | An incomplete project reports the failed builds from its model | port contract | REQ-2043 | `tests/release_contracts/first_use.rs::first_use_incomplete_sync_reads_failed_builds_from_project_model` |
//! | A failed synchronization reports the server error request | port contract | REQ-2043 | `tests/release_contracts/first_use.rs::first_use_failed_sync_reports_show_message_request_reason` |
//! | LLVM profile merging sorts raw profiles and weights every scenario from its summary | port contract | — | `tests/release_contracts/profile.rs::llvm_merge_filters_raw_files_and_weights_each_scenario_after_its_summary` |
//! | LLVM profile merging refuses missing, zero, or unwritten profiles | error path | — | `tests/release_contracts/profile.rs::llvm_merge_rejects_missing_profiles_zero_counts_and_unwritten_output` |
//! | Profile command errors abort subsequent operations | error path | — | `tests/release_contracts/profile.rs::llvm_merge_stops_on_directory_merge_or_summary_errors` |
//! | Release smoke requires CLI diagnostics and an LSP round trip | port contract | — | `tests/crates/vlie-xtask-tests/tests/it/release_smoke.rs::release_smoke_requires_cli_diagnostics_and_an_lsp_round_trip` |
//! | A candidate is installed and warmed up in a private home before both editor checks | port contract | — | `tests/release_contracts/acceptance.rs::editor_jobs_run_the_prebuilt_xtask_in_repo_root_with_isolated_home` |
//! | Acceptance stops after a failed installer, version check, warm-up, project, or editor step | error path | — | `tests/release_contracts/acceptance.rs::acceptance_rejects_bad_install_version_warmup_and_editor_results` |
//! | Acceptance stops when the candidate cannot be isolated | error path | — | `tests/release_contracts/acceptance.rs::acceptance_stops_for_failed_project_operations_or_an_unisolated_path` |
//! | MCP responses use the expected protocol, request ID, and result | port contract | — | `tests/release_contracts/acceptance.rs::mcp_rejects_malformed_frames_wrong_ids_and_nonexclusive_results` |
//! | MCP discovery and caller text identify the required operation | port contract | — | `tests/release_contracts/acceptance.rs::mcp_acceptance_requires_a_single_named_tool_and_successful_caller_text` |
//! | Acceptance scratch and daemon directories are private and removed | port contract | — | `tests/release_contracts/acceptance.rs::acceptance_workspace_is_private_and_cleaned_up` |
//! | First use measurements are complete, nonnegative, and chronological | configuration parsing | REQ-2043 | `tests/release_contracts/first_use.rs::first_use_measurement_requires_complete_ordered_nonnegative_phase_times` |
//! | The installer rejects corrupted assets while preserving the original pair | port contract | — | `tests/release_contracts/installer_smoke.rs::local_smoke_copies_only_files_and_rejects_corruption_without_changing_the_pair` |
//! | Corruption acceptance, wrong failure reason, or modification of the pair fails smoke | error path | — | `tests/release_contracts/installer_smoke.rs::local_smoke_fails_on_accepted_corruption_wrong_failure_or_changed_pair` |
//! | Missing script or archive and failed install or reinstall stop smoke | error path | — | `tests/release_contracts/installer_smoke.rs::local_smoke_stops_on_missing_script_install_reinstall_or_archive` |
//! | The installed client and engine must disclose the expected version and matching build ID | error path | REQ-9962 | `tests/release_contracts/installer_smoke.rs::installer_rejects_bad_version_json_missing_engine_and_mismatched_build` |
//! | A draft smoke test downloads the platform installer and verifies the pair | port contract | — | `tests/release_contracts/installer_smoke.rs::draft_smoke_downloads_only_the_installer_and_checks_the_installed_pair` |
//! | Container smoke verifies the correct musl archive before running without network or credentials | port contract | — | `tests/release_contracts/installer_smoke.rs::container_smoke_attests_the_selected_musl_archive_and_disables_network_and_tokens` |
//! | Unsupported architecture or failed download, attestation, or container invocation stops smoke | error path | — | `tests/release_contracts/installer_smoke.rs::container_smoke_refuses_unsupported_architecture_and_failed_download_attestation_or_run` |
//! | Both client version forms and the engine build ID must agree | port contract | REQ-9962 | `tests/release_contracts/pair.rs::pair_verification_checks_both_cli_version_forms_and_build_ids` |
//! | Pair verification stops at its first invalid response | error path | REQ-9962 | `tests/release_contracts/pair.rs::pair_verification_stops_on_command_failure_version_mismatch_and_invalid_build_id` |
//! | Static binary checks inspect both tables of each executable | port contract | — | `tests/release_contracts/pair.rs::static_check_inspects_both_tables_of_each_binary_and_stops_at_dynamic_dependency` |
//! | External command capture requires UTF-8 output and reports invocation failure | error path | — | `tests/release_contracts/pair.rs::command_capture_rejects_non_utf8_and_start_failure` |
//! | npm publishes a missing version with provenance and validates its channel | port contract | REQ-0956, REQ-0957 | `tests/release_contracts/npm.rs::npm_publishes_only_missing_versions_with_provenance_and_verifies_new_tag` |
//! | npm retries in fresh directories and verifies the exact tested bytes | port contract | REQ-0956 | `tests/release_contracts/npm.rs::npm_retries_install_and_pack_with_fresh_directories_and_does_not_republish` |
//! | Only a registry not-found response authorizes publication | error path | REQ-0956 | `tests/release_contracts/npm.rs::npm_refuses_registry_errors_and_successful_views_of_the_wrong_version` |
//! | npm retries are bounded and pack names must be root files | error path | REQ-0956 | `tests/release_contracts/npm.rs::npm_stops_after_ten_failed_attempts_and_never_reads_an_unsafe_pack_path` |
//! | Smoke CLI diagnostics and the daemon environment are exact | port contract | REQ-9960 | `tests/release_contracts/smoke.rs::smoke_cli_requires_exact_java_and_kotlin_errors_and_an_isolated_daemon` |
//! | Invalid CLI exit status and diagnostics fail smoke | error path | REQ-9960 | `tests/release_contracts/smoke.rs::smoke_cli_rejects_bad_exit_and_malformed_missing_or_extra_diagnostics` |
//! | LSP completes indexing, pulls both diagnostic reports, retries with fresh IDs, and exits | port contract | REQ-9960 | `tests/release_contracts/smoke.rs::smoke_lsp_requires_indexing_and_full_diagnostics_then_exit_with_fresh_retry_ids` |
//! | Invalid initialization, indexing, and response envelopes fail smoke | error path | REQ-9960 | `tests/release_contracts/smoke.rs::smoke_lsp_rejects_invalid_initialization_indexing_and_response_envelopes` |
//! | LSP diagnostic, cancellation, shutdown, and exit failures stop smoke | error path | REQ-9960 | `tests/release_contracts/smoke.rs::smoke_lsp_rejects_bad_diagnostics_bounded_cancellation_shutdown_and_exit` |
//! | Daemon smoke requires one call of each kind and balanced lifetime logs | port contract | REQ-9960 | `tests/release_contracts/smoke.rs::smoke_daemon_requires_one_of_each_call_and_balanced_lifetime_before_deadline` |
//! | Daemon log files are read in path order and unreadable files are skipped | port contract | REQ-9960 | `tests/release_contracts/smoke.rs::smoke_daemon_reads_log_files_in_path_order_and_skips_unreadable_files` |
//! | Archive extraction streams exactly the root files and preserves executable modes | port contract | REQ-9960 | `tests/release_contracts/archive.rs::archive_stream_requires_the_exact_root_files_and_preserves_binary_modes` |
//! | Archive extraction rejects non-files, duplicate entries and nonexecutable binaries | error path | REQ-9960 | `tests/release_contracts/archive.rs::archive_stream_never_writes_non_files_duplicate_or_nonexecutable_binary_entries` |
//! | Archive packaging stages the pair, notices, license, inventory, and signing record | port contract | REQ-0965 | `tests/release_contracts/archive.rs::archive_packaging_stages_only_expected_files_and_writes_signing_after_inventory_and_archive` |
//! | Archive packaging aborts on invalid inputs and generation failures | error path | REQ-0965 | `tests/release_contracts/archive.rs::archive_packaging_stops_on_bad_signing_notices_missing_source_or_serialization` |
//! | Archive verification checks checksum, extraction, signature, pair, and smoke in order | port contract | REQ-9961 | `tests/release_contracts/archive.rs::archive_verification_checks_checksum_extraction_platform_signature_pair_and_smoke_in_order` |
//! | Archive verification aborts when evidence is missing or any step fails | error path | REQ-9961 | `tests/release_contracts/archive.rs::archive_verification_refuses_missing_status_archive_signer_and_stops_at_failed_check` |
//! | Linux package generation checks both executables before packaging | port contract | REQ-0967 | `tests/release_contracts/linux.rs::linux_package_checks_both_executables_before_generating_deb_and_rpm` |
//! | Linux packaging stops on archive, dependency, or packager failure | error path | REQ-0967 | `tests/release_contracts/linux.rs::linux_package_stops_on_missing_archive_bad_checksum_unexpected_dependency_or_packager_failure` |
//! | Linux verification tests upgrades and refusal on all pinned distributions | port contract | REQ-0967 | `tests/release_contracts/linux.rs::linux_container_checks_use_previous_version_and_all_current_and_older_distribution_modes` |
//! | Linux container verification stops on checksum, pull or check failure | error path | REQ-0967 | `tests/release_contracts/linux.rs::linux_container_verification_stops_on_bad_package_checksum_pull_or_check` |
//! | macOS signing without credentials records unsigned and rejects incomplete credentials | port contract | REQ-9964 | `tests/release_contracts/macos.rs::mac_signing_leaves_unsigned_pair_when_secrets_absent_and_rejects_partial_or_missing_input` |
//! | macOS signing restores the keychain and removes the certificate before notarizing | port contract | REQ-9961 | `tests/release_contracts/macos.rs::mac_signing_restores_keychain_and_deletes_certificate_before_notarizing_the_pair` |
//! | macOS signing cleans up after failed operations and removes stale evidence | error path | REQ-9961 | `tests/release_contracts/macos.rs::mac_signing_cleans_up_after_every_keychain_or_signing_failure_and_never_records_success` |
//! | Notarization requires acceptance and fetches logs for failed submissions | error path | REQ-9961 | `tests/release_contracts/macos.rs::mac_notarization_requires_accepted_success_and_fetches_failure_log_when_submission_is_known` |
//! | macOS verification checks architectures, quarantine, signature, and notarization | port contract | REQ-9961 | `tests/release_contracts/macos.rs::mac_verification_checks_architecture_quarantine_signature_and_notarization_for_both_binaries` |
//! | Wrong architecture, invalid signature, and missing details fail verification | error path | REQ-9961 | `tests/release_contracts/macos.rs::mac_verification_refuses_wrong_architecture_failed_signature_or_incomplete_details` |
//! | Draft retries remove foreign assets before upload and verify a fresh download | port contract | REQ-0964 | `tests/release_contracts/publish.rs::publication_retries_draft_by_deleting_foreign_assets_uploading_notes_and_verifying_download` |
//! | A missing draft is created with the correct release channel | port contract | REQ-9960 | `tests/release_contracts/publish.rs::publication_creates_only_missing_draft_with_expected_release_channel` |
//! | Invalid drafts and failed deletion stop publication | error path | REQ-0964 | `tests/release_contracts/publish.rs::publication_refuses_public_duplicate_malformed_drafts_and_failed_foreign_asset_deletion` |
//! | Final publication requires matching assets and successful download verification | port contract | REQ-0964 | `tests/release_contracts/publish.rs::final_publication_verifies_exact_assets_and_stops_on_edit_download_or_attestation_failure` |
//! | BOLT applies the matching instrumentation and training to static and dynamic engines | port contract | — | `tests/release_contracts/bolt.rs::static_and_dynamic_engines_get_their_own_instrumentation_and_training` |
//! | BOLT failure stops before the original engine is replaced | error path | — | `tests/release_contracts/bolt.rs::failures_end_the_bolt_workflow_before_replacing_the_engine` |
//! | BOLT tools resolve explicit paths before PATH and newest executable LLVM | port contract | — | `tests/release_contracts/bolt.rs::tools_use_explicit_then_path_then_newest_executable_llvm` |
//! | Comparisons alternate the engines and publish only completed measurements | port contract | — | `tests/release_contracts/compare.rs::a_measurement_alternates_engines_and_writes_only_a_completed_comparison` |
//! | Draft release notes organize sections, retain reviewed notes, and filter references | port contract | — | `tests/release_contracts/notes.rs::draft_orders_sections_retains_reviewed_notes_and_filters_references` |
//! | Preparation before a tag uses reviewed changes and enforces the version policy | port contract | — | `tests/release_contracts/notes.rs::prep_without_a_tag_uses_reviewed_changes_and_checks_version_policy` |
//! | Preparation verifies cleanliness and rolls versioned files back after failed Cargo | error path | — | `tests/release_contracts/notes.rs::preparation_checks_cleanliness_stamps_every_file_and_rolls_back_if_cargo_fails` |
//! | Preparation permits a missing lockfile and preserves its absence on failure | error path | — | `tests/release_contracts/notes.rs::preparation_allows_missing_lock_and_restores_absence_on_failed_cargo_update` |
//! | Preparation refuses nonregular or unreadable lockfiles before writing | error path | — | `tests/release_contracts/notes.rs::preparation_rejects_nonregular_or_unreadable_lock_before_writing` |
//! | CLI training uses one file of each language and BOLT one check | port contract | — | `tests/release_contracts/pgo_train.rs::cli_training_uses_one_file_of_each_language_and_bolt_uses_a_single_check` |
//! | Editor training initializes, indexes, reads, edits, and shuts down | port contract | — | `tests/release_contracts/pgo_train.rs::editor_training_initializes_indexes_reads_edits_and_shuts_down` |
//! | Agent training runs read-only scripts and Java signature dry-run | port contract | — | `tests/release_contracts/pgo_train.rs::agent_training_runs_read_scripts_and_only_java_signature_in_dry_run_mode` |
//! | Project training cleans its configuration while preserving user configuration | port contract | — | `tests/release_contracts/pgo_train.rs::project_training_removes_its_configuration_on_success_and_failure_and_keeps_user_config` |
//! | Failed preparation ends only its own process family | port contract | — | `tests/release_contracts/prepare.rs::a_preparation_observes_and_ends_only_its_failed_family` |
//! | Training clears stale profiles and requires a raw profile for each scenario | port contract | — | `tests/release_contracts/profile.rs::training_clears_the_old_directory_and_requires_a_nonempty_raw_profile_per_scenario` |
//! | Training validation and failed effects stop before profile checks | error path | — | `tests/release_contracts/profile.rs::training_validation_and_failed_effects_stop_before_profile_checks` |
//! | Profiler uses the Rust toolchain unless overridden | port contract | — | `tests/release_contracts/profile.rs::the_rust_toolchain_supplies_profdata_unless_overridden` |
//! | Tracked source discovery deduplicates names and stops on Git errors | port contract | — | `tests/release_contracts/sources.rs::tracked_source_discovery_stops_on_bad_git_results_and_deduplicates_names` |
//! | Bundle assembly verifies archives and includes every package and signing record | port contract | REQ-0964 | `tests/release_contracts/bundle.rs::bundle_assembly_verifies_archives_and_adds_every_package_and_signing_record` |
//! | Bundle validates every input before writing output | error path | REQ-0964 | `tests/release_contracts/bundle.rs::a_bundle_validates_every_input_before_writing_any_output` |
//! | Profile collection rejects missing, empty, invalid, and unwritable profiles | error path | — | `tests/release_contracts/pgo_train.rs::collection_refuses_missing_empty_invalid_and_unwritable_profiles` |
//! | Release readiness queries eligible CI runs until the full gate passes | port contract | REQ-9960 | `tests/release_contracts/readiness.rs::readiness_queries_full_ci_only_until_an_eligible_run_has_passed` |
//! | An annotated signed tag requires successful preparation of the same commit | port contract | REQ-9960 | `tests/release_contracts/readiness.rs::readiness_verifies_annotated_tag_signature_and_exact_preparation_before_build` |
//! | First-use trials isolate caller overrides and use the specified cache mode | port contract | REQ-2043 | `tests/release_contracts/first_use.rs::first_use_isolated_environment_and_cache_modes_ignore_caller_overrides` |
//! | Native and scripted command ports preserve output and status | port contract | — | `tests/release_contracts/commands.rs::native_and_scripted_command_ports_preserve_output_and_exit_status` |
//! | Native command execution distinguishes launch, exit, UTF-8 output, and invalid timeout | error path | — | `tests/release_contracts/commands.rs::native_command_helpers_distinguish_spawn_failure_nonzero_exit_and_utf8_output` |
//! | Native deadlines terminate children and bound inherited stdout and stderr | port contract | — | `tests/release_contracts/commands.rs::native_command_deadline_terminates_running_children_and_bounds_inherited_pipes` |
//! | First-use measurement records arrival times of each expected phase | port contract | REQ-2043 | `tests/release_contracts/first_use.rs::measured_first_use_records_actual_phase_arrivals_in_seconds` |
//! | First-use measurement rejects invalid deadlines and early observations | error path | REQ-2043 | `tests/release_contracts/first_use.rs::first_use_rejects_an_unrepresentable_deadline_or_arrival_before_the_trial` |
//! | Checksum generation and verification agree on exact sorted archive records | port contract | REQ-9960 | `tests/release_contracts/checksums.rs::checksum_writer_and_verifier_use_exact_sorted_archive_records` |
//! | Checksum generation validates all inputs before publishing records | error path | REQ-9960 | `tests/release_contracts/checksums.rs::checksum_writer_rejects_bad_inputs_before_publishing_sidecars_or_manifest` |
//! | SHA-256 hashes stream bytes and propagates read errors | pure algorithm | REQ-9960 | `tests/release_contracts/checksums.rs::checksum_hashes_stream_bytes_and_propagates_read_errors` |
//! | Release tools resolve the nearest pins and checked platform downloads | port contract | REQ-9960 | `tests/release_contracts/tools.rs::release_tools_use_nearest_pins_specific_versions_and_platform_downloads` |
//! | Invalid pins, missing locks, and incomplete download checks fail | error path | REQ-9960 | `tests/release_contracts/tools.rs::release_tools_reject_invalid_pins_missing_locks_and_unchecked_downloads` |
//! | Workflow tool checks resolve matrix values and refuse unsupported jobs | port contract | REQ-9960 | `tests/release_contracts/tools.rs::release_tool_workflow_checks_resolve_matrix_values_and_report_unsupported_jobs` |
//! | The target Cargo graph and lock generate the server inventory | port contract | REQ-0964 | `tests/release_contracts/sbom.rs::inventory_writes_locked_target_graph_through_command_and_file_ports` |
//! | Inventories require distinct workspace roots and valid component hashes | error path | REQ-0964 | `tests/release_contracts/sbom.rs::inventory_requires_distinct_workspace_roots_valid_hashes_and_consistent_components` |
//! | Command output preserves untrimmed UTF-8 and reports failures | port contract | — | `tests/release_contracts/sbom.rs::shared_output_contract_preserves_utf8_and_line_endings_and_rejects_bad_commands` |
//! | The release version command writes the parsed field and reports sink failure | port contract | REQ-9960 | `tests/release_contracts/version.rs::release_version_command_writes_the_requested_field_and_reports_sink_failure` |
//! | The complete VSIX set includes each native platform and valid bundled executables | port contract | REQ-0965 | `tests/release_contracts/zip_archive.rs::vsix_set_requires_each_platform_and_rejects_bad_contents_before_further_checks` |

pub mod pgo;
pub mod release;
