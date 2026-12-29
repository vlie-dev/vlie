// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the `vlie` client and the `vlied` engine share: the command line, the
//! color decision, usage errors, the build identity, the handoff between the
//! two (`SPC-0750`) and the calls a daemon takes (`SPC-0755`). It depends on
//! no engine crate, so the client stays thin (`REQ-6222`).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Strict and ordinary checks preserve clean and diagnostic exit codes | configuration, project-model or command-line parsing | REQ-8408 | `tests/it/check_cli.rs::strict_check_clean_project_and_stdin` |
//! | Structured output, protocol commands and offline sync exclude release checks | configuration, project-model or command-line parsing | REQ-0797 | `cli::tests::release_notice_skips_machine_output_and_offline_commands` |
//! | A release lookup that gets no response does not delay a completed check | concurrency or cancellation | REQ-0797 | `tests/it/release_notice.rs::release_notice_check_finishes_while_proxy_is_unanswered` |
//! | Terminal opt-outs suppress requests and the cached release is announced once | configuration, project-model or command-line parsing | REQ-0797 | `tests/it/release_notice.rs::release_notice_terminal_emits_cached_version_once` |
//! | On Windows a background release worker does not hold a piped stdout | concurrency or cancellation | REQ-0797 | `tests/it/windows_engine.rs::release_notice_does_not_inherit_stdout` |
//! | An addressed opted-out LSP session stays in the daemon | configuration, project-model or command-line parsing | REQ-0797 | `tests/it/daemon/trace.rs::release_notice_opted_out_addressed_lsp_stays_in_process` |
//! | Terminal and standalone or daemon-backed LSP sessions share the notice state | concurrency or cancellation | REQ-0797 | `tests/it/release_notice.rs::release_notice_language_server_shares_the_terminal_state` |
//! | `--quiet` and `--verbose` conflict across subcommands | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::quiet_and_verbose_conflict_across_subcommand_boundaries` |
//! | Proposed-text stdin is refused at a terminal or when named twice | configuration, project-model or command-line parsing | REQ-0735 | `cli::tests::overlay_stdin_terminal_and_duplicate_input_are_usage_errors` |
//! | Every visible subcommand and option carries help text | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::every_visible_subcommand_and_option_has_help_text` |
//! | Global conflicts and per-command format limits are enforced by validation | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::validate_enforces_global_conflicts_and_command_format_limits` |
//! | CLI value parsers reject malformed build systems, overlays, and key-value pairs | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::value_parsers_reject_malformed_inputs` |
//! | Usage errors render each clap error kind and stop subcommand lookup at `--` | configuration, project-model or command-line parsing | REQ-0731 | `usage::tests::every_kind_vlie_can_hit_renders_whole` |
//! | Usage errors stop subcommand lookup at `--` and format missing required args | configuration, project-model or command-line parsing | REQ-0731 | `usage::tests::invoked_path_stops_at_double_dash_and_missing_required_renders` |
//! | Terminal color choice respects TTY, `NO_COLOR`, explicit overrides, and `--` | configuration, project-model or command-line parsing | REQ-0736 | `terminal::tests::from_args_reads_both_spellings_and_stops_at_the_separator` |
//! | Verbose log filter raises levels below info without lowering debug or trace | configuration, project-model or command-line parsing | — | `logging::tests::verbose_raises_below_info_and_keeps_more_detailed_levels` |
//! | Invalid or non-Unicode log filter directives fall back to default with a notice | an error path that no source file can reach | — | `logging::tests::invalid_or_non_unicode_directives_fall_back_with_a_notice` |
//! | Engine handoff arguments round-trip ahead of the command line and preserve non-Unicode log paths | pure data structure or algorithm | REQ-0768 | `handoff::tests::a_handoff_round_trips_ahead_of_the_command_line` |
//! | Engine build mismatch reports path and both build IDs | an error path that no source file can reach | REQ-0768 | `handoff::tests::mismatch_and_broken_installation_name_path_and_builds` |
//! | A call keeps paths and variables that aren't Unicode | pure data structure or algorithm | REQ-0762 | `daemon::tests::a_call_keeps_bytes_that_are_not_unicode` |
//! | Request identifiers accept only bounded ASCII tokens | pure data structure or algorithm | REQ-0775 | `daemon::tests::request_id_validates_ascii_tokens_and_length` |
//! | Daemon wire methods, log generations, and input credit round-trip | pure data structure or algorithm | REQ-0762 | `daemon::tests::method_names_and_log_generations_round_trip` |
//! | One process at a time holds the startup lock | concurrency or cancellation | REQ-0761 | `daemon::tests::the_startup_lock_admits_one_holder` |
//! | Only commands that read stdin take client input, and non-analysis commands start no daemon | configuration, project-model or command-line parsing | REQ-0762 | `client::tests::only_a_command_that_reads_input_takes_it` |
//! | Malformed LSP bridge frames are rejected without corrupting framing | an error path that no source file can reach | REQ-0767 | `client::relay::mirror::tests::malformed_frames_are_rejected` |
//! | LSP bridge mirrors edits, pending requests, and workspace folders across daemon reconnects | concurrency or cancellation | REQ-0767 | `client::relay::mirror::tests::replay_keeps_folder_order_latest_configuration_and_open_documents` |
//! | Daemon log reader follows rotated generations without repeating records | concurrency or cancellation | — | `client::management::logs::tests::a_reader_beside_a_rotating_writer_repeats_nothing` |
//! | Session table formatting truncates non-ASCII repo group labels on UTF-8 boundaries | an error path that no source file can reach | — | `client::management::tests::write_sessions_handles_non_ascii_repo_group_without_panicking` |
//! | Agent hook extracts only Java/Kotlin edited paths and reverses unambiguous prior text | pure data structure or algorithm | REQ-6225 | `hook::tests::prior_text_reverses_edits_and_rejects_ambiguous_replacements` |
//! | On Windows a build tool that starts during an interrupt ends with its call | concurrency or cancellation | REQ-0768 | `tests/it/daemon/ends.rs::a_tool_that_starts_during_an_interrupt_ends_too` |
//! | Atomic replacement leaves the previous report intact | concurrency or cancellation | REQ-9501 | `atomic_output::tests::replacement_keeps_the_previous_file_intact` |
//! | A report is replaced while a reader holds the previous one open | concurrency or cancellation | REQ-9501 | `atomic_output::tests::replacement_leaves_an_open_reader_its_report` |
//! | Atomic replacement retains the existing report access mode | pure data structure or algorithm | REQ-0768 | `atomic_output::tests::replacement_preserves_existing_access_mode` |
//! | Failed publication cleans up the temporary file | an error path that no source file can reach | REQ-3227 | `atomic_output::tests::publication_failure_leaves_no_temporary_file` |
//! | Report publication preserves a special file at the destination | an error path that no source file can reach | REQ-3227 | `atomic_output::tests::publication_does_not_replace_a_socket` |
//! | Format-preserving patching keeps comments and unrelated entries across JSON, JSONC, TOML, and YAML, is idempotent, and round-trips on remove | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_setup_patch.rs::golden_patch_upsert_idempotency_and_remove_roundtrip_for_every_format` |
//! | All 15 coding-agent adapters pass golden patch, idempotency, and unpatch round-trips | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_setup_agents.rs::golden_patch_idempotency_and_unpatch_roundtrip_for_all_15_agents` |
//! | All 15 coding-agent adapters detect over fake `HOME` and `PATH` probes, aliases, and Windows executable suffixes | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_setup_agents.rs::detection_over_fake_home_and_path` |
//! | All 15 coding-agent adapters resolve OS and scope MCP and skills paths, deduplicating shared `.agents/skills` | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_setup_agents.rs::os_and_scope_full_matrix_path_resolution_and_shared_skills_dir` |
//! | An interrupted atomic write, competing `.bak`, or concurrent modification leaves the original file intact and never clobbers `.bak` | an error path that no source file can reach | REQ-6225 | `agent_setup::patch::tests::interrupted_write_competing_backup_and_concurrent_conflict_keep_original_intact` |
//! | `vlie agent` previews, confirms, applies and reverses changes, and a second `setup` changes nothing | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_cli.rs::setup_twice_changes_nothing_the_second_time` |
//! | `vlie agent setup` and `update` pass daemon settings into each entry's environment block without writing `VLIE_DAEMON_TOKEN`, `status` checks each entry's `vlied` handshake, and `vlie daemon status` reports outdated agent installs | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_daemon.rs::setup_and_update_pass_daemon_env_into_each_shape_and_never_write_token` |
//! | Opt-in post-edit hooks preview, install, report status, and uninstall with the original configuration restored | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_cli.rs::hooks_are_opt_in_previewed_and_round_trip` |
//! | The hook deadline includes waiting for input | concurrency or cancellation | REQ-6225 | `tests/it/daemon.rs::agent_hook_deadline_includes_waiting_for_input` |
//! | Hook checks skip unavailable models and untrusted workspaces, keep only new dependent errors, and bound the output | an error path that no source file can reach | REQ-6225 | `tests/it/daemon.rs::agent_hook_checks_edited_sources_and_new_dependent_errors` |
//! | `vlie refactor` accepts `<kind> <range>`, `--list <range>`, `--apply`, and `--option key=value` while rejecting conflicting or incomplete arguments | configuration, project-model or command-line parsing | REQ-6221 | `cli::tests::refactor_parses_kind_range_list_and_options` |

pub mod agent_setup;
pub mod atomic_output;
pub mod cli;
pub mod daemon;
pub mod handoff;
pub mod logging;
/// Background release worker launch.
pub mod release_notice;
pub mod terminal;
pub mod usage;

/// The identity of this build: the package version, the commit, the Cargo
/// profile and the store format version. `vlie` runs an engine only when the
/// two agree (`REQ-0768`).
pub const BUILD_ID: &str = env!("VLIE_BUILD_ID");

/// The source revision captured when this library was built, even if the
/// checkout has moved or the build artifacts are run elsewhere.
pub const BUILD_COMMIT: &str = env!("VLIE_BUILD_COMMIT");

/// Returns the version string of the `vlie` and `vlied` binaries.
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
