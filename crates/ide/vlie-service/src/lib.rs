// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The service layer (SPC-0220): Vlie's IDE features as protocol-agnostic
//! functions over the Salsa database.
//!
//! Every function takes a database snapshot and file and offset types the
//! core uses, and returns plain structs with byte ranges, never protocol
//! types (REQ-1225), so the LSP server, the MCP server and tests adapt the
//! same answers (REQ-1229). A function reads queries and never changes the
//! database (REQ-1230).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Schema completion and definition use the typed generated property and its source anchor. | pure data structure or algorithm | REQ-8491 | `tests/crates/vlie-service-tests/tests/it/dataframe.rs::dataframe_schema_column_completion_and_navigation` |
//! | Cursor recovery within a method agrees with a full placeholder parse. | a pure data structure or algorithm | REQ-8758 | `crates/ide/vlie-ide-completion/src/completion/cursor.rs::marker_splice_matches_whole_cursor_parse` |
//! | Folding preserves exact block, import and comment bounds in Java and Kotlin. | a pure data structure or algorithm | REQ-8802 | `crates/ide/vlie-ide-core/src/structure/folding.rs::folding_covers_bodies_imports_and_comments` |
//! | Java and Kotlin position targets round-trip CR, CRLF and Unicode scalar coordinates. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-service-tests/tests/it/target.rs::position_targets_follow_cr_and_unicode_boundaries` |
//! | A declaration is selected by its own name in the outline, never by a type or an annotation spelled the same. | a pure data structure or algorithm | REQ-8752 | `crates/ide/vlie-ide-core/src/structure.rs::a_declaration_is_selected_by_its_own_name` |
//! | No semantic token spans a declaration or overlaps another, in a malformed file too. | a pure data structure or algorithm | REQ-1382 | `semantic_tokens::tests::a_token_never_spans_a_declaration` |
//! | A picked color changes the values alone and keeps names, comments and layout. | a pure data structure or algorithm | REQ-9845 | `tests/crates/vlie-service-tests/tests/it/view_colors.rs::a_presentation_keeps_what_stands_between_the_arguments` |
//! | Declaration targets uniquely round-trip or list every match | a pure data structure or algorithm | REQ-0723, REQ-0724, REQ-0725 | `tests/crates/vlie-service-tests/tests/it/target.rs::java_targets_round_trip_and_disambiguate` |
//! | Kotlin top-level declarations resolve through package and facade names | a pure data structure or algorithm | REQ-0726 | `tests/crates/vlie-service-tests/tests/it/target.rs::kotlin_package_and_facade_targets_agree` |
//! | Duplicate qualified declarations have distinct file targets | a pure data structure or algorithm | REQ-0723, REQ-0724 | `tests/crates/vlie-service-tests/tests/it/target.rs::duplicate_qualified_names_have_independent_file_targets` |
//! | Fields and extension properties have independent targets | a pure data structure or algorithm | REQ-0723, REQ-0724 | `tests/crates/vlie-service-tests/tests/it/target.rs::library_field_and_record_accessor_targets_round_trip` |
//! | Library Kotlin package names and multi-file facades agree | a pure data structure or algorithm | REQ-0726 | `tests/crates/vlie-service-tests/tests/it/target.rs::kotlin_library_package_and_multifile_facade_targets_agree` |
//! | Records, escaped names, and extension properties resolve | a pure data structure or algorithm | REQ-0724, REQ-0725 | `tests/crates/vlie-service-tests/tests/it/target.rs::source_records_and_extension_properties_have_distinct_targets` |
//! | Library overload targets round-trip | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-service-tests/tests/it/target.rs::binary_library_targets_round_trip` |
//! | Unfinished documentation markup is read to its end and keeps its text. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-service-tests/tests/it/view_documentation.rs::unfinished_markup_ends` |
//! | The searches for the end of markup read a comment a bounded number of times. | a pure data structure or algorithm | REQ-8768 | `crates/ide/vlie-ide-view/src/hover/documentation/tests.rs::malformed_markup_is_read_a_bounded_number_of_times` |
//! | An archive's source file is read no further than the limit. | an error path that no source file can reach | REQ-9874 | `crates/ide/vlie-ide-view/src/library/tests.rs::an_endless_source_file_is_not_read` |
//! | Replacing a library source attachment refreshes the documentation. | incremental recomputation | REQ-8490 | `tests/crates/vlie-service-tests/tests/it/view_library_signature_docs.rs::kotlin_facade_reads_source_file_and_attachment_changes` |
//! | Merged diagnostics retain the winning view's fixes. | a pure data structure or algorithm | REQ-3200 | `diagnostics::tests::merging_preserves_the_most_severe_views_payload` |
//! | The severity floor applies after rule and origin resolution. | configuration, project-model or command-line parsing | REQ-3200 | `diagnostics::tests::reporting_applies_the_floor_after_the_override` |
//! | Ordering an import block never drops code or a comment, nor hands a comment to another import. | a pure data structure or algorithm | REQ-9931 | `tests/crates/vlie-service-tests/tests/it/edit_imports.rs::a_comment_after_the_last_import_stops_organize` |
//! | An import that moves takes the comment on its line along. | a pure data structure or algorithm | REQ-1442 | `tests/crates/vlie-service-tests/tests/it/edit_imports.rs::a_repathed_import_takes_its_comment_along` |
//! | An added import leaves each comment of the block with its import. | a pure data structure or algorithm | REQ-9934 | `tests/crates/vlie-service-tests/tests/it/edit_import_comments.rs::an_added_import_leaves_each_comment_with_its_import` |
//! | A batch keeps or adds the import that each of its edits needs. | a pure data structure or algorithm | REQ-9802 | `crates/ide/vlie-ide-quick-fixes/src/fixes/batch_import_tests.rs::a_batch_keeps_the_import_that_one_of_its_edits_needs` |
//! | A partial report is never retained, so the next request computes it again. | an error path that no source file can reach | REQ-1228 | `diagnostics::cache::tests::partial_report_is_not_cached_and_evicts_prior_entry` |
//! | Every registered fix provider has a harness fixture in each language it serves. | a pure data structure or algorithm | REQ-9802 | `crates/ide/vlie-ide-quick-fixes/src/fixes/harness.rs::every_registered_provider_has_its_fixtures` |
//! | A diagnostic’s range and the written ranges follow every edit of a file. | a pure data structure or algorithm | REQ-9806 | `crates/ide/vlie-ide-quick-fixes/src/fixes/correspond.rs::a_range_moves_with_the_edits_around_and_inside_it` |
//! | A diagnostic that only touches an edit does not stand at it. | a pure data structure or algorithm | REQ-9410 | `crates/ide/vlie-ide-quick-fixes/src/fixes/correspond.rs::a_neighbor_does_not_stand_at_the_edited_position` |
//! | A finding an edit moves to another site is new, though their count stays. | a pure data structure or algorithm | REQ-9802 | `crates/ide/vlie-ide-quick-fixes/src/fixes/correspond.rs::exchanged_sites_are_new_across_edits_and_within_one` |
//! | Matching the findings of an edited file reads each edit a bounded number of times. | a pure data structure or algorithm | REQ-9802 | `crates/ide/vlie-ide-quick-fixes/src/fixes/correspond.rs::matching_findings_reads_each_edit_a_bounded_number_of_times` |
//! | A fix that repairs one parse error and makes another fails the harness. | an error path that no source file can reach | REQ-9802 | `crates/ide/vlie-ide-quick-fixes/src/fixes/harness.rs::a_fix_that_exchanges_parse_errors_fails` |
//! | A fix that introduces a feature-gated error fails the harness. | an error path that no source file can reach | REQ-9802 | `crates/ide/vlie-ide-quick-fixes/src/fixes/harness.rs::a_fix_that_introduces_a_feature_gated_error_fails` |
//! | A fix that leaves its diagnostic fails the harness. | an error path that no source file can reach | REQ-9806 | `crates/ide/vlie-ide-quick-fixes/src/fixes/harness.rs::a_fix_that_leaves_its_diagnostic_fails` |
//! | A component's fingerprint changes with exactly the nodes it reaches, in one pass with no sort. | a pure data structure or algorithm | REQ-8305 | `crates/ide/vlie-ide-core/src/dependencies/graph.rs::a_fingerprint_follows_exactly_what_a_node_reaches` |
//! | Extension content and activation changes invalidate usage fingerprints. | incremental recomputation | REQ-8305 | `crates/ide/vlie-ide-core/src/declarations.rs::an_extension_changes_the_fingerprint` |
//! | Types named by extensions or their configuration invalidate all dependent usage fingerprints. | incremental recomputation | REQ-8305 | `crates/ide/vlie-ide-core/src/declarations.rs::extension_named_declarations_are_implicit_dependencies` |
//! | The per-declaration hashes change exactly when the file's hash does, and name what changed. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/declarations/each/tests.rs::an_edit_changes_the_hashes_of_what_it_declares` |
//! | Declarations are listed in source order, so moving one changes the list as it changes the file's hash. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/declarations/each/tests.rs::declarations_are_listed_in_source_order` |
//! | The idle flush of the memo budget evicts the per-declaration hashes. | incremental recomputation | — | `crates/ide/vlie-ide-core/src/declarations/each/tests.rs::a_memo_flush_evicts_the_hashes` |
//! | An import counts for the declarations that spell the name it binds. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/declarations/each/tests.rs::an_import_counts_for_the_declarations_that_use_it` |
//! | The body that lowers a call is found at the call's node, without lowering the file's other bodies. | a pure data structure or algorithm | REQ-1366 | `crates/ide/vlie-ide-core/src/cursor_scope/owners.rs::the_body_of_every_call_is_found_at_its_node` |
//! | A file's declaration ranges are read again after an edit of the file and kept after one of another file. | incremental recomputation | REQ-9422 | `crates/ide/vlie-ide-core/src/cursor_scope/owners.rs::an_edit_of_the_file_moves_its_owner_ranges` |
//! | A private member of a class in a body is visible in the top-level class around it in Java, and in the class alone in Kotlin. | a pure data structure or algorithm | REQ-2527 | `tests/crates/vlie-service-tests/tests/core/access_tests.rs::a_private_member_of_a_body_class_is_visible_where_its_language_says` |
//! | A body edit keeps a file's per-declaration hashes and a signature edit replaces them. | incremental recomputation | REQ-0734 | `crates/ide/vlie-ide-core/src/declarations/each/tests.rs::an_edit_in_one_database_hashes_the_new_text` |
//! | A caller depends on a changed signature, and no file on a changed block body. | incremental recomputation | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents.rs::a_caller_depends_on_a_signature_and_not_on_a_body` |
//! | A changed declaration is found by every name another file can spell it by. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/spellings.rs::a_declaration_is_found_by_each_of_its_spellings` |
//! | Name widening reaches transitive workspace subtypes. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_follows_subtypes` |
//! | SAM parameter widening reaches lambda callers through JVM spellings. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_follows_functional_interface_parameters` |
//! | Projected setters inherit functional-interface parameter bounds from their class. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_follows_generic_projected_setter_parameters` |
//! | Projected JVM setters reach lambda callers through their parameter types. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_follows_projected_setter_parameters` |
//! | Deleting a SAM reaches callers through Kotlin aliases. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_follows_deleted_interfaces_through_aliases` |
//! | Delegated properties propagate inferred types through convention names. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_follows_delegated_inferred_types` |
//! | Inferred Kotlin declarations propagate through the name worklist. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_follows_inferred_types` |
//! | SAM parameter and inferred-type routes compose. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_composes_parameter_and_inferred_routes` |
//! | Cyclic hierarchies and mutually inferred declarations reach a fixed point. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_terminates_on_cycles` |
//! | A changed declaration that syntax reaches without a word asks for the whole workspace. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents.rs::a_declaration_reached_by_syntax_takes_the_whole_workspace` |
//! | A deep supertype chain uses no stack, and a coverage question about it ends early. | a pure data structure or algorithm | REQ-9889 | `crates/ide/vlie-ide-core/src/dependencies/graph.rs::a_deep_chain_uses_no_stack_and_no_unbounded_walk` |
//! | A restart resolves again only the usage lists a change can reach, and answers as a cold start. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::every_change_answers_as_a_cold_start` |
//! | An overload a class file declares over workspace types follows their hierarchy. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::an_overload_over_types_only_a_library_names_follows_them` |
//! | A module-only reassignment makes the lists it changes stale. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::moving_a_file_to_another_module_reaches_its_users` |
//! | In one database, a remote declaration edit reaches a two-level subtype, and a body edit no other file. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::an_edit_in_one_database_answers_as_a_cold_start` |
//! | Validating a workspace's stored usage lists stays within its time budget. | incremental recomputation | REQ-8305 | `tests/scale.rs::stored_usages_are_validated_without_a_walk_per_file` |
//! | A type with an implicit workspace supertype is its subtype, cold and warm. | incremental recomputation | REQ-9850 | `tests/crates/vlie-service-tests/tests/core/hierarchy_tests.rs::an_implicit_supertype_in_the_workspace_has_its_subtypes` |
//! | JVM-signature usage keys distinguish overloads and match across library copies. | a pure data structure or algorithm | REQ-9920 | `crates/ide/vlie-ide-core/src/symbol.rs::library_usage_keys_distinguish_jvm_and_metadata_overloads` |
//! | A source alias has a serialized identity that selects its declaration. | a pure data structure or algorithm | REQ-9920 | `crates/ide/vlie-ide-core/src/symbol.rs::a_type_alias_symbol_id_selects_the_alias` |
//! | A method overrides a generic one by its erasure alone, and a Java box by a Kotlin primitive. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `tests/crates/vlie-service-tests/tests/core/implementation_tests.rs::a_generic_method_is_overridden_by_its_erasure_alone` |
//! | A method overrides by the erased parameter types of a raw supertype. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `crates/ide/vlie-ide-core/src/implementation/signature_tests.rs::a_raw_supertype_gives_the_erasure_of_the_parameter` |
//! | A method overrides by the type arguments that its class gives the supertype. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `crates/ide/vlie-ide-core/src/implementation/signature_tests.rs::a_type_variable_argument_is_compared_by_its_identity_and_its_bound` |
//! | A Java method implements a `suspend` function by its continuation. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `crates/ide/vlie-ide-core/src/implementation/compiled_parameter_tests.rs::a_java_method_implements_a_suspend_function` |
//! | Context parameters come before the others in the signature that a method implements. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `crates/ide/vlie-ide-core/src/implementation/compiled_parameter_tests.rs::context_parameters_come_before_the_others` |
//! | The body of an enum constant implements its enum and the interfaces of that. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `tests/crates/vlie-service-tests/tests/core/implementation_tests.rs::an_enum_constant_body_implements_its_enum` |
//! | An alias use retains the expanded class for hierarchy, implementation and monikers. | a pure data structure or algorithm | REQ-8608, REQ-9852 | `tests/crates/vlie-service-tests/tests/core/navigation_tests.rs::alias_uses_keep_the_expanded_class_editor_requests` |
//! | A shared source alias has one declaration in refining views. | a pure data structure or algorithm | REQ-9920 | `multiplatform_tests::a_type_alias_has_one_identity_in_refining_views` |
//! | A nested metadata alias has a location, target and deprecation annotation. | bytecode decoding | REQ-9920 | `crates/ide/vlie-ide-view/src/library/tests.rs::a_nested_library_type_alias_has_a_location_and_target` |
//! | An item of a changed parameter or argument list keeps its comments, and the list its lines. | a pure data structure or algorithm | REQ-1442 | `crates/ide/vlie-ide-change-signature/src/signature/list_text.rs::items_keep_their_comments_and_the_list_its_lines` |
//! | Transaction target reservation unifies Windows verbatim, ordinary, and drive-case spellings while keeping relative paths distinct. | a pure data structure or algorithm | REQ-9919 | `crates/ide/vlie-ide-edit/src/transaction/targets.rs::validate_targets_handles_windows_verbatim_moves_and_cross_spelling_collisions` |
//! | A transaction with two entries for one file is refused. | a pure data structure or algorithm | REQ-9919 | `tests/crates/vlie-service-tests/tests/it/edit_transactions.rs::two_entries_of_one_file_are_refused` |
//! | An override stub writes the inherited signature as the overriding class and its language read it. | a pure data structure or algorithm | REQ-8774 | `tests/crates/vlie-service-tests/tests/core/member_stub_tests.rs::a_method_type_parameter_does_not_capture_a_type_argument` |
//! | A file move is refused where Java code could no longer name the class. | a pure data structure or algorithm | REQ-9866 | `tests/crates/vlie-service-tests/tests/it/rename_file_moves.rs::a_move_that_hides_a_java_type_in_the_default_package_is_refused` |
//! | A file move is refused where a declaration that comes into reach changes what code means. | a pure data structure or algorithm | REQ-9866 | `tests/crates/vlie-service-tests/tests/it/rename_file_moves/joined_tests.rs::a_move_that_forms_an_override_is_refused` |
//! | A file move looks up each destination once however many files move. | a pure data structure or algorithm | REQ-9866 | `tests/crates/vlie-service-tests/tests/it/rename_file_moves/joined_tests.rs::a_cycle_of_moves_reads_each_move_once` |
//! | A file move is refused where Java code would lose access to a declaration. | a pure data structure or algorithm | REQ-9866 | `tests/crates/vlie-service-tests/tests/it/rename_file_moves/effects_tests.rs::a_move_that_ends_package_access_is_refused` |
//! | Idle memo flushes evict per-file usages and confirmed reference queries. | incremental recomputation | REQ-8305 | `tests/crates/vlie-service-tests/tests/core/usages_tests.rs::memo_flush_evicts_file_usages_and_confirmed_references` |
//! | Camel-case matching runs linearly on long repeated humps and folds expanding Unicode humps consistently. | a pure data structure or algorithm | REQ-1344 | `crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs::camel_case_handles_adversarial_humps_without_backtracking` |
//! | Shared source-set files appear once across multi-compilation workspace symbol queries. | a pure data structure or algorithm | REQ-8600 | `crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs::shared_file_across_compilations_appears_once_in_workspace_symbols` |
//! | Declaration-part ranges align Java field declarators, enum constants and record components. | a pure data structure or algorithm | REQ-0724 | `crates/ide/vlie-ide-core/src/declaration_parts.rs::java_declarator_and_record_component_parts_align_with_declaration_nodes` |
//! | Kotlin header property and parameter annotations retain distinct declaration-part roles. | a pure data structure or algorithm | REQ-0724 | `crates/ide/vlie-ide-core/src/declaration_parts.rs::declaration_part_splits_kotlin_class_parameter_annotation_roles` |
//! | Kotlin JVM monikers expand typealiases, arrays, named function types, and high-arity FunctionN descriptors. | a pure data structure or algorithm | REQ-9852 | `crates/ide/vlie-ide-core/src/moniker.rs::kotlin_arrays_typealiases_and_function_arity_match_jvm_descriptors` |
//! | A `suspend` function and one with context parameters have the moniker of their class file. | bytecode decoding | REQ-9852 | `crates/ide/vlie-ide-core/src/moniker/compiled_tests.rs::a_member_function_has_the_moniker_of_its_class_file` |
//! | Generic `kotlin.Array<T>` overrides match substituted element erasures. | a pure data structure or algorithm | REQ-8608 | `tests/crates/vlie-service-tests/tests/core/implementation_tests.rs::kotlin_overrides_match_substituted_generic_array_parameters` |
//! | Type definition resolves multidimensional arrays, top-level/inferred Kotlin declarations, and body-class fields without enclosing-expression shadowing. | a pure data structure or algorithm | REQ-8607 | `tests/crates/vlie-service-tests/tests/core/implementation_tests.rs::type_definition_handles_multidimensional_arrays_and_top_level_kotlin` |
//! | Default-package library targets emit no leading slash and library-index fallback filters workspace duplicates deterministically. | a pure data structure or algorithm | REQ-0723, REQ-0724 | `tests/crates/vlie-service-tests/tests/it/target.rs::default_package_target_has_no_leading_slash_form` |
//! | A match in a library source names the document that shows the matched file, or none. | a pure data structure or algorithm | REQ-9874 | `crates/ide/vlie-ide-view/src/library/source_tests.rs::a_search_names_the_document_that_shows_the_matched_file` |
//! | A cancelled request stops between the entries of an archive. | concurrency or cancellation | REQ-9874 | `crates/ide/vlie-ide-view/src/library/source_tests.rs::a_cancelled_search_for_nested_classes_stops` |
//! | A rendered name is one its language can write, and leads back to its class. | bytecode decoding | REQ-9874 | `crates/ide/vlie-ide-view/src/library/name_tests.rs::a_nested_class_named_by_a_keyword_is_rendered_and_located` |
//! | Library source text search preserves release suffixes across shared source archives with disjoint class views. | a pure data structure or algorithm | REQ-8609 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::shared_source_zip_with_disjoint_classpath_views_preserves_both_prefixes` |
//! | Outer SAM type-parameter widening respects lexical shadowing and chained enclosing bounds. | a pure data structure or algorithm | REQ-0734 | `crates/ide/vlie-ide-core/src/dependents/tests/widening.rs::widening_respects_shadowed_and_chained_enclosing_sam_bounds` |
//! | Typealias usage freshness resolves alias targets in the declaring scope rather than the using file's imports. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::type_alias_dependency_resolves_in_declaring_scope_not_using_scope` |
//! | Kotlin generic extension-property rename conflicts compare erased receiver bounds. | a pure data structure or algorithm | REQ-1452 | `tests/crates/vlie-service-tests/tests/it/rename_kotlin_spelling.rs::kotlin_generic_extension_property_conflicts_by_erased_receiver` |
//! | A rename refuses a name under which a member would override, implement or hide one of a related class. | a pure data structure or algorithm | REQ-1452 | `tests/crates/vlie-service-tests/tests/it/rename_public.rs::a_method_takes_no_name_it_would_override_by` |
//! | An import that names a static through a subclass is a use of it and is renamed with it. | a pure data structure or algorithm | REQ-1455 | `tests/crates/vlie-service-tests/tests/it/rename_public.rs::an_inherited_static_renames_with_the_imports_of_a_subclass` |
//! | A renamed Java field may hide another field only where no use changes its meaning. | a pure data structure or algorithm | REQ-1452 | `tests/crates/vlie-service-tests/tests/it/rename_public.rs::a_field_hides_an_inherited_one_only_where_no_use_changes` |
//! | Rename validates primary identifiers before accessor checks, supports Windows path separators, and handles nested scope shadowing. | a pure data structure or algorithm | REQ-1440, REQ-1452 | `tests/crates/vlie-service-tests/tests/it/rename_public.rs::invalid_name_rejected_before_accessor_override_check` |
//! | Private, internal, nested, and friend Kotlin typealiases narrow reference candidates and keep deterministic reference and usage tie ordering. | a pure data structure or algorithm | REQ-1335 | `tests/crates/vlie-service-tests/tests/core/references_tests.rs::nested_and_friend_type_alias_visibility_narrows_candidates` |
//! | Expect/actual and definition navigation deduplicate shared targets while preserving order. | a pure data structure or algorithm | REQ-8608, REQ-9834 | `multiplatform_tests::expect_actual_navigation_deduplicates_shared_source_set_views` |

#[cfg(test)]
use vlie_test_support as _;

pub mod diagnostics;
pub mod semantic_tokens;

pub use vlie_ide_completion::completion;
pub use vlie_ide_core::{
    access, api_types, callables, cursor_scope, declaration_parts, declarations, dependencies,
    dependents, document, expression_types, portable, range_tree, references, scope, semantic,
    spelling, symbol, usages,
};
pub use vlie_ide_edit::{
    add_override, formatting, importable, imports, member_stub, on_type, replace_text, transaction,
};
pub use vlie_ide_quick_fixes::fixes;

/// Refactoring entry points across the separately owned transformations.
pub mod refactor {
    pub use vlie_ide_extract_local::refactor::{ExtractLocal, extract, selection};
    pub use vlie_ide_parameter_edits::change_signature;
    pub use vlie_ide_edit::types;
    pub use vlie_ide_change_signature::refactor_signature as signature;

    pub use change_signature::{
        MoveDirection, MoveParameter, Refusal, RemoveParameter, add_default_parameter,
    };
    pub use signature::{
        ChangeSignature, ChangeSignatureOptions, change_signature as change_method_signature,
    };
}
pub use vlie_ide_rename::{file_moves, rename};
pub use vlie_ide_view::{
    colors, hover, inlay_hints, inline_values, lenses, library, render, target,
};
pub use vlie_ide_signature as signature;
pub use vlie_ide_symbol_search::workspace_symbols;
pub use vlie_ide_text_search::text_search;

/// Implementation and type-definition resolution.
pub mod implementation {
    pub use vlie_ide_core::implementation::*;
    pub use vlie_ide_view::navigation_ext::type_definition;
}

/// File structure, outline, folding, selection, highlights, and documentation links.
pub mod structure {
    pub use vlie_ide_core::structure::*;
    pub use vlie_ide_view::structure_links::{
        LinkTarget, document_link_destination, document_links, resolve_reference,
    };
}

/// Go-to-definition, destinations, and symbol lookup across workspace and
/// library documents.
pub mod navigation {
    pub use vlie_ide_core::navigation::*;
    pub use vlie_ide_view::navigation_ext::{definition, destination, destination_in};
}

/// Declaration, type hierarchy, and call hierarchy.
pub mod hierarchy {
    pub use vlie_ide_core::hierarchy::*;
    pub use vlie_ide_view::navigation_ext::{
        Call, callable_item, callable_item_in, declaration, incoming_calls, incoming_calls_in,
        outgoing_calls, type_item,
    };
}

/// LSIF/JVM symbol monikers across workspace and library documents.
pub mod moniker {
    pub use vlie_ide_core::moniker::*;
    pub use vlie_ide_view::navigation_ext::library_moniker;
}

/// Every per-file index the workspace store holds (ADR-0452), which `vlie
/// check` and the language server both load on start and write back, so a
/// warm start of either reads what the other wrote.
pub fn workspace_indexes() -> [&'static dyn vlie_item_tree::persist::StoredIndex; 8] {
    let [a, b, c, d, e, f, g] = content_indexes();
    [
        a,
        b,
        c,
        d,
        e,
        f,
        g,
        vlie_item_tree::persist::erased::<usages::UsageIndex>(),
    ]
}

/// Size every IDE crate's memo capacities for `budget`, as
/// `vlie_analysis::set_memo_capacity` sizes the analysis crates'.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    vlie_ide_core::set_memo_capacity(db, budget);
    vlie_ide_view::set_memo_capacity(db, budget);
    if let Some(cap) = budget.capacity(32, 2) {
        workspace_symbols::set_memo_capacity(db, cap);
    }
}

/// The per-file indexes that depend on no other file, which any
/// front end that has parsed the workspace writes cheaply. The language
/// server collects semantic usage lists for open files separately.
pub fn content_indexes() -> [&'static dyn vlie_item_tree::persist::StoredIndex; 7] {
    [
        vlie_item_tree::persist::erased::<vlie_item_tree::persist::ItemTreeIndex>(),
        vlie_item_tree::persist::erased::<vlie_item_tree::persist::TypeIndexPersist>(),
        vlie_item_tree::persist::erased::<vlie_source_index::word_filter::WordFilterIndex>(),
        vlie_item_tree::persist::erased::<text_search::TrigramIndex>(),
        vlie_item_tree::persist::erased::<workspace_symbols::OutlineIndex>(),
        vlie_item_tree::persist::erased::<declarations::DeclarationHashIndex>(),
        vlie_item_tree::persist::erased::<vlie_source_index::subtype_edges::SubtypeEdgesIndex>(),
    ]
}

pub use api_types::{declaration_type, type_at_offset, type_text};
pub use completion::{
    CompletionItem, CompletionKind, Completions, InlineSuggestion, OverrideInsertion,
    inline_suggestion, override_insertion,
};
pub use declaration_parts::{Part, PartKind, declaration_part, part_at};
pub use declarations::{DeclarationHash, file_declaration_hash};
pub use dependents::{ChangedFile, Dependents, WholeWorkspaceReason, dependent_files};
pub use formatting::{FormatOptions, IndentStyle, format, format_range};
pub use hierarchy::{
    Call, HierarchyItem, anonymous_at, body_class_at, callable_item, callables_at, declaration,
    incoming_calls, outgoing_calls, subtypes, supertypes, type_at, type_item,
};
pub use hover::{HoverResult, LinkUri, hover_linked, symbol_hover};
pub use implementation::{implementation, implementations, overriders, type_definition};
pub use imports::import_transaction;
pub use member_stub::MemberStub;
pub use moniker::{MONIKER_SCHEME, Moniker, MonikerKind, MonikerUnique, moniker};
pub use navigation::{
    Destination, NavTarget, definition, destination, name_at, symbol_at, symbols_at,
};
pub use references::{
    FileReferences, Reference, ReferenceKind, file_references, find_references,
    find_references_by_file_in,
};
pub use rename::{RenameError, prepare_rename};
pub use scope::SearchScope;
pub use semantic_tokens::{
    SemanticToken, TOKEN_MODIFIERS, TOKEN_TYPES, TokenType, semantic_tokens,
};
pub use signature::{Signature, SignatureHelp, signature_help};
pub use structure::{
    FoldKind, FoldingRange, LinkTarget, Symbol, SymbolKind, document_links, document_symbols,
    folding_ranges, highlights, linked_label_ranges, selection_ranges,
};
pub use text_search::{TextMatch, TextSearch, TextSearchError, text_search};
/// The symbol a name declares or names, which the request families start
/// from.
pub use vlie_hir_queries::DefKind;
pub use vlie_source_index::word_filter::{WordFilter, file_word_filter, may_spell};
pub use workspace_symbols::{
    FileSymbol, FileSymbols, FoundSymbol, LibrarySymbol, SymbolMatches, all_symbol_matches,
    file_symbols, symbol_matches, workspace_symbols,
};

#[cfg(test)]
mod multiplatform_tests;
#[cfg(test)]
mod tests {
    use parking_lot::Mutex;
    use std::sync::Arc;

    use rowan::{TextRange, TextSize};
    use vlie_salsa::{AvailabilityLevel, TestDb};

    use super::*;

    /// REQ-1227: below `FullSemantic` an entry point that needs inference,
    /// called directly as any front end calls it, answers its empty value
    /// and runs no inference, in Java and Kotlin; at `FullSemantic` the
    /// same calls answer.
    #[test]
    fn semantic_entry_points_answer_empty_before_full_semantics() {
        let java =
            "class B {}\nclass A { void f() { var b = new B(); b.hashCode(); g(); } void g() {} }";
        let kotlin = "class B\nclass A { fun f() { val b = B(); b.hashCode(); g() }\n fun g() {} }";
        for (text, kotlin_file) in [(java, false), (kotlin, true)] {
            let logs = Arc::new(Mutex::new(None));
            let mut db = TestDb::with_logs_at(logs.clone(), AvailabilityLevel::FullyParsed);
            let (file, _) = if kotlin_file {
                db.add_kotlin(text)
            } else {
                db.add_java(text)
            };
            db.seal_workspace();
            let at = |needle: &str, nth: usize| {
                TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
            };
            let all = TextRange::up_to(TextSize::of(text));
            *logs.lock() = Some(Vec::new());
            let answers = |db: &TestDb| {
                let g = symbol_at(db.db(), file, at("g()", 1)).expect("a declaration resolves");
                let f = symbol_at(db.db(), file, at("f()", 0)).expect("a declaration resolves");
                (
                    type_definition(db.db(), file, at("b.", 0)).len(),
                    inlay_hints::inlay_hints(db.db(), file, all, Default::default()).len(),
                    find_references(db.db(), &g, true).len(),
                    lenses::code_lenses(db.db(), file).len(),
                    hierarchy::outgoing_calls(db.db(), &f).len(),
                    rename(db.db(), file, at("g()", 1), "h").is_ok(),
                )
            };
            assert_eq!(answers(&db), (0, 0, 0, 0, 0, false), "{text}");
            let queries = logs.lock().take().unwrap().join("\n");
            assert!(!queries.contains("inference("), "{text}:\n{queries}");
            db.set_availability(AvailabilityLevel::FullSemantic);
            let (types, _, references, _, calls, renamed) = answers(&db);
            assert!(
                types > 0 && references == 2 && calls > 0 && renamed,
                "{text}"
            );
        }
    }
}
