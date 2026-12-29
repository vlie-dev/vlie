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
//! Also provides the `item_tree` Salsa tracked query and the `DefDb` trait
//! for ergonomic access.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Cancellation from an extension host propagates through declaration queries and permits retry. | concurrency or cancellation | — | `extensions::tests::host_cancellation_propagates_through_declarations` |
//! | Module suffixes preserve the character categories kotlinc accepts. | pure algorithm | REQ-3005 | `jvm_names::tests::module_names_follow_kotlinc_normalization` |
//! | A projected class view ignores invalid positions and restricts classpath lookup to visible copies. | pure data structure or algorithm | REQ-7912 | `decl_queries::archive_views::tests::projected_view_handles_invalid_archive_positions` |
//! | A class type parameter shadows a file alias across declaration edits. | incremental recomputation | REQ-6953 | `type_aliases::tests::declaration_alias_expansion_tracks_type_parameter_shadowing` |
//! | A nested alias RHS sees enclosing classifiers without capturing class parameters. | pure algorithm | REQ-6953 | `type_aliases::tests::nested_alias_rhs_uses_file_alias_across_enclosing_parameter` |
//! | A non-inner class boundary hides outer type parameters while retaining classifiers. | pure algorithm | REQ-6953 | `type_aliases::tests::class_alias_scope_respects_nested_capture_boundaries` |
//! | Kotlin library alias declarations preserve metadata visibility. | bytecode decoding | — | `type_aliases::tests::library_alias_declarations_preserve_metadata_visibility` |
//! | Moving a file between modules backdates unaffected module consumers. | incremental recomputation | REQ-8601 | `module_units::tests::moving_a_file_backdates_the_unaffected_module_partition` |
//! | A file ranks by the first source path entry whose directory holds it. | pure data structure or algorithm | REQ-9509 | `source_path::tests::a_file_ranks_by_the_first_entry_whose_directory_holds_it` |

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
pub use collector::{extract_import_spans, extract_item_tree, kotlin_annotation_entry};
pub use collector::{
    java_array_of, java_dimensions, java_named_type, java_trailing_dimensions, java_type_arg_list,
    java_type_params, java_type_ref, java_variable_arity, kotlin_merge_where_constraints,
    kotlin_type_arg_list, kotlin_type_params, kotlin_type_ref,
};
pub use compact_unit::item_tree_of_text;
pub use compilation_scope::{CompilationScope, same_compilation};
pub use contracts::{ContractCond, ContractEffect, ContractParam, ContractReturn};
pub use decl_provider::{
    CompanionFact, DeclKind, DeclProvider, ErrorDecl, FieldScope, InlineParamKind, ItemLoc,
    JavaMemberNullabilityInfo, KotlinBuiltinDecl, KotlinDeclaration, KotlinMemberDeclaration,
    MemberDecl, MemberDeclKind, MembersNamed, SourceLocation, SourceTypeDecl, SupertypeTypeArg,
    TypeDecl, TypeDeclKind, TypeParamDecl, class_member, compute_fqn, function_item, inline_param,
    inline_param_kind, is_kotlin_builtin, is_kotlin_mapped_type, is_serializable_builtin,
    jvm_mapped_name, kotlin_builtin_names, kotlin_builtin_type_id, kotlin_builtin_type_id_from,
    kotlin_builtin_type_id_in_view, kotlin_metadata_type_ref, navigate_class_item,
    same_mapped_type, shown_java_members, stub_type_ref_to_def_type_ref,
};
pub use decl_queries::{
    ArchiveSet, ClassCopy, ClassView, ClassViewKey, CompilationView, DeclaredMember, FileTypes,
    NestedLookup, ScopedTypeIndex, SourceView, TypeIndex, ViewDependence, archives_in,
    auxiliary_class_file, class_copies, class_copy_decl_of, class_copy_from, class_copy_in,
    class_copy_named, class_file_unreadable, class_item_for_fqn, class_view,
    classpath_class_corrupt, classpath_class_missing_dependency, classpath_package_member,
    classpath_package_members, classpath_type_id, classpath_type_id_from, companion_type_id,
    companion_type_id_in, compilation_sees, copies_differ, declarations_in, declared_member,
    declared_member_loc, declared_nested_type_id, declared_nested_type_id_in, declaring_language,
    enclosing_class_type_id, enclosing_class_type_id_in, enclosing_instance_class,
    enclosing_instance_class_in, hierarchy_copies_differ, inner_method_type_param_owner,
    is_friend_archive, is_importable_from, is_importable_from_in, is_internal_proprietary,
    later_copy_supertypes, locate_class_path, method_type_param_owner,
    method_type_param_owner_in_view, own_view_dependence, package_declares_types, package_exists,
    resolve_type_id, resolve_type_id_from, resolve_type_id_in_view, source_facade,
    source_facade_name, source_facade_parts, source_method_type_param_owner, type_decl,
    type_decl_from, type_decl_in, visible_types, workspace_type_index,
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
    ArgumentMappingError, LastArgument, MappedParam, map_kotlin_arguments, map_kotlin_call_args,
};
pub use module_imports::{archive_module_named, module_import_packages};
pub use module_units::{SymbolUnit, symbol_units, unit_files};
pub use override_visibility::overridden_visibility;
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
    TypeAliasDecl, TypeAliasLoc, aliased_type, aliased_with_params, class_and_enclosing,
    declared_type_alias, enclosing_type_alias_named, expand_enclosing_type_alias,
    expand_enclosing_type_alias_in_scope, expand_type_alias, expand_type_alias_loc,
    package_type_alias, source_alias_at, source_alias_item, source_type_alias, type_alias_decl,
    type_alias_in_scope, type_alias_name, type_alias_named,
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
pub use vlie_stubs::{JavaNullabilityAnnotation, MemberNullability};
pub use vlie_stubs::{kotlin_inherited_name, kotlin_mapped_name};
