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
//! | A spread annotation argument keeps the array it spreads. | pure algorithm | REQ-6301 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_api/annotation_arguments.rs::a_spread_argument_keeps_the_array_it_spreads` |
//! | Annotation enum references preserve the written qualifier and entry name. | pure algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/item_tree_api/annotation_arguments.rs::an_argument_keeps_the_constant_it_writes` |
//! | Module suffixes preserve the character categories kotlinc accepts. | pure algorithm | REQ-3005 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_api/jvm_names.rs::module_names_follow_kotlinc_normalization` |
//! | Moving a file between modules backdates unaffected module consumers. | incremental recomputation | REQ-8601 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_api/module_units.rs::moving_a_file_backdates_the_unaffected_module_partition` |
//! | Worktree and configuration churn retires idle checkout stores while attached persisted readers stay live until detached. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs::worktree_and_config_churn_retires_idle_stores_while_persisted_readers_stay_live` |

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
