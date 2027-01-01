// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! ItemTree data model and extraction for the Vlie platform.
//!
//! Provides [`ItemTree`] — the per-file declaration summary extracted from a
//! diet-parsed CST — and [`extract_item_tree`] — the collector that walks the
//! CST and produces it. Serves as the Salsa invalidation barrier between parsing
//! and name resolution: body edits leave the ItemTree unchanged, preventing
//! unnecessary downstream re-computation.
//!
//! Also provides the `item_tree` Salsa tracked query.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Explicit unknown field and return types stay flexible in a marked class. | bytecode decoding | REQ-3101 | `decl_provider::tests::bytecode::null_marked_bytecode_preserves_flexible_fields_and_results` |
//! | Decoded metadata hides JVM-only interface forwarders while ambiguous or undecoded metadata retains recovery. | bytecode decoding | REQ-9716 | `decl_provider::tests::member_lookup::kotlin_member_lookup_hides_legacy_interface_forwarders` |
//! | Ambiguous facade metadata keeps its exact structural candidate methods visible. | bytecode decoding | REQ-3102 | `decl_provider::tests::member_lookup::ambiguous_kotlin_facade_package_names_keep_recovery_candidates` |
//! | A schema declaration retains paired column slots and stable identity. | pure data structure or algorithm | REQ-8491 | `decl_queries::archive_views::tests::dataframe_schema_decl_preserves_column_slots_and_identity` |
//! | The nearest source view shadows the same file along a compilation chain and follows membership changes | incremental recomputation | REQ-7028 | `decl_queries::tests::shared_source_view_shadows_its_dependency_copy` |
//! | The nearest declaring view shadows a shared Kotlin source through refinement | pure data structure or algorithm | REQ-7028 | `decl_queries::tests::shared_kotlin_source_view_shadows_through_refinement` |
//! | The nearest declaring view shadows a shared source across modules | pure data structure or algorithm | REQ-7028 | `decl_queries::tests::shared_source_view_shadows_across_modules` |
//! | Cancellation from an extension host propagates through declaration queries and permits retry. | concurrency or cancellation | — | `extensions::tests::host_cancellation_propagates_through_declarations` |
//! | A probed store batch resolves sources in the storage that encodes it. | incremental recomputation | REQ-9897 | `persist::tests::a_batch_resolves_files_after_storage_rebuild` |
//! | Module suffixes preserve the character categories kotlinc accepts. | pure algorithm | REQ-3005 | `jvm_names::tests::module_names_follow_kotlinc_normalization` |
//! | A projected class view ignores invalid positions and restricts classpath lookup to visible copies. | pure data structure or algorithm | REQ-7912 | `decl_queries::archive_views::tests::projected_view_handles_invalid_archive_positions` |
//! | A class type parameter shadows a file alias across declaration edits. | incremental recomputation | REQ-6953 | `type_aliases::tests::declaration_alias_expansion_tracks_type_parameter_shadowing` |
//! | A nested alias RHS sees enclosing classifiers without capturing class parameters. | pure algorithm | REQ-6953 | `type_aliases::tests::nested_alias_rhs_uses_file_alias_across_enclosing_parameter` |
//! | A non-inner class boundary hides outer type parameters while retaining classifiers. | pure algorithm | REQ-6953 | `type_aliases::tests::class_alias_scope_respects_nested_capture_boundaries` |
//! | Class-header alias lookup respects outer capture and the header's own type parameters. | pure algorithm | REQ-6953 | `type_aliases::tests::class_header_alias_scope_respects_capture_boundaries` |
//! | Kotlin library alias declarations preserve metadata visibility. | bytecode decoding | — | `type_aliases::tests::library_alias_declarations_preserve_metadata_visibility` |
//! | Moving a file between modules backdates unaffected module consumers. | incremental recomputation | REQ-8601 | `module_units::tests::moving_a_file_backdates_the_unaffected_module_partition` |
//! | A file ranks by the first source path entry whose directory holds it. | pure data structure or algorithm | REQ-9509 | `source_path::tests::a_file_ranks_by_the_first_entry_whose_directory_holds_it` |
//! | Library Kotlin metadata inner-class aliases preserve enclosing outer types and parameters. | bytecode decoding | REQ-6953 | `type_aliases::tests::library_metadata_inner_class_alias_preserves_outer_type` |
//! | Library Kotlin metadata lowering decodes context parameters, rejects absent aliases, and propagates budget limits to the root. | bytecode decoding | REQ-6953 | `type_aliases::tests::library_metadata_context_params_absent_alias_and_budget_propagation` |
//! | Kotlin callable availability follows the reader's API version. | pure data structure or algorithm | REQ-2515 | `decl_queries::tests::classpath::classpath_package_members_obey_binary_kotlin_api_availability` |
//! | Nested erased Kotlin signature arguments retain metadata types while Java reads the raw signature of the same class file. | bytecode decoding | REQ-3011 | `decl_provider::kotlin_types::tests::compiler_nested_supertype_arguments_differ_by_language_view` |
//! | Nested argument recovery preserves written JVM references, raw Java types, star projections and enclosing types. | pure data structure or algorithm | REQ-3011 | `decl_provider::kotlin_types::tests::nested_supertype_arguments_restore_recursively_but_raw_java_types_remain_raw` |
//! | The Java bytecode view excludes Kotlin-only members while preserving member indices. | pure data structure or algorithm | REQ-3102 | `decl_provider::tests::member_lookup::bytecode_jvm_view_excludes_kotlin_only_members` |
//! | Annotation facts gate properties and preserve experimental APIs. | pure data structure or algorithm | REQ-2515 | `decl_provider::kotlin_api::tests::annotation_facts_gate_properties_and_preserve_experimental_apis` |
//! | Internal overload annotations resolve package identity through imports and aliases without matching user-declared classes. | pure data structure or algorithm | REQ-6054 | `kotlin_internal_annotations::tests::internal_overload_annotations_resolve_identity_with_imports_and_aliases` |
//! | Worktree and configuration churn retires idle checkout stores while attached persisted readers stay live until detached. | concurrency or cancellation | REQ-6223 | `persist::tests::worktree_and_config_churn_retires_idle_stores_while_persisted_readers_stay_live` |

#[cfg(test)]
use vlie_test_support as _;

mod actuals;
mod api_declarations;
mod api_model;
mod ast_ids;
mod canonical;
mod collector;
mod compact_unit;
mod compilation_scope;
mod contracts;
pub mod counters;
mod decl_provider;
mod decl_queries;
pub mod decl_syntax;
mod declaration_resolver;
mod expanded_type;
pub mod expect_actual;
pub mod extensions;
mod import_spans;
mod item_tree;
pub mod jvm_names;
pub mod jvm_projection;
mod kotlin_args;
mod kotlin_internal_annotations;
pub use kotlin_internal_annotations::{
    has_low_priority_in_overload_resolution, has_only_input_types,
    has_overload_resolution_by_lambda_return_type,
};
mod module_imports;
mod module_units;
mod override_visibility;
pub mod persist;
pub mod queries;
mod serialization;
mod source_callables;
mod source_nullability;
mod source_path;
mod type_aliases;

pub use api_declarations::{alias_declaration, class_declaration, declared_member_declaration};
pub use ast_ids::{DeclarationNodeTable, declaration_node, declaration_nodes};
pub(crate) use canonical::source_refs_depend_on_reader;
pub use canonical::{canonical_in_view, has_reader_dependent_sources, resolve_binary_class};
pub use collector::{
    class_item_from_node, java_anonymous_class_members, java_constructor_item_from_node,
    java_field_items_from_node, kotlin_constructor_item_from_node, kotlin_object_literal_members,
    kotlin_primary_constructor_property_names, kotlin_property_item_from_node,
    method_item_from_node,
};
pub use collector::{
    extract_import_spans, extract_item_tree, implied_permits, kotlin_annotation_entry,
};
pub use collector::{
    java_array_of, java_dimensions, java_named_type, java_trailing_dimensions, java_type_arg_list,
    java_type_params, java_type_ref, java_variable_arity, kotlin_merge_where_constraints,
    kotlin_type_arg_list, kotlin_type_params, kotlin_type_ref,
};
pub use compact_unit::item_tree_of_text;
pub use compilation_scope::{CompilationScope, same_compilation};
pub use contracts::{ContractCond, ContractEffect, ContractParam, ContractReturn};
pub use decl_provider::SYNTHETIC_ENUM_ENTRIES_INDEX;
pub use decl_provider::{
    ClassWalk, ClassWalkEvent, CompanionFact, DeclKind, DeclProvider, ErrorDecl, FieldScope,
    InlineParamKind, ItemLoc, JavaMemberNullabilityInfo, JavaNullabilityScopes,
    KotlinApiAvailability, KotlinApiUseSite, KotlinBuiltinDecl, KotlinDeclaration,
    KotlinMemberDeclaration, MemberDecl, MemberDeclKind, MembersNamed, SchemaDecl,
    SinceKotlinVersion, SourceLocation, SourceTypeDecl, SupertypeTypeArg, TypeDecl, TypeDeclKind,
    TypeParamDecl, class_member, compute_fqn, function_item, inline_param, inline_param_kind,
    is_kotlin_builtin, is_kotlin_mapped_type, is_serializable_builtin, jvm_mapped_name,
    kotlin_builtin_names, kotlin_builtin_type_id, kotlin_builtin_type_id_from,
    kotlin_builtin_type_id_in_view, kotlin_metadata_type_ref, mapped_java_super_signature,
    navigate_class_item, same_mapped_type, script_property_api_availability, shown_java_members,
    source_api_availability, source_property_api_availability, stub_type_ref_to_def_type_ref,
    top_level_fn_api_availability, type_alias_api_availability, walk_class,
};
pub use decl_queries::{
    ArchiveSet, ClassCopy, ClassView, ClassViewKey, CompilationView, DeclaredMember, FileTypes,
    NestedLookup, ScopedTypeIndex, SourceView, TypeIndex, ViewDependence, archives_in,
    auxiliary_class_file, class_copies, class_copy_decl_of, class_copy_from, class_copy_in,
    class_copy_named, class_file_unreadable, class_item_for_fqn, class_view,
    classpath_class_missing_dependency, classpath_class_unloadable, classpath_package_member,
    classpath_package_members, classpath_type_id, classpath_type_id_from, companion_type_id,
    companion_type_id_in, compilation_sees, copies_differ, declarations_in, declared_member,
    declared_member_loc, declared_nested_type_id, declared_nested_type_id_in,
    declared_nested_type_names_in, declaring_language, enclosing_class_type_id,
    enclosing_class_type_id_in, enclosing_instance_class, enclosing_instance_class_in,
    hierarchy_copies_differ, inner_method_type_param_owner, is_friend_archive, is_importable_from,
    is_importable_from_in, is_internal_proprietary, later_copy_supertypes, locate_class_path,
    method_type_param_owner, method_type_param_owner_in_view, own_view_dependence,
    package_declares_types, package_exists, resolve_type_id, resolve_type_id_from,
    resolve_type_id_in_view, source_facade, source_facade_name, source_facade_parts,
    source_method_type_param_owner, type_decl, type_decl_from, type_decl_in, visible_types,
    workspace_type_index,
};
pub use declaration_resolver::{
    DeclarationResolver, DirectSupertypes, TypeParameterScope, TypeScope,
};
pub use expanded_type::{ExpandedType, expand_kotlin_type, item_loc_class_path};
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
pub use module_imports::{
    archive_module_named, module_import_packages, owning_module_info_file, package_info_file,
};
pub use module_units::{SymbolUnit, symbol_units, unit_files};
pub use override_visibility::OverrideVisibilityIndex;
pub use source_callables::{
    SourceCallable, SourceTopLevel, SourceTypeAlias, class_source_name, receiver_key,
    source_callables_in, source_callables_named, source_callables_without_receiver,
    source_extensions_on, source_package_members,
};
pub use source_nullability::{
    normalize_java_class_declaration, normalize_java_member_declarations,
    normalized_java_declarations,
};
pub use source_path::reads_from_source;
pub use type_aliases::{
    AliasError, ClassifierLookup, ClassifierScope, ExpandedAlias, ExpandedAliasType,
    ExpandedFunctionType, ExpandedTypeArg, MAX_ALIAS_EXPANSION_DEPTH, MAX_ALIAS_EXPANSION_NODES,
    MAX_TYPE_REF_NODES, TypeAliasDecl, TypeAliasLoc, alias_on_cycle, aliased_type,
    aliased_with_params, class_and_enclosing, classifier_in_declaration_scope,
    companion_classifier_scope, declared_type_alias, enclosing_type_alias_in_scope,
    enclosing_type_alias_named, enclosing_type_alias_named_in_header, expand_enclosing_type_alias,
    expand_enclosing_type_alias_in_scope, expand_type_alias, expand_type_alias_loc,
    expand_type_alias_loc_resolved, expanded_alias_decl, lookup_kotlin_classifier,
    lookup_kotlin_classifier_including_inaccessible, lookup_kotlin_inherited_classifier,
    package_type_alias, resolve_kotlin_classifier, resolve_kotlin_classifier_with_imports,
    source_alias_at, source_alias_item, source_type_alias, star_imported_classifier,
    type_alias_decl, type_alias_in_declaration_scope, type_alias_in_scope, type_alias_name,
    type_alias_named, value_of_ambiguous_classifier,
};
/// How a declaration is deprecated, as its annotation or class file says.
pub use vlie_stubs::Deprecation;
/// How many times a Kotlin `callsInPlace` contract invokes a functional parameter.
pub use vlie_stubs::InvocationKind;
/// Shape of one Kotlin value parameter decoded from `@kotlin.Metadata`.
pub use vlie_stubs::KotlinValueParam;
/// Whether the JDK marks a declaration a preview API.
pub use vlie_stubs::PreviewApi;
/// Bytecode Java nullability and mutability annotation provenance.
pub use vlie_stubs::{JavaTypeAnnotation, MemberNullability};
pub use vlie_stubs::{kotlin_inherited_name, kotlin_mapped_name};
