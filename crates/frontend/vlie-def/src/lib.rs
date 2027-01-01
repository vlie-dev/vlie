// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration layer facade for the Vlie platform.
//!
//! Re-exports the complete public API of `vlie-def-item-tree`,
//! `vlie-def-model`, `vlie-def-kotlin`, and `vlie-def-ext` so downstream
//! consumers import a single unified declaration surface while each internal
//! layer builds independently.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Explicit unknown field and return types stay flexible in a marked class. | bytecode decoding | REQ-3101 | `crates/frontend/vlie-def-model/src/decl_provider/tests/bytecode.rs::null_marked_bytecode_preserves_flexible_fields_and_results` |
//! | Decoded metadata hides JVM-only interface forwarders while ambiguous or undecoded metadata retains recovery. | bytecode decoding | REQ-9716 | `crates/frontend/vlie-def-model/src/decl_provider/tests/member_lookup.rs::kotlin_member_lookup_hides_legacy_interface_forwarders` |
//! | Ambiguous facade metadata keeps its exact structural candidate methods visible. | bytecode decoding | REQ-3102 | `crates/frontend/vlie-def-model/src/decl_provider/tests/member_lookup.rs::ambiguous_kotlin_facade_package_names_keep_recovery_candidates` |
//! | A schema declaration retains paired column slots and stable identity. | pure data structure or algorithm | REQ-8491 | `crates/frontend/vlie-def-model/src/decl_queries/archive_views.rs::dataframe_schema_decl_preserves_column_slots_and_identity` |
//! | The nearest source view shadows the same file along a compilation chain and follows membership changes | incremental recomputation | REQ-7028 | `crates/frontend/vlie-def-model/src/decl_queries/tests.rs::shared_source_view_shadows_its_dependency_copy` |
//! | The nearest declaring view shadows a shared Kotlin source through refinement | pure data structure or algorithm | REQ-7028 | `crates/frontend/vlie-def-model/src/decl_queries/tests.rs::shared_kotlin_source_view_shadows_through_refinement` |
//! | The nearest declaring view shadows a shared source across modules | pure data structure or algorithm | REQ-7028 | `crates/frontend/vlie-def-model/src/decl_queries/tests.rs::shared_source_view_shadows_across_modules` |
//! | Cancellation from an extension host propagates through declaration queries and permits retry. | concurrency or cancellation | — | `crates/frontend/vlie-def-ext/src/extensions/tests.rs::host_cancellation_propagates_through_declarations` |
//! | A probed store batch resolves sources in the storage that encodes it. | incremental recomputation | REQ-9897 | `crates/frontend/vlie-def-item-tree/src/persist/tests.rs::a_batch_resolves_files_after_storage_rebuild` |
//! | Module suffixes preserve the character categories kotlinc accepts. | pure algorithm | REQ-3005 | `crates/frontend/vlie-def-item-tree/src/jvm_names.rs::module_names_follow_kotlinc_normalization` |
//! | A projected class view ignores invalid positions and restricts classpath lookup to visible copies. | pure data structure or algorithm | REQ-7912 | `crates/frontend/vlie-def-model/src/decl_queries/archive_views.rs::projected_view_handles_invalid_archive_positions` |
//! | A class type parameter shadows a file alias across declaration edits. | incremental recomputation | REQ-6953 | `crates/frontend/vlie-def-kotlin/src/type_aliases/tests.rs::declaration_alias_expansion_tracks_type_parameter_shadowing` |
//! | A nested alias RHS sees enclosing classifiers without capturing class parameters. | pure algorithm | REQ-6953 | `crates/frontend/vlie-def-kotlin/src/type_aliases/tests.rs::nested_alias_rhs_uses_file_alias_across_enclosing_parameter` |
//! | A non-inner class boundary hides outer type parameters while retaining classifiers. | pure algorithm | REQ-6953 | `crates/frontend/vlie-def-kotlin/src/type_aliases/tests.rs::class_alias_scope_respects_nested_capture_boundaries` |
//! | Class-header alias lookup respects outer capture and the header's own type parameters. | pure algorithm | REQ-6953 | `crates/frontend/vlie-def-kotlin/src/type_aliases/tests.rs::class_header_alias_scope_respects_capture_boundaries` |
//! | Kotlin library alias declarations preserve metadata visibility. | bytecode decoding | — | `crates/frontend/vlie-def-kotlin/src/type_aliases/tests.rs::library_alias_declarations_preserve_metadata_visibility` |
//! | Moving a file between modules backdates unaffected module consumers. | incremental recomputation | REQ-8601 | `crates/frontend/vlie-def-item-tree/src/module_units.rs::moving_a_file_backdates_the_unaffected_module_partition` |
//! | A file ranks by the first source path entry whose directory holds it. | pure data structure or algorithm | REQ-9509 | `crates/frontend/vlie-def-model/src/source_path.rs::a_file_ranks_by_the_first_entry_whose_directory_holds_it` |
//! | Library Kotlin metadata inner-class aliases preserve enclosing outer types and parameters. | bytecode decoding | REQ-6953 | `crates/frontend/vlie-def-kotlin/src/type_aliases/tests.rs::library_metadata_inner_class_alias_preserves_outer_type` |
//! | Library Kotlin metadata lowering decodes context parameters, rejects absent aliases, and propagates budget limits to the root. | bytecode decoding | REQ-6953 | `crates/frontend/vlie-def-kotlin/src/type_aliases/tests.rs::library_metadata_context_params_absent_alias_and_budget_propagation` |
//! | Kotlin callable availability follows the reader's API version. | pure data structure or algorithm | REQ-2515 | `crates/frontend/vlie-def-model/src/decl_queries/tests/classpath.rs::classpath_package_members_obey_binary_kotlin_api_availability` |
//! | Nested erased Kotlin signature arguments retain metadata types while Java reads the raw signature of the same class file. | bytecode decoding | REQ-3011 | `crates/frontend/vlie-def-model/src/decl_provider/kotlin_types/tests.rs::compiler_nested_supertype_arguments_differ_by_language_view` |
//! | Nested argument recovery preserves written JVM references, raw Java types, star projections and enclosing types. | pure data structure or algorithm | REQ-3011 | `crates/frontend/vlie-def-model/src/decl_provider/kotlin_types/tests.rs::nested_supertype_arguments_restore_recursively_but_raw_java_types_remain_raw` |
//! | The Java bytecode view excludes Kotlin-only members while preserving member indices. | pure data structure or algorithm | REQ-3102 | `crates/frontend/vlie-def-model/src/decl_provider/tests/member_lookup.rs::bytecode_jvm_view_excludes_kotlin_only_members` |
//! | Annotation facts gate properties and preserve experimental APIs. | pure data structure or algorithm | REQ-2515 | `crates/frontend/vlie-def-model/src/decl_provider/kotlin_api/tests.rs::annotation_facts_gate_properties_and_preserve_experimental_apis` |
//! | Internal overload annotations resolve package identity through imports and aliases without matching user-declared classes. | pure data structure or algorithm | REQ-6054 | `crates/frontend/vlie-def-model/src/kotlin_internal_annotations.rs::internal_overload_annotations_resolve_identity_with_imports_and_aliases` |
//! | Worktree and configuration churn retires idle checkout stores while attached persisted readers stay live until detached. | concurrency or cancellation | REQ-6223 | `crates/frontend/vlie-def-item-tree/src/persist/tests.rs::worktree_and_config_churn_retires_idle_stores_while_persisted_readers_stay_live` |

#[cfg(test)]
use vlie_test_support as _;

pub use vlie_def_ext::extensions;
pub use vlie_def_item_tree::{
    counters, decl_syntax, expect_actual, jvm_names, persist, queries,
};
pub use vlie_def_kotlin::jvm_projection;

pub use vlie_def_ext::{alias_declaration, class_declaration, declared_member_declaration};
pub use vlie_def_item_tree::{
    Annotation, AnnotationArgument, ArgumentMappingError, CONSTRUCTOR_NAME, ClassItem, ClassKind,
    ClassParameterRole, CompilationScope, ConstructorItem, DeclarationNodeTable, EnumConstantItem,
    FieldItem, FileAstId, FileHeader, FileTypes, FunctionItem, ImportItem, ImportSpan,
    InitializerItem, Item, ItemTree, LastArgument, LazyImportSpans, MappedParam, MemberItem,
    Modifiers, ModuleExports, ModuleItem, ModuleOpens, ModuleProvides, ModuleRequires, Name,
    PackageName, ParamItem, PrimitiveType, PropertyItem, SymbolUnit, TypeAliasItem, TypeParam,
    TypeRef, Variance, Visibility, WildcardBound, class_item_from_node, declaration_node,
    declaration_nodes, extract_import_spans, extract_item_tree, implied_permits, item_tree_of_text,
    java_anonymous_class_members, java_array_of, java_constructor_item_from_node, java_dimensions,
    java_field_items_from_node, java_named_type, java_trailing_dimensions, java_type_arg_list,
    java_type_params, java_type_ref, java_variable_arity, kotlin_annotation_entry,
    kotlin_constructor_item_from_node, kotlin_merge_where_constraints,
    kotlin_object_literal_members, kotlin_primary_constructor_property_names,
    kotlin_property_item_from_node, kotlin_type_arg_list, kotlin_type_params, kotlin_type_ref,
    map_each_kotlin_argument, map_kotlin_arguments, map_kotlin_call_args, method_item_from_node,
    same_compilation, symbol_units, unfilled_parameter, unit_files,
};
pub use vlie_def_kotlin::{
    AliasError, ClassifierLookup, ClassifierScope, ExpandedAlias, ExpandedAliasType,
    ExpandedFunctionType, ExpandedType, ExpandedTypeArg, MAX_ALIAS_EXPANSION_DEPTH,
    MAX_ALIAS_EXPANSION_NODES, MAX_TYPE_REF_NODES, OverrideVisibilityIndex, TypeAliasDecl,
    TypeAliasLoc, alias_on_cycle, aliased_type, aliased_with_params, class_and_enclosing,
    classifier_in_declaration_scope, companion_classifier_scope, declared_type_alias,
    enclosing_type_alias_in_scope, enclosing_type_alias_named,
    enclosing_type_alias_named_in_header, expand_enclosing_type_alias,
    expand_enclosing_type_alias_in_scope, expand_kotlin_type, expand_type_alias,
    expand_type_alias_loc, expand_type_alias_loc_resolved, expanded_alias_decl,
    item_loc_class_path, lookup_kotlin_classifier,
    lookup_kotlin_classifier_including_inaccessible, lookup_kotlin_inherited_classifier,
    package_type_alias, resolve_kotlin_classifier, resolve_kotlin_classifier_with_imports,
    source_alias_at, source_alias_item, source_type_alias, star_imported_classifier,
    type_alias_api_availability, type_alias_decl, type_alias_in_declaration_scope,
    type_alias_in_scope, type_alias_name, type_alias_named, value_of_ambiguous_classifier,
};
pub use vlie_def_model::{
    ArchiveSet, ClassCopy, ClassView, ClassViewKey, ClassWalk, ClassWalkEvent, CompanionFact,
    CompilationView, ContractCond, ContractEffect, ContractParam, ContractReturn, DeclKind,
    DeclProvider, DeclarationResolver, DeclaredMember, DirectSupertypes, ErrorDecl, FieldScope,
    InlineParamKind, ItemLoc, JavaMemberNullabilityInfo, JavaNullabilityScopes,
    KotlinApiAvailability, KotlinApiUseSite, KotlinBuiltinDecl, KotlinDeclaration,
    KotlinMemberDeclaration, MemberDecl, MemberDeclKind, MembersNamed, NestedLookup,
    SYNTHETIC_ENUM_ENTRIES_INDEX, SchemaDecl, ScopedTypeIndex, SinceKotlinVersion, SourceCallable,
    SourceLocation, SourceTopLevel, SourceTypeAlias, SourceTypeDecl, SourceView, SupertypeTypeArg,
    TypeDecl, TypeDeclKind, TypeIndex, TypeParamDecl, TypeParameterScope, TypeScope,
    ViewDependence, archive_module_named, archives_in, auxiliary_class_file, canonical_in_view,
    class_copies, class_copy_decl_of, class_copy_from, class_copy_in, class_copy_named,
    class_file_unreadable, class_item_for_fqn, class_member, class_source_name, class_view,
    classpath_class_missing_dependency, classpath_class_unloadable, classpath_package_member,
    classpath_package_members, classpath_type_id, classpath_type_id_from, companion_type_id,
    companion_type_id_in, compilation_sees, compute_fqn, copies_differ, declarations_in,
    declared_member, declared_member_loc, declared_nested_type_id, declared_nested_type_id_in,
    declared_nested_type_names_in, declaring_language, enclosing_class_type_id,
    enclosing_class_type_id_in, enclosing_instance_class, enclosing_instance_class_in,
    function_item, has_low_priority_in_overload_resolution, has_only_input_types,
    has_overload_resolution_by_lambda_return_type, has_reader_dependent_sources,
    hierarchy_copies_differ, inline_param, inline_param_kind, inner_method_type_param_owner,
    is_friend_archive, is_importable_from, is_importable_from_in, is_internal_proprietary,
    is_kotlin_builtin, is_kotlin_mapped_type, is_serializable_builtin, jvm_mapped_name,
    kotlin_builtin_names, kotlin_builtin_type_id, kotlin_builtin_type_id_from,
    kotlin_builtin_type_id_in_view, kotlin_metadata_type_ref, later_copy_supertypes,
    locate_class_path, mapped_java_super_signature, method_type_param_owner,
    method_type_param_owner_in_view, module_import_packages, navigate_class_item,
    normalize_java_class_declaration, normalize_java_member_declarations,
    normalized_java_declarations, own_view_dependence, owning_module_info_file,
    package_declares_types, package_exists, package_info_file, reads_from_source, receiver_key,
    resolve_binary_class, resolve_type_id, resolve_type_id_from, resolve_type_id_in_view,
    same_mapped_type, script_property_api_availability, shown_java_members,
    source_api_availability, source_callables_in, source_callables_named,
    source_callables_without_receiver, source_extensions_on, source_facade, source_facade_name,
    source_facade_parts, source_method_type_param_owner, source_package_members,
    source_property_api_availability, stub_type_ref_to_def_type_ref,
    top_level_fn_api_availability, type_decl, type_decl_from, type_decl_in, visible_types,
    walk_class, workspace_type_index,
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
