// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration provider ([`DeclProvider`], [`TypeDecl`]), declaration queries,
//! source callables, canonicalization, and Java source nullability for the Vlie
//! platform.

#[cfg(test)]
use vlie_test_support as _;

pub use vlie_def_item_tree::{
    Annotation, AnnotationArgument, ArgumentMappingError, CONSTRUCTOR_NAME, ClassItem, ClassKind,
    ClassParameterRole, CompilationScope, ConstructorItem, DeclarationNodeTable, EnumConstantItem,
    FieldItem, FileAstId, FileHeader, FileTypes, FunctionItem, ImportItem, ImportSpan,
    InitializerItem, Item, ItemTree, LastArgument, LazyImportSpans, MappedParam, MemberItem,
    Modifiers, ModuleExports, ModuleItem, ModuleOpens, ModuleProvides, ModuleRequires, Name,
    PackageName, ParamItem, PrimitiveType, PropertyItem, SymbolUnit, TypeAliasItem, TypeParam,
    TypeRef, Variance, Visibility, WildcardBound, ast_ids, class_item_from_node, collector,
    compilation_scope, counters, decl_syntax, declaration_node, declaration_nodes, expect_actual,
    extract_import_spans, extract_item_tree, file_types, implied_permits, import_spans,
    indexed_file_types, item_tree, item_tree_of_text, java_anonymous_class_members, java_array_of,
    java_constructor_item_from_node, java_dimensions, java_field_items_from_node, java_named_type,
    java_trailing_dimensions, java_type_arg_list, java_type_params, java_type_ref,
    java_variable_arity, jvm_names, kotlin_annotation_entry, kotlin_args,
    kotlin_constructor_item_from_node, kotlin_merge_where_constraints,
    kotlin_object_literal_members, kotlin_primary_constructor_property_names,
    kotlin_property_item_from_node, kotlin_type_arg_list, kotlin_type_params, kotlin_type_ref,
    map_each_kotlin_argument, map_kotlin_arguments, map_kotlin_call_args, method_item_from_node,
    module_units, persist, primitive_from_name, queries, same_compilation, symbol_units,
    synthesize_enum_members, unfilled_parameter, unit_files,
};

pub mod actuals;
pub mod canonical;
pub mod contracts;
pub mod decl_provider;
pub mod decl_queries;
pub mod declaration_resolver;
pub mod kotlin_internal_annotations;
pub mod module_imports;
pub mod source_callables;
pub mod source_nullability;
pub mod source_path;

pub use canonical::{
    canonical_in_view, has_reader_dependent_sources, resolve_binary_class,
    source_refs_depend_on_reader,
};
pub use contracts::{ContractCond, ContractEffect, ContractParam, ContractReturn};
pub use decl_provider::{
    ClassWalk, ClassWalkEvent, CompanionFact, DeclKind, DeclProvider, ErrorDecl, FieldScope,
    InlineParamKind, ItemLoc, JavaMemberNullabilityInfo, JavaNullabilityScopes,
    KotlinApiAvailability, KotlinApiUseSite, KotlinBuiltinDecl, KotlinDeclaration,
    KotlinMemberDeclaration, MemberDecl, MemberDeclKind, MembersNamed,
    SYNTHETIC_ENUM_ENTRIES_INDEX, SchemaDecl, SinceKotlinVersion, SourceLocation, SourceTypeDecl,
    SupertypeTypeArg, TypeDecl, TypeDeclKind, TypeParamDecl, class_member, compute_fqn,
    function_item, inline_param, inline_param_kind, is_kotlin_builtin, is_kotlin_mapped_type,
    is_serializable_builtin, jvm_mapped_name, kotlin_builtin_names, kotlin_builtin_type_id,
    kotlin_builtin_type_id_from, kotlin_builtin_type_id_in_view, kotlin_metadata_type_ref,
    mapped_java_super_signature, navigate_class_item, same_mapped_type,
    script_property_api_availability, shown_java_members, source_api_availability,
    source_property_api_availability, stub_type_ref_to_def_type_ref, top_level_fn_api_availability,
    walk_class,
};
pub use decl_queries::{
    ArchiveSet, ClassCopy, ClassView, ClassViewKey, CompilationView, DeclaredMember, NestedLookup,
    ScopedTypeIndex, SourceView, TypeIndex, ViewDependence, archives_in, auxiliary_class_file,
    class_copies, class_copy_decl_of, class_copy_from, class_copy_in, class_copy_named,
    class_file_unreadable, class_item_for_fqn, class_view, classpath_class_missing_dependency,
    classpath_class_unloadable, classpath_package_member, classpath_package_members,
    classpath_type_id, classpath_type_id_from, companion_type_id, companion_type_id_in,
    compilation_sees, copies_differ, declarations_in, declared_member, declared_member_loc,
    declared_nested_type_id, declared_nested_type_id_in, declared_nested_type_names_in,
    declaring_language, enclosing_class_type_id, enclosing_class_type_id_in,
    enclosing_instance_class, enclosing_instance_class_in, hierarchy_copies_differ,
    inner_method_type_param_owner, is_friend_archive, is_importable_from, is_importable_from_in,
    is_internal_proprietary, later_copy_supertypes, locate_class_path, method_type_param_owner,
    method_type_param_owner_in_view, own_view_dependence, package_declares_types, package_exists,
    resolve_type_id, resolve_type_id_from, resolve_type_id_in_view, source_facade,
    source_facade_name, source_facade_parts, source_method_type_param_owner, type_decl,
    type_decl_from, type_decl_in, visible_types, workspace_type_index,
};
pub use declaration_resolver::{
    DeclarationResolver, DirectSupertypes, KotlinDecl, KotlinDefPort, SourceDeclarationsPort,
    TypeAliasLoc, TypeParameterScope, TypeScope, source_declarations,
};
pub use kotlin_internal_annotations::{
    has_low_priority_in_overload_resolution, has_only_input_types,
    has_overload_resolution_by_lambda_return_type,
};
pub use module_imports::{
    archive_module_named, module_import_packages, owning_module_info_file, package_info_file,
};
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
