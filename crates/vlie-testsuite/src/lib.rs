// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Theme-organized gold test suite for the Vlie platform.
//!
//! This crate is test-only (`publish = false`). Its discovery runner drives the
//! full pipeline (`vlie_analysis::all_diagnostics`) per fixture over two gold
//! trees at the workspace root — `tests/diagnostics/<lang>/<MM-slug>/` (grouped
//! by diagnostic theme) and `tests/pipeline/<lang>/<feature>/` (valid programs
//! grouped by language feature) — rendering every pipeline layer per fixture.
//!
//! The crate's library target is the end-to-end harness: [`EndToEnd`] puts the
//! real `vlie` binary, its `vlied`, a scripted language server client
//! ([`LspClient`]) and an MCP client ([`McpClient`]) on one workspace. The root
//! package's `tests/it/daemon_e2e.rs` holds its scenarios. The gold suites are
//! integration tests under `tests/`; see `tests/diagnostics/README.md`.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A dump of a daemon's logs holds every generation in order, whatever its bytes | pure data structure or algorithm | — | `daemon_log::tests::a_dump_holds_every_generation_and_any_bytes` |
//! | A dump without a log says so | pure data structure or algorithm | — | `daemon_log::tests::a_dump_says_that_there_is_no_log` |
//! | A count takes each log being written by itself | pure data structure or algorithm | — | `daemon_log::tests::a_count_takes_each_current_file_by_itself` |
//! | A failed scenario prints its daemon's logs | error path that no source file can reach | — | `end_to_end::tests::a_failed_scenario_prints_its_daemons_log` |
//! | Failing `vlie daemon list` panics with exit status and stderr | error path that no source file can reach | — | `end_to_end::tests::sessions_panics_with_stderr_when_command_exits_non_zero` |
//! | Malformed LSP frames fail without pre-allocating declared length | pure data structure or algorithm | — | `lsp::tests::malformed_frames_fail_without_allocating_declared_length` |
//! | `LspClient::receive_until` surfaces malformed frames from stdout | error path that no source file can reach | — | `lsp::tests::client_receive_until_surfaces_malformed_frame_from_stub_process` |
//! | `McpClient` reader surfaces read errors and non-JSON lines | error path that no source file can reach | — | `mcp::tests::reader_surfaces_read_errors_and_non_json_lines` |
//! | `McpClient::receive` panics with the framing or read error reason | error path that no source file can reach | — | `mcp::tests::receive_panics_with_reason_on_non_json_and_unreadable_stdout` |
//! | All `tests/projects/` directories are discovered and match `project.gold` | pure data structure or algorithm | REQ-8943 | `tests/it/projects.rs::all_projects_match_gold` |
//! | Each Java diagnostics fixture is checked once for the agreement of the two judgements of reachability, whatever edits run | pure data structure or algorithm | REQ-4950 | `tests/it/gold_trials_checks.rs::each_java_fixture_is_checked_for_agreement_once_whatever_edits_run` |
//! | A run of some fixtures checks the agreement for its own Java fixtures | pure data structure or algorithm | REQ-4950 | `tests/it/gold_trials_checks.rs::a_selection_checks_its_own_java_fixtures_for_agreement` |
//! | A fixture with a malformed header fails instead of leaving its checks out | error path that no source file can reach | — | `tests/it/gold_trials_checks.rs::a_malformed_fixture_header_leaves_nothing_to_check` |
//! | In a fixture without a JDK, an unresolved name isn't measured by the javac position of another report, and every other range is | pure data structure or algorithm | REQ-5353 | `tests/it/counterparts.rs::a_hidden_jdk_leaves_a_name_without_a_javac_position` |
//! | Typed condition tables report missing owed kinds, unknown kinds and missing exemption reasons | pure data structure or algorithm | REQ-3435 | `tests/it/coverage.rs::typed_conditions_require_owed_kinds_and_reasons` |
//! | Header-required conditions need header targets while legacy tables keep condition coverage | pure data structure or algorithm | REQ-3435 | `tests/it/coverage.rs::header_conditions_require_header_targets_and_legacy_tables_remain_valid` |
//! | A complete typed condition table accepts explicit exemptions and fixture targets | pure data structure or algorithm | REQ-3435 | `tests/it/coverage.rs::complete_typed_list_accepts_named_and_exempt_conditions` |
//! | A common delegated override is compatible in each refining compilation view. | configuration, project-model or command-line parsing | REQ-9716 | `tests/it/compilation_views.rs::delegated_generic_override_returns_match_in_refining_views` |

#[cfg(test)]
use vlie_test_support as _;

mod daemon_log;
mod end_to_end;
mod lsp;
mod mcp;
mod runtime;

pub use end_to_end::{EndToEnd, Running};
pub use lsp::{LspClient, SESSION_BOUND, file_uri, read_message, read_message_body, wait_within};
pub use mcp::McpClient;
pub use runtime::RuntimeDir;
