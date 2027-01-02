// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared LSP client, javac facts oracle, server installer, and
//! benchmark recording harness.
//!
//! Reusable benchmark harness: javac fact derivation, stdio LSP client,
//! language-server descriptions and installation, process sampling, answer
//! judging, result recording, and regression comparison.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A run needs a run a file and a change within the files | pure algorithm | — | `tests/units/attach.rs::a_run_needs_a_run_a_file_and_a_change_within_the_files` |
//! | Scaling adds a small repository and larger change sets within the files | pure algorithm | — | `tests/units/attach.rs::scaling_adds_a_small_repository_and_larger_change_sets_within_the_files` |
//! | The changed files are spread over the repository | pure algorithm | — | `tests/units/attach.rs::the_changed_files_are_spread_over_the_repository` |
//! | The sibling session states what it shares with its base | pure algorithm | — | `tests/units/attach.rs::the_sibling_session_states_what_it_shares_with_its_base` |
//! | The report sorts the times and counts those inside the budget | pure algorithm | — | `tests/units/attach.rs::the_report_sorts_the_times_and_counts_those_inside_the_budget` |
//! | Memory that was never read is not reported | pure algorithm | — | `tests/units/attach.rs::memory_that_was_never_read_is_not_reported` |
//! | The generated pair changes ten files spread over the packages | pure algorithm | — | `tests/units/worktree_pair.rs::the_generated_pair_changes_ten_files_spread_over_the_packages` |
//! | The summary sorts the times and counts those under 20 ms | pure algorithm | — | `tests/units/worktree_pair.rs::the_summary_sorts_the_times_and_counts_those_under_20_ms` |
//! | An offset counts UTF-16 columns and clamps at the line end | pure algorithm | — | `tests/units/answers.rs::an_offset_counts_utf16_columns_and_clamps_at_the_line_end` |
//! | Text edits apply against the original text | pure algorithm | — | `tests/units/answers.rs::text_edits_apply_against_the_original_text` |
//! | A workspace edit applies to each file it names | pure algorithm | — | `tests/units/answers.rs::a_workspace_edit_applies_to_each_file_it_names` |
//! | A token delta applies to the previous data | pure algorithm | — | `tests/units/answers.rs::a_token_delta_applies_to_the_previous_data` |
//! | An abbreviation is the capital letters | pure algorithm | — | `tests/units/answers.rs::an_abbreviation_is_the_capital_letters` |
//! | A definition URI names its class and kind | pure algorithm | — | `tests/units/answers.rs::a_definition_uri_names_its_class_and_kind` |
//! | A hostile token delta or token data is refused | pure algorithm | — | `tests/units/answers.rs::a_hostile_token_delta_or_token_data_is_refused` |
//! | A text edit that names no valid span applies to nothing | pure algorithm | — | `tests/units/answers.rs::a_text_edit_that_names_no_valid_span_applies_to_nothing` |
//! | A window needs a reading newer than the one before | pure algorithm | — | `tests/units/soak.rs::a_window_needs_a_reading_newer_than_the_one_before` |
//! | Milestones take the first reading after them | pure algorithm | — | `tests/units/soak.rs::milestones_take_the_first_reading_after_them` |
//! | A valid completion is kept in its window | pure algorithm | — | `tests/units/soak.rs::a_valid_completion_is_kept_in_its_window` |
//! | Failed soak completion reports the cause | pure algorithm | — | `tests/units/soak.rs::failed_soak_completion_reports_the_cause` |
//! | A keystroke inserts after the typed characters in UTF-16 units | pure algorithm | — | `tests/units/completion.rs::a_keystroke_inserts_after_the_typed_characters_in_utf16_units` |
//! | Typing a name back after deleting it restores the text | pure algorithm | — | `tests/units/completion.rs::typing_a_name_back_after_deleting_it_restores_the_text` |
//! | An offset counts UTF-16 units and rejects a position past the line | pure algorithm | — | `tests/units/completion.rs::an_offset_counts_utf16_units_and_rejects_a_position_past_the_line` |
//! | The context requeries an incomplete list and names a listed trigger | pure algorithm | — | `tests/units/completion.rs::the_context_requeries_an_incomplete_list_and_names_a_listed_trigger` |
//! | A statement ends at its first semicolon outside brackets and strings | pure algorithm | — | `tests/units/completion.rs::a_statement_ends_at_its_first_semicolon_outside_brackets_and_strings` |
//! | A select inside parentheses ends with its statement | pure algorithm | REQ-4012 | `tests/units/completion.rs::a_select_inside_parentheses_ends_with_its_statement` |
//! | Resolve asks after a prefix that keeps the label listed | pure algorithm | REQ-4008 | `tests/units/completion.rs::resolve_asks_after_a_prefix_that_keeps_the_label_listed` |
//! | A sync kind reads from a number or options | pure algorithm | — | `tests/units/completion.rs::a_sync_kind_reads_from_a_number_or_options` |
//! | An item naming the package wins and its import edit is found | pure algorithm | — | `tests/units/completion.rs::an_item_naming_the_package_wins_and_its_import_edit_is_found` |
//! | A statement end is not taken from inside a literal or a comment | pure algorithm | — | `tests/units/completion.rs::a_statement_end_is_not_taken_from_inside_a_literal_or_a_comment` |
//! | A resolve passes with a label or an import of the package | pure algorithm | — | `tests/units/completion.rs::a_resolve_passes_with_a_label_or_an_import_of_the_package` |
//! | A hover on a JDK type names the type | pure algorithm | — | `tests/units/completion.rs::a_hover_on_a_jdk_type_names_the_type` |
//! | An import removal asks at the first use below the import | pure algorithm | — | `tests/units/completion.rs::an_import_removal_asks_at_the_first_use_below_the_import` |
//! | Only a line of one import is removed | pure algorithm | — | `tests/units/completion.rs::only_a_line_of_one_import_is_removed` |
//! | A line is inserted with the indentation of its statement | pure algorithm | — | `tests/units/completion.rs::a_line_is_inserted_with_the_indentation_of_its_statement` |
//! | The text around a position is read by UTF-16 columns | pure algorithm | — | `tests/units/completion.rs::the_text_around_a_position_is_read_by_utf16_columns` |
//! | A replacement rejects a reversed range and one outside the text | pure algorithm | — | `tests/units/completion.rs::a_replacement_rejects_a_reversed_range_and_one_outside_the_text` |
//! | A file URI decodes only complete hex escapes | pure algorithm | — | `tests/facts/answers.rs::a_file_uri_decodes_only_complete_hex_escapes` |
//! | A location in an unreadable shape matches nothing | pure algorithm | — | `tests/facts/answers.rs::a_location_in_an_unreadable_shape_matches_nothing` |
//! | Nothing expected is found in any answer | pure algorithm | — | `tests/facts/answers.rs::nothing_expected_is_found_in_any_answer` |
//! | A label ends at its first non identifier character | pure algorithm | — | `tests/facts/answers.rs::a_label_ends_at_its_first_non_identifier_character` |
//! | Only an error in a diagnostic list counts | pure algorithm | — | `tests/facts/answers.rs::only_an_error_in_a_diagnostic_list_counts` |
//! | An absent active parameter is the first | pure algorithm | — | `tests/facts/answers.rs::an_absent_active_parameter_is_the_first` |
//! | A signature label names a whole word | pure algorithm | — | `tests/facts/answers.rs::a_signature_label_names_a_whole_word` |
//! | Type tokens drop qualifiers and annotations | pure algorithm | — | `tests/facts/answers.rs::type_tokens_drop_qualifiers_and_annotations` |
//! | A hover matches a type whether or not it shows annotations | pure algorithm | — | `tests/facts/answers.rs::a_hover_matches_a_type_whether_or_not_it_shows_annotations` |
//! | A local or nested supertype is named by its simple name | pure algorithm | — | `tests/facts/answers.rs::a_local_or_nested_supertype_is_named_by_its_simple_name` |
//! | Missing symbols keep the expected order and spelling | pure algorithm | — | `tests/facts/answers.rs::missing_symbols_keep_the_expected_order_and_spelling` |
//! | A highlight covers a range that starts inside it | pure algorithm | — | `tests/facts/answers.rs::a_highlight_covers_a_range_that_starts_inside_it` |
//! | An incoming call without a readable caller counts for nothing | pure algorithm | — | `tests/facts/answers.rs::an_incoming_call_without_a_readable_caller_counts_for_nothing` |
//! | A links range is read in UTF-16 units | pure algorithm | — | `tests/facts/answers.rs::a_links_range_is_read_in_utf_16_units` |
//! | A URL written twice needs two links | pure algorithm | — | `tests/facts/answers.rs::a_url_written_twice_needs_two_links` |
//! | A hint without a position or a readable label covers nothing | pure algorithm | — | `tests/facts/answers.rs::a_hint_without_a_position_or_a_readable_label_covers_nothing` |
//! | An inline value states its name or covers it | pure algorithm | — | `tests/facts/answers.rs::an_inline_value_states_its_name_or_covers_it` |
//! | The slash before a drive letter is not part of the path | pure algorithm | — | `tests/facts/answers.rs::the_slash_before_a_drive_letter_is_not_part_of_the_path` |
//! | Only Java files of Java roots are sources | pure algorithm | — | `tests/facts/cache.rs::only_java_files_of_java_roots_are_sources` |
//! | A root a compilation names without describing it is read | pure algorithm | — | `tests/facts/cache.rs::a_root_a_compilation_names_without_describing_it_is_read` |
//! | The key covers paths and bytes of sources and the oracle | pure algorithm | — | `tests/facts/cache.rs::the_key_covers_paths_and_bytes_of_sources_and_the_oracle` |
//! | The oracle runs once with the JDK the project and the threshold | port contract | — | `tests/facts/derive.rs::the_oracle_runs_once_with_the_jdk_the_project_and_the_threshold` |
//! | A cache file that is damaged or miscounted is derived again | port contract | — | `tests/facts/derive.rs::a_cache_file_that_is_damaged_or_miscounted_is_derived_again` |
//! | An oracle output its summary miscounts is refused | port contract | — | `tests/facts/derive.rs::an_oracle_output_its_summary_miscounts_is_refused` |
//! | Facts that would grade against too little are refused | port contract | — | `tests/facts/derive.rs::facts_that_would_grade_against_too_little_are_refused` |
//! | A Java that does not report its version is not run further | port contract | — | `tests/facts/derive.rs::a_java_that_does_not_report_its_version_is_not_run_further` |
//! | A failed oracle run reports the last twenty five lines | port contract | — | `tests/facts/derive.rs::a_failed_oracle_run_reports_the_last_twenty_five_lines` |
//! | Another JDK version has its own cache file | port contract | — | `tests/facts/derive.rs::another_jdk_version_has_its_own_cache_file` |
//! | A missing facts file is named | port contract | — | `tests/facts/derive.rs::a_missing_facts_file_is_named` |
//! | A fold needs a line between the braces | pure algorithm | — | `tests/facts/documents.rs::a_fold_needs_a_line_between_the_braces` |
//! | Link files are those with urls with all of them in order | pure algorithm | — | `tests/facts/documents.rs::link_files_are_those_with_urls_with_all_of_them_in_order` |
//! | Without a URL every file expects no link | pure algorithm | — | `tests/facts/documents.rs::without_a_url_every_file_expects_no_link` |
//! | A var file lists its var locals with a type | pure algorithm | — | `tests/facts/documents.rs::a_var_file_lists_its_var_locals_with_a_type` |
//! | A test file counts the methods annotated as tests | pure algorithm | — | `tests/facts/documents.rs::a_test_file_counts_the_methods_annotated_as_tests` |
//! | A simple name drops qualifiers arguments and annotations | pure algorithm | — | `tests/facts/documents.rs::a_simple_name_drops_qualifiers_arguments_and_annotations` |
//! | An inline value name is declared before the stop and in scope | pure algorithm | — | `tests/facts/documents.rs::an_inline_value_name_is_declared_before_the_stop_and_in_scope` |
//! | An inline value name belongs to the method of the site | pure algorithm | — | `tests/facts/documents.rs::an_inline_value_name_belongs_to_the_method_of_the_site` |
//! | A site that names no declared local expects no inline value | pure algorithm | — | `tests/facts/documents.rs::a_site_that_names_no_declared_local_expects_no_inline_value` |
//! | A signature edit breaks each calling file once | pure algorithm | — | `tests/facts/edits.rs::a_signature_edit_breaks_each_calling_file_once` |
//! | A removed import breaks each simple use of its type | pure algorithm | — | `tests/facts/edits.rs::a_removed_import_breaks_each_simple_use_of_its_type` |
//! | Error lines are the files error lines once each in order | pure algorithm | — | `tests/facts/edits.rs::error_lines_are_the_files_error_lines_once_each_in_order` |
//! | A family is refused or renamed as one | pure algorithm | — | `tests/facts/edits.rs::a_family_is_refused_or_renamed_as_one` |
//! | A rename’s count is taken from the sites it can rename | pure algorithm | — | `tests/facts/edits.rs::a_renames_count_is_taken_from_the_sites_it_can_rename` |
//! | Only a type’s rename takes its constructors | pure algorithm | — | `tests/facts/edits.rs::only_a_types_rename_takes_its_constructors` |
//! | Every multi-line body and block is folded, including static initializers | port contract | — | `tests/private_contracts_api.rs::every_multi_line_body_and_block_must_be_folded` |
//! | A select is drawn by its kind and receiver | pure algorithm | — | `tests/facts/positions.rs::a_select_is_drawn_by_its_kind_and_receiver` |
//! | A statement start expects a local before a field or the keywords | pure algorithm | — | `tests/facts/positions.rs::a_statement_start_expects_a_local_before_a_field_or_the_keywords` |
//! | The largest scopes come first with ties in path order | pure algorithm | — | `tests/facts/positions.rs::the_largest_scopes_come_first_with_ties_in_path_order` |
//! | A call is a site by its context overloads and arguments | pure algorithm | — | `tests/facts/positions.rs::a_call_is_a_site_by_its_context_overloads_and_arguments` |
//! | A constructor signature is named by the class it constructs | pure algorithm | — | `tests/facts/positions.rs::a_constructor_signature_is_named_by_the_class_it_constructs` |
//! | Annotations and tags are sites at their names | pure algorithm | — | `tests/facts/positions.rs::annotations_and_tags_are_sites_at_their_names` |
//! | A literal or a comment word expects nothing | pure algorithm | — | `tests/facts/positions.rs::a_literal_or_a_comment_word_expects_nothing` |
//! | An override site needs a class with a method to override | pure algorithm | — | `tests/facts/positions.rs::an_override_site_needs_a_class_with_a_method_to_override` |
//! | Implementors are the classes below an interface through any supertype | pure algorithm | — | `tests/facts/positions.rs::implementors_are_the_classes_below_an_interface_through_any_supertype` |
//! | Implementors end on a cycle of supertypes | pure algorithm | — | `tests/facts/positions.rs::implementors_end_on_a_cycle_of_supertypes` |
//! | Callers are the method calls naming the declaration in its file | pure algorithm | — | `tests/facts/positions.rs::callers_are_the_method_calls_naming_the_declaration_in_its_file` |
//! | A hierarchy site is at the types name | pure algorithm | — | `tests/facts/positions.rs::a_hierarchy_site_is_at_the_types_name` |
//! | A reference is drawn by what it names and where that is declared | pure algorithm | — | `tests/facts/positions.rs::a_reference_is_drawn_by_what_it_names_and_where_that_is_declared` |
//! | A target has its declaration and every reference in order | pure algorithm | — | `tests/facts/positions.rs::a_target_has_its_declaration_and_every_reference_in_order` |
//! | A target outside the project has no declaration | pure algorithm | — | `tests/facts/positions.rs::a_target_outside_the_project_has_no_declaration` |
//! | An interface typed variable expects the interface | pure algorithm | — | `tests/facts/positions.rs::an_interface_typed_variable_expects_the_interface` |
//! | Declarations are sites by kind and top level | pure algorithm | — | `tests/facts/positions.rs::declarations_are_sites_by_kind_and_top_level` |
//! | An import site expects the simple uses of a top level type | pure algorithm | — | `tests/facts/positions.rs::an_import_site_expects_the_simple_uses_of_a_top_level_type` |
//! | A second site at one position is dropped and files sort first | pure algorithm | — | `tests/facts/positions.rs::a_second_site_at_one_position_is_dropped_and_files_sort_first` |
//! | Every category is listed once and empty facts give no site | pure algorithm | — | `tests/facts/positions.rs::every_category_is_listed_once_and_empty_facts_give_no_site` |
//! | A soak site is below the brace of an executable block | pure algorithm | — | `tests/facts/positions.rs::a_soak_site_is_below_the_brace_of_an_executable_block` |
//! | A private symbol position uses what only the file can name | pure algorithm | — | `tests/facts/positions.rs::a_private_symbol_position_uses_what_only_the_file_can_name` |
//! | The largest and smallest files break ties by path | pure algorithm | — | `tests/facts/positions.rs::the_largest_and_smallest_files_break_ties_by_path` |
//! | A files symbols are its members outside every body | pure algorithm | — | `tests/facts/positions.rs::a_files_symbols_are_its_members_outside_every_body` |
//! | Every kind the oracle writes is read and written back the same | configuration or parsing | — | `tests/facts/schema.rs::every_kind_the_oracle_writes_is_read_and_written_back_the_same` |
//! | A line without a field the oracle always writes is rejected | configuration or parsing | — | `tests/facts/schema.rs::a_line_without_a_field_the_oracle_always_writes_is_rejected` |
//! | A line with a field the oracle never writes is rejected | configuration or parsing | — | `tests/facts/schema.rs::a_line_with_a_field_the_oracle_never_writes_is_rejected` |
//! | An object inside a line has exactly its fields | configuration or parsing | — | `tests/facts/schema.rs::an_object_inside_a_line_has_exactly_its_fields` |
//! | A position or a range has exactly its numbers | configuration or parsing | — | `tests/facts/schema.rs::a_position_or_a_range_has_exactly_its_numbers` |
//! | Positions order by line before column | configuration or parsing | — | `tests/facts/schema.rs::positions_order_by_line_before_column` |
//! | A rejected line is named by its number with blank lines counted | configuration or parsing | — | `tests/facts/schema.rs::a_rejected_line_is_named_by_its_number_with_blank_lines_counted` |
//! | Each captured fact is kept under its kind | configuration or parsing | — | `tests/facts/schema.rs::each_captured_fact_is_kept_under_its_kind` |
//! | Rebased facts name the copy and keep the content | configuration or parsing | — | `tests/facts/schema.rs::rebased_facts_name_the_copy_and_keep_the_content` |
//! | A path outside the project stays whole | configuration or parsing | — | `tests/facts/schema.rs::a_path_outside_the_project_stays_whole` |
//! | Committed fixtures exist | pure algorithm | — | `tests/fixtures_present.rs::committed_fixtures_exist` |
//! | A figure from an edit ends at the answers first byte | pure algorithm | REQ-3930 | `tests/judge_api.rs::a_figure_from_an_edit_ends_at_the_answers_first_byte` |
//! | A completion passes only with the expected label | pure algorithm | — | `tests/judge_api.rs::a_completion_passes_only_with_the_expected_label` |
//! | A cut short list excuses only a member asked for again | pure algorithm | REQ-3992 | `tests/judge_api.rs::a_cut_short_list_excuses_only_a_member_asked_for_again` |
//! | An empty expectation fails a non empty list | pure algorithm | — | `tests/judge_api.rs::an_empty_expectation_fails_a_non_empty_list` |
//! | Highlights and a prepared rename pass without a URI or the declaration | pure algorithm | — | `tests/judge_api.rs::highlights_and_a_prepared_rename_pass_without_a_uri_or_the_declaration` |
//! | A hover with no known type still has to name the symbol | pure algorithm | — | `tests/judge_api.rs::a_hover_with_no_known_type_still_has_to_name_the_symbol` |
//! | An answer no expectation decides does not pass | pure algorithm | REQ-3943 | `tests/judge_api.rs::an_answer_no_expectation_decides_does_not_pass` |
//! | A wait error maps to its outcome | pure algorithm | — | `tests/judge_api.rs::a_wait_error_maps_to_its_outcome` |
//! | A tally reports the passed share and every other outcome | pure algorithm | — | `tests/outcome_api.rs::a_tally_reports_the_passed_share_and_every_other_outcome` |
//! | An outcome serializes in kebab case | pure algorithm | — | `tests/outcome_api.rs::an_outcome_serializes_in_kebab_case` |
//! | The key changes when a source byte changes | pure algorithm | — | `tests/private_contracts_api.rs::the_key_changes_when_a_source_byte_changes` |
//! | The key changes with the JDK and the classpath | pure algorithm | — | `tests/private_contracts_api.rs::the_key_changes_with_the_jdk_and_the_classpath` |
//! | The key changes with the release a module compiles for | pure algorithm | — | `tests/private_contracts_api.rs::the_key_changes_with_the_release_a_module_compiles_for` |
//! | The key changes when an archive appears or its bytes change | pure algorithm | — | `tests/private_contracts_api.rs::the_key_changes_when_an_archive_appears_or_its_bytes_change` |
//! | The key changes when a class directory changes | pure algorithm | — | `tests/private_contracts_api.rs::the_key_changes_when_a_class_directory_changes` |
//! | An unreadable source root fails and an absent one is empty | pure algorithm | — | `tests/private_contracts_api.rs::an_unreadable_source_root_fails_and_an_absent_one_is_empty` |
//! | Module info is not a source the oracle compiles | pure algorithm | — | `tests/private_contracts_api.rs::module_info_is_not_a_source_the_oracle_compiles` |
//! | A facts file round trips through its JSON lines | pure algorithm | — | `tests/private_contracts_api.rs::a_facts_file_round_trips_through_its_json_lines` |
//! | Cached facts are read again and damaged ones are derived again | port contract | — | `tests/private_contracts_api.rs::cached_facts_are_read_again_and_damaged_ones_are_derived_again` |
//! | A project javac compiles no file of is rejected | port contract | — | `tests/private_contracts_api.rs::a_project_javac_compiles_no_file_of_is_rejected` |
//! | Facts with a stopped scan are rejected | pure algorithm | — | `tests/private_contracts_api.rs::facts_with_a_stopped_scan_are_rejected` |
//! | A path converts between absolute and relative | pure algorithm | — | `tests/private_contracts_api.rs::a_path_converts_between_absolute_and_relative` |
//! | A qualified type prints by its simple names | pure algorithm | — | `tests/private_contracts_api.rs::a_qualified_type_prints_by_its_simple_names` |
//! | The oracle lists every declared type and method | port contract | — | `tests/private_contracts_api.rs::the_oracle_lists_every_declared_type_and_method` |
//! | A comment lists its links and a plain word inside it | port contract | — | `tests/private_contracts_api.rs::a_comment_lists_its_links_and_a_plain_word_inside_it` |
//! | A var local carries its inferred type | port contract | — | `tests/private_contracts_api.rs::a_var_local_carries_its_inferred_type` |
//! | A test method is found by its annotation | port contract | — | `tests/private_contracts_api.rs::a_test_method_is_found_by_its_annotation` |
//! | Inline values expect the method locals used in the range | port contract | — | `tests/private_contracts_api.rs::inline_values_expect_the_method_locals_used_in_the_range` |
//! | The largest list is asked where the scope is largest | port contract | — | `tests/private_contracts_api.rs::the_largest_list_is_asked_where_the_scope_is_largest` |
//! | A member select lists the method written there | port contract | — | `tests/private_contracts_api.rs::a_member_select_lists_the_method_written_there` |
//! | An interface lists both implementors | port contract | — | `tests/private_contracts_api.rs::an_interface_lists_both_implementors` |
//! | A call names its callee and its dependents | port contract | — | `tests/private_contracts_api.rs::a_call_names_its_callee_and_its_dependents` |
//! | The oracle marks overriding methods and the edit skips them | port contract | — | `tests/private_contracts_api.rs::the_oracle_marks_overriding_methods_and_the_edit_skips_them` |
//! | The oracle reports overridden methods import types and labels | port contract | — | `tests/private_contracts_api.rs::the_oracle_reports_overridden_methods_import_types_and_labels` |
//! | A removed import breaks each use of its type | port contract | — | `tests/private_contracts_api.rs::a_removed_import_breaks_each_use_of_its_type` |
//! | Every category draws the same sites twice | port contract | — | `tests/private_contracts_api.rs::every_category_draws_the_same_sites_twice` |
//! | The rule spreads across the sorted sites | pure algorithm | — | `tests/private_contracts_api.rs::the_rule_spreads_across_the_sorted_sites` |
//! | The files on disk name the expected symbols | port contract | — | `tests/private_contracts_api.rs::the_files_on_disk_name_the_expected_symbols` |
//! | A second derive reads the cache | port contract | — | `tests/private_contracts_api.rs::a_second_derive_reads_the_cache` |
//! | Unresolved symbols over the threshold fail naming the project | port contract | — | `tests/private_contracts_api.rs::unresolved_symbols_over_the_threshold_fail_naming_the_project` |
//! | A download that stands still fails | port contract | — | `tests/private_contracts_api.rs::a_download_that_stands_still_fails` |
//! | A gzip encoded download is saved decoded | port contract | — | `tests/private_contracts_api.rs::a_gzip_encoded_download_is_saved_decoded` |
//! | A checksum mismatch is refused and the download deleted | port contract | — | `tests/private_contracts_api.rs::a_checksum_mismatch_is_refused_and_the_download_deleted` |
//! | An installed version is not downloaded again | port contract | — | `tests/private_contracts_api.rs::an_installed_version_is_not_downloaded_again` |
//! | A failed build leaves no installation | port contract | — | `tests/private_contracts_api.rs::a_failed_build_leaves_no_installation` |
//! | Prune removes versions no description pins | pure algorithm | — | `tests/private_contracts_api.rs::prune_removes_versions_no_description_pins` |
//! | The JDK pin covers every platform with a checksum | pure algorithm | — | `tests/private_contracts_api.rs::the_jdk_pin_covers_every_platform_with_a_checksum` |
//! | A pinned JDK installs from its archive | port contract | — | `tests/private_contracts_api.rs::a_pinned_jdk_installs_from_its_archive` |
//! | An unknown key of a JDK platform is refused | pure algorithm | — | `tests/private_contracts_api.rs::an_unknown_key_of_a_jdk_platform_is_refused` |
//! | Pruning a cache that cannot be read fails | pure algorithm | — | `tests/private_contracts_api.rs::pruning_a_cache_that_cannot_be_read_fails` |
//! | The install root is under the user cache | pure algorithm | — | `tests/private_contracts_api.rs::the_install_root_is_under_the_user_cache` |
//! | A frame split across reads takes its first and last read instants | pure algorithm | — | `tests/private_contracts_api.rs::a_frame_split_across_reads_takes_its_first_and_last_read_instants` |
//! | Two frames in one read both take that read’s instant | pure algorithm | — | `tests/private_contracts_api.rs::two_frames_in_one_read_both_take_that_reads_instant` |
//! | Every cut of a stream yields the same frames | pure algorithm | — | `tests/private_contracts_api.rs::every_cut_of_a_stream_yields_the_same_frames` |
//! | A header name matches in any case | pure algorithm | — | `tests/private_contracts_api.rs::a_header_name_matches_in_any_case` |
//! | The frames before a broken header are delivered | pure algorithm | — | `tests/private_contracts_api.rs::the_frames_before_a_broken_header_are_delivered` |
//! | A message a server never reads ends at the limit | port contract | — | `tests/private_contracts_api.rs::a_message_a_server_never_reads_ends_at_the_limit` |
//! | Finish checked reports a nonzero exit after shutdown | port contract | — | `tests/private_contracts_api.rs::finish_checked_reports_a_nonzero_exit_after_shutdown` |
//! | A tree holds what its root started and nothing beside it | pure algorithm | — | `tests/private_contracts_api.rs::a_tree_holds_what_its_root_started_and_nothing_beside_it` |
//! | A member with a new parent stays and so does what it starts | pure algorithm | — | `tests/private_contracts_api.rs::a_member_with_a_new_parent_stays_and_so_does_what_it_starts` |
//! | A process that reuses a member’s number starts nothing in the tree | pure algorithm | — | `tests/private_contracts_api.rs::a_process_that_reuses_a_members_number_starts_nothing_in_the_tree` |
//! | A revision is that of the checkout asked for | port contract | — | `tests/private_contracts_api.rs::a_revision_is_that_of_the_checkout_asked_for` |
//! | The sampler reads its own process tree | port contract | — | `tests/private_contracts_api.rs::the_sampler_reads_its_own_process_tree` |
//! | A child process counts in the tree | port contract | — | `tests/private_contracts_api.rs::a_child_process_counts_in_the_tree` |
//! | The threads of a process add nothing to its memory | port contract | — | `tests/private_contracts_api.rs::the_threads_of_a_process_add_nothing_to_its_memory` |
//! | A root that exited has no reading | port contract | — | `tests/private_contracts_api.rs::a_root_that_exited_has_no_reading` |
//! | The time a child used stays after it exits | port contract | — | `tests/private_contracts_api.rs::the_time_a_child_used_stays_after_it_exits` |
//! | A summary keeps what earlier steps wrote | pure algorithm | — | `tests/private_contracts_api.rs::a_summary_keeps_what_earlier_steps_wrote` |
//! | Records that share no figure are refused | pure algorithm | — | `tests/public_api/comparison_api.rs::records_that_share_no_figure_are_refused` |
//! | Invalid cold records cannot be compared | pure algorithm | — | `tests/public_api/comparison_api.rs::invalid_cold_records_cannot_be_compared` |
//! | Nightly records compare only on the same runner class | pure algorithm | — | `tests/public_api/comparison_api.rs::nightly_records_compare_only_on_the_same_runner_class` |
//! | Comparison reports a writer failure | port contract | — | `tests/public_api/comparison_api.rs::comparison_reports_a_writer_failure` |
//! | A noisy base raises the threshold to its spread | pure algorithm | — | `tests/public_api/comparison_api.rs::a_noisy_base_raises_the_threshold_to_its_spread` |
//! | A noisy change raises the threshold to its spread | pure algorithm | — | `tests/public_api/comparison_api.rs::a_noisy_change_raises_the_threshold_to_its_spread` |
//! | Quiet runs are held to the five percent floor | pure algorithm | — | `tests/public_api/comparison_api.rs::quiet_runs_are_held_to_the_five_percent_floor` |
//! | An improvement is not a regression | pure algorithm | — | `tests/public_api/comparison_api.rs::an_improvement_is_not_a_regression` |
//! | A changed processor is named and warns only without a runner class | pure algorithm | — | `tests/public_api/comparison_api.rs::a_changed_processor_is_named_and_warns_only_without_a_runner_class` |
//! | Compare leaves out shares | pure algorithm | — | `tests/public_api/comparison_api.rs::compare_leaves_out_shares` |
//! | Compare skips phase times off one worker and counts | pure algorithm | — | `tests/public_api/comparison_api.rs::compare_skips_phase_times_off_one_worker_and_counts` |
//! | Changed counts reads every run | pure algorithm | — | `tests/public_api/comparison_api.rs::changed_counts_reads_every_run` |
//! | A base of zero has no percentage | pure algorithm | — | `tests/public_api/comparison_api.rs::a_base_of_zero_has_no_percentage` |
//! | A figure one record lacks is named with its record | pure algorithm | — | `tests/public_api/comparison_api.rs::a_figure_one_record_lacks_is_named_with_its_record` |
//! | Changed counts reports removed base counters | pure algorithm | — | `tests/public_api/comparison_api.rs::changed_counts_reports_removed_base_counters` |
//! | Compare treats parse bytes metadata as count not memory regression | pure algorithm | — | `tests/public_api/comparison_api.rs::compare_treats_parse_bytes_metadata_as_count_not_memory_regression` |
//! | A fold passes on a range starting on any of its lines | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_fold_passes_on_a_range_starting_on_any_of_its_lines` |
//! | Links pass on the exact count and every URL | pure algorithm | — | `tests/public_api/facts_checks_api.rs::links_pass_on_the_exact_count_and_every_url` |
//! | A var hint passes on its line with the type in its label | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_var_hint_passes_on_its_line_with_the_type_in_its_label` |
//! | Inline values pass when every name is covered | pure algorithm | — | `tests/public_api/facts_checks_api.rs::inline_values_pass_when_every_name_is_covered` |
//! | A file URI decodes to its path | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_file_uri_decodes_to_its_path` |
//! | A location matches on its file and the identifier start | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_location_matches_on_its_file_and_the_identifier_start` |
//! | A location matches through a symbolic link | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_location_matches_through_a_symbolic_link` |
//! | References pass as a subset and record the count | pure algorithm | — | `tests/public_api/facts_checks_api.rs::references_pass_as_a_subset_and_record_the_count` |
//! | A cut short list passes without the label and a complete one does not | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_cut_short_list_passes_without_the_label_and_a_complete_one_does_not` |
//! | A completion passes on the label without its decoration | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_completion_passes_on_the_label_without_its_decoration` |
//! | An empty answer passes only when it holds nothing | pure algorithm | — | `tests/public_api/facts_checks_api.rs::an_empty_answer_passes_only_when_it_holds_nothing` |
//! | A symbol list passes when it holds every name | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_symbol_list_passes_when_it_holds_every_name` |
//! | A diagnostic passes when an error covers the line | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_diagnostic_passes_when_an_error_covers_the_line` |
//! | Signature help passes on its name and active parameter | pure algorithm | — | `tests/public_api/facts_checks_api.rs::signature_help_passes_on_its_name_and_active_parameter` |
//! | A hover passes when it names the type | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_hover_passes_when_it_names_the_type` |
//! | A hover on a variable arity parameter names its element type | pure algorithm | — | `tests/public_api/facts_checks_api.rs::a_hover_on_a_variable_arity_parameter_names_its_element_type` |
//! | Prepare rename passes when its range holds the identifier | pure algorithm | — | `tests/public_api/facts_checks_api.rs::prepare_rename_passes_when_its_range_holds_the_identifier` |
//! | Incoming calls pass when every call is listed | pure algorithm | — | `tests/public_api/facts_checks_api.rs::incoming_calls_pass_when_every_call_is_listed` |
//! | Inline values expect the names visible at the stop | pure algorithm | REQ-4006 | `tests/public_api/facts_documents_api.rs::inline_values_expect_the_names_visible_at_the_stop` |
//! | A type prints by its simple name without arguments | pure algorithm | — | `tests/public_api/facts_documents_api.rs::a_type_prints_by_its_simple_name_without_arguments` |
//! | A signature edit picks only a method javac breaks every call to | pure algorithm | REQ-3994 | `tests/public_api/facts_edits_api.rs::a_signature_edit_picks_only_a_method_javac_breaks_every_call_to` |
//! | A method with callers keeps overriding and overloaded methods | pure algorithm | — | `tests/public_api/facts_edits_api.rs::a_method_with_callers_keeps_overriding_and_overloaded_methods` |
//! | A facts file without a summary is rejected | configuration or parsing | — | `tests/public_api/facts_parse_api.rs::a_facts_file_without_a_summary_is_rejected` |
//! | A project with no model fails naming it | configuration or parsing | — | `tests/public_api/facts_parse_api.rs::a_project_with_no_model_fails_naming_it` |
//! | A position reads as line and character | configuration or parsing | — | `tests/public_api/facts_parse_api.rs::a_position_reads_as_line_and_character` |
//! | A type hierarchy site expects every supertype but object | pure algorithm | — | `tests/public_api/facts_positions_api.rs::a_type_hierarchy_site_expects_every_supertype_but_object` |
//! | An import site names no member type | pure algorithm | REQ-4008 | `tests/public_api/facts_positions_api.rs::an_import_site_names_no_member_type` |
//! | An override site prefers a method object does not declare | pure algorithm | REQ-4008 | `tests/public_api/facts_positions_api.rs::an_override_site_prefers_a_method_object_does_not_declare` |
//! | A label is asked at its declaration and every use | pure algorithm | REQ-4010 | `tests/public_api/facts_positions_api.rs::a_label_is_asked_at_its_declaration_and_every_use` |
//! | The rule is stated for the record | pure algorithm | — | `tests/public_api/facts_positions_api.rs::the_rule_is_stated_for_the_record` |
//! | A constructor call s signature is named by its class | pure algorithm | — | `tests/public_api/facts_positions_api.rs::a_constructor_call_s_signature_is_named_by_its_class` |
//! | A member inside a body is not an expected symbol | pure algorithm | — | `tests/public_api/facts_positions_api.rs::a_member_inside_a_body_is_not_an_expected_symbol` |
//! | Fields declared together are all expected symbols | pure algorithm | — | `tests/public_api/facts_positions_api.rs::fields_declared_together_are_all_expected_symbols` |
//! | The rule takes the first the last and evenly spaced sites | pure algorithm | — | `tests/public_api/facts_positions_api.rs::the_rule_takes_the_first_the_last_and_evenly_spaced_sites` |
//! | A rename picks no method overriding a library method | pure algorithm | — | `tests/public_api/facts_rename_api.rs::a_rename_picks_no_method_overriding_a_library_method` |
//! | A method rename expects its whole override family | pure algorithm | — | `tests/public_api/facts_rename_api.rs::a_method_rename_expects_its_whole_override_family` |
//! | A type rename expects its imports and constructors | pure algorithm | — | `tests/public_api/facts_rename_api.rs::a_type_rename_expects_its_imports_and_constructors` |
//! | The first byte stamp follows the server’s write | port contract | — | `tests/public_api/lsp_client_api.rs::the_first_byte_stamp_follows_the_servers_write` |
//! | A slow large answer stamps its first and last byte apart | port contract | — | `tests/public_api/lsp_client_api.rs::a_slow_large_answer_stamps_its_first_and_last_byte_apart` |
//! | Requests in flight are matched by id | port contract | — | `tests/public_api/lsp_client_api.rs::requests_in_flight_are_matched_by_id` |
//! | A server request is answered and a closed server reports exited | port contract | — | `tests/public_api/lsp_client_api.rs::a_server_request_is_answered_and_a_closed_server_reports_exited` |
//! | A header block without a usable length ends the wait | port contract | — | `tests/public_api/lsp_client_api.rs::a_header_block_without_a_usable_length_ends_the_wait` |
//! | Two lengths that disagree end the wait | port contract | — | `tests/public_api/lsp_client_api.rs::two_lengths_that_disagree_end_the_wait` |
//! | A length no message has ends the wait | port contract | — | `tests/public_api/lsp_client_api.rs::a_length_no_message_has_ends_the_wait` |
//! | Output that never ends a header block ends the wait | port contract | — | `tests/public_api/lsp_client_api.rs::output_that_never_ends_a_header_block_ends_the_wait` |
//! | A message to a closed server reports exited | port contract | — | `tests/public_api/lsp_client_api.rs::a_message_to_a_closed_server_reports_exited` |
//! | A change sends the next version of an open document | port contract | — | `tests/public_api/lsp_client_api.rs::a_change_sends_the_next_version_of_an_open_document` |
//! | A large answer is not parsed before the next read | port contract | REQ-3930 | `tests/public_api/lsp_client_api.rs::a_large_answer_is_not_parsed_before_the_next_read` |
//! | A harvest takes what arrived and keeps the rest | port contract | — | `tests/public_api/lsp_in_flight_api.rs::a_harvest_takes_what_arrived_and_keeps_the_rest` |
//! | A request past its deadline is harvested as a timeout | port contract | — | `tests/public_api/lsp_in_flight_api.rs::a_request_past_its_deadline_is_harvested_as_a_timeout` |
//! | Finish checked reports a shutdown error | port contract | — | `tests/public_api/lsp_process_api.rs::finish_checked_reports_a_shutdown_error` |
//! | A dropped client ends what its server started | port contract | — | `tests/public_api/lsp_process_api.rs::a_dropped_client_ends_what_its_server_started` |
//! | Ending a server reaches every level of its tree and nothing else | port contract | — | `tests/public_api/lsp_process_api.rs::ending_a_server_reaches_every_level_of_its_tree_and_nothing_else` |
//! | A server that ends before it connects reports exited | port contract | — | `tests/public_api/lsp_process_api.rs::a_server_that_ends_before_it_connects_reports_exited` |
//! | A server that never connects is ended | port contract | — | `tests/public_api/lsp_process_api.rs::a_server_that_never_connects_is_ended` |
//! | CPU between two instants is the difference of their samples | port contract | — | `tests/public_api/sampler_api.rs::cpu_between_two_instants_is_the_difference_of_their_samples` |
//! | Memory settles at the first value stable for five seconds | port contract | — | `tests/public_api/sampler_api.rs::memory_settles_at_the_first_value_stable_for_five_seconds` |
//! | Memory settles whatever the time between two samples | port contract | — | `tests/public_api/sampler_api.rs::memory_settles_whatever_the_time_between_two_samples` |
//! | Resident memory after an instant is the first sample from it | port contract | — | `tests/public_api/sampler_api.rs::resident_memory_after_an_instant_is_the_first_sample_from_it` |
//! | Memory that never settles reports its last value | port contract | — | `tests/public_api/sampler_api.rs::memory_that_never_settles_reports_its_last_value` |
//! | Stats take the minimum and the spread against it | pure algorithm | — | `tests/record_api.rs::stats_take_the_minimum_and_the_spread_against_it` |
//! | Project record retains language and invalid reason | pure algorithm | — | `tests/record_api.rs::project_record_retains_language_and_invalid_reason` |
//! | A saved record keeps its load | pure algorithm | REQ-3920 | `tests/record_api.rs::a_saved_record_keeps_its_load` |
//! | A record without a load reads as unknown | pure algorithm | REQ-3920 | `tests/record_api.rs::a_record_without_a_load_reads_as_unknown` |
//! | A saved record keeps its runner class and budgets | pure algorithm | REQ-3920 | `tests/record_api.rs::a_saved_record_keeps_its_runner_class_and_budgets` |
//! | A record without a processor field loads | pure algorithm | — | `tests/record_api.rs::a_record_without_a_processor_field_loads` |
//! | The runner class stands for the processor model | pure algorithm | — | `tests/record_api.rs::the_runner_class_stands_for_the_processor_model` |
//! | A budget judges the fastest run and the highest count | pure algorithm | — | `tests/record_api.rs::a_budget_judges_the_fastest_run_and_the_highest_count` |
//! | Stats of no runs is none | pure algorithm | — | `tests/record_api.rs::stats_of_no_runs_is_none` |
//! | Save rejects empty or path traversal labels | pure algorithm | — | `tests/record_api.rs::save_rejects_empty_or_path_traversal_labels` |
//! | A minimal description parses and validates | configuration or parsing | — | `tests/servers_api.rs::a_minimal_description_parses_and_validates` |
//! | A license off the OSI list is refused | configuration or parsing | — | `tests/servers_api.rs::a_license_off_the_osi_list_is_refused` |
//! | A download without a checksum is refused | configuration or parsing | — | `tests/servers_api.rs::a_download_without_a_checksum_is_refused` |
//! | A workspace install needs no checksum | configuration or parsing | — | `tests/servers_api.rs::a_workspace_install_needs_no_checksum` |
//! | An install key its kind does not take is refused | configuration or parsing | — | `tests/servers_api.rs::an_install_key_its_kind_does_not_take_is_refused` |
//! | A git install downloads the commit it names | configuration or parsing | — | `tests/servers_api.rs::a_git_install_downloads_the_commit_it_names` |
//! | A version that names a parent directory is refused | configuration or parsing | — | `tests/servers_api.rs::a_version_that_names_a_parent_directory_is_refused` |
//! | State that climbs out of the run is refused | configuration or parsing | — | `tests/servers_api.rs::state_that_climbs_out_of_the_run_is_refused` |
//! | A JVM launch must use the shared collector | configuration or parsing | REQ-3940 | `tests/servers_api.rs::a_jvm_launch_must_use_the_shared_collector` |
//! | State outside the run is refused | configuration or parsing | REQ-3986 | `tests/servers_api.rs::state_outside_the_run_is_refused` |
//! | A JVM launch must use the shared JDK and heap | configuration or parsing | — | `tests/servers_api.rs::a_jvm_launch_must_use_the_shared_jdk_and_heap` |
//! | Placeholders expand in arguments environment and state | configuration or parsing | — | `tests/servers_api.rs::placeholders_expand_in_arguments_environment_and_state` |
//! | A double star state path names every module’s metadata | configuration or parsing | — | `tests/servers_api.rs::a_double_star_state_path_names_every_module_s_metadata` |
//! | An empty collector drops its argument and a socket appends its port | configuration or parsing | — | `tests/servers_api.rs::an_empty_collector_drops_its_argument_and_a_socket_appends_its_port` |
//! | The entry wildcard matches one file | configuration or parsing | — | `tests/servers_api.rs::the_entry_wildcard_matches_one_file` |
//! | A named entry that is not there is an error | configuration or parsing | — | `tests/servers_api.rs::a_named_entry_that_is_not_there_is_an_error` |
//! | A matcher reads a pointer into params | configuration or parsing | — | `tests/servers_api.rs::a_matcher_reads_a_pointer_into_params` |
//! | Configuration answers each item by section | configuration or parsing | — | `tests/servers_api.rs::configuration_answers_each_item_by_section` |
//! | Every committed description validates | configuration or parsing | — | `tests/servers_api.rs::every_committed_description_validates` |
//! | Samples pool across runs | pure algorithm | — | `tests/stats_api.rs::samples_pool_across_runs` |
//! | A tail from too few samples is the maximum | pure algorithm | — | `tests/stats_api.rs::a_tail_from_too_few_samples_is_the_maximum` |
//! | A tail from enough samples is estimated | pure algorithm | — | `tests/stats_api.rs::a_tail_from_enough_samples_is_estimated` |
//! | No samples have no distribution | pure algorithm | — | `tests/stats_api.rs::no_samples_have_no_distribution` |
//! | A request carries the next id and its params | port contract | — | `tests/units/client.rs::a_request_carries_the_next_id_and_its_params` |
//! | A response is its error object else its result else null | port contract | — | `tests/units/client.rs::a_response_is_its_error_object_else_its_result_else_null` |
//! | Latency runs to the first byte and never below zero | port contract | — | `tests/units/client.rs::latency_runs_to_the_first_byte_and_never_below_zero` |
//! | A wait ends as a timeout while the server says nothing | port contract | — | `tests/units/client.rs::a_wait_ends_as_a_timeout_while_the_server_says_nothing` |
//! | A response to a request never sent is an error | port contract | — | `tests/units/client.rs::a_response_to_a_request_never_sent_is_an_error` |
//! | An answer that arrived before the server left is still returned | port contract | — | `tests/units/client.rs::an_answer_that_arrived_before_the_server_left_is_still_returned` |
//! | A notification passed over is found later and taken once | port contract | — | `tests/units/client.rs::a_notification_passed_over_is_found_later_and_taken_once` |
//! | A server request gets the responders result under its own id | port contract | — | `tests/units/client.rs::a_server_request_gets_the_responders_result_under_its_own_id` |
//! | A notification is kept and not replied to | port contract | — | `tests/units/client.rs::a_notification_is_kept_and_not_replied_to` |
//! | Cancelling names the request | port contract | — | `tests/units/client.rs::cancelling_names_the_request` |
//! | Document versions start at one advance by change and end at close | port contract | — | `tests/units/client.rs::document_versions_start_at_one_advance_by_change_and_end_at_close` |
//! | A client over streams has no process | port contract | — | `tests/units/client.rs::a_client_over_streams_has_no_process` |
//! | A trace holds every message with its direction in order | port contract | — | `tests/units/client.rs::a_trace_holds_every_message_with_its_direction_in_order` |
//! | A harvest keeps what is unanswered and drain waits for it | port contract | — | `tests/units/client.rs::a_harvest_keeps_what_is_unanswered_and_drain_waits_for_it` |
//! | A drain gives each request past its deadline a timeout | port contract | — | `tests/units/client.rs::a_drain_gives_each_request_past_its_deadline_a_timeout` |
//! | A client with a server has its id start and exit | port contract | — | `tests/units/client.rs::a_client_with_a_server_has_its_id_start_and_exit` |
//! | A checked finish needs a successful exit | port contract | — | `tests/units/client.rs::a_checked_finish_needs_a_successful_exit` |
//! | A server that exits during the last pause counts as exited | port contract | — | `tests/units/client.rs::a_server_that_exits_during_the_last_pause_counts_as_exited` |
//! | A connection wait ends by the connection the exit the limit or an error | port contract | — | `tests/units/client.rs::a_connection_wait_ends_by_the_connection_the_exit_the_limit_or_an_error` |
//! | A file URI percent escapes what a path may not hold | port contract | — | `tests/units/client.rs::a_file_uri_percent_escapes_what_a_path_may_not_hold` |
//! | A page names both conditions and says when nothing regressed | pure algorithm | — | `tests/units/compare.rs::a_page_names_both_conditions_and_says_when_nothing_regressed` |
//! | Each regressed project gets one flamegraph command | pure algorithm | REQ-7413 | `tests/units/compare.rs::each_regressed_project_gets_one_flamegraph_command` |
//! | A figure without runs is not compared | pure algorithm | — | `tests/units/compare.rs::a_figure_without_runs_is_not_compared` |
//! | Records of two kinds are refused before anything is written | pure algorithm | — | `tests/units/compare.rs::records_of_two_kinds_are_refused_before_anything_is_written` |
//! | Records that share nothing name what each measured alone | pure algorithm | — | `tests/units/compare.rs::records_that_share_nothing_name_what_each_measured_alone` |
//! | Every budget holds its requirements threshold | pure algorithm | — | `tests/units/figures.rs::every_budget_holds_its_requirements_threshold` |
//! | A bound admits its limit only when inclusive | pure algorithm | — | `tests/units/figures.rs::a_bound_admits_its_limit_only_when_inclusive` |
//! | A tally counts each outcome and prints them in one order | pure algorithm | — | `tests/units/figures.rs::a_tally_counts_each_outcome_and_prints_them_in_one_order` |
//! | Outcomes keep their record names | pure algorithm | — | `tests/units/figures.rs::outcomes_keep_their_record_names` |
//! | A p95 needs twenty samples and a p99 a hundred | pure algorithm | — | `tests/units/figures.rs::a_p95_needs_twenty_samples_and_a_p99_a_hundred` |
//! | A median is the sample at the rounded up rank | pure algorithm | — | `tests/units/figures.rs::a_median_is_the_sample_at_the_rounded_up_rank` |
//! | Samples that are not finite are not pooled | pure algorithm | — | `tests/units/figures.rs::samples_that_are_not_finite_are_not_pooled` |
//! | Memory growth is admitted up to ten percent | pure algorithm | REQ-4014 | `tests/units/figures.rs::memory_growth_is_admitted_up_to_ten_percent` |
//! | An even edit inserts a space and the next removes it | pure algorithm | — | `tests/units/figures.rs::an_even_edit_inserts_a_space_and_the_next_removes_it` |
//! | The soak schedule is the required one | pure algorithm | REQ-3964 | `tests/units/figures.rs::the_soak_schedule_is_the_required_one` |
//! | A header block declares its end and body length | port contract | — | `tests/units/framing.rs::a_header_block_declares_its_end_and_body_length` |
//! | A header block may be sixteen kibibytes and no longer | port contract | — | `tests/units/framing.rs::a_header_block_may_be_sixteen_kibibytes_and_no_longer` |
//! | An empty read starts no frame | port contract | — | `tests/units/framing.rs::an_empty_read_starts_no_frame` |
//! | A frame after a finished one starts its own clock | port contract | — | `tests/units/framing.rs::a_frame_after_a_finished_one_starts_its_own_clock` |
//! | An interrupted read is retried and another error ends the output | port contract | — | `tests/units/framing.rs::an_interrupted_read_is_retried_and_another_error_ends_the_output` |
//! | A body that is not JSON is dropped and broken framing comes last | port contract | — | `tests/units/framing.rs::a_body_that_is_not_json_is_dropped_and_broken_framing_comes_last` |
//! | A frame declares its length in bytes not characters | port contract | — | `tests/units/framing.rs::a_frame_declares_its_length_in_bytes_not_characters` |
//! | A flush with nothing queued has no write to report | port contract | — | `tests/units/framing.rs::a_flush_with_nothing_queued_has_no_write_to_report` |
//! | A write the server refuses reports it exited | port contract | — | `tests/units/framing.rs::a_write_the_server_refuses_reports_it_exited` |
//! | An archive is unpacked with the tool its name asks for | port contract | — | `tests/units/install.rs::an_archive_is_unpacked_with_the_tool_its_name_asks_for` |
//! | An installation is reused until what made it changes | port contract | — | `tests/units/install.rs::an_installation_is_reused_until_what_made_it_changes` |
//! | An installation whose entry is gone is made again | port contract | — | `tests/units/install.rs::an_installation_whose_entry_is_gone_is_made_again` |
//! | Every failure leaves no installation behind | port contract | — | `tests/units/install.rs::every_failure_leaves_no_installation_behind` |
//! | A download with another digest is refused and not unpacked | port contract | — | `tests/units/install.rs::a_download_with_another_digest_is_refused_and_not_unpacked` |
//! | A download that is not pinned runs nothing | port contract | — | `tests/units/install.rs::a_download_that_is_not_pinned_runs_nothing` |
//! | Stripping needs exactly one directory at each level | port contract | — | `tests/units/install.rs::stripping_needs_exactly_one_directory_at_each_level` |
//! | A build runs in the installation with the shared JDK | port contract | — | `tests/units/install.rs::a_build_runs_in_the_installation_with_the_shared_jdk` |
//! | A checkout server is built in place and never downloaded | port contract | — | `tests/units/install.rs::a_checkout_server_is_built_in_place_and_never_downloaded` |
//! | A download asks curl to follow decode and give up on a stall | port contract | — | `tests/units/install.rs::a_download_asks_curl_to_follow_decode_and_give_up_on_a_stall` |
//! | A failed download removes what it saved | port contract | — | `tests/units/install.rs::a_failed_download_removes_what_it_saved` |
//! | A JDK home is the one the pin names and needs a Java | port contract | — | `tests/units/install.rs::a_jdk_home_is_the_one_the_pin_names_and_needs_a_java` |
//! | A platform without a pin is refused naming the ones pinned | port contract | — | `tests/units/install.rs::a_platform_without_a_pin_is_refused_naming_the_ones_pinned` |
//! | Pruning keeps the directory a pinned version installs in | port contract | — | `tests/units/install.rs::pruning_keeps_the_directory_a_pinned_version_installs_in` |
//! | Only an answer the check accepts is timed | pure algorithm | — | `tests/units/judge.rs::only_an_answer_the_check_accepts_is_timed` |
//! | A request without a response is not checked or timed | pure algorithm | — | `tests/units/judge.rs::a_request_without_a_response_is_not_checked_or_timed` |
//! | A figure from a start is absent unless the answer passed | pure algorithm | — | `tests/units/judge.rs::a_figure_from_a_start_is_absent_unless_the_answer_passed` |
//! | Seconds never run backwards | pure algorithm | — | `tests/units/judge.rs::seconds_never_run_backwards` |
//! | Each request is judged by its own rule | pure algorithm | — | `tests/units/judge.rs::each_request_is_judged_by_its_own_rule` |
//! | A definition of a symbol the project does not declare never passes | pure algorithm | — | `tests/units/judge.rs::a_definition_of_a_symbol_the_project_does_not_declare_never_passes` |
//! | Highlights are those of the symbols own file | pure algorithm | — | `tests/units/judge.rs::highlights_are_those_of_the_symbols_own_file` |
//! | An expectation of another kind decides nothing | pure algorithm | — | `tests/units/judge.rs::an_expectation_of_another_kind_decides_nothing` |
//! | A tree is stopped whole before it is killed | port contract | — | `tests/units/processes.rs::a_tree_is_stopped_whole_before_it_is_killed` |
//! | A process found at a later look is stopped once | port contract | — | `tests/units/processes.rs::a_process_found_at_a_later_look_is_stopped_once` |
//! | A tree that keeps growing is looked at eight times for each signal | port contract | — | `tests/units/processes.rs::a_tree_that_keeps_growing_is_looked_at_eight_times_for_each_signal` |
//! | A root that is not listed is signalled nothing | port contract | — | `tests/units/processes.rs::a_root_that_is_not_listed_is_signalled_nothing` |
//! | The caller is never signalled | port contract | — | `tests/units/processes.rs::the_caller_is_never_signalled` |
//! | A process without a parent joins no tree | pure algorithm | — | `tests/units/processes.rs::a_process_without_a_parent_joins_no_tree` |
//! | A root whose number another process has grows nothing | pure algorithm | — | `tests/units/processes.rs::a_root_whose_number_another_process_has_grows_nothing` |
//! | A reading sums the tree and keeps the time of what left | pure algorithm | — | `tests/units/processes.rs::a_reading_sums_the_tree_and_keeps_the_time_of_what_left` |
//! | An absent exited or replaced root has no reading | pure algorithm | — | `tests/units/processes.rs::an_absent_exited_or_replaced_root_has_no_reading` |
//! | CPU times name each process by number and start | pure algorithm | — | `tests/units/processes.rs::cpu_times_name_each_process_by_number_and_start` |
//! | No samples answer nothing | pure algorithm | — | `tests/units/processes.rs::no_samples_answer_nothing` |
//! | The reading at an instant is the last not after it | pure algorithm | — | `tests/units/processes.rs::the_reading_at_an_instant_is_the_last_not_after_it` |
//! | Processor time needs a sample at both ends and never goes negative | pure algorithm | — | `tests/units/processes.rs::processor_time_needs_a_sample_at_both_ends_and_never_goes_negative` |
//! | Memory is stable within two percent for five seconds | pure algorithm | — | `tests/units/processes.rs::memory_is_stable_within_two_percent_for_five_seconds` |
//! | Memory settles only from the instant asked and within a minute | pure algorithm | — | `tests/units/processes.rs::memory_settles_only_from_the_instant_asked_and_within_a_minute` |
//! | Stats keep the extremes of the finite runs | pure algorithm | — | `tests/units/record.rs::stats_keep_the_extremes_of_the_finite_runs` |
//! | A spread is against the fastest run and zero for a zero one | pure algorithm | — | `tests/units/record.rs::a_spread_is_against_the_fastest_run_and_zero_for_a_zero_one` |
//! | A count is judged by its highest run and the rest by the lowest | pure algorithm | — | `tests/units/record.rs::a_count_is_judged_by_its_highest_run_and_the_rest_by_the_lowest` |
//! | Each unit shows its value | pure algorithm | — | `tests/units/record.rs::each_unit_shows_its_value` |
//! | Memory is shown in whole megabytes or a dash | pure algorithm | — | `tests/units/record.rs::memory_is_shown_in_whole_megabytes_or_a_dash` |
//! | Each condition but the revision and load decides comparability | pure algorithm | — | `tests/units/record.rs::each_condition_but_the_revision_and_load_decides_comparability` |
//! | Current conditions name the profile jobs and cache asked for | pure algorithm | — | `tests/units/record.rs::current_conditions_name_the_profile_jobs_and_cache_asked_for` |
//! | A checks only record keeps everything but times and prints it | pure algorithm | — | `tests/units/record.rs::a_checks_only_record_keeps_everything_but_times_and_prints_it` |
//! | A project finds its figure by the whole name | pure algorithm | — | `tests/units/record.rs::a_project_finds_its_figure_by_the_whole_name` |
//! | A budget is left out of a figure without one | pure algorithm | — | `tests/units/record.rs::a_budget_is_left_out_of_a_figure_without_one` |
//! | A record is read by name with or without its extension | pure algorithm | — | `tests/units/record.rs::a_record_is_read_by_name_with_or_without_its_extension` |
//! | A revision is the short commit marked when the tree has changes | pure algorithm | — | `tests/units/record.rs::a_revision_is_the_short_commit_marked_when_the_tree_has_changes` |
//! | A missing git leaves the revision unknown | pure algorithm | — | `tests/units/record.rs::a_missing_git_leaves_the_revision_unknown` |
//! | The workspace root holds this crates sources | pure algorithm | — | `tests/units/record.rs::the_workspace_root_holds_this_crates_sources` |
//! | The dist binary is measured before the release one | pure algorithm | — | `tests/units/record.rs::the_dist_binary_is_measured_before_the_release_one` |
//! | A summary is appended without anything of its own | pure algorithm | — | `tests/units/record.rs::a_summary_is_appended_without_anything_of_its_own` |
//! | Only an install cache above ten gibibytes gets a notice | pure algorithm | — | `tests/units/record.rs::only_an_install_cache_above_ten_gibibytes_gets_a_notice` |
//! | Each missing or malformed field is refused | configuration or parsing | — | `tests/units/servers.rs::each_missing_or_malformed_field_is_refused` |
//! | A socket transport with a port placeholder is accepted | configuration or parsing | — | `tests/units/servers.rs::a_socket_transport_with_a_port_placeholder_is_accepted` |
//! | A download needs a URL and sixty four lowercase hex digits | configuration or parsing | — | `tests/units/servers.rs::a_download_needs_a_url_and_sixty_four_lowercase_hex_digits` |
//! | A git commit is forty lowercase hex digits | configuration or parsing | — | `tests/units/servers.rs::a_git_commit_is_forty_lowercase_hex_digits` |
//! | Each install kind takes and needs its own keys | configuration or parsing | — | `tests/units/servers.rs::each_install_kind_takes_and_needs_its_own_keys` |
//! | Only the checkout has no download | configuration or parsing | — | `tests/units/servers.rs::only_the_checkout_has_no_download` |
//! | A matcher compares params when it has no pointer | configuration or parsing | — | `tests/units/servers.rs::a_matcher_compares_params_when_it_has_no_pointer` |
//! | A placeholder without a value stays so the launch names it | configuration or parsing | — | `tests/units/servers.rs::a_placeholder_without_a_value_stays_so_the_launch_names_it` |
//! | An import command exists only for a model import with a program | configuration or parsing | — | `tests/units/servers.rs::an_import_command_exists_only_for_a_model_import_with_a_program` |
//! | A configuration request without items has an empty answer | configuration or parsing | — | `tests/units/servers.rs::a_configuration_request_without_items_has_an_empty_answer` |
//! | An entry wildcard matches its parts in order | configuration or parsing | — | `tests/units/servers.rs::an_entry_wildcard_matches_its_parts_in_order` |
//! | A session reads the whole installation or the checkouts entry | configuration or parsing | — | `tests/units/servers.rs::a_session_reads_the_whole_installation_or_the_checkouts_entry` |
//! | Descriptions load sorted without the JDK pin and other files | configuration or parsing | — | `tests/units/servers.rs::descriptions_load_sorted_without_the_jdk_pin_and_other_files` |
//! | Descriptions live in this crate | configuration or parsing | — | `tests/units/servers.rs::descriptions_live_in_this_crate` |
//! | A generated worktree uses a fixed Git identity and the supplied paths | port contract | — | `tests/units/worktree_pair.rs::the_generated_worktree_is_committed_with_its_own_identity` |
//! | Git failure stops preparation and retains its output | port contract | — | `tests/units/worktree_pair.rs::git_failure_stops_preparation_and_reports_its_output` |
//! | Unavailable Git stops before creating a worktree | port contract | — | `tests/units/worktree_pair.rs::an_unavailable_git_stops_before_creating_a_worktree` |
//! | Startup selects the smallest class, a test file and the deepest file | pure algorithm | REQ-3953 | `tests/facts/positions.rs::startup_uses_the_smallest_class_a_test_file_and_the_deepest_file` |
//! | Startup measures a warm process only when server state persists | pure algorithm | REQ-3937 | `tests/units/servers.rs::startup_sessions_follow_the_server_persistence_contract` |
//! | A resident memory window cannot use an earlier or later sample | pure algorithm | REQ-4014 | `tests/units/processes.rs::the_window_reading_cannot_come_from_the_previous_or_next_window` |

pub mod budgets;
pub mod compare;
pub mod facts;
pub mod filesystem;
pub mod install;
pub mod java_source;
pub mod judge;
pub mod lsp_client;
pub mod outcome;
pub mod record;
pub mod sampler;
pub mod servers;
pub mod soak;
pub mod stats;
pub mod summary;
pub mod worktree_pair;
