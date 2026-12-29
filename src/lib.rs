// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the `vlie` client and the `vlied` engine share: the command line, the
//! color decision, usage errors, the build identity, the handoff between the
//! two (`SPC-0750`) and the calls a daemon takes (`SPC-0755`). It depends on
//! no engine crate, so the client stays thin (`REQ-6222`).
//!
//! # Testing
//!
//! | Category | Requirement | Invariant | Test |
//! | --- | --- | --- | --- |
//! | configuration, project-model or command-line parsing | `REQ-8408` | Strict and ordinary checks preserve clean and diagnostic exit codes | `tests/it/check_cli.rs::strict_check_clean_project_and_stdin` |
//! | configuration, project-model or command-line parsing | `REQ-0797` | Structured output, protocol commands and offline sync exclude release checks | `cli::tests::release_notice_skips_machine_output_and_offline_commands` |
//! | concurrency or cancellation | `REQ-0797` | A release lookup that gets no response does not delay a completed check | `tests/it/release_notice.rs::release_notice_check_finishes_while_proxy_is_unanswered` |
//! | configuration, project-model or command-line parsing | `REQ-0797` | Terminal opt-outs suppress requests and the cached release is announced once | `tests/it/release_notice.rs::release_notice_terminal_emits_cached_version_once` |
//! | concurrency or cancellation | `REQ-0797` | On Windows a background release worker does not hold a piped stdout | `tests/it/windows_engine.rs::release_notice_does_not_inherit_stdout` |
//! | configuration, project-model or command-line parsing | `REQ-0797` | An addressed opted-out LSP session stays in the daemon | `tests/it/daemon/trace.rs::release_notice_opted_out_addressed_lsp_stays_in_process` |
//! | concurrency or cancellation | `REQ-0797` | Terminal and standalone or daemon-backed LSP sessions share the notice state | `tests/it/release_notice.rs::release_notice_language_server_shares_the_terminal_state` |
//! | command line | `REQ-0731` | `--quiet` and `--verbose` conflict across subcommands | `cli::tests::quiet_and_verbose_conflict_across_subcommand_boundaries` |
//! | configuration, project-model or command-line parsing | `REQ-0735` | Proposed-text stdin is refused at a terminal or when named twice | `cli::tests::overlay_stdin_terminal_and_duplicate_input_are_usage_errors` |
//! | a pure data structure or algorithm | `REQ-0762` | A call keeps paths and variables that aren't Unicode | `daemon::tests::a_call_keeps_bytes_that_are_not_unicode` |
//! | a pure data structure or algorithm | `REQ-0775` | Request identifiers accept only bounded ASCII tokens | `daemon::tests::request_id_validates_ascii_tokens_and_length` |
//! | concurrency or cancellation | `REQ-0761` | One process at a time holds the startup lock | `daemon::tests::the_startup_lock_admits_one_holder` |
//! | concurrency or cancellation | `REQ-0768` | On Windows a build tool that starts during an interrupt ends with its call | `tests/it/daemon/ends.rs::a_tool_that_starts_during_an_interrupt_ends_too` |
//! | concurrency or cancellation | `REQ-9501` | Atomic replacement leaves the previous report intact | `atomic_output::tests::replacement_keeps_the_previous_file_intact` |
//! | concurrency or cancellation | `REQ-9501` | A report is replaced while a reader holds the previous one open | `atomic_output::tests::replacement_leaves_an_open_reader_its_report` |
//! | a pure data structure or algorithm | `REQ-0768` | Atomic replacement retains the existing report access mode | `atomic_output::tests::replacement_preserves_existing_access_mode` |
//! | an error path that no source file can reach | `REQ-3227` | Failed publication cleans up the temporary file | `atomic_output::tests::publication_failure_leaves_no_temporary_file` |
//! | an error path that no source file can reach | `REQ-3227` | Report publication preserves a special file at the destination | `atomic_output::tests::publication_does_not_replace_a_socket` |
//! | configuration, project-model or command-line parsing | `REQ-6225` | Format-preserving patching keeps comments and unrelated entries across JSON, JSONC, TOML, and YAML, is idempotent, and round-trips on remove | `tests/it/agent_setup_patch.rs::golden_patch_upsert_idempotency_and_remove_roundtrip_for_every_format` |
//! | configuration, project-model or command-line parsing | `REQ-6225` | All 15 coding-agent adapters pass golden patch, idempotency, and unpatch round-trips | `tests/it/agent_setup_agents.rs::golden_patch_idempotency_and_unpatch_roundtrip_for_all_15_agents` |
//! | configuration, project-model or command-line parsing | `REQ-6225` | All 15 coding-agent adapters detect over fake `HOME` and `PATH` probes, aliases, and Windows executable suffixes | `tests/it/agent_setup_agents.rs::detection_over_fake_home_and_path` |
//! | configuration, project-model or command-line parsing | `REQ-6225` | All 15 coding-agent adapters resolve OS and scope MCP and skills paths, deduplicating shared `.agents/skills` | `tests/it/agent_setup_agents.rs::os_and_scope_full_matrix_path_resolution_and_shared_skills_dir` |
//! | an error path that no source file can reach | `REQ-6225` | An interrupted atomic write, competing `.bak`, or concurrent modification leaves the original file intact and never clobbers `.bak` | `agent_setup::patch::tests::interrupted_write_competing_backup_and_concurrent_conflict_keep_original_intact` |
//! | configuration, project-model or command-line parsing | `REQ-6225` | `vlie agent` previews, confirms, applies and reverses changes, and a second `setup` changes nothing | `tests/it/agent_cli.rs::setup_twice_changes_nothing_the_second_time` |
//! | configuration, project-model or command-line parsing | `REQ-6225` | `vlie agent setup` and `update` pass daemon settings into each entry's environment block without writing `VLIE_DAEMON_TOKEN`, `status` checks each entry's `vlied` handshake, and `vlie daemon status` reports outdated agent installs | `tests/it/agent_daemon.rs::setup_and_update_pass_daemon_env_into_each_shape_and_never_write_token` |
//! | configuration, project-model or command-line parsing | `REQ-6225` | Opt-in post-edit hooks preview, install, report status, and uninstall with the original configuration restored | `tests/it/agent_cli.rs::hooks_are_opt_in_previewed_and_round_trip` |
//! | concurrency or cancellation | `REQ-6225` | The hook deadline includes waiting for input | `tests/it/daemon.rs::agent_hook_deadline_includes_waiting_for_input` |
//! | an error path that no source file can reach | `REQ-6225` | Hook checks skip unavailable models and untrusted workspaces, keep only new dependent errors, and bound the output | `tests/it/daemon.rs::agent_hook_checks_edited_sources_and_new_dependent_errors` |
//! | configuration, project-model or command-line parsing | `REQ-6221` | `vlie refactor` accepts `<kind> <range>`, `--list <range>`, `--apply`, and `--option key=value` while rejecting conflicting or incomplete arguments | `cli::tests::refactor_parses_kind_range_list_and_options` |
//! | incremental recomputation | `REQ-0761` | Daemon replay preserves the last accepted document version and text | `client::relay::mirror::tests::replay_ignores_stale_changes_and_accepts_reopened_documents` |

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
