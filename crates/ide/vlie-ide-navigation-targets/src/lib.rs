// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-document definition, declaration and hierarchy targets, call
//! hierarchy, document links, and target parsing.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Java and Kotlin position targets round-trip CR, CRLF and Unicode scalar coordinates. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/target.rs::position_targets_follow_cr_and_unicode_boundaries` |
//! | Declaration targets uniquely round-trip or list every match | a pure data structure or algorithm | REQ-0723, REQ-0724, REQ-0725 | `tests/crates/vlie-ide-navigation-targets-tests/src/target.rs::java_targets_round_trip_and_disambiguate` |
//! | Kotlin top-level declarations resolve through package and facade names | a pure data structure or algorithm | REQ-0726 | `tests/crates/vlie-ide-navigation-targets-tests/src/target.rs::kotlin_package_and_facade_targets_agree` |
//! | Duplicate qualified declarations have distinct file targets | a pure data structure or algorithm | REQ-0723, REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/target.rs::duplicate_qualified_names_have_independent_file_targets` |
//! | Fields and extension properties have independent targets | a pure data structure or algorithm | REQ-0723, REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/target.rs::library_field_and_record_accessor_targets_round_trip` |
//! | Library Kotlin package names and multi-file facades agree | a pure data structure or algorithm | REQ-0726 | `tests/crates/vlie-ide-navigation-targets-tests/src/target.rs::kotlin_library_package_and_multifile_facade_targets_agree` |
//! | Records, escaped names, and extension properties resolve | a pure data structure or algorithm | REQ-0724, REQ-0725 | `tests/crates/vlie-ide-navigation-targets-tests/src/target.rs::source_records_and_extension_properties_have_distinct_targets` |
//! | Library overload targets round-trip | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/target.rs::binary_library_targets_round_trip` |
//! | Type definition resolves multidimensional arrays, top-level/inferred Kotlin declarations, and body-class fields without enclosing-expression shadowing. | a pure data structure or algorithm | REQ-8607 | `tests/crates/vlie-ide-navigation-targets-tests/src/type_definition.rs::type_definition_handles_multidimensional_arrays_and_top_level_kotlin` |
//! | Default-package library targets emit no leading slash and library-index fallback filters workspace duplicates deterministically. | a pure data structure or algorithm | REQ-0723, REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/target.rs::default_package_target_has_no_leading_slash_form` |
//! | Expect/actual and definition navigation deduplicate shared targets while preserving order. | a pure data structure or algorithm | REQ-8608, REQ-9834 | `tests/crates/vlie-ide-tests/tests/it/multiplatform_contract.rs::expect_actual_navigation_deduplicates_shared_source_set_views` |
//! | Malformed targets are distinguishable from missing declarations. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs::malformed_positions_are_distinct_from_absent_declarations` |
//! | Position targets count scalars and reject line terminators. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs::positions_count_scalars_and_reject_line_terminators` |
//! | Calls are grouped by caller and callee with ordered ranges. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs::hierarchy_groups_calls_by_their_caller_and_callee` |
//! | Hierarchy items and type definition share a declaration target. | a pure data structure or algorithm | REQ-8607 | `tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs::type_items_and_type_definition_share_the_declaration_target` |
//! | Documentation links and URLs have separate ranges. | a pure data structure or algorithm | REQ-9842, REQ-9843 | `tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs::documentation_and_url_links_have_distinct_ranges` |
//! | Kotlin type aliases preserve their identity through position and name targets. | a pure data structure or algorithm | REQ-0724, REQ-0726 | `tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs::kotlin_type_alias_targets_keep_alias_identity_and_disambiguate_by_file` |
//! | Rooted ambiguities identify each candidate by a resolvable relative target. | a pure data structure or algorithm | REQ-0725 | `tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs::rooted_ambiguous_targets_return_independent_relative_spellings` |
//! | File-qualified overloads validate and normalize signatures consistently with global names. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs::file_qualified_overloads_accept_the_same_signature_grammar_as_global_targets` |
//! | Absolute logical Windows target paths preserve their spelling on every host. | a pure data structure or algorithm | REQ-0725 | `tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs::absolute_logical_windows_targets_are_independent_of_the_host_platform` |
//! | Definitions and declarations track a renamed header. | incremental recomputation | REQ-8608, REQ-9834 | `tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs::unresolved_definition_does_not_create_destinations_and_refreshes_after_a_header_edit` |
//! | Unknown library documents have no moniker. | an error path that no source file can reach | REQ-9852 | `tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs::unavailable_or_unknown_library_documents_have_no_moniker` |
//! | Library document links report URLs without source declaration targets. | a pure data structure or algorithm | REQ-9842, REQ-9843 | `tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs::library_document_links_are_eager_urls_without_unresolvable_documentation_targets` |
//! | Hierarchy calls follow availability and caller text changes. | incremental recomputation | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs::hierarchy_is_gated_on_full_semantics_and_refreshes_ranges_after_caller_edits` |
//! | Document links unwind when a request is cancelled. | incremental recomputation | REQ-9842 | `tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs::navigation_observes_cancellation_at_the_public_request_boundary` |
//! | Calls inside local or anonymous methods have their own transient hierarchy item and caller. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::local_and_anonymous_method_calls_belong_to_their_own_caller` |
//! | Local Java constructors and field initializers have separate callers and navigable declaration selections. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::local_java_constructors_and_field_initializers_get_distinct_hierarchy_items` |
//! | A local Kotlin property accessor calls from its property, with the property's source selection. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::kotlin_local_property_accessors_are_callers_and_keep_the_property_selection` |
//! | Calls within lambda arguments remain calls of their enclosing callable. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::lambda_and_argument_calls_still_belong_to_the_enclosing_callable` |
//! | Local initializers have their own caller; Kotlin primary constructors without a keyword share the class-name selection. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::local_class_initialization_has_its_own_caller_and_default_constructor_selection` |
//! | Library hierarchy targets and monikers retain the same archive declaration. | a pure data structure or algorithm | REQ-9852 | `tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs::library_hierarchy_items_and_monikers_resolve_to_the_archive_declaration` |
//! | A library symbol-index entry enumerates each overload once, with independently resolving names. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs::library_indexed_declarations_enumerate_each_overload_and_skip_unknown_symbols` |
//! | Each variable of a Java multi-field declaration owns only calls in its own initializer. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::java_multi_field_initializers_are_attributed_to_each_declarator` |
//! | An explicit local Kotlin secondary constructor retains its written keyword selection distinct from the primary constructor. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::explicit_kotlin_local_secondary_constructor_keeps_its_own_selection` |
//! | Synthesized local record accessors use their component's exact selection and a distinct transient method kind. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::synthesized_local_record_accessor_round_trips_at_its_component_selection` |
//! | Named Kotlin local functions own their calls and use content-relative binding selections; function-valued variables stay bindings. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::local_kotlin_functions_own_calls_and_round_trip_their_binding_identity` |
//! | Local enum constant arguments and anonymous subclass methods have independently selected callers. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::local_enum_constant_arguments_and_anonymous_method_bodies_have_distinct_callers` |
//! | Replacing a binary archive refreshes overloads, destinations, and hierarchy identity and rejects stale archive selections. | incremental recomputation | REQ-0724, REQ-9847, REQ-9852 | `tests/crates/vlie-ide-navigation-targets-tests/src/binary_replacement.rs::replacing_a_binary_archive_at_the_same_path_refreshes_targets_and_hierarchy_items` |
//! | Nested library type and member names resolve in dotted, binary, and internal spellings. | a pure data structure or algorithm | REQ-0724, REQ-0725 | `tests/crates/vlie-ide-navigation-targets-tests/src/additional_boundaries.rs::nested_library_binary_and_internal_names_select_the_same_declaration` |
//! | Same-named local bindings have distinct exact position targets and package declarations are unnameable. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-navigation-targets-tests/src/additional_boundaries.rs::positions_distinguish_same_named_local_bindings_and_packages_have_no_canonical_target` |
//! | Each kind of source text emits complete Unicode-boundary URL ranges and separate declaration ranges. | a pure data structure or algorithm | REQ-9842, REQ-9843 | `tests/crates/vlie-ide-navigation-targets-tests/src/additional_boundaries.rs::every_text_holding_token_kind_reports_complete_unicode_url_ranges` |
//! | A release change in a multi-release library changes its declaration targets and view identity even when binary bytes stay fixed. | incremental recomputation | REQ-0724, REQ-9852 | `tests/crates/vlie-ide-navigation-targets-tests/src/additional_boundaries.rs::multi_release_archive_targets_follow_release_views_of_the_same_binary_bytes` |
//! | Local and anonymous property initializers and delegates own their calls. | a pure data structure or algorithm | REQ-9847, REQ-9848 | `tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs::local_and_anonymous_property_initializers_and_delegates_own_their_calls` |

pub mod hierarchy_calls;
pub mod navigation_ext;
pub mod structure_links;
pub mod target;

use vlie_ide_declaration_rendering::{library, render};
use vlie_ide_symbol_queries::{document, range_tree, references, semantic, symbol};

pub(crate) mod hierarchy {
    pub use vlie_ide_symbol_queries::hierarchy::*;
}

pub(crate) mod moniker {
    pub use vlie_ide_symbol_queries::moniker::*;
}

pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}

pub use vlie_ide_symbol_queries::navigation::Destination;
use vlie_ide_symbol_queries::structure::SymbolKind;
