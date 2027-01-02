// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local benchmark workloads, memory and work checks, and server comparison commands (SPC-0830).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A script keeps the parameters and adds one | pure algorithm | — | `tests/bench_api/api_change.rs::a_script_keeps_the_parameters_and_adds_one` |
//! | A compiler error counts once however often the build prints it | pure algorithm | — | `tests/bench_api/api_change.rs::a_compiler_error_counts_once_however_often_the_build_prints_it` |
//! | One scenario is selected by its project name | pure algorithm | — | `tests/bench_api/api_change.rs::one_scenario_is_selected_by_its_project_name` |
//! | Only a committed transaction counts | pure algorithm | — | `tests/bench_api/api_change.rs::only_a_committed_transaction_counts` |
//! | A failed build with no compiler error is not a measurement | pure algorithm | — | `tests/bench_api/api_change.rs::a_failed_build_with_no_compiler_error_is_not_a_measurement` |
//! | Only errors that name a Java or Kotlin file are compiler errors | pure algorithm | — | `tests/bench_api/api_change.rs::only_errors_that_name_a_java_or_kotlin_file_are_compiler_errors` |
//! | At most ten errors are listed and the rest are counted | pure algorithm | — | `tests/bench_api/api_change.rs::at_most_ten_errors_are_listed_and_the_rest_are_counted` |
//! | A file is changed when its text differs or it is gone | pure algorithm | — | `tests/bench_api/api_change.rs::a_file_is_changed_when_its_text_differs_or_it_is_gone` |
//! | Build output and metadata directories hold no source | pure algorithm | — | `tests/bench_api/api_change.rs::build_output_and_metadata_directories_hold_no_source` |
//! | A text pass costs one search and a read and an edit of each match | pure algorithm | — | `tests/bench_api/api_change.rs::a_text_pass_costs_one_search_and_a_read_and_an_edit_of_each_match` |
//! | The comparison counts what the text edits missed and what they added | pure algorithm | — | `tests/bench_api/api_change.rs::the_comparison_counts_what_the_text_edits_missed_and_what_they_added` |
//! | Every subcommand parses with its defaults | configuration or parsing | — | `tests/bench_api/arguments.rs::every_subcommand_parses_with_its_defaults` |
//! | A command line that names no measurement is rejected | configuration or parsing | — | `tests/bench_api/arguments.rs::a_command_line_that_names_no_measurement_is_rejected` |
//! | A run rejects settings it cannot measure | configuration or parsing | — | `tests/bench_api/arguments.rs::a_run_rejects_settings_it_cannot_measure` |
//! | Cold comparison rejects inversion and warm spread | pure algorithm | — | `tests/bench_api/check.rs::cold_comparison_rejects_inversion_and_warm_spread` |
//! | Phase report omits invalid projects and projects without phase data | pure algorithm | — | `tests/bench_api/check.rs::phase_report_omits_invalid_projects_and_projects_without_phase_data` |
//! | Parse reads a joined prefetch | pure algorithm | — | `tests/bench_api/check.rs::parse_reads_a_joined_prefetch` |
//! | Parse reads the check report | pure algorithm | — | `tests/bench_api/check.rs::parse_reads_the_check_report` |
//! | Run rejects zero runs | pure algorithm | — | `tests/bench_api/check.rs::run_rejects_zero_runs` |
//! | A run is labeled by its cache mode and workers | pure algorithm | — | `tests/bench_api/check.rs::a_run_is_labeled_by_its_cache_mode_and_workers` |
//! | The measured command sets workers and phases only when asked | pure algorithm | — | `tests/bench_api/check.rs::the_measured_command_sets_workers_and_phases_only_when_asked` |
//! | Timings keep every run and sizes and counters the last one | pure algorithm | — | `tests/bench_api/check.rs::timings_keep_every_run_and_sizes_and_counters_the_last_one` |
//! | A report that lacks a timing line is an error | pure algorithm | — | `tests/bench_api/check.rs::a_report_that_lacks_a_timing_line_is_an_error` |
//! | The report flags noise falsification and invalid runs | pure algorithm | — | `tests/bench_api/check.rs::the_report_flags_noise_falsification_and_invalid_runs` |
//! | A cold comparison needs both totals | pure algorithm | — | `tests/bench_api/check.rs::a_cold_comparison_needs_both_totals` |
//! | Daemon selection keeps the five required projects including mixed PMD | pure algorithm | — | `tests/bench_api/daemon.rs::daemon_selection_keeps_the_five_required_projects_including_mixed_pmd` |
//! | Each project is measured on the four required operations | pure algorithm | — | `tests/bench_api/daemon.rs::each_project_is_measured_on_the_four_required_operations` |
//! | Only a finished answer of the right kind is measured | pure algorithm | — | `tests/bench_api/daemon.rs::only_a_finished_answer_of_the_right_kind_is_measured` |
//! | A warm run is faster only when its minimum beats the cold minimum | pure algorithm | — | `tests/bench_api/daemon.rs::a_warm_run_is_faster_only_when_its_minimum_beats_the_cold_minimum` |
//! | Only an index delta of exactly the changed files is measured | pure algorithm | — | `tests/bench_api/delta.rs::only_an_index_delta_of_exactly_the_changed_files_is_measured` |
//! | Kotlin probe selects and edits a block function | pure algorithm | — | `tests/bench_api/edit.rs::kotlin_probe_selects_and_edits_a_block_function` |
//! | An unreadable source fails the choice of the file to edit | pure algorithm | — | `tests/bench_api/edit.rs::an_unreadable_source_fails_the_choice_of_the_file_to_edit` |
//! | The choice walks outward from the median size | pure algorithm | — | `tests/bench_api/edit.rs::the_choice_walks_outward_from_the_median_size` |
//! | Kotlin member function edit and expression only file | pure algorithm | — | `tests/bench_api/edit.rs::kotlin_member_function_edit_and_expression_only_file` |
//! | Representative file selects only loaded workspace files | pure algorithm | — | `tests/bench_api/edit.rs::representative_file_selects_only_loaded_workspace_files` |
//! | Measure project runs open before opening the edit session | pure algorithm | REQ-7061 | `tests/bench_api/edit.rs::measure_project_runs_open_before_opening_the_edit_session` |
//! | A body edit adds a statement inside the first body | pure algorithm | — | `tests/bench_api/edit.rs::a_body_edit_adds_a_statement_inside_the_first_body` |
//! | A signature edit renames the first method | pure algorithm | — | `tests/bench_api/edit.rs::a_signature_edit_renames_the_first_method` |
//! | A file without a body has no edit | pure algorithm | — | `tests/bench_api/edit.rs::a_file_without_a_body_has_no_edit` |
//! | A figure within the budget passes and one over fails | pure algorithm | — | `tests/bench_api/edit.rs::a_figure_within_the_budget_passes_and_one_over_fails` |
//! | Check names each project over the budget or unmeasured | pure algorithm | — | `tests/bench_api/edit.rs::check_names_each_project_over_the_budget_or_unmeasured` |
//! | The default label names the diagnostic mode | pure algorithm | — | `tests/bench_api/edit.rs::the_default_label_names_the_diagnostic_mode` |
//! | All diagnostics enables an off by default kind | pure algorithm | — | `tests/bench_api/edit.rs::all_diagnostics_enables_an_off_by_default_kind` |
//! | Parse open reads total and analysis | pure algorithm | — | `tests/bench_api/edit.rs::parse_open_reads_total_and_analysis` |
//! | Session open reports missing archive warnings to bench edit | pure algorithm | — | `tests/bench_api/edit.rs::session_open_reports_missing_archive_warnings_to_bench_edit` |
//! | Rerun figures separate file and project scopes | incremental recomputation | — | `tests/bench_api/edit.rs::rerun_figures_separate_file_and_project_scopes` |
//! | Run rejects zero runs | pure algorithm | — | `tests/bench_api/edit.rs::run_rejects_zero_runs` |
//! | An open line needs both the total and the analysis time | pure algorithm | — | `tests/bench_api/edit.rs::an_open_line_needs_both_the_total_and_the_analysis_time` |
//! | The fixed time of an open is what analysis leaves and never negative | pure algorithm | — | `tests/bench_api/edit.rs::the_fixed_time_of_an_open_is_what_analysis_leaves_and_never_negative` |
//! | The open command checks one file without a daemon | pure algorithm | — | `tests/bench_api/edit.rs::the_open_command_checks_one_file_without_a_daemon` |
//! | A missing binary names the cargo profile that builds it | pure algorithm | — | `tests/bench_api/edit.rs::a_missing_binary_names_the_cargo_profile_that_builds_it` |
//! | A run counts the rerun work of each phase and marks the budget | incremental recomputation | — | `tests/bench_api/edit.rs::a_run_counts_the_rerun_work_of_each_phase_and_marks_the_budget` |
//! | Percentile takes the nearest rank | pure algorithm | — | `tests/bench_api/flow.rs::percentile_takes_the_nearest_rank` |
//! | The budgets are the requirements numbers | pure algorithm | — | `tests/bench_api/flow.rs::the_budgets_are_the_requirements_numbers` |
//! | Measure times every pass on a Java and a Kotlin body | pure algorithm | — | `tests/bench_api/flow.rs::measure_times_every_pass_on_a_java_and_a_kotlin_body` |
//! | A declaration with no body is not counted | pure algorithm | — | `tests/bench_api/flow.rs::a_declaration_with_no_body_is_not_counted` |
//! | A deeply nested body is measured | pure algorithm | — | `tests/bench_api/flow.rs::a_deeply_nested_body_is_measured` |
//! | Each run gives one sample of each pass and percentile | pure algorithm | — | `tests/bench_api/flow.rs::each_run_gives_one_sample_of_each_pass_and_percentile` |
//! | The report puts each pass beside its budget | pure algorithm | — | `tests/bench_api/flow.rs::the_report_puts_each_pass_beside_its_budget` |
//! | The generated files are a thousand lines that need formatting | pure algorithm | — | `tests/bench_api/format.rs::the_generated_files_are_a_thousand_lines_that_need_formatting` |
//! | The range request of a generated file produces an edit | pure algorithm | — | `tests/bench_api/format.rs::the_range_request_of_a_generated_file_produces_an_edit` |
//! | A range request in a script edits its top level statement | pure algorithm | — | `tests/bench_api/format.rs::a_range_request_in_a_script_edits_its_top_level_statement` |
//! | Measure takes one sample per run | pure algorithm | — | `tests/bench_api/format.rs::measure_takes_one_sample_per_run` |
//! | A file is formatted in the language its extension names | pure algorithm | — | `tests/bench_api/format.rs::a_file_is_formatted_in_the_language_its_extension_names` |
//! | Load places range target on a utf8 char boundary | pure algorithm | — | `tests/bench_api/format.rs::load_places_range_target_on_a_utf8_char_boundary` |
//! | The report shows times with their spread and counts without | pure algorithm | — | `tests/bench_api/format.rs::the_report_shows_times_with_their_spread_and_counts_without` |
//! | The budget is the requirements number | pure algorithm | — | `tests/bench_api/infer.rs::the_budget_is_the_requirements_number` |
//! | Measure times a Java and a Kotlin body | pure algorithm | — | `tests/bench_api/infer.rs::measure_times_a_java_and_a_kotlin_body` |
//! | A declaration with no body is not counted | pure algorithm | — | `tests/bench_api/infer.rs::a_declaration_with_no_body_is_not_counted` |
//! | Every sampled body executes cold including linked callers and cycles | pure algorithm | — | `tests/bench_api/infer.rs::every_sampled_body_executes_cold_including_linked_callers_and_cycles` |
//! | Prerequisites stay outside the timed interval | pure algorithm | — | `tests/bench_api/infer.rs::prerequisites_stay_outside_the_timed_interval` |
//! | A deeply nested body is measured | pure algorithm | — | `tests/bench_api/infer.rs::a_deeply_nested_body_is_measured` |
//! | Report and saved record include percentiles budget and conditions | pure algorithm | REQ-3920 | `tests/bench_api/infer.rs::report_and_saved_record_include_percentiles_budget_and_conditions` |
//! | Each run gives one sample of each percentile | pure algorithm | — | `tests/bench_api/infer.rs::each_run_gives_one_sample_of_each_percentile` |
//! | The report shows the worst spread and a dash for a missing percentile | pure algorithm | — | `tests/bench_api/infer.rs::the_report_shows_the_worst_spread_and_a_dash_for_a_missing_percentile` |
//! | A daemon no command reached needs no stop | pure algorithm | — | `tests/bench_api/isolated_daemon.rs::a_daemon_no_command_reached_needs_no_stop` |
//! | A daemon that does not stop is an error within the limit | pure algorithm | — | `tests/bench_api/isolated_daemon.rs::a_daemon_that_does_not_stop_is_an_error_within_the_limit` |
//! | A command reaches only the benchmark s own daemon | pure algorithm | — | `tests/bench_api/isolated_daemon.rs::a_command_reaches_only_the_benchmark_s_own_daemon` |
//! | Reparseable body lines select incremental body lines for all indentations | incremental recomputation | — | `tests/bench_api/keystroke.rs::reparseable_body_lines_select_incremental_body_lines_for_all_indentations` |
//! | Every keystroke reparses a Java body | configuration or parsing | — | `tests/bench_api/keystroke.rs::every_keystroke_reparses_a_java_body` |
//! | Keystroke gate reference inputs | pure algorithm | — | `tests/bench_api/keystroke.rs::keystroke_gate_reference_inputs` |
//! | Keystroke gate checks minimum per file and mode | pure algorithm | — | `tests/bench_api/keystroke.rs::keystroke_gate_checks_minimum_per_file_and_mode` |
//! | Keystroke gate rejects a declined reparse | incremental recomputation | — | `tests/bench_api/keystroke.rs::keystroke_gate_rejects_a_declined_reparse` |
//! | Language for path handles Java kt kts and rejects other | pure algorithm | — | `tests/bench_api/keystroke.rs::language_for_path_handles_java_kt_kts_and_rejects_other` |
//! | Validate input len bounds before parsing | pure algorithm | — | `tests/bench_api/keystroke.rs::validate_input_len_bounds_before_parsing` |
//! | Every keystroke reparses a Kotlin script | configuration or parsing | — | `tests/bench_api/keystroke.rs::every_keystroke_reparses_a_kotlin_script` |
//! | A text with no body or no line has nothing to edit | pure algorithm | — | `tests/bench_api/keystroke.rs::a_text_with_no_body_or_no_line_has_nothing_to_edit` |
//! | A limit keeps the body lines nearest the middle | pure algorithm | — | `tests/bench_api/keystroke.rs::a_limit_keeps_the_body_lines_nearest_the_middle` |
//! | The report shows times in milliseconds and counts as numbers | pure algorithm | — | `tests/bench_api/keystroke.rs::the_report_shows_times_in_milliseconds_and_counts_as_numbers` |
//! | Default probes match probe table | pure algorithm | — | `tests/bench_api/lsp_hooks.rs::default_probes_match_probe_table` |
//! | Kotlin and Java sites ignore long headers | pure algorithm | — | `tests/bench_api/lsp_hooks.rs::kotlin_and_java_sites_ignore_long_headers` |
//! | Keystrokes edit inside a body for incremental reparse | incremental recomputation | REQ-9883 | `tests/bench_api/lsp_hooks.rs::keystrokes_edit_inside_a_body_for_incremental_reparse` |
//! | Keystrokes warms document and handles Kotlin script and bodyless files | pure algorithm | REQ-9883 | `tests/bench_api/lsp_hooks.rs::keystrokes_warms_document_and_handles_kotlin_script_and_bodyless_files` |
//! | Kotlin sites are the member accesses inside multiline bodies | pure algorithm | — | `tests/bench_api/lsp_hooks.rs::kotlin_sites_are_the_member_accesses_inside_multiline_bodies` |
//! | Both memory budgets reject the limit and missing readings | pure algorithm | — | `tests/bench_api/memory.rs::both_memory_budgets_reject_the_limit_and_missing_readings` |
//! | The record keeps every reading beside its limit | pure algorithm | — | `tests/bench_api/memory.rs::the_record_keeps_every_reading_beside_its_limit` |
//! | Checkpoint rejects each incorrect server state | pure algorithm | — | `tests/bench_api/memory.rs::checkpoint_rejects_each_incorrect_server_state` |
//! | Checkpoint fails when valid metrics never include memory | pure algorithm | — | `tests/bench_api/memory.rs::checkpoint_fails_when_valid_metrics_never_include_memory` |
//! | Checkpoint renders budget and attribution over all queries | pure algorithm | — | `tests/bench_api/memory.rs::checkpoint_renders_budget_and_attribution_over_all_queries` |
//! | A reference pair is a Java class and its Kotlin caller | pure algorithm | — | `tests/bench_api/memory.rs::a_reference_pair_is_a_java_class_and_its_kotlin_caller` |
//! | A cancelled diagnostic pull is asked again while time remains | concurrency or cancellation | — | `tests/bench_api/memory.rs::a_cancelled_diagnostic_pull_is_asked_again_while_time_remains` |
//! | A batch peak counts only a successful check of every file | pure algorithm | — | `tests/bench_api/memory.rs::a_batch_peak_counts_only_a_successful_check_of_every_file` |
//! | A settled server without a reading yet is asked again | pure algorithm | — | `tests/bench_api/memory.rs::a_settled_server_without_a_reading_yet_is_asked_again` |
//! | A record without readings still holds every budgeted figure | pure algorithm | — | `tests/bench_api/memory.rs::a_record_without_readings_still_holds_every_budgeted_figure` |
//! | Language from name parses correctly | configuration or parsing | — | `tests/bench_api/parse.rs::language_from_name_parses_correctly` |
//! | Language extensions match expected | pure algorithm | — | `tests/bench_api/parse.rs::language_extensions_match_expected` |
//! | Compute stats with single sample | pure algorithm | — | `tests/bench_api/parse.rs::compute_stats_with_single_sample` |
//! | Compute stats with odd count | pure algorithm | — | `tests/bench_api/parse.rs::compute_stats_with_odd_count` |
//! | Compute stats with even count | pure algorithm | — | `tests/bench_api/parse.rs::compute_stats_with_even_count` |
//! | Source files total mb sums correctly | pure algorithm | — | `tests/bench_api/parse.rs::source_files_total_mb_sums_correctly` |
//! | Mode defaults to full and expands to parse modes | pure algorithm | — | `tests/bench_api/parse.rs::mode_defaults_to_full_and_expands_to_parse_modes` |
//! | Compare alternates which mode runs first | pure algorithm | — | `tests/bench_api/parse.rs::compare_alternates_which_mode_runs_first` |
//! | Diet speedup is full over diet | pure algorithm | — | `tests/bench_api/parse.rs::diet_speedup_is_full_over_diet` |
//! | Run passes records one duration per mode and iteration | pure algorithm | — | `tests/bench_api/parse.rs::run_passes_records_one_duration_per_mode_and_iteration` |
//! | Run rejects zero iterations | pure algorithm | — | `tests/bench_api/parse.rs::run_rejects_zero_iterations` |
//! | Default corpus dir matches corpus download layout | pure algorithm | — | `tests/bench_api/parse.rs::default_corpus_dir_matches_corpus_download_layout` |
//! | Run in writes record with mode iterations and conditions | pure algorithm | — | `tests/bench_api/parse.rs::run_in_writes_record_with_mode_iterations_and_conditions` |
//! | Run in fails when corpus directory is missing | pure algorithm | — | `tests/bench_api/parse.rs::run_in_fails_when_corpus_directory_is_missing` |
//! | Diet speedup handles zero duration | pure algorithm | — | `tests/bench_api/parse.rs::diet_speedup_handles_zero_duration` |
//! | The summary reports throughput by the median | pure algorithm | — | `tests/bench_api/parse.rs::the_summary_reports_throughput_by_the_median` |
//! | The comparison puts both medians beside the speedup | pure algorithm | — | `tests/bench_api/parse.rs::the_comparison_puts_both_medians_beside_the_speedup` |
//! | A record has one timing figure per mode and the corpus counts | pure algorithm | — | `tests/bench_api/parse.rs::a_record_has_one_timing_figure_per_mode_and_the_corpus_counts` |
//! | Selection includes Kotlin and mixed probes with languages | pure algorithm | — | `tests/bench_api/probe.rs::selection_includes_kotlin_and_mixed_probes_with_languages` |
//! | Cache removal handles missing and invalid directories | pure algorithm | — | `tests/bench_api/probe.rs::cache_removal_handles_missing_and_invalid_directories` |
//! | A directory s size is its files and an unreadable one fails | pure algorithm | — | `tests/bench_api/probe.rs::a_directory_s_size_is_its_files_and_an_unreadable_one_fails` |
//! | Peak RSS reads bsd bytes and gnu kbytes | pure algorithm | — | `tests/bench_api/probe.rs::peak_rss_reads_bsd_bytes_and_gnu_kbytes` |
//! | Parse secs rejects overflowing durations | pure algorithm | — | `tests/bench_api/probe.rs::parse_secs_rejects_overflowing_durations` |
//! | Clear dir ignores missing and removes existing | pure algorithm | — | `tests/bench_api/probe.rs::clear_dir_ignores_missing_and_removes_existing` |
//! | Select fails on missing input and allows partial default probe set | pure algorithm | — | `tests/bench_api/probe.rs::select_fails_on_missing_input_and_allows_partial_default_probe_set` |
//! | A selection keeps what is downloaded and notes the rest | pure algorithm | — | `tests/bench_api/probe.rs::a_selection_keeps_what_is_downloaded_and_notes_the_rest` |
//! | Only the first peak line is read and one without a number gives none | pure algorithm | — | `tests/bench_api/probe.rs::only_the_first_peak_line_is_read_and_one_without_a_number_gives_none` |
//! | Seconds are the leading decimal number | pure algorithm | — | `tests/bench_api/probe.rs::seconds_are_the_leading_decimal_number` |
//! | Reference gate rejects missing interrupted and over budget answers | pure algorithm | — | `tests/bench_api/references.rs::reference_gate_rejects_missing_interrupted_and_over_budget_answers` |
//! | Mixed cold public gate requires a complete answer under five seconds | pure algorithm | — | `tests/bench_api/references.rs::mixed_cold_public_gate_requires_a_complete_answer_under_five_seconds` |
//! | The summary shows every search with its limits | pure algorithm | — | `tests/bench_api/references.rs::the_summary_shows_every_search_with_its_limits` |
//! | The gate needs three files and the fixed mixed size | pure algorithm | — | `tests/bench_api/references.rs::the_gate_needs_three_files_and_the_fixed_mixed_size` |
//! | Only Java searches a package name and only the full mixed project is cold gated | pure algorithm | — | `tests/bench_api/references.rs::only_java_searches_a_package_name_and_only_the_full_mixed_project_is_cold_gated` |
//! | A generated project declares once calls twice and repeats the common name | pure algorithm | — | `tests/bench_api/references.rs::a_generated_project_declares_once_calls_twice_and_repeats_the_common_name` |
//! | A location is the first occurrence of the name | pure algorithm | — | `tests/bench_api/references.rs::a_location_is_the_first_occurrence_of_the_name` |
//! | Only a content modified error is asked again | pure algorithm | — | `tests/bench_api/references.rs::only_a_content_modified_error_is_asked_again` |
//! | An answer joins the response with the batches of its token | pure algorithm | — | `tests/bench_api/references.rs::an_answer_joins_the_response_with_the_batches_of_its_token` |
//! | An answer is exact only with every location once | pure algorithm | — | `tests/bench_api/references.rs::an_answer_is_exact_only_with_every_location_once` |
//! | A session times from the first open and ranks the repeats | pure algorithm | — | `tests/bench_api/references.rs::a_session_times_from_the_first_open_and_ranks_the_repeats` |
//! | A checks only summary shows interruptions alone | pure algorithm | — | `tests/bench_api/references.rs::a_checks_only_summary_shows_interruptions_alone` |
//! | Declarations calls and references change by their shape | pure algorithm | — | `tests/bench_api/text_change.rs::declarations_calls_and_references_change_by_their_shape` |
//! | A change that keeps the parameters only renames | pure algorithm | — | `tests/bench_api/text_change.rs::a_change_that_keeps_the_parameters_only_renames` |
//! | Another word is no match | pure algorithm | — | `tests/bench_api/text_change.rs::another_word_is_no_match` |
//! | A comparison and a construction are calls | pure algorithm | — | `tests/bench_api/text_change.rs::a_comparison_and_a_construction_are_calls` |
//! | A Kotlin declaration keeps its type parameters and receiver | pure algorithm | — | `tests/bench_api/text_change.rs::a_kotlin_declaration_keeps_its_type_parameters_and_receiver` |
//! | A parenthesis inside a literal does not close the arguments | pure algorithm | — | `tests/bench_api/text_change.rs::a_parenthesis_inside_a_literal_does_not_close_the_arguments` |
//! | A dollar or an underscore is part of a word | pure algorithm | — | `tests/bench_api/text_change.rs::a_dollar_or_an_underscore_is_part_of_a_word` |
//! | Assembly stops at the requested file count | pure algorithm | — | `tests/bench_api/workspace.rs::assembly_stops_at_the_requested_file_count` |
//! | Assembling over a partial workspace keeps the corpus sources | pure algorithm | — | `tests/bench_api/workspace.rs::assembling_over_a_partial_workspace_keeps_the_corpus_sources` |
//! | A module id becomes one path segment | pure algorithm | — | `tests/bench_api/workspace.rs::a_module_id_becomes_one_path_segment` |
//! | Run rejects zero files or zero runs | pure algorithm | — | `tests/bench_api/workspace.rs::run_rejects_zero_files_or_zero_runs` |
//! | Assemble ignores absent source root when present root has files | pure algorithm | — | `tests/bench_api/workspace.rs::assemble_ignores_absent_source_root_when_present_root_has_files` |
//! | Assemble propagates unreadable source root error | pure algorithm | — | `tests/bench_api/workspace.rs::assemble_propagates_unreadable_source_root_error` |
//! | A plan repeats the templates and stops at the target | pure algorithm | — | `tests/bench_api/workspace.rs::a_plan_repeats_the_templates_and_stops_at_the_target` |
//! | A root that got no file leaves the model and its compilations | pure algorithm | — | `tests/bench_api/workspace.rs::a_root_that_got_no_file_leaves_the_model_and_its_compilations` |
//! | A copy prefixes ids and offsets pool indices per project | pure algorithm | — | `tests/bench_api/workspace.rs::a_copy_prefixes_ids_and_offsets_pool_indices_per_project` |
//! | Templates without a file cannot reach a target | pure algorithm | — | `tests/bench_api/workspace.rs::templates_without_a_file_cannot_reach_a_target` |
//! | Every character that is not a path safe ascii one becomes an underscore | pure algorithm | — | `tests/bench_api/workspace.rs::every_character_that_is_not_a_path_safe_ascii_one_becomes_an_underscore` |

pub mod bench;
