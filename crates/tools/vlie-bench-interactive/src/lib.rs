// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Interactive LSP latency, memory, and soak budgets.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The defaults are three runs at twenty positions | pure algorithm | — | `tests/public_api/command.rs::the_defaults_are_three_runs_at_twenty_positions` |
//! | The gate needs a project and checks only needs the gate | pure algorithm | — | `tests/public_api/command.rs::the_gate_needs_a_project_and_checks_only_needs_the_gate` |
//! | Run rejects counts it can not measure | pure algorithm | — | `tests/public_api/command.rs::run_rejects_counts_it_can_not_measure` |
//! | A command measures its project else its directories else the probes | pure algorithm | — | `tests/public_api/command.rs::a_command_measures_its_project_else_its_directories_else_the_probes` |
//! | A missing project the command names fails the run | pure algorithm | — | `tests/public_api/command.rs::a_missing_project_the_command_names_fails_the_run` |
//! | A probe that is not there does not fail the selection | pure algorithm | — | `tests/public_api/command.rs::a_probe_that_is_not_there_does_not_fail_the_selection` |
//! | Each class has its own budget and the workspace none | pure algorithm | — | `tests/public_api/command.rs::each_class_has_its_own_budget_and_the_workspace_none` |
//! | A percentile is the sample at its rank | pure algorithm | — | `tests/public_api/command.rs::a_percentile_is_the_sample_at_its_rank` |
//! | A keystroke p95 is not the slowest sample | pure algorithm | REQ-3949 | `tests/public_api/command.rs::a_keystroke_p95_is_not_the_slowest_sample` |
//! | Only the indexed trace ends the indexing wait | pure algorithm | — | `tests/public_api/command.rs::only_the_indexed_trace_ends_the_indexing_wait` |
//! | A configuration request is answered per item | configuration or parsing | — | `tests/public_api/command.rs::a_configuration_request_is_answered_per_item` |
//! | A file URI is absolute and encoded | pure algorithm | — | `tests/public_api/command.rs::a_file_uri_is_absolute_and_encoded` |
//! | Each run gives one sample to each figure | pure algorithm | — | `tests/public_api/figures.rs::each_run_gives_one_sample_to_each_figure` |
//! | A failed session keeps its budgeted figures | pure algorithm | — | `tests/public_api/figures.rs::a_failed_session_keeps_its_budgeted_figures` |
//! | A private symbol position comes from the facts in the 20 ms class | pure algorithm | REQ-3900 | `tests/public_api/figures.rs::a_private_symbol_position_comes_from_the_facts_in_the_20_ms_class` |
//! | A failed private lookup leaves no private latency in the record | pure algorithm | REQ-3900 | `tests/public_api/figures.rs::a_failed_private_lookup_leaves_no_private_latency_in_the_record` |
//! | Token samples aggregate per row and run | pure algorithm | — | `tests/public_api/figures.rs::token_samples_aggregate_per_row_and_run` |
//! | A partial soak keeps its budgeted figures | pure algorithm | — | `tests/public_api/figures.rs::a_partial_soak_keeps_its_budgeted_figures` |
//! | Soak growth is measured in each session | pure algorithm | — | `tests/public_api/figures.rs::soak_growth_is_measured_in_each_session` |
//! | A file is opened under its language | pure algorithm | — | `tests/public_api/sources.rs::a_file_is_opened_under_its_language` |
//! | The largest file within the limit is chosen | pure algorithm | — | `tests/public_api/sources.rs::the_largest_file_within_the_limit_is_chosen` |
//! | A session chooses a document for each request | pure algorithm | REQ-3902 | `tests/public_api/sources.rs::a_session_chooses_a_document_for_each_request` |
//! | Formatting takes the short document only past a thousand lines | pure algorithm | — | `tests/public_api/sources.rs::formatting_takes_the_short_document_only_past_a_thousand_lines` |
//! | A project without its directory or model is a gap | pure algorithm | — | `tests/public_api/sources.rs::a_project_without_its_directory_or_model_is_a_gap` |
//! | A named project without a file to measure ends an ungated run | pure algorithm | — | `tests/public_api/sources.rs::a_named_project_without_a_file_to_measure_ends_an_ungated_run` |
//! | A failed selection is recorded only under the gate | pure algorithm | — | `tests/public_api/sources.rs::a_failed_selection_is_recorded_only_under_the_gate` |
//! | A project with no file near a thousand lines is exempt from tokens | pure algorithm | — | `tests/public_api/sources.rs::a_project_with_no_file_near_a_thousand_lines_is_exempt_from_tokens` |
//! | Source files are the language’s own outside build directories | pure algorithm | — | `tests/public_api/sources.rs::source_files_are_the_languages_own_outside_build_directories` |
//! | A selection that misses a source fails | pure algorithm | — | `tests/public_api/sources.rs::a_selection_that_misses_a_source_fails` |
//! | A record within every budget passes | pure algorithm | — | `tests/session_api/gate.rs::a_record_within_every_budget_passes` |
//! | Each row is judged at its bound | pure algorithm | — | `tests/session_api/gate.rs::each_row_is_judged_at_its_bound` |
//! | The worst sample decides | pure algorithm | — | `tests/session_api/gate.rs::the_worst_sample_decides` |
//! | An error reply fails its method | pure algorithm | — | `tests/session_api/gate.rs::an_error_reply_fails_its_method` |
//! | Only a Java file owes private references | pure algorithm | — | `tests/session_api/gate.rs::only_a_java_file_owes_private_references` |
//! | A failure or an empty record fails the gate | pure algorithm | — | `tests/session_api/gate.rs::a_failure_or_an_empty_record_fails_the_gate` |
//! | Checks only keeps correctness and memory independent of latency | pure algorithm | — | `tests/session_api/gate.rs::checks_only_keeps_correctness_and_memory_independent_of_latency` |
//! | Nightly gate judges the recorded growth of every session | pure algorithm | REQ-4014 | `tests/session_api/gate.rs::nightly_gate_judges_the_recorded_growth_of_every_session` |
//! | Nightly gate omits only ineligible token rows | pure algorithm | — | `tests/session_api/gate.rs::nightly_gate_omits_only_ineligible_token_rows` |
//! | Soak growth compares the last window with the first | pure algorithm | — | `tests/session_api/gate.rs::soak_growth_compares_the_last_window_with_the_first` |
//! | A full soak records every window | pure algorithm | — | `tests/session_api/gate.rs::a_full_soak_records_every_window` |
//! | A checks only soak marks completions without a time | pure algorithm | — | `tests/session_api/gate.rs::a_checks_only_soak_marks_completions_without_a_time` |
//! | A failed soak retains finished windows | pure algorithm | — | `tests/session_api/gate.rs::a_failed_soak_retains_finished_windows` |
//! | An unanswered completion leaves its window without a figure | pure algorithm | — | `tests/session_api/gate.rs::an_unanswered_completion_leaves_its_window_without_a_figure` |
//! | A soak of a partial window is refused | pure algorithm | — | `tests/session_api/gate.rs::a_soak_of_a_partial_window_is_refused` |
//! | The completion target is the first site that answers | pure algorithm | — | `tests/session_api/gate.rs::the_completion_target_is_the_first_site_that_answers` |
//! | A search past twenty sites finds no target | pure algorithm | — | `tests/session_api/gate.rs::a_search_past_twenty_sites_finds_no_target` |
//! | A hover row gives a verdict against each limit | pure algorithm | — | `tests/session_api/report.rs::a_hover_row_gives_a_verdict_against_each_limit` |
//! | A method row shows the fastest run and the spread | pure algorithm | — | `tests/session_api/report.rs::a_method_row_shows_the_fastest_run_and_the_spread` |
//! | A row names the class of its method | pure algorithm | — | `tests/session_api/report.rs::a_row_names_the_class_of_its_method` |
//! | Error replies are summed over the runs | pure algorithm | — | `tests/session_api/report.rs::error_replies_are_summed_over_the_runs` |
//! | Failed lookups invalidate the private row | pure algorithm | — | `tests/session_api/report.rs::failed_lookups_invalidate_the_private_row` |
//! | A budgeted token row gives a verdict | pure algorithm | REQ-1380 | `tests/session_api/report.rs::a_budgeted_token_row_gives_a_verdict` |
//! | A token budget is judged at its boundary | pure algorithm | — | `tests/session_api/report.rs::a_token_budget_is_judged_at_its_boundary` |
//! | A report states the session figures before its table | pure algorithm | — | `tests/session_api/report.rs::a_report_states_the_session_figures_before_its_table` |
//! | A report judges the cold start and omits what no run measured | pure algorithm | — | `tests/session_api/report.rs::a_report_judges_the_cold_start_and_omits_what_no_run_measured` |
//! | Each shape is asked its own number of times | pure algorithm | — | `tests/session_api/sample.rs::each_shape_is_asked_its_own_number_of_times` |
//! | A request carries the params of its method | pure algorithm | — | `tests/session_api/sample.rs::a_request_carries_the_params_of_its_method` |
//! | A request without its subject is not sent | pure algorithm | REQ-3902 | `tests/session_api/sample.rs::a_request_without_its_subject_is_not_sent` |
//! | A checks only sample marks presence without a time | pure algorithm | — | `tests/session_api/sample.rs::a_checks_only_sample_marks_presence_without_a_time` |
//! | A hover error is counted and never timed | pure algorithm | — | `tests/session_api/sample.rs::a_hover_error_is_counted_and_never_timed` |
//! | Only a permitted rename refusal is timed | pure algorithm | REQ-1450 | `tests/session_api/sample.rs::only_a_permitted_rename_refusal_is_timed` |
//! | A private lookup error counts as a failed lookup | pure algorithm | — | `tests/session_api/sample.rs::a_private_lookup_error_counts_as_a_failed_lookup` |
//! | A private answer must hold the asked position | pure algorithm | — | `tests/session_api/sample.rs::a_private_answer_must_hold_the_asked_position` |
//! | Identifiers skip keywords and short names | pure algorithm | — | `tests/session_api/sample.rs::identifiers_skip_keywords_and_short_names` |
//! | A word ends at the first other character | pure algorithm | — | `tests/session_api/sample.rs::a_word_ends_at_the_first_other_character` |
//! | A position counts lines and UTF-16 units | pure algorithm | — | `tests/session_api/sample.rs::a_position_counts_lines_and_utf16_units` |
//! | Readiness retries cancelled documents | port contract | — | `tests/session_api/session.rs::readiness_retries_cancelled_documents` |
//! | Readiness fails on persistent cancellation or other errors | port contract | — | `tests/session_api/session.rs::readiness_fails_on_persistent_cancellation_or_other_errors` |
//! | A readiness wait without an answer keeps its cause | port contract | — | `tests/session_api/session.rs::a_readiness_wait_without_an_answer_keeps_its_cause` |
//! | Keystrokes type and delete a space on the chosen line | port contract | REQ-3949 | `tests/session_api/session.rs::keystrokes_type_and_delete_a_space_on_the_chosen_line` |
//! | A failed syntax answer fails the keystrokes | port contract | — | `tests/session_api/session.rs::a_failed_syntax_answer_fails_the_keystrokes` |
//! | A round edits waits for diagnostics and chains result ids | pure algorithm | — | `tests/session_api/tokens.rs::a_round_edits_waits_for_diagnostics_and_chains_result_ids` |
//! | An open file is restored and left open | pure algorithm | — | `tests/session_api/tokens.rs::an_open_file_is_restored_and_left_open` |
//! | A checks only round times nothing | pure algorithm | — | `tests/session_api/tokens.rs::a_checks_only_round_times_nothing` |
//! | A cancelled pull is sent again | concurrency or cancellation | — | `tests/session_api/tokens.rs::a_cancelled_pull_is_sent_again` |
//! | A bad answer fails the sampling | pure algorithm | — | `tests/session_api/tokens.rs::a_bad_answer_fails_the_sampling` |
//! | A computation time is read from the answer’s own line | pure algorithm | — | `tests/session_api/tokens.rs::a_computation_time_is_read_from_the_answers_own_line` |
//! | A tokens file is the one nearest a thousand lines | pure algorithm | — | `tests/session_api/tokens.rs::a_tokens_file_is_the_one_nearest_a_thousand_lines` |

pub mod lsp;
