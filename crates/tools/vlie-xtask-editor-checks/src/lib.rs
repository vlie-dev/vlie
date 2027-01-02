// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor client verification and input protocol test server.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Case selectors identify the class or test and unknown selectors fail | pure data structure or algorithm | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/cases.rs::only_the_selected_cases_run_and_an_unknown_selector_fails` |
//! | Failfast stops execution but recognizes selected cases | pure data structure or algorithm | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/cases.rs::a_selected_case_behind_a_failure_is_not_reported_as_unknown` |
//! | Required tools fail where optional tools skip | pure data structure or algorithm | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/cases.rs::a_missing_tool_skips_unless_it_is_required` |
//! | A process beyond its deadline is killed and reaped | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/cases.rs::a_process_that_outlives_its_limit_is_killed_and_reaped` |
//! | Helix admits the expected server and language list | configuration, project-model or command-line parsing | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/helix.rs::unexpected_language_and_extra_server_options_are_rejected` |
//! | Emacs validates required client entries | configuration, project-model or command-line parsing | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/emacs.rs::every_required_entry_is_checked` |
//! | An input client reports declarations and answers in order | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/input_server.rs::asks_both_questions_and_reports_what_the_client_declared_and_answered` |
//! | Only the outstanding input question accepts a response | pure data structure or algorithm | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/input_server.rs::only_the_outstanding_question_accepts_an_answer` |
//! | Invalid or truncated input frames fail | error path | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/input_server.rs::invalid_or_truncated_frames_fail_and_empty_input_ends_the_stream` |
//! | A missing Neovim server skips before Java lookup | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::a_spec_that_needs_a_server_skips_without_one_and_before_java` |
//! | Neovim completion requires a successful end-to-end marker | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::an_end_to_end_run_passes_only_when_its_script_reached_the_end` |
//! | Neovim settings map to server schema kinds | configuration, project-model or command-line parsing | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::lua_tables_read_as_json_schema_kinds` |
//! | The pinned grammar and version match the workspace | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::a_moved_pin_or_version_fails` |
//! | Custom legend entries have links | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::a_legend_entry_without_a_link_fails` |
//! | Duplicate settings in a Lua table are rejected | error path | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::a_duplicate_lua_setting_is_rejected_even_with_matching_types` |
//! | Errors delivering input reports propagate to the caller | error path | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/input_server.rs::report_sink_failure_is_returned` |
//! | Helix selection checks the supplied client configuration | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/helix.rs::selected_helix_configuration_is_checked_without_an_editor` |
//! | Emacs missing prerequisites obey the required policy | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/emacs.rs::emacs_missing_prerequisites_skip_or_fail_under_required_policy` |
//! | Emacs requires one successful ERT result in its isolated environment | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/emacs.rs::emacs_runs_ert_with_sorted_plugins_and_requires_exactly_one_success` |
//! | Neovim specs isolate state and require a completion marker | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::a_neovim_spec_uses_its_own_environment_and_checks_completion` |
//! | Pinned grammar source is fetched and compiled | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::neovim_grammar_build_fetches_the_exact_pin_and_compiles_present_units` |
//! | Failed grammar fetch stops compilation | error path | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::a_failed_grammar_fetch_stops_before_compilation` |
//! | Neovim end-to-end fixtures run in separate scratch directories | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::neovim_e2e_runs_the_two_isolated_projects_in_order` |
//! | Tree-sitter checks require parsers and plugins | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::neovim_treesitter_requires_its_parsers_and_plugins` |
//! | The selected built server supplies its settings schema | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::neovim_settings_check_reads_the_schema_from_the_built_server` |
//! | Reporter routes statuses and honors verbose override | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/cases.rs::report_streams_distinguish_verbose_success_skip_failure_and_unknown_selector` |
//! | Input questions require handshake and exactly one answer field | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/input_server.rs::questions_wait_for_the_handshake_and_malformed_replies_do_not_advance_it` |
//! | Broken framing and output transport fail the conversation | error path | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/input_server.rs::framing_and_output_failures_stop_the_conversation` |
//! | Emacs structural check distinguishes comments and strings from code | configuration, project-model or command-line parsing | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/emacs.rs::emacs_balancing_ignores_comments_and_strings_but_rejects_bad_nesting` |
//! | Java home overrides and absence avoid unnecessary process invocation | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::java_home_override_and_absence_do_not_start_java` |
//! | Failed Java lookup and false completion markers stop a spec | error path | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::nonzero_java_status_and_substring_completion_are_rejected` |
//! | A grammar build requires parser source and a successful compiler | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::a_grammar_without_parser_source_and_a_failed_compiler_are_rejected` |
//! | Neovim manifest definitions cannot be satisfied by commented settings | configuration, project-model or command-line parsing | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::manifest_checks_reject_commented_out_definitions_and_invalid_enums` |
//! | Missing schema property types and invalid enum values fail | error path | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::settings_schema_errors_distinguish_missing_types_and_non_string_enums` |
//! | Emacs falls back to PATH and Eglot can run without plugin directories | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/emacs.rs::emacs_falls_back_to_path_and_eglot_needs_no_plugin_directory` |
//! | An unreadable Emacs plugin directory prevents editor startup | error path | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/emacs.rs::unreadable_plugin_directory_prevents_emacs_from_starting` |
//! | Explicit Neovim and Vlie paths take precedence over workspace fallback | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::neovim_and_server_discovery_use_explicit_overrides_then_workspace_fallbacks` |
//! | A Java launcher without a reported home leaves the editor environment unset | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::a_java_launcher_without_a_home_property_does_not_insert_an_empty_override` |
//! | End-to-end Neovim uses the default fixture and release binary directories | port contract | — | `tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks/neovim.rs::neovim_e2e_uses_the_default_fixture_and_release_binary_directories` |

pub mod editor_test;
