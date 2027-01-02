// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostics and layer gold suites, counting checks, and workspace
//! governance tests.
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
//! | A failed scenario dumps every daemon log generation in order, whatever its bytes | error path that no source file can reach | — | `tests/it/harness_helpers.rs::a_failed_scenario_dumps_every_generation_in_order_and_any_bytes` |
//! | A failed scenario without a daemon log says so | error path that no source file can reach | — | `tests/it/harness_helpers.rs::a_failed_scenario_without_a_log_says_so` |
//! | Log and call counts read each current daemon log file by itself | pure data structure or algorithm | — | `tests/it/harness_helpers.rs::logged_and_calls_run_count_each_current_log_file_by_itself` |
//! | End-to-end workspace creation and writes populate the canonical root | pure data structure or algorithm | — | `tests/it/harness_helpers.rs::workspace_creation_and_write_populate_root` |
//! | Runtime directories isolate daemon state and lock usage collection | configuration, project-model or command-line parsing | — | `tests/it/harness_helpers.rs::runtime_dir_isolation_and_usage_collection_lock` |
//! | Runtime directory configuration sets isolated paths and clears ambient daemon variables | configuration, project-model or command-line parsing | — | `tests/it/harness_helpers.rs::runtime_dir_configure_sets_and_clears_daemon_env` |
//! | End-to-end command runners collect output and parse daemon sessions JSON | pure data structure or algorithm | — | `tests/it/harness_helpers.rs::end_to_end_runs_commands_and_reads_sessions` |
//! | Failing `vlie daemon list` panics with exit status and stderr | error path that no source file can reach | — | `tests/it/harness_helpers.rs::sessions_panics_with_stderr_when_command_exits_non_zero` |
//! | Dropping LSP and MCP clients waits for the server to finish after EOF | error path that no source file can reach | — | `tests/it/harness_helpers.rs::dropping_clients_waits_for_the_server_to_finish_after_eof` |
//! | File URIs percent-escape non-URI path bytes | pure data structure or algorithm | — | `tests/it/harness_helpers.rs::a_file_uri_escapes_the_bytes_of_the_path` |
//! | Malformed LSP frames fail without pre-allocating declared length and report each framing error | pure data structure or algorithm | — | `tests/it/harness_helpers.rs::read_message_and_body_cover_valid_and_malformed_frames` |
//! | `LspClient` round-trips initialization and surfaces malformed frames from stdout | error path that no source file can reach | — | `tests/it/harness_helpers.rs::lsp_client_round_trip_and_malformed_frame_handling` |
//! | Timed-out child processes are killed and reported by `wait_within` | error path that no source file can reach | — | `tests/it/harness_helpers.rs::wait_within_kills_and_panics_on_timeout` |
//! | `McpClient` evaluates calls, finishes cleanly, and panics on non-JSON or unreadable stdout | error path that no source file can reach | — | `tests/it/harness_helpers.rs::mcp_client_eval_finish_and_malformed_stdout` |
//! | All `tests/projects/` directories are discovered and match `project.gold` | pure data structure or algorithm | REQ-8943 | `tests/it/projects.rs::all_projects_match_gold` |
//! | Each Java diagnostics fixture is checked once for the agreement of the two judgements of reachability, whatever edits run | pure data structure or algorithm | REQ-4950 | `tests/it/gold_trials_checks.rs::each_java_fixture_is_checked_for_agreement_once_whatever_edits_run` |
//! | A run of some fixtures checks the agreement for its own Java fixtures | pure data structure or algorithm | REQ-4950 | `tests/it/gold_trials_checks.rs::a_selection_checks_its_own_java_fixtures_for_agreement` |
//! | A fixture with a malformed header fails instead of leaving its checks out | error path that no source file can reach | — | `tests/it/gold_trials_checks.rs::a_malformed_fixture_header_leaves_nothing_to_check` |
//! | In a fixture without a JDK, an unresolved name isn't measured by the javac position of another report, and every other range is | pure data structure or algorithm | REQ-5353 | `tests/it/counterparts.rs::a_hidden_jdk_leaves_a_name_without_a_javac_position` |
//! | Typed condition tables report missing owed kinds, unknown kinds and missing exemption reasons | pure data structure or algorithm | REQ-3435 | `tests/it/coverage.rs::typed_conditions_require_owed_kinds_and_reasons` |
//! | Header-required conditions need header targets while legacy tables keep condition coverage | pure data structure or algorithm | REQ-3435 | `tests/it/coverage.rs::header_conditions_require_header_targets_and_legacy_tables_remain_valid` |
//! | A complete typed condition table accepts explicit exemptions and fixture targets | pure data structure or algorithm | REQ-3435 | `tests/it/coverage.rs::complete_typed_list_accepts_named_and_exempt_conditions` |
//! | A table row whose code or condition isn't quoted is reported, not left out | error path that no source file can reach | REQ-9433 | `tests/it/coverage.rs::a_row_without_a_quoted_code_or_condition_is_reported` |
//! | Unknown diagnostic codes and unlisted fixture conditions are rejected | pure data structure or algorithm | REQ-3435 | `tests/it/coverage.rs::unknown_codes_and_unlisted_fixture_conditions_are_rejected` |
//! | A gold row whose message holds quotation marks keeps its range | pure data structure or algorithm | REQ-5353 | `tests/it/counterparts.rs::a_row_keeps_the_range_after_a_message_with_quotation_marks` |
//! | Counterpart checks reject mismatched javac keys, wrong lines, out-of-range positions, and mismatched spec refs | pure data structure or algorithm | REQ-9783 | `tests/it/counterparts.rs::counterpart_checks_reject_mismatched_keys_wrong_lines_and_mismatched_spec_refs` |
//! | An edit is chosen in a fixture of any encoding | pure data structure or algorithm | REQ-9444 | `tests/it/gold_trials_checks.rs::an_edit_stated_in_any_encoding_is_chosen` |
//! | A selection that holds no fixture fails instead of passing with nothing tested | error path that no source file can reach | — | `tests/it/gold_trials_checks.rs::a_selection_that_holds_no_fixture_is_refused` |
//! | A name in a selection that is no fixture fails the run, which names it | error path that no source file can reach | — | `tests/it/gold_trials_checks.rs::a_listed_name_that_is_no_fixture_is_refused_beside_one_that_is` |
//! | A source check that finds no file to read fails | error path that no source file can reach | — | `tests/it/sources.rs::a_directory_without_sources_fails` |
//! | A test module in a file of its own hides no code below it from the file-reading check | pure data structure or algorithm | REQ-1008 | `tests/it/crate_graph.rs::a_test_module_in_its_own_file_hides_no_code_below_it` |
//! | Crate layering checks reject CFG, parser model, and transitive runtime violations | pure data structure or algorithm | REQ-2913 | `tests/it/crate_layering.rs::crate_layering_checks_reject_cfg_parser_and_runtime_violations` |
//! | Crate size counting excludes test modules and detects oversized production files | pure data structure or algorithm | — | `tests/it/crate_size.rs::production_line_counter_excludes_test_modules_and_rejects_oversized_files` |
//! | Crate size checks reject undocumented cohesion exceptions and oversized crates | pure data structure or algorithm | — | `tests/it/crate_size.rs::crate_size_check_rejects_undocumented_exceptions_and_oversized_crates` |
//! | Port boundary scanners reject manifest, process, HTTP, filesystem, archive, and sync-core bypasses | pure data structure or algorithm | — | `tests/it/port_boundaries.rs::port_boundary_scanners_reject_direct_adapters_and_skip_test_code` |
//! | Layer order and inline test scanners reject upward dependencies and inline tests | pure data structure or algorithm | REQ-1000 | `tests/it/crate_graph.rs::layer_order_and_inline_test_scanners_reject_violations` |
//! | Reader/writer graph check rejects direct and transitive source-writer dependencies | pure data structure or algorithm | REQ-1000 | `tests/it/crate_graph.rs::reader_writer_check_rejects_direct_and_transitive_writer_dependencies` |
//! | LSP protocol disk-access scanner rejects filesystem usage in protocol sources | pure data structure or algorithm | REQ-1000 | `tests/it/crate_graph.rs::lsp_protocol_disk_access_check_rejects_filesystem_usage` |
//! | Shipped-binary dependency check rejects test/dev crates and `test-utils` features | pure data structure or algorithm | REQ-1000 | `tests/it/crate_graph.rs::shipped_binary_check_rejects_test_crates_and_test_utils_features` |
//! | Client dependency check rejects forbidden crates linked by `vlie` | pure data structure or algorithm | REQ-0762 | `tests/it/crate_graph.rs::client_dependency_check_rejects_forbidden_dependencies` |
//! | VFS and Salsa coupling check rejects mutual dependencies in either direction | pure data structure or algorithm | REQ-1000 | `tests/it/crate_graph.rs::vfs_salsa_coupling_check_rejects_mutual_dependencies` |
//! | Workspace bridge check rejects missing VFS, Salsa, or project-model inputs | pure data structure or algorithm | REQ-1000 | `tests/it/crate_graph.rs::workspace_bridge_check_rejects_missing_inputs` |
//! | Stray test location check rejects `crates/*/tests/`, root `tests/it/`, and inline tests | pure data structure or algorithm | REQ-1000 | `tests/it/crate_graph.rs::stray_test_location_check_rejects_crate_tests_dirs_root_it_and_inline_tests` |
//! | Direct filesystem read check rejects `fs::read`, `fs::read_to_string`, and `File::open` above test modules | pure data structure or algorithm | REQ-1008 | `tests/it/crate_graph.rs::direct_fs_read_check_rejects_fs_reads_above_test_module` |
//! | Crate responsibility description check rejects mismatched `Cargo.toml`, `SPC-0100`, or crate docs | pure data structure or algorithm | REQ-1000 | `tests/it/crate_graph.rs::responsibility_description_check_rejects_mismatched_manifest_spec_or_doc` |
//! | Workspace lint and `clippy.toml` checks reject missing denied lints, uninherited packages, and bad thresholds | configuration, project-model or command-line parsing | REQ-6213 | `tests/it/workspace_lints.rs::workspace_lint_and_clippy_config_checks_reject_missing_settings` |
//! | Semantic tier inference-read scan rejects offending source files | pure data structure or algorithm | REQ-2912 | `tests/it/semantic_tier_reads_no_inference.rs::inference_read_scan_rejects_offending_semantic_files` |
//! | Config isolation finds targets with tests and detects missing isolation links | pure data structure or algorithm | — | `tests/it/config_isolation.rs::test_roots_detects_unlinked_targets_and_skips_testless_libs_or_excluded_bins` |
//! | Fixpoint LRU scanner rejects tracked queries declaring both `lru` and a cycle handler | pure data structure or algorithm | REQ-1065 | `tests/it/fixpoint_queries_never_evict.rs::a_fixpoint_query_with_lru_is_rejected` |
//! | Requirement link scanner rejects missing or unclosed test paths and inactive statuses | pure data structure or algorithm | REQ-9725 | `tests/it/requirements.rs::missing_or_unclosed_test_links_and_inactive_requirements_are_rejected` |
//! | A parenthesis in a literal doesn't end the emitter call it is passed in | pure data structure or algorithm | REQ-9205 | `tests/it/template_arguments.rs::a_parenthesis_in_a_literal_does_not_end_the_call` |
//! | Literal-argument checker rejects unreviewed diagnostic literals and unused allowlist entries | pure data structure or algorithm | REQ-9205 | `tests/it/template_arguments.rs::comments_and_first_argument_are_ignored_while_unreviewed_literals_are_found` |
//! | A finding two stages can see is reported once | pure data structure or algorithm | REQ-1252 | `tests/it/single_emitter.rs::no_fixture_reports_a_finding_twice` |
//! | Repeated-finding scanner rejects duplicate diagnostic lines within one file | pure data structure or algorithm | REQ-1252 | `tests/it/single_emitter.rs::a_repeated_finding_is_found_in_one_file_only` |
//! | A common delegated override is compatible in each refining compilation view. | configuration, project-model or command-line parsing | REQ-9716 | `tests/it/compilation_views.rs::delegated_generic_override_returns_match_in_refining_views` |

mod daemon_log;
mod end_to_end;
mod lsp;
mod mcp;
mod runtime;

pub use end_to_end::{EndToEnd, Running};
pub use lsp::{LspClient, SESSION_BOUND, file_uri, read_message, read_message_body, wait_within};
pub use mcp::McpClient;
pub use runtime::RuntimeDir;
