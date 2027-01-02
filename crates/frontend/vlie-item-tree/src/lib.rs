// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-file ItemTree data model, CST collector, queries, and persistent
//! index.
//!
//! Per-file [`ItemTree`] data model, CST collector, Salsa queries, and
//! persistent declaration index for the Vlie platform.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A probed store batch resolves sources in the storage that encodes it. | incremental recomputation | REQ-9897 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs::a_batch_resolves_files_after_storage_rebuild` |
//! | Module suffixes preserve the character categories kotlinc accepts. | pure algorithm | REQ-3005 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_api/jvm_names.rs::module_names_follow_kotlinc_normalization` |
//! | Moving a file between modules backdates unaffected module consumers. | incremental recomputation | REQ-8601 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_api/module_units.rs::moving_a_file_backdates_the_unaffected_module_partition` |
//! | Worktree and configuration churn retires idle checkout stores while attached persisted readers stay live until detached. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs::worktree_and_config_churn_retires_idle_stores_while_persisted_readers_stay_live` |
//! | Every Java text, whole or broken, pairs each item with its node. | pure data structure or algorithm | REQ-3004 | `tests/crates/vlie-declaration-tests/tests/it/java_collector_api/malformed.rs::every_prefix_of_a_text_pairs_items_with_nodes` |
//! | An interface method is abstract unless it is private, default or static. | pure data structure or algorithm | REQ-8282 | `tests/crates/vlie-declaration-tests/tests/it/java_collector_api/members.rs::an_interface_method_is_abstract_and_public_unless_it_says_otherwise` |
//! | A written canonical constructor is the only one. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/java_collector_api/class.rs::a_written_canonical_constructor_is_the_only_one` |
//! | An import whose name cannot be read enters neither the tree nor the spans. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/java_collector_api/imports.rs::an_unread_import_leaves_the_others_paired_with_their_spans` |
//! | Import spans are read only when asked for. | incremental recomputation | REQ-9895 | `tests/crates/vlie-declaration-tests/tests/it/java_collector_api/import_spans.rs::a_reader_reads_no_span_until_one_is_asked_for` |
//! | Cyclic supertype lookups do not make implicit permits order-dependent. | pure data structure or algorithm | REQ-9740 | `tests/crates/vlie-declaration-tests/tests/it/java_collector_api/permits.rs::a_cycle_does_not_make_permits_depend_on_an_unrelated_lookup` |
//! | Nesting classes does not multiply the search for implicitly permitted ones. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/java_implicit_permits_work.rs::nesting_does_not_multiply_the_supertype_search` |
//! | Every declaration kind comes back from its stored form. | pure data structure or algorithm | REQ-8303 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/archive.rs::every_declaration_comes_back_from_its_stored_form` |
//! | A damaged stored tree is refused. | pure data structure or algorithm | REQ-8304 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/archive.rs::a_damaged_tree_is_refused` |
//! | Each ID names the node of its record, also in broken Kotlin files. | pure data structure or algorithm | REQ-3004 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/ast_ids.rs::any_kotlin_file_keeps_ids_and_records_together` |
//! | An edit of a script's statement or body reruns only what reads the changed part. | incremental recomputation | REQ-3003 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/queries.rs::a_script_edit_reruns_only_what_reads_the_changed_part` |
//! | A body edit after adoption changes neither file. | incremental recomputation | REQ-1060 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/shared_trees.rs::a_body_edit_after_adoption_changes_neither_file` |
//! | A stopped extraction fills no slot, and a retry completes. | concurrency or cancellation | — | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/shared_trees.rs::a_stopped_extraction_fills_no_slot` |
//! | Files that fill a slot at once keep their own names. | concurrency or cancellation | — | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/shared_trees.rs::files_that_fill_a_slot_at_once_keep_their_own_names` |
//! | A file that comes or goes reruns its own module only. | incremental recomputation | REQ-8601 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/module_units.rs::a_file_that_comes_or_goes_reruns_its_own_module` |
//! | A stored value answers only for its own content. | incremental recomputation | REQ-8304 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/persist.rs::a_stored_value_answers_only_for_its_own_content` |
//! | Worktrees name their files alike. | pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/persist_checkout.rs::worktrees_name_their_files_alike` |
//! | Only an extraction counts as work. | incremental recomputation | REQ-9895 | `tests/crates/vlie-declaration-tests/tests/item_tree_counters.rs::only_an_extraction_counts` |
//! | A Kotlin file's facade has the name kotlinc gives it. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_collector_api/jvm_names.rs::a_files_facade_has_the_name_kotlinc_gives_it` |
//! | Only an internal Kotlin member has a module suffix. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_collector_api/jvm_names.rs::only_an_internal_member_has_a_module_suffix` |
//! | A data class's component is as visible as its property. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/kotlin_collector_api/synthetic.rs::a_component_is_as_visible_as_its_property` |
//! | An expect and an actual function pair by their whole signature. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/kotlin_collector_api/expect_actual.rs::functions_pair_by_their_whole_signature` |
//! | A call's arguments map to parameters by Kotlin's rules. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/kotlin_collector_api/kotlin_args.rs::any_call_maps_by_the_rules` |
//! | A constant string with half a surrogate pair has no text. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/kotlin_collector_api/constants.rs::a_surrogate_without_its_pair_has_no_text` |
//! | A cancelled read of import spans leaves the next one whole. | concurrency or cancellation | — | `tests/crates/vlie-declaration-tests/tests/it/kotlin_collector_api/import_spans.rs::a_cancelled_read_leaves_the_next_one_whole` |
//! | An edit rereads the types of one file and keeps an equal result. | incremental recomputation | — | `tests/crates/vlie-declaration-tests/tests/it/kotlin_collector_api/file_types.rs::an_edit_reads_one_file_again_and_keeps_an_equal_result` |
//! | A diet parse of a Java file gives the item tree of a full parse, with syntax errors too. | property over generated input | REQ-3002 | `tests/crates/vlie-declaration-tests/tests/it/diet_parity/java.rs::damaged_units_have_equal_item_trees` |
//! | A diet parse of a Kotlin file gives the item tree of a full parse, with syntax errors too. | property over generated input | REQ-3002 | `tests/crates/vlie-declaration-tests/tests/it/diet_parity/kotlin.rs::damaged_files_have_equal_item_trees` |

pub mod ast_ids;
pub mod collector;
mod compact_unit;
pub mod compilation_scope;
pub mod counters;
pub mod decl_syntax;
pub mod expect_actual;
pub mod file_types;
pub mod import_spans;
pub mod item_tree;
pub mod jvm_names;
pub mod kotlin_args;
pub mod module_units;
pub mod persist;
pub mod queries;

pub use ast_ids::{DeclarationNodeTable, declaration_node, declaration_nodes};
pub use collector::{
    class_item_from_node, extract_import_spans, extract_item_tree, implied_permits,
    java_anonymous_class_members, java_array_of, java_constructor_item_from_node, java_dimensions,
    java_field_items_from_node, java_named_type, java_trailing_dimensions, java_type_arg_list,
    java_type_params, java_type_ref, java_variable_arity, kotlin_annotation_entry,
    kotlin_constructor_item_from_node, kotlin_merge_where_constraints,
    kotlin_object_literal_members, kotlin_primary_constructor_property_names,
    kotlin_property_item_from_node, kotlin_type_arg_list, kotlin_type_params, kotlin_type_ref,
    method_item_from_node, primitive_from_name, synthesize_enum_members,
};
pub use compact_unit::item_tree_of_text;
pub use compilation_scope::{CompilationScope, same_compilation};
pub use file_types::{FileTypes, indexed_file_types};
pub use import_spans::{ImportSpan, LazyImportSpans};
pub use item_tree::{
    Annotation, AnnotationArgument, CONSTRUCTOR_NAME, ClassItem, ClassKind, ClassParameterRole,
    ConstructorItem, EnumConstantItem, FieldItem, FileAstId, FileHeader, FunctionItem, ImportItem,
    InitializerItem, Item, ItemTree, MemberItem, Modifiers, ModuleExports, ModuleItem, ModuleOpens,
    ModuleProvides, ModuleRequires, Name, PackageName, ParamItem, PrimitiveType, PropertyItem,
    TypeAliasItem, TypeParam, TypeRef, Variance, Visibility, WildcardBound,
};
/// Kotlin call-argument-to-parameter mapping.
pub use kotlin_args::{
    ArgumentMappingError, LastArgument, MappedParam, map_each_kotlin_argument,
    map_kotlin_arguments, map_kotlin_call_args, unfilled_parameter,
};
pub use module_units::{SymbolUnit, symbol_units, unit_files};
