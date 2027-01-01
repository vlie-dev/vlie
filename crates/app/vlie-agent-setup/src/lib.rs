// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local coding-agent configuration, patching, hooks, and packaged
//! skills.
//!
//! Agent setup support for configuring AI coding agents (`REQ-6225`).

//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Format-preserving patching keeps comments and unrelated entries across JSON, JSONC, TOML, and YAML, is idempotent, and round-trips on remove | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/agent_setup_patch.rs::golden_patch_upsert_idempotency_and_remove_roundtrip_for_every_format` |
//! | All 15 coding-agent adapters pass golden patch, idempotency, and unpatch round-trips | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/agent_setup_agents.rs::golden_patch_idempotency_and_unpatch_roundtrip_for_all_15_agents` |
//! | All 15 coding-agent adapters detect over fake `HOME` and `PATH` probes, aliases, and Windows executable suffixes | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/agent_setup_agents.rs::detection_over_fake_home_and_path` |
//! | All 15 coding-agent adapters resolve OS and scope MCP and skills paths, deduplicating shared `.agents/skills` | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/agent_setup_agents.rs::os_and_scope_full_matrix_path_resolution_and_shared_skills_dir` |
//! | An interrupted atomic write, competing `.bak`, or concurrent modification leaves the original file intact and never clobbers `.bak` | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/patch_faults.rs::interrupted_write_competing_backup_and_concurrent_conflict_keep_original_intact` |
//! | Compact JSONC preserves single-line layout and byte-exact round-trips with trailing commas, block comments, and `/*` strings | pure data structure or algorithm | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/patch_contract.rs::compact_jsonc_preserves_layout_for_comments_and_slash_star_strings` |
//! | Patch upsert, read, and remove preserve neighbors and round-trip over generated empty, compact, and multiline documents | property over generated input | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/patch_contract.rs::roundtrip_property_across_all_formats_for_generated_keys_and_values` |
//! | Patch commits enforce the previewed snapshot before rewriting or deleting a file | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/patch_contract.rs::commit_enforces_before_snapshot_and_deletes_when_after_is_none` |
//! | Locked file deletion rejects concurrent replacement before unlink and preserves the new bytes | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/patch_faults.rs::delete_existing_file_rejects_concurrent_replacement_and_keeps_new_bytes` |
//! | JSON array patching validates key segments, rejects non-array targets, and round-trips entries | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/patch_contract.rs::edit_json_array_validates_segments_rejects_non_array_and_roundtrips` |
//! | Dangling symlink resolution stops at the symlink depth limit with an I/O error | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/patch_faults.rs::dangling_symlink_cycle_returns_io_error` |
//! | Skill relative-path validation accepts generated safe paths and rejects traversal, metadata names, and Windows reserved names | property over generated input | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_contract.rs::validate_relative_path_property_accepts_safe_and_rejects_unsafe_paths` |
//! | Skill version comparison obeys SemVer precedence, total order, and build-metadata invariance | property over generated input | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_contract.rs::compare_versions_property_satisfies_total_order_and_ignores_build_metadata` |
//! | Skill version precedence compares arbitrary-length numeric prerelease identifiers and falls back for malformed versions | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_contract.rs::compare_versions_handles_prerelease_lengths_types_and_lexical_fallback` |
//! | Concurrent skill file replacement before publish returns a conflict and preserves the competing bytes | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_faults.rs::concurrent_modification_before_persist_returns_conflict_and_keeps_writer_bytes` |
//! | Mid-install skill failures checkpoint the manifest so already-written files stay tracked | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_faults.rs::mid_install_failure_preserves_manifest_tracking_for_already_written_files` |
//! | Forced skill updates replace non-UTF-8 modified tracked files when unchanged since preview | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_contract.rs::apply_update_force_replaces_non_utf8_modified_tracked_file` |
//! | Forced skill updates reject non-UTF-8 edits made between preview and apply | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_contract.rs::apply_update_force_rejects_non_utf8_edit_between_preview_and_apply` |
//! | Forced skill pruning rejects non-UTF-8 edits made between preview and apply | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_faults.rs::reconcile_force_prune_rejects_non_utf8_edit_between_preview_and_apply` |
//! | Forced skill pruning rejects concurrent file replacement during locked deletion | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_faults.rs::reconcile_force_prune_rejects_concurrent_edit_during_deletion` |
//! | Skill uninstall rejects concurrent file replacement during locked deletion | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_faults.rs::uninstall_rejects_concurrent_edit_during_deletion` |
//! | Skill directory locks retain their identity across uninstall and subsequent install | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_contract.rs::uninstall_preserves_stable_lock_identity` |
//! | Shared-owner skill uninstall preserves skills for remaining owners and rejects post-preview conflicts | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/skills_contract.rs::preview_and_apply_detect_conflicts_and_manage_shared_owners` |
//! | Agent setup records reverse only unbroken chains of Vlie writes | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/setup_records.rs::only_an_unbroken_chain_of_writes_is_reversed` |
//! | Agent setup records reject malformed JSON and unsupported schema versions | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/setup_records.rs::parse_rejects_malformed_json_and_unsupported_schema_version` |
//! | Agent setup record removal restores original bytes from `.bak` and falls back to entry removal when unrecoverable | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/setup_records.rs::removal_restores_from_backup_and_falls_back_when_original_unrecoverable` |
//! | Agent setup records round-trip generated entries through render and parse | property over generated input | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/setup_records.rs::records_render_and_parse_roundtrip_property` |
//! | Agent adapters report typed errors for unsupported scopes, missing home directories, and missing project roots | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/adapter_contract.rs::adapter_errors_for_unsupported_scope_missing_home_and_missing_project_root` |
//! | Malformed setup records fail `detect` and `status` with stderr diagnostics and exit code 2 | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/command_contract.rs::detect_and_status_report_malformed_record_to_stderr_and_exit_two` |
//! | Partial plan errors are reported once while valid steps still apply | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/command_contract.rs::partial_plan_error_is_reported_once_during_apply` |
//! | Agent setup write failures surface the underlying OS error cause on stderr | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/command_contract.rs::write_failure_surfaces_underlying_io_cause_on_stderr` |
//! | Malformed hook files report their path, non-array hook events fail, and existing hook scripts are not overwritten | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/command_contract.rs::malformed_and_non_array_hook_files_report_path_and_occupied_script_fails` |
//! | A `.bak` file created between preview and apply is kept with a warning | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/command_contract.rs::backup_created_between_preview_and_apply_emits_warning_and_keeps_backup` |
//! | Entry daemon target parsing resolves flags, environment variables, and disable overrides | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-agent-setup-tests/tests/it/command_contract.rs::daemon_target_parses_flags_env_vars_and_disable_overrides` |
//! | Uninstall leaves a pre-existing hook untouched when Vlie did not create it | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-tests/tests/it/agent_cli.rs::uninstall_keeps_a_hook_that_was_present_before_setup` |
//! | `vlie agent` previews, confirms, applies and reverses changes, and a second `setup` changes nothing | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-tests/tests/it/agent_cli.rs::setup_twice_changes_nothing_the_second_time` |
//! | Opt-in post-edit hooks preview, install, report status, and uninstall with the original configuration restored | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-tests/tests/it/agent_cli.rs::hooks_are_opt_in_previewed_and_round_trip` |

pub mod agents;
mod atomic_output;
pub mod cli;
pub mod command;
pub mod daemon_target;
#[cfg(feature = "test-utils")]
pub mod faults;
pub mod patch;
pub mod record;
pub mod skills;
