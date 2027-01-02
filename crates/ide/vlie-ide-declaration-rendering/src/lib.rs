// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source and binary declaration rendering, attached library documents
//! and documentation, hover, library-aware destinations, and owned API
//! type presentation.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Unfinished documentation markup is read to its end and keeps its text. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::unfinished_markup_ends` |
//! | The searches for the end of markup read a comment a bounded number of times. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/documentation_markup_work_contract.rs::malformed_markup_is_read_a_bounded_number_of_times` |
//! | An archive's source file is read no further than the limit. | an error path that no source file can reach | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract.rs::an_endless_source_file_is_not_read` |
//! | Replacing a library source attachment refreshes the documentation. | incremental recomputation | REQ-8490 | `tests/crates/vlie-ide-tests/tests/it/view_library_signature_docs.rs::kotlin_facade_reads_source_file_and_attachment_changes` |
//! | A nested metadata alias has a location, target and deprecation annotation. | bytecode decoding | REQ-9920 | `tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs::a_nested_library_type_alias_has_a_location_and_target` |
//! | A match in a library source names the document that shows the matched file, or none. | a pure data structure or algorithm | REQ-9874 | `tests/crates/vlie-ide-tests/tests/it/view_library_sources.rs::a_search_names_the_document_that_shows_the_matched_file` |
//! | A cancelled request stops between the entries of an archive. | concurrency or cancellation | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract/source_scan.rs::a_cancelled_search_for_nested_classes_stops` |
//! | A rendered name is one its language can write, and leads back to its class. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract/names.rs::a_nested_class_named_by_a_keyword_is_rendered_and_located` |
//! | Owned types preserve source-language projections, function receivers and nullness. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::owned_types_keep_java_and_kotlin_spelling` |
//! | Declaration type requests refuse unavailable semantic data and stale offsets. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::declared_type_is_unavailable_until_semantic_analysis` |
//! | Only an exact documentation reference range yields a navigation destination. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/documentation_targets.rs::documentation_destinations_require_an_exact_reference_range` |
//! | Signature parameter ranges delimit whole UTF-8 parameter labels. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::callable_ranges_point_to_whole_utf8_parameters` |
//! | Parameter rendering preserves the language-specific name and vararg marker. | a pure data structure or algorithm | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::parameters_keep_source_order_names_and_vararg_markers` |
//! | Plain-text hover preserves content and block boundaries. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::plain_hover_preserves_content_and_block_boundaries` |
//! | Class source selection uses the first readable explicit attachment. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::attachment_selection_prefers_an_explicit_readable_archive` |
//! | Platform attachment lookup distinguishes flat and module source layouts. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::platform_sources_follow_jdk_archive_layout` |
//! | Source archives reject non-source entries and reuse the last read entry. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::source_entries_filter_non_source_files_and_reuse_the_last_read` |
//! | The chosen source document declares the correct class and supplies its range. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::source_document_selects_the_file_that_declares_the_class` |
//! | Source reads retain valid bytes and report read failures. | an error path that no source file can reach | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::source_read_preserves_valid_text_and_rejects_io_errors` |
//! | Ambiguous source overloads retain no parameter names. | a pure data structure or algorithm | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract.rs::a_source_overload_is_matched_by_its_parameter_types` |
//! | Facades locate each declaration at its unique source or rendered range. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_facade_contract.rs::every_facade_declaration_has_its_own_place_in_both_documents` |
//! | A stale library document has no symbols or destinations. | a pure data structure or algorithm | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::stale_library_documents_have_no_symbols_or_destinations` |
//! | Class, constructor, member and alias types follow the source declaration. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::declaration_types_follow_their_named_source_declarations` |
//! | Inferred Kotlin arrays distinguish JVM primitives and references. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::inferred_types_distinguish_primitive_arrays_from_reference_arrays` |
//! | Source callable signatures preserve parameter names, defaults and varargs. | a pure data structure or algorithm | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::source_member_rendering_reads_written_parameters_and_defaults` |
//! | Kotlin callable metadata supplies receiver, context, defaults and variadic flags. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::kotlin_metadata_signatures_preserve_callable_shape` |
//! | Kotlin property metadata has no value-parameter ranges. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::kotlin_metadata_properties_have_no_parameter_ranges` |
//! | Kotlin class modifiers reproduce their metadata flags. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::metadata_class_modifiers_follow_the_declared_kind` |
//! | Shared source archives only expose files that a library document actually shows. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::shared_source_archive_exposes_only_documents_that_show_each_file` |
//! | Library document declarations are ordered by text and each resolves back to its symbol. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_memo_positions.rs::declaration_symbols_follow_the_text` |
//! | A memo flush evicts source parameter name queries. | incremental recomputation | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_memo_positions.rs::a_memo_flush_evicts_source_parameter_names` |
//! | Source documentation remains distinct from absent library documentation. | a pure data structure or algorithm | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::library_documentation_rejects_source_and_nonmember_symbols` |
//! | Parameter lookup distinguishes a zero-parameter member from a missing declaration. | a pure data structure or algorithm | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract.rs::matching_parameter_names_distinguishes_empty_and_missing_slots` |
//! | Changing a classpath source view refreshes library documents, comments and parameters and survives database rebuild. | incremental recomputation | REQ-8490 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/mocked_library_queries.rs::changing_only_the_source_reader_invalidates_documents_and_memos` |
//! | A library class with no attached source retains its parameter-name slots and renders from bytecode. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/mocked_library_queries.rs::absence_of_source_keeps_member_slots_and_a_rendered_document` |
//! | Kotlin metadata and JVM descriptors identify each constructor, accessor and callable comment. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8490 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/mocked_library_queries.rs::kotlin_metadata_selects_constructor_overload_and_property_accessor_docs` |
//! | A class-file constructor has no return type, and its displayed declaration locates the same constructor. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8767 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs::a_library_constructor_shows_no_return_type` |
//! | A Java library constructor call returns the declared signature without a JVM void result. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8767 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs::a_java_library_constructor_use_shows_its_declared_signature` |
//! | Rendered documents include valid transitive member classes at their correct nesting. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_document_positions.rs::a_rendered_document_holds_classes_nested_at_any_depth` |
//! | Source archives pass over files that do not declare the requested class. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_document_positions.rs::a_source_file_that_declares_another_class_is_passed_over` |
//! | The ZIP adapter reads library source comments in a non-UTF-8 file. | an error path that no source file can reach | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_document_positions.rs::a_source_file_in_another_encoding_is_read` |
//! | A Java field in a compound declaration has its own source symbol and range. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_document_positions.rs::a_later_java_declarator_has_its_own_place` |
//! | Quoted HTML attributes cannot end or nest the surrounding element. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::quoted_html_attributes_do_not_finish_the_element` |
//! | KDoc hover links resolve the same complete references as document links. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/documentation_targets.rs::kotlin_hover_and_document_links_agree_on_complete_references` |
//! | Inferred member and top-level declaration types retain the qualified class name. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::kotlin_member_and_top_level_inferred_types_keep_their_qualified_name` |
//! | Inferred type projections, suspend receivers and nullability retain their arguments. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::inferred_projection_and_function_types_preserve_arguments` |
//! | Enum entries and unnamed companions identify their declaration types. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::enum_entries_and_unnamed_companions_have_their_declared_type` |
//! | Package and type-parameter declarations have no value type. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::type_parameter_and_package_symbols_have_no_declaration_value_type` |
//! | Inferred type parameters, Unit, Nothing, and Java void retain their language types. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::inferred_unit_never_and_type_parameters_keep_language_types` |
//! | Inferred Java intersection, wildcard capture, and nested arrays retain their owned type shape. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::inferred_java_intersection_capture_and_nested_array_types_are_owned` |
//! | Platform reference arrays retain unknown nullness in the owned type. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::flexible_java_reference_array_keeps_the_platform_nullness_in_owned_type` |
//! | Function types used as receivers retain required parentheses and nullability. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::a_function_type_used_as_an_owned_receiver_is_parenthesized` |
//! | Local and anonymous class members retain written and inferred declaration types. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/api_boundaries.rs::body_class_declaration_types_preserve_written_and_inferred_results` |
//! | Modular JDK source selection respects each class file's module prefix. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::modular_source_lookup_respects_the_class_files_module_prefix` |
//! | A class file cannot select a source by an archive-relative traversal path. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::source_file_metadata_cannot_supply_an_archive_relative_path` |
//! | One attachment retains the distinct class document paths of its binary views. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::source_archive_grouping_keeps_distinct_binary_views_of_one_attachment` |
//! | Source lookup handles empty and malformed archives and unreadable entries. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs::source_archives_handle_empty_malformed_and_unreadable_entries` |
//! | Metadata type aliases keep literal names, enclosing type arguments and parseable recovery. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_facade_contract.rs::metadata_type_aliases_share_source_type_spelling_and_recovery` |
//! | Numeric and named code entities decode only valid characters and code delimiters remain safe. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::code_elements_decode_entities_and_choose_safe_delimiters` |
//! | HTML list items and block-tag paragraphs retain text and ordering. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::html_sections_and_block_tags_preserve_their_content_and_order` |
//! | Java Markdown comments preserve HTML, fenced code and indentation. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::java_markdown_comment_preserves_html_and_code_examples` |
//! | Markdown block tags retain indented code blocks including an initial example. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::markdown_block_tags_keep_indented_examples` |
//! | Markdown escapes and unclosed fences preserve literal text. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::markdown_escapes_and_unclosed_fences_protect_code` |
//! | Indented fence markers are literal code and do not consume later tags. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::an_indented_fence_marker_is_literal_code_and_cannot_hide_following_tags` |
//! | A labeled KDoc reference links the label and preserves external and unresolved links. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/documentation_targets.rs::kotlin_labeled_hover_links_keep_the_author_label_and_external_links` |
//! | Metadata function receivers and substituted type parameters retain their shape and value parameter ranges. | bytecode decoding | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::metadata_signature_preserves_function_receivers_and_substituted_parameters` |
//! | Generated metadata signatures have parseable platform types and quoted type parameters. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::metadata_signatures_keep_platform_nullability_only_for_display` |
//! | A raw Kotlin class ID retains a literal dollar in source overload lookup. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract.rs::kotlin_metadata_matching_respects_literal_dollar_class_names` |
//! | Legal dollar identifiers in Java and Kotlin are rendered while metadata bridges and accessors are omitted. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract/names.rs::a_dollar_is_not_a_synthetic_member_flag` |
//! | A source facade signature retains explicit and inferred return types, including its type parameters. | a pure data structure or algorithm | REQ-8767 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::kotlin_facade_signatures_retain_written_and_inferred_return_types` |
//! | Body class callables expose their written parameters, defaults and results. | a pure data structure or algorithm | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::body_class_callables_expose_their_written_parameters_and_return_types` |
//! | A nonfinal Kotlin variadic parameter is a Java array parameter. | a pure data structure or algorithm | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::kotlin_nonfinal_vararg_is_not_a_java_variadic_parameter` |
//! | Kotlin override names preserve unnamed and unmatched argument slots. | a pure data structure or algorithm | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::kotlin_override_names_replace_only_named_argument_slots` |
//! | Flushing and restoring the rendering memo budget evicts and preserves source documentation entries. | incremental recomputation | REQ-8490 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_memo_positions.rs::rendering_memo_budget_flushes_and_restores_source_documentation` |
//! | Source documentation keeps empty comments distinct from missing or stale declarations. | incremental recomputation | REQ-8490 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_memo_positions.rs::documentation_memos_distinguish_empty_missing_and_outdated_declarations` |
//! | Preformatted HTML closing tags with whitespace preserve an entire indented example. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::html_preformatted_closing_tag_whitespace_keeps_indented_code_together` |
//! | Explicit Java type qualifiers distinguish overloaded parameters and array elements. | a pure data structure or algorithm | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract.rs::qualified_java_overloads_keep_distinct_source_parameter_names` |
//! | Kotlin context and qualified receiver overloads identify separate declaration positions. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract.rs::kotlin_context_and_qualified_receiver_overloads_have_distinct_positions` |
//! | Facade property matching includes both context and receiver types. | bytecode decoding | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_facade_contract.rs::facade_property_overloads_match_qualified_receivers_and_context_parameters` |
//! | Replacing a binary archive invalidates its old document URL, declaration positions, source names and documentation while retaining the source view. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/mocked_library_queries.rs::replacing_binary_archive_bytes_refreshes_source_members_and_destinations` |
//! | A source scan checks cancellation during the archive entry reads. | concurrency or cancellation | REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract/source_scan.rs::a_source_scan_cancels_after_reads_start_and_before_the_archive_is_exhausted` |
//! | Library signatures, comments, parameters and locations read the requesting compilation’s copy. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8490, REQ-8706, REQ-9874 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/mocked_library_queries.rs::compilation_views_render_their_own_binary_members_and_attached_sources` |
//! | Cancelled library documentation and parameter requests leave the workspace handle usable. | concurrency or cancellation | — | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_memo_positions.rs::cancelled_library_documentation_and_parameter_requests_leave_warm_memos_usable` |
//! | Library source documentation memos are evicted and restored with the budget. | incremental recomputation | REQ-8490 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_memo_positions.rs::library_source_documentation_memo_recomputes_after_flush_and_stays_after_restore` |
//! | Malformed and nested markup retain the prose, code and later block tags. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs::nested_and_reopened_code_markup_keeps_text_and_following_tags` |
//! | Kotlin hover preserves neighboring local declarations across an incomplete initializer. | a pure data structure or algorithm | REQ-8766 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs::kotlin_hover_recovers_neighboring_declarations_and_excludes_missing_bindings` |
//! | Deep callable metadata preserves nested variance, nullable receivers and parameter ranges. | bytecode decoding | REQ-8767 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs::deeply_nested_callable_metadata_preserves_projections_and_parameter_ranges` |
//! | Literal dollar class and member names retain generated and attached-source declarations and parameter slots. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8706 | `tests/crates/vlie-ide-declaration-rendering-tests/tests/it/mocked_library_queries.rs::literal_dollar_classes_render_and_match_attached_source_parameters` |

pub mod api_types;
pub mod documentation_targets;
pub mod hover;
pub mod library;
pub mod render;

use vlie_ide_symbol_queries::{document, expression_types, implementation, semantic, symbol};

pub(crate) mod structure {
    pub use vlie_ide_symbol_queries::structure::*;
}

pub(crate) mod moniker {
    pub use vlie_ide_symbol_queries::moniker::*;
}

pub(crate) mod navigation {
    pub use crate::library::destination;
    pub use vlie_ide_symbol_queries::navigation::*;
}

pub use hover::{HoverResult, LinkUri, hover, hover_linked, symbol_hover};
pub use vlie_ide_symbol_queries::navigation::Destination;

/// Size declaration documentation and library rendering memo capacities.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        hover::set_memo_capacity(db, cap);
        library::set_memo_capacity(db, cap);
    }
    if let Some(cap) = budget.capacity(512, 32) {
        library::set_parameter_memo_capacity(db, cap);
    }
}
