// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Multi-server comparison scenarios and drivers.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A change is the range or the whole text by what the server syncs | port contract | — | `tests/answers/completion.rs::a_change_is_the_range_or_the_whole_text_by_what_the_server_syncs` |
//! | On type triggers are read from a registration | pure algorithm | REQ-3990 | `tests/answers/formatting.rs::on_type_triggers_are_read_from_a_registration` |
//! | Formatting passes only when it changes a file that needs it | pure algorithm | REQ-3943 | `tests/answers/formatting.rs::formatting_passes_only_when_it_changes_a_file_that_needs_it` |
//! | A method spans its line to its closing brace | pure algorithm | — | `tests/answers/formatting.rs::a_method_spans_its_line_to_its_closing_brace` |
//! | A semicolon deviation indents a whole statement seven more spaces | pure algorithm | — | `tests/answers/formatting.rs::a_semicolon_deviation_indents_a_whole_statement_seven_more_spaces` |
//! | A newline is judged by the new lines indentation | pure algorithm | REQ-4006 | `tests/answers/formatting.rs::a_newline_is_judged_by_the_new_lines_indentation` |
//! | A brace deviation moves a nested brace to column zero | pure algorithm | — | `tests/answers/formatting.rs::a_brace_deviation_moves_a_nested_brace_to_column_zero` |
//! | The deviation is fixed only by edits restoring the indentation | pure algorithm | — | `tests/answers/formatting.rs::the_deviation_is_fixed_only_by_edits_restoring_the_indentation` |
//! | A first format passes only when its edits apply and change the text | pure algorithm | — | `tests/answers/formatting.rs::a_first_format_passes_only_when_its_edits_apply_and_change_the_text` |
//! | A method end moves with the lines the edits add | pure algorithm | — | `tests/answers/formatting.rs::a_method_end_moves_with_the_lines_the_edits_add` |
//! | The file nearest a length is taken and ties go by path | pure algorithm | — | `tests/answers/formatting.rs::the_file_nearest_a_length_is_taken_and_ties_go_by_path` |
//! | A method end is not found inside a literal a comment or its parameters | pure algorithm | — | `tests/answers/formatting.rs::a_method_end_is_not_found_inside_a_literal_a_comment_or_its_parameters` |
//! | Planting skips lines that take no deviation | pure algorithm | — | `tests/answers/formatting.rs::planting_skips_lines_that_take_no_deviation` |
//! | Formatting scenarios pass a right formatter and fail a silent one | pure algorithm | — | `tests/answers/formatting.rs::formatting_scenarios_pass_a_right_formatter_and_fail_a_silent_one` |
//! | A file that formats again and again is not formatted | pure algorithm | — | `tests/answers/formatting.rs::a_file_that_formats_again_and_again_is_not_formatted` |
//! | A group j request the server does not offer is not offered | port contract | — | `tests/answers/formatting.rs::a_group_j_request_the_server_does_not_offer_is_not_offered` |
//! | A dead server s resolves are crashes | port contract | REQ-3944 | `tests/answers/hints.rs::a_dead_server_s_resolves_are_crashes` |
//! | Inline values ask about five lines on each side stopped on one | pure algorithm | REQ-4006 | `tests/answers/hints.rs::inline_values_ask_about_five_lines_on_each_side_stopped_on_one` |
//! | Hints pass only with the type of each var on its line | pure algorithm | — | `tests/answers/hints.rs::hints_pass_only_with_the_type_of_each_var_on_its_line` |
//! | Lenses pass with one per test method and are counted beyond them | pure algorithm | — | `tests/answers/hints.rs::lenses_pass_with_one_per_test_method_and_are_counted_beyond_them` |
//! | A list with nothing to judge passes as a list or null | pure algorithm | — | `tests/answers/hints.rs::a_list_with_nothing_to_judge_passes_as_a_list_or_null` |
//! | A resolve passes only with what it fills in | pure algorithm | — | `tests/answers/hints.rs::a_resolve_passes_only_with_what_it_fills_in` |
//! | A test directory is one below the project named test | pure algorithm | — | `tests/answers/hints.rs::a_test_directory_is_one_below_the_project_named_test` |
//! | A line length counts UTF-16 units without the line break | pure algorithm | — | `tests/answers/hints.rs::a_line_length_counts_utf16_units_without_the_line_break` |
//! | Every group l scenario passes a right server and fails a wrong one | port contract | — | `tests/answers/hints.rs::every_group_l_scenario_passes_a_right_server_and_fails_a_wrong_one` |
//! | A group l request the server does not offer is not offered | port contract | — | `tests/answers/hints.rs::a_group_l_request_the_server_does_not_offer_is_not_offered` |
//! | A definition outside the project names the class used | pure algorithm | — | `tests/answers/navigation.rs::a_definition_outside_the_project_names_the_class_used` |
//! | A definition figure names the kind of URI | port contract | — | `tests/answers/navigation.rs::a_definition_figure_names_the_kind_of_uri` |
//! | A type definition is the declaration of the type | pure algorithm | — | `tests/answers/navigation.rs::a_type_definition_is_the_declaration_of_the_type` |
//! | A call is a name followed by a parenthesis | pure algorithm | — | `tests/answers/navigation.rs::a_call_is_a_name_followed_by_a_parenthesis` |
//! | Implementations are asked where most classes implement | pure algorithm | — | `tests/answers/navigation.rs::implementations_are_asked_where_most_classes_implement` |
//! | The common name is the one most methods declare | pure algorithm | — | `tests/answers/navigation.rs::the_common_name_is_the_one_most_methods_declare` |
//! | A hierarchy follows the first prepared item | pure algorithm | — | `tests/answers/navigation.rs::a_hierarchy_follows_the_first_prepared_item` |
//! | A group g request the server does not offer is not offered | port contract | — | `tests/answers/navigation.rs::a_group_g_request_the_server_does_not_offer_is_not_offered` |
//! | Navigation passes a right answer and fails an empty one | pure algorithm | — | `tests/answers/navigation.rs::navigation_passes_a_right_answer_and_fails_an_empty_one` |
//! | Incoming calls are judged against every call of the prepared item | pure algorithm | — | `tests/answers/navigation.rs::incoming_calls_are_judged_against_every_call_of_the_prepared_item` |
//! | An error answered after the limit is a timeout | pure algorithm | — | `tests/answers/refactoring.rs::an_error_answered_after_the_limit_is_a_timeout` |
//! | A dead server s action resolve is a crash | port contract | REQ-3944 | `tests/answers/refactoring.rs::a_dead_server_s_action_resolve_is_a_crash` |
//! | A rename passes by the text it leaves whatever its edits | pure algorithm | — | `tests/answers/refactoring.rs::a_rename_passes_by_the_text_it_leaves_whatever_its_edits` |
//! | The import fix passes when any candidate inserts the import | pure algorithm | REQ-4002 | `tests/answers/refactoring.rs::the_import_fix_passes_when_any_candidate_inserts_the_import` |
//! | Extract is offered only under an extract or refactor kind | pure algorithm | REQ-4004 | `tests/answers/refactoring.rs::extract_is_offered_only_under_an_extract_or_refactor_kind` |
//! | A blank line keeps every other line in place | pure algorithm | — | `tests/answers/refactoring.rs::a_blank_line_keeps_every_other_line_in_place` |
//! | A call range spans an unqualified call only | pure algorithm | — | `tests/answers/refactoring.rs::a_call_range_spans_an_unqualified_call_only` |
//! | An action edit is found in the action or its command | pure algorithm | — | `tests/answers/refactoring.rs::an_action_edit_is_found_in_the_action_or_its_command` |
//! | A resolved action passes only with an edit | pure algorithm | — | `tests/answers/refactoring.rs::a_resolved_action_passes_only_with_an_edit` |
//! | Organize imports passes only when an action removes the planted import | pure algorithm | — | `tests/answers/refactoring.rs::organize_imports_passes_only_when_an_action_removes_the_planted_import` |
//! | Only extract kinds are extract actions | pure algorithm | — | `tests/answers/refactoring.rs::only_extract_kinds_are_extract_actions` |
//! | The error taken is the first severity one on the line | pure algorithm | — | `tests/answers/refactoring.rs::the_error_taken_is_the_first_severity_one_on_the_line` |
//! | An unused import goes before the first import | pure algorithm | — | `tests/answers/refactoring.rs::an_unused_import_goes_before_the_first_import` |
//! | A call ends at its parenthesis outside literals and comments | pure algorithm | — | `tests/answers/refactoring.rs::a_call_ends_at_its_parenthesis_outside_literals_and_comments` |
//! | Every group i scenario passes a right server and fails a wrong one | port contract | — | `tests/answers/refactoring.rs::every_group_i_scenario_passes_a_right_server_and_fails_a_wrong_one` |
//! | A group i request the server does not offer is not offered | port contract | — | `tests/answers/refactoring.rs::a_group_i_request_the_server_does_not_offer_is_not_offered` |
//! | Every scenario of a dead server records a crash | port contract | REQ-3944 | `tests/answers/requests.rs::every_scenario_of_a_dead_server_records_a_crash` |
//! | Evenly takes the first the last and spaced items | pure algorithm | — | `tests/answers/requests.rs::evenly_takes_the_first_the_last_and_spaced_items` |
//! | A chain is timed from its start to the last byte | pure algorithm | — | `tests/answers/requests.rs::a_chain_is_timed_from_its_start_to_the_last_byte` |
//! | The run holds every group but the milestones and the sampler | pure algorithm | — | `tests/answers/scenarios.rs::the_run_holds_every_group_but_the_milestones_and_the_sampler` |
//! | A silent scenario still gets a row | pure algorithm | — | `tests/answers/scenarios.rs::a_silent_scenario_still_gets_a_row` |
//! | A workspace symbol answer passes only with the type | pure algorithm | — | `tests/answers/symbols.rs::a_workspace_symbol_answer_passes_only_with_the_type` |
//! | A broad query passes with any symbol | pure algorithm | — | `tests/answers/symbols.rs::a_broad_query_passes_with_any_symbol` |
//! | Completion and hover groups judge scripted answers | port contract | — | `tests/answers/completion.rs::completion_and_hover_groups_judge_scripted_answers` |
//! | A short type name has no prefix scenario site | port contract | REQ-4012 | `tests/answers/symbols.rs::a_name_too_short_for_a_prefix_has_no_site` |
//! | A prefix query is the first three letters of a longer name | pure algorithm | REQ-4012 | `tests/answers/symbols.rs::a_prefix_query_is_the_first_three_letters_of_a_longer_name` |
//! | The broad letter starts the most type names | pure algorithm | — | `tests/answers/symbols.rs::the_broad_letter_starts_the_most_type_names` |
//! | Every group h scenario passes a right server and fails a wrong one | port contract | — | `tests/answers/symbols.rs::every_group_h_scenario_passes_a_right_server_and_fails_a_wrong_one` |
//! | A group h request the server does not offer is not offered | port contract | — | `tests/answers/symbols.rs::a_group_h_request_the_server_does_not_offer_is_not_offered` |
//! | A broad query records the count of a failed answer too | pure algorithm | REQ-3943 | `tests/answers/symbols.rs::a_broad_query_records_the_count_of_a_failed_answer_too` |
//! | The first round is excluded from warm samples | pure algorithm | REQ-3938 | `tests/answers/symbols.rs::the_first_round_is_excluded_from_warm_samples` |
//! | A selection passes only around the position with a parent | pure algorithm | — | `tests/answers/syntax.rs::a_selection_passes_only_around_the_position_with_a_parent` |
//! | Linked ranges cover every occurrence of the label in the file | pure algorithm | — | `tests/answers/syntax.rs::linked_ranges_cover_every_occurrence_of_the_label_in_the_file` |
//! | Tokens are a non empty list of whole five integer tokens | pure algorithm | — | `tests/answers/syntax.rs::tokens_are_a_non_empty_list_of_whole_five_integer_tokens` |
//! | A delta passes when it gives the fresh data | pure algorithm | — | `tests/answers/syntax.rs::a_delta_passes_when_it_gives_the_fresh_data` |
//! | A range answer holds every token of its window | pure algorithm | — | `tests/answers/syntax.rs::a_range_answer_holds_every_token_of_its_window` |
//! | Windows start from the first line to the last whole window | pure algorithm | — | `tests/answers/syntax.rs::windows_start_from_the_first_line_to_the_last_whole_window` |
//! | Every group k scenario passes a right server and fails a wrong one | port contract | — | `tests/answers/syntax.rs::every_group_k_scenario_passes_a_right_server_and_fails_a_wrong_one` |
//! | A group k request the server does not offer is not offered | port contract | — | `tests/answers/syntax.rs::a_group_k_request_the_server_does_not_offer_is_not_offered` |
//! | Arguments that cannot give a record are refused | configuration or parsing | — | `tests/driver/arguments.rs::arguments_that_cannot_give_a_record_are_refused` |
//! | A group is one letter of the catalog in either case | configuration or parsing | — | `tests/driver/arguments.rs::a_group_is_one_letter_of_the_catalog_in_either_case` |
//! | Values at the limits are taken | configuration or parsing | — | `tests/driver/arguments.rs::values_at_the_limits_are_taken` |
//! | An unset argument takes the value of a full run | configuration or parsing | — | `tests/driver/arguments.rs::an_unset_argument_takes_the_value_of_a_full_run` |
//! | Servers are listed by commas and the project and corpus are one each | configuration or parsing | — | `tests/driver/arguments.rs::servers_are_listed_by_commas_and_the_project_and_corpus_are_one_each` |
//! | The catalog matches the specification | pure algorithm | — | `tests/driver/catalog.rs::the_catalog_matches_the_specification` |
//! | The catalog has every group a to q in order | pure algorithm | — | `tests/driver/catalog.rs::the_catalog_has_every_group_a_to_q_in_order` |
//! | Each group is numbered from one without a gap | pure algorithm | — | `tests/driver/catalog.rs::each_group_is_numbered_from_one_without_a_gap` |
//! | A scenario is found by its exact identifier | pure algorithm | — | `tests/driver/catalog.rs::a_scenario_is_found_by_its_exact_identifier` |
//! | Every scenario names its title and both events | pure algorithm | REQ-3931 | `tests/driver/catalog.rs::every_scenario_names_its_title_and_both_events` |
//! | A list result is timed to its last byte | pure algorithm | REQ-3932 | `tests/driver/catalog.rs::a_list_result_is_timed_to_its_last_byte` |
//! | Milestones and resources are per run figures and requests are pooled | pure algorithm | REQ-3933 | `tests/driver/catalog.rs::milestones_and_resources_are_per_run_figures_and_requests_are_pooled` |
//! | Every gating capability can be registered | pure algorithm | REQ-3945 | `tests/driver/catalog.rs::every_gating_capability_can_be_registered` |
//! | Servers are chosen by id in description order | port contract | — | `tests/driver/driver.rs::servers_are_chosen_by_id_in_description_order` |
//! | An unknown server is refused beside a known one | port contract | — | `tests/driver/driver.rs::an_unknown_server_is_refused_beside_a_known_one` |
//! | State is deleted or the run is not cold | pure algorithm | REQ-3935 | `tests/driver/driver.rs::state_is_deleted_or_the_run_is_not_cold` |
//! | A linked state path is removed without its target | pure algorithm | — | `tests/driver/driver.rs::a_linked_state_path_is_removed_without_its_target` |
//! | A once figure takes its events from the catalog | pure algorithm | REQ-3931 | `tests/driver/driver.rs::a_once_figure_takes_its_events_from_the_catalog` |
//! | Merging keeps each runs samples apart | pure algorithm | — | `tests/driver/driver.rs::merging_keeps_each_runs_samples_apart` |
//! | A run without a sample keeps its place | pure algorithm | — | `tests/driver/driver.rs::a_run_without_a_sample_keeps_its_place` |
//! | Only the same scenario and figure are merged | pure algorithm | — | `tests/driver/driver.rs::only_the_same_scenario_and_figure_are_merged` |
//! | A model servers cold milestones include its preparation | port contract | REQ-3939 | `tests/driver/driver.rs::a_model_servers_cold_milestones_include_its_preparation` |
//! | Each milestone after initialize has a total | pure algorithm | — | `tests/driver/driver.rs::each_milestone_after_initialize_has_a_total` |
//! | A self importing servers milestones are repeated unchanged | port contract | — | `tests/driver/driver.rs::a_self_importing_servers_milestones_are_repeated_unchanged` |
//! | A failed or missing preparation leaves no total | pure algorithm | — | `tests/driver/driver.rs::a_failed_or_missing_preparation_leaves_no_total` |
//! | A milestone a run missed stays missed in its total | pure algorithm | — | `tests/driver/driver.rs::a_milestone_a_run_missed_stays_missed_in_its_total` |
//! | The build phase seconds are read from the sync line | pure algorithm | REQ-3983 | `tests/driver/driver.rs::the_build_phase_seconds_are_read_from_the_sync_line` |
//! | A scratch clone replaces the previous one | pure algorithm | — | `tests/driver/driver.rs::a_scratch_clone_replaces_the_previous_one` |
//! | A server that answers every probe reaches every milestone | port contract | REQ-3933 | `tests/driver/milestones.rs::a_server_that_answers_every_probe_reaches_every_milestone` |
//! | An answer that fails its check reaches no milestone | port contract | REQ-3934 | `tests/driver/milestones.rs::an_answer_that_fails_its_check_reaches_no_milestone` |
//! | A server that exits crashes every milestone | port contract | REQ-3944 | `tests/driver/milestones.rs::a_server_that_exits_crashes_every_milestone` |
//! | A pushed error on the planted line is the first diagnostics | port contract | — | `tests/driver/milestones.rs::a_pushed_error_on_the_planted_line_is_the_first_diagnostics` |
//! | A server that publishes no such error times out | port contract | — | `tests/driver/milestones.rs::a_server_that_publishes_no_such_error_times_out` |
//! | A milestone waits for every signal the description names | port contract | REQ-3934 | `tests/driver/milestones.rs::a_milestone_waits_for_every_signal_the_description_names` |
//! | A server that exits before a signal crashed | port contract | — | `tests/driver/milestones.rs::a_server_that_exits_before_a_signal_crashed` |
//! | A milestone without a probe has no site | port contract | REQ-4012 | `tests/driver/milestones.rs::a_milestone_without_a_probe_has_no_site` |
//! | A wait for a milestone ends when the server breaks the framing | port contract | — | `tests/driver/milestones.rs::a_wait_for_a_milestone_ends_when_the_server_breaks_the_framing` |
//! | A probe answered after the limit is a timeout | port contract | — | `tests/driver/milestones.rs::a_probe_answered_after_the_limit_is_a_timeout` |
//! | A probe is repeated only while the server can be asked | port contract | — | `tests/driver/milestones.rs::a_probe_is_repeated_only_while_the_server_can_be_asked` |
//! | A spent limit asks once | port contract | — | `tests/driver/milestones.rs::a_spent_limit_asks_once` |
//! | Only an answer that passes its check gives its first byte | port contract | — | `tests/driver/milestones.rs::only_an_answer_that_passes_its_check_gives_its_first_byte` |
//! | The planted file takes the first files package and errs on its line | port contract | — | `tests/driver/milestones.rs::the_planted_file_takes_the_first_files_package_and_errs_on_its_line` |
//! | Nothing is planted beside a file that cannot be read | port contract | — | `tests/driver/milestones.rs::nothing_is_planted_beside_a_file_that_cannot_be_read` |
//! | A per request figure reports its pooled tail with the sample count | pure algorithm | — | `tests/driver/record.rs::a_per_request_figure_reports_its_pooled_tail_with_the_sample_count` |
//! | A percentile with enough samples is printed as an estimate | pure algorithm | REQ-3949 | `tests/driver/record.rs::a_percentile_with_enough_samples_is_printed_as_an_estimate` |
//! | A per run figure reports its minimum and spread | pure algorithm | — | `tests/driver/record.rs::a_per_run_figure_reports_its_minimum_and_spread` |
//! | A figure without a passed sample says so | pure algorithm | — | `tests/driver/record.rs::a_figure_without_a_passed_sample_says_so` |
//! | The first round is reported apart | pure algorithm | REQ-3978 | `tests/driver/record.rs::the_first_round_is_reported_apart` |
//! | A value is printed in its unit | pure algorithm | — | `tests/driver/record.rs::a_value_is_printed_in_its_unit` |
//! | A saved record reads back unchanged | pure algorithm | — | `tests/driver/record.rs::a_saved_record_reads_back_unchanged` |
//! | A record that cannot be written names the path | pure algorithm | — | `tests/driver/record.rs::a_record_that_cannot_be_written_names_the_path` |
//! | The report states the conditions of every server | port contract | REQ-3942 | `tests/driver/record.rs::the_report_states_the_conditions_of_every_server` |
//! | The report lists scenarios in catalog order | pure algorithm | — | `tests/driver/record.rs::the_report_lists_scenarios_in_catalog_order` |
//! | Servers share a scenarios heading and only the unimported is flagged | port contract | REQ-3947 | `tests/driver/record.rs::servers_share_a_scenarios_heading_and_only_the_unimported_is_flagged` |
//! | A registration of its request offers each capability and no other | pure algorithm | — | `tests/driver/registration.rs::a_registration_of_its_request_offers_each_capability_and_no_other` |
//! | An advertised value offers a capability unless it says no | pure algorithm | — | `tests/driver/registration.rs::an_advertised_value_offers_a_capability_unless_it_says_no` |
//! | A registration offers what initialize refused | pure algorithm | — | `tests/driver/registration.rs::a_registration_offers_what_initialize_refused` |
//! | A registration without options offers the request | pure algorithm | — | `tests/driver/registration.rs::a_registration_without_options_offers_the_request` |
//! | Registrations are laid over each other in order | pure algorithm | — | `tests/driver/registration.rs::registrations_are_laid_over_each_other_in_order` |
//! | A registration of a sub method offers the request | pure algorithm | — | `tests/driver/registration.rs::a_registration_of_a_sub_method_offers_the_request` |
//! | One message may register several requests | pure algorithm | — | `tests/driver/registration.rs::one_message_may_register_several_requests` |
//! | A message that registers nothing offers nothing | pure algorithm | — | `tests/driver/registration.rs::a_message_that_registers_nothing_offers_nothing` |
//! | A registration cannot offer an unknown capability | pure algorithm | — | `tests/driver/registration.rs::a_registration_cannot_offer_an_unknown_capability` |
//! | A file is opened once with its text | port contract | — | `tests/driver/session.rs::a_file_is_opened_once_with_its_text` |
//! | A file that cannot be read is not opened | port contract | — | `tests/driver/session.rs::a_file_that_cannot_be_read_is_not_opened` |
//! | A request returns the servers result or error | port contract | — | `tests/driver/session.rs::a_request_returns_the_servers_result_or_error` |
//! | A sessions options include what the server registered since | port contract | REQ-3990 | `tests/driver/session.rs::a_sessions_options_include_what_the_server_registered_since` |
//! | A session before its handshake has nothing recorded or offered | port contract | — | `tests/driver/session.rs::a_session_before_its_handshake_has_nothing_recorded_or_offered` |
//! | A server that answers shutdown and exits has its time | port contract | — | `tests/driver/session.rs::a_server_that_answers_shutdown_and_exits_has_its_time` |
//! | A refused shutdown is an error | port contract | — | `tests/driver/session.rs::a_refused_shutdown_is_an_error` |
//! | A crashed server has no shutdown time | port contract | — | `tests/driver/session.rs::a_crashed_server_has_no_shutdown_time` |
//! | A memory figure without a reading keeps its unit and its reason | port contract | REQ-3944 | `tests/driver/session.rs::a_memory_figure_without_a_reading_keeps_its_unit_and_its_reason` |
//! | An unread memory figure of a running server failed | port contract | REQ-3944 | `tests/driver/session.rs::an_unread_memory_figure_of_a_running_server_failed` |
//! | Memory readings of one figure share a row named with the state | port contract | — | `tests/driver/session.rs::memory_readings_of_one_figure_share_a_row_named_with_the_state` |
//! | Settling closes every open document | port contract | REQ-3968 | `tests/driver/session.rs::settling_closes_every_open_document` |
//! | A session appends its progress beside its log | port contract | REQ-3985 | `tests/driver/session.rs::a_session_appends_its_progress_beside_its_log` |
//! | A log outside the servers directory writes no progress | port contract | — | `tests/driver/session.rs::a_log_outside_the_servers_directory_writes_no_progress` |
//! | A session without watcher registration declares none | port contract | REQ-3996 | `tests/driver/session.rs::a_session_without_watcher_registration_declares_none` |
//! | The brace copy drops the first method s closing brace | pure algorithm | — | `tests/stress/broken.rs::the_brace_copy_drops_the_first_method_s_closing_brace` |
//! | A brace after a non ascii comment is removed | pure algorithm | — | `tests/stress/broken.rs::a_brace_after_a_non_ascii_comment_is_removed` |
//! | The semicolon copy drops the last statement s semicolon before the member | pure algorithm | — | `tests/stress/broken.rs::the_semicolon_copy_drops_the_last_statement_s_semicolon_before_the_member` |
//! | No copy is made without a break on a line before the member | pure algorithm | — | `tests/stress/broken.rs::no_copy_is_made_without_a_break_on_a_line_before_the_member` |
//! | The first method s end is found past types fields and initializers | pure algorithm | — | `tests/stress/broken.rs::the_first_method_s_end_is_found_past_types_fields_and_initializers` |
//! | A method header has parentheses and declares no type or value | pure algorithm | — | `tests/stress/broken.rs::a_method_header_has_parentheses_and_declares_no_type_or_value` |
//! | A missing brace passes on an error ending at or after its line | pure algorithm | — | `tests/stress/broken.rs::a_missing_brace_passes_on_an_error_ending_at_or_after_its_line` |
//! | A broken copy is opened beside its file and judged on three figures | pure algorithm | REQ-3965 | `tests/stress/broken.rs::a_broken_copy_is_opened_beside_its_file_and_judged_on_three_figures` |
//! | A request a server does not offer is not sent for a broken copy | port contract | REQ-3945 | `tests/stress/broken.rs::a_request_a_server_does_not_offer_is_not_sent_for_a_broken_copy` |
//! | A pull answered with an error ends the wait for the break | pure algorithm | REQ-3944 | `tests/stress/broken.rs::a_pull_answered_with_an_error_ends_the_wait_for_the_break` |
//! | A push passes once it reports the break | pure algorithm | — | `tests/stress/broken.rs::a_push_passes_once_it_reports_the_break` |
//! | A file with nothing to break is no site on every figure | pure algorithm | — | `tests/stress/broken.rs::a_file_with_nothing_to_break_is_no_site_on_every_figure` |
//! | An identifier ends at its last identifier character | port contract | — | `tests/stress/concurrency.rs::an_identifier_ends_at_its_last_identifier_character` |
//! | A completion is stale only when its items predate its request | port contract | REQ-3946 | `tests/stress/concurrency.rs::a_completion_is_stale_only_when_its_items_predate_its_request` |
//! | An answer before the cancel is timed only when it is a result | port contract | — | `tests/stress/concurrency.rs::an_answer_before_the_cancel_is_timed_only_when_it_is_a_result` |
//! | The older completions share one wait | port contract | — | `tests/stress/concurrency.rs::the_older_completions_share_one_wait` |
//! | Five completions are typed and the newest is judged | port contract | REQ-3946 | `tests/stress/concurrency.rs::five_completions_are_typed_and_the_newest_is_judged` |
//! | An older answer from an older text adds a stale outcome | port contract | — | `tests/stress/concurrency.rs::an_older_answer_from_an_older_text_adds_a_stale_outcome` |
//! | A file that cannot be read is an error of the completions | port contract | — | `tests/stress/concurrency.rs::a_file_that_cannot_be_read_is_an_error_of_the_completions` |
//! | Interleaving takes one of each list in turn | port contract | — | `tests/stress/concurrency.rs::interleaving_takes_one_of_each_list_in_turn` |
//! | The storm holds only the request classes the server offers | port contract | — | `tests/stress/concurrency.rs::the_storm_holds_only_the_request_classes_the_server_offers` |
//! | The storm judges folding ranges by the file s folds | port contract | REQ-3943 | `tests/stress/concurrency.rs::the_storm_judges_folding_ranges_by_the_file_s_folds` |
//! | Early requests are judged against the member and the file | port contract | — | `tests/stress/concurrency.rs::early_requests_are_judged_against_the_member_and_the_file` |
//! | A crash before a registration is a crash of the early requests | port contract | REQ-3944 | `tests/stress/concurrency.rs::a_crash_before_a_registration_is_a_crash_of_the_early_requests` |
//! | A project without an early site gives m3 no site | port contract | REQ-4012 | `tests/stress/concurrency.rs::a_project_without_an_early_site_gives_m3_no_site` |
//! | A server without capabilities is not offered the scenarios that need one | port contract | REQ-3945 | `tests/stress/edit_scenarios.rs::a_server_without_capabilities_is_not_offered_the_scenarios_that_need_one` |
//! | Typing needs a syntax request and reopening needs symbols | port contract | — | `tests/stress/edit_scenarios.rs::typing_needs_a_syntax_request_and_reopening_needs_symbols` |
//! | A reopened file is closed and timed to its symbols | port contract | — | `tests/stress/edit_scenarios.rs::a_reopened_file_is_closed_and_timed_to_its_symbols` |
//! | A planted error and its fix each record both diagnostics figures | port contract | REQ-3957 | `tests/stress/edit_scenarios.rs::a_planted_error_and_its_fix_each_record_both_diagnostics_figures` |
//! | A fix is correct at javac s errors for the file | port contract | — | `tests/stress/edit_scenarios.rs::a_fix_is_correct_at_javac_s_errors_for_the_file` |
//! | A statement start past the file s end is no site for either scenario | port contract | — | `tests/stress/edit_scenarios.rs::a_statement_start_past_the_file_s_end_is_no_site_for_either_scenario` |
//! | A push for an older version is stale | port contract | REQ-3946 | `tests/stress/edit_scenarios.rs::a_push_for_an_older_version_is_stale` |
//! | A wait passes on the watched file s own correct push | port contract | — | `tests/stress/edit_scenarios.rs::a_wait_passes_on_the_watched_file_s_own_correct_push` |
//! | A wrong push before the server exits times the first message only | port contract | REQ-3957 | `tests/stress/edit_scenarios.rs::a_wrong_push_before_the_server_exits_times_the_first_message_only` |
//! | Each mode the server offers records its own figures | port contract | — | `tests/stress/edit_scenarios.rs::each_mode_the_server_offers_records_its_own_figures` |
//! | A workspace report passes only with the planted file s error | port contract | REQ-3990 | `tests/stress/edit_scenarios.rs::a_workspace_report_passes_only_with_the_planted_file_s_error` |
//! | A workspace request answered with an error fails both figures | port contract | — | `tests/stress/edit_scenarios.rs::a_workspace_request_answered_with_an_error_fails_both_figures` |
//! | A pull asks again after content modified and server cancelled | port contract | — | `tests/stress/edit_scenarios.rs::a_pull_asks_again_after_content_modified_and_server_cancelled` |
//! | A pull asks only for the files still failing | port contract | — | `tests/stress/edit_scenarios.rs::a_pull_asks_only_for_the_files_still_failing` |
//! | A document is restored only when it changed | port contract | — | `tests/stress/edit_scenarios.rs::a_document_is_restored_only_when_it_changed` |
//! | A removed import errs at its uses until it is added back | port contract | REQ-3956 | `tests/stress/edit_scenarios.rs::a_removed_import_errs_at_its_uses_until_it_is_added_back` |
//! | An import no line uses is no site | port contract | — | `tests/stress/edit_scenarios.rs::an_import_no_line_uses_is_no_site` |
//! | A signature edit waits for every call s error and closes dependents | port contract | REQ-3956 | `tests/stress/edit_scenarios.rs::a_signature_edit_waits_for_every_call_s_error_and_closes_dependents` |
//! | A method with no parameter list is no site and leaves nothing open | port contract | — | `tests/stress/edit_scenarios.rs::a_method_with_no_parameter_list_is_no_site_and_leaves_nothing_open` |
//! | A new buffer passes only with an error on its planted line alone | port contract | — | `tests/stress/edit_operations.rs::a_new_buffer_passes_only_with_an_error_on_its_planted_line_alone` |
//! | A paste and its undo are judged against fresh opens | port contract | REQ-3956 | `tests/stress/edit_operations.rs::a_paste_and_its_undo_are_judged_against_fresh_opens` |
//! | A paste site past the file s end is no site for both | port contract | — | `tests/stress/edit_operations.rs::a_paste_site_past_the_file_s_end_is_no_site_for_both` |
//! | A save writes the planted error then restores the file | port contract | — | `tests/stress/edit_operations.rs::a_save_writes_the_planted_error_then_restores_the_file` |
//! | A server that asks for no save is not offered one | port contract | — | `tests/stress/edit_operations.rs::a_server_that_asks_for_no_save_is_not_offered_one` |
//! | Will save edits are applied and other answers fail | port contract | — | `tests/stress/edit_operations.rs::will_save_edits_are_applied_and_other_answers_fail` |
//! | Completion is asked after each of three typed characters | port contract | REQ-3952 | `tests/stress/edit_operations.rs::completion_is_asked_after_each_of_three_typed_characters` |
//! | A member select with no name in the text is no site for completion | port contract | — | `tests/stress/edit_operations.rs::a_member_select_with_no_name_in_the_text_is_no_site_for_completion` |
//! | A burst passes only when its answer equals a fresh open s | port contract | REQ-3943 | `tests/stress/edit_operations.rs::a_burst_passes_only_when_its_answer_equals_a_fresh_open_s` |
//! | An offset counts UTF-16 columns and ends at the line break | pure algorithm | — | `tests/stress/edits.rs::an_offset_counts_utf16_columns_and_ends_at_the_line_break` |
//! | A position counts the UTF-16 units since the line start | pure algorithm | — | `tests/stress/edits.rs::a_position_counts_the_utf16_units_since_the_line_start` |
//! | The differing part leaves the common ends on character boundaries | pure algorithm | — | `tests/stress/edits.rs::the_differing_part_leaves_the_common_ends_on_character_boundaries` |
//! | An identifier ends at its first other character | pure algorithm | — | `tests/stress/edits.rs::an_identifier_ends_at_its_first_other_character` |
//! | An incremental edit sends its range on the old text | pure algorithm | — | `tests/stress/edits.rs::an_incremental_edit_sends_its_range_on_the_old_text` |
//! | A full edit sends the whole new text | pure algorithm | — | `tests/stress/edits.rs::a_full_edit_sends_the_whole_new_text` |
//! | Replacing the whole text sends only what differs | pure algorithm | — | `tests/stress/edits.rs::replacing_the_whole_text_sends_only_what_differs` |
//! | An edit then its undo returns to the original | pure algorithm | — | `tests/stress/edits.rs::an_edit_then_its_undo_returns_to_the_original` |
//! | The sync kind reads as a number or an options object | pure algorithm | — | `tests/stress/edits.rs::the_sync_kind_reads_as_a_number_or_an_options_object` |
//! | An incremental server is typed in both ways and a full one in one | port contract | — | `tests/stress/edits.rs::an_incremental_server_is_typed_in_both_ways_and_a_full_one_in_one` |
//! | The save options read whether the text is wanted | pure algorithm | — | `tests/stress/edits.rs::the_save_options_read_whether_the_text_is_wanted` |
//! | A parameter goes after the paren with a comma when needed | pure algorithm | — | `tests/stress/edits.rs::a_parameter_goes_after_the_paren_with_a_comma_when_needed` |
//! | A new buffer takes the package and errs on its own line | pure algorithm | — | `tests/stress/edits.rs::a_new_buffer_takes_the_package_and_errs_on_its_own_line` |
//! | The paste block takes bodies in order and pads to the count | pure algorithm | — | `tests/stress/edits.rs::the_paste_block_takes_bodies_in_order_and_pads_to_the_count` |
//! | A cut block closes the braces it leaves open | pure algorithm | — | `tests/stress/edits.rs::a_cut_block_closes_the_braces_it_leaves_open` |
//! | Braces outside code do not count in a paste | pure algorithm | — | `tests/stress/edits.rs::braces_outside_code_do_not_count_in_a_paste` |
//! | A paste is never cut inside a comment or a text block | pure algorithm | — | `tests/stress/edits.rs::a_paste_is_never_cut_inside_a_comment_or_a_text_block` |
//! | A comment ending in a brace is no class header | pure algorithm | — | `tests/stress/edits.rs::a_comment_ending_in_a_brace_is_no_class_header` |
//! | Workspace diagnostics are offered by the provider or a registration | pure algorithm | — | `tests/stress/edits.rs::workspace_diagnostics_are_offered_by_the_provider_or_a_registration` |
//! | Error lines are the start lines of errors in a pull or a push | pure algorithm | — | `tests/stress/edits.rs::error_lines_are_the_start_lines_of_errors_in_a_pull_or_a_push` |
//! | A watcher registered against the client is not measured | pure algorithm | REQ-3996 | `tests/stress/files.rs::a_watcher_registered_against_the_client_is_not_measured` |
//! | A file change nobody can ask about is not offered | pure algorithm | REQ-3945 | `tests/stress/files.rs::a_file_change_nobody_can_ask_about_is_not_offered` |
//! | A crash before a registration is q5 s outcome | pure algorithm | REQ-3944 | `tests/stress/files.rs::a_crash_before_a_registration_is_q5_s_outcome` |
//! | Discovery waits for a declared type only where a file declares one | pure algorithm | — | `tests/stress/files.rs::discovery_waits_for_a_declared_type_only_where_a_file_declares_one` |
//! | A project without a closed source gives q5 no site | pure algorithm | REQ-4012 | `tests/stress/files.rs::a_project_without_a_closed_source_gives_q5_no_site` |
//! | A created file is timed to its symbol and removed | pure algorithm | REQ-3966 | `tests/stress/files.rs::a_created_file_is_timed_to_its_symbol_and_removed` |
//! | A deleted file is timed to references without it | pure algorithm | REQ-3966 | `tests/stress/files.rs::a_deleted_file_is_timed_to_references_without_it` |
//! | A rename passes when its edit changes every importer | pure algorithm | REQ-3966 | `tests/stress/files.rs::a_rename_passes_when_its_edit_changes_every_importer` |
//! | A registered rename without did rename sends no notice | pure algorithm | — | `tests/stress/files.rs::a_registered_rename_without_did_rename_sends_no_notice` |
//! | Two hundred changed files are timed and written back | pure algorithm | REQ-3966 | `tests/stress/files.rs::two_hundred_changed_files_are_timed_and_written_back` |
//! | A package line is taken from the first package declaration | pure algorithm | — | `tests/stress/files.rs::a_package_line_is_taken_from_the_first_package_declaration` |
//! | A workspace edit names its files in either form | pure algorithm | — | `tests/stress/files.rs::a_workspace_edit_names_its_files_in_either_form` |
//! | A path compares by its parent and name | pure algorithm | — | `tests/stress/files.rs::a_path_compares_by_its_parent_and_name` |
//! | The space edits return the text to its original every second edit | pure algorithm | — | `tests/stress/soak.rs::the_space_edits_return_the_text_to_its_original_every_second_edit` |
//! | Edits fall in ten windows of five hundred | pure algorithm | — | `tests/stress/soak.rs::edits_fall_in_ten_windows_of_five_hundred` |
//! | Memory within ten percent of the first window passes | pure algorithm | REQ-4014 | `tests/stress/soak.rs::memory_within_ten_percent_of_the_first_window_passes` |
//! | An offset counts UTF-16 columns and clamps to the line and the text | pure algorithm | — | `tests/stress/stress.rs::an_offset_counts_utf16_columns_and_clamps_to_the_line_and_the_text` |
//! | A position is the inverse of an offset at a character | pure algorithm | — | `tests/stress/stress.rs::a_position_is_the_inverse_of_an_offset_at_a_character` |
//! | Whole document sync is told from either form | pure algorithm | — | `tests/stress/stress.rs::whole_document_sync_is_told_from_either_form` |
//! | Every edit scenario of a dead server records a crash | port contract | — | `tests/stress/edit_operations.rs::every_edit_scenario_of_a_dead_server_records_a_crash` |
//! | A paste into a dead server is a crash of its undo too | port contract | — | `tests/stress/edit_operations.rs::a_paste_into_a_dead_server_is_a_crash_of_its_undo_too` |
//! | A crash on the planted error is a crash of its fix too | port contract | — | `tests/stress/edit_operations.rs::a_crash_on_the_planted_error_is_a_crash_of_its_fix_too` |
//! | A save leaves the file as it was when the server crashes | port contract | — | `tests/stress/edit_operations.rs::a_save_leaves_the_file_as_it_was_when_the_server_crashes` |
//! | An empty syntax answer is no keystroke time | port contract | — | `tests/stress/edit_operations.rs::an_empty_syntax_answer_is_no_keystroke_time` |
//! | A pull answered after the limit is a timeout | port contract | — | `tests/stress/edit_operations.rs::a_pull_answered_after_the_limit_is_a_timeout` |

pub mod servers;
