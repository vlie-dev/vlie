// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration providers, tracked scoped queries, canonicalization, and
//! Java source nullability.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Explicit unknown field and return types stay flexible in a marked class. | bytecode decoding | REQ-3101 | `tests/crates/vlie-declaration-tests/tests/it/declaration_provider/bytecode.rs::null_marked_bytecode_preserves_flexible_fields_and_results` |
//! | Decoded metadata hides JVM-only interface forwarders while ambiguous or undecoded metadata retains recovery. | bytecode decoding | REQ-9716 | `tests/crates/vlie-declaration-tests/tests/it/declaration_provider/member_lookup.rs::kotlin_member_lookup_hides_legacy_interface_forwarders` |
//! | Ambiguous facade metadata keeps its exact structural candidate methods visible. | bytecode decoding | REQ-3102 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_bytecode_view_members.rs::ambiguous_kotlin_facade_package_names_keep_recovery_candidates` |
//! | A schema declaration retains paired column slots and stable identity. | pure data structure or algorithm | REQ-8491 | `tests/crates/vlie-declaration-tests/tests/it/declaration_visibility.rs::dataframe_schema_decl_preserves_column_slots_and_identity` |
//! | The nearest source view shadows the same file along a compilation chain and follows membership changes | incremental recomputation | REQ-7028 | `tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs::shared_source_view_shadows_its_dependency_copy` |
//! | The nearest declaring view shadows a shared Kotlin source through refinement | pure data structure or algorithm | REQ-7028 | `tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs::shared_kotlin_source_view_shadows_through_refinement` |
//! | The nearest declaring view shadows a shared source across modules | pure data structure or algorithm | REQ-7028 | `tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs::shared_source_view_shadows_across_modules` |
//! | A projected class view ignores invalid positions and restricts classpath lookup to visible copies. | pure data structure or algorithm | REQ-7912 | `tests/crates/vlie-declaration-tests/tests/it/declaration_visibility.rs::projected_view_handles_invalid_archive_positions` |
//! | A file ranks by the first source path entry whose directory holds it. | pure data structure or algorithm | REQ-9509 | `tests/crates/vlie-declaration-tests/tests/it/declaration_visibility.rs::a_file_ranks_by_the_first_entry_whose_directory_holds_it` |
//! | Kotlin callable availability follows the reader's API version. | pure data structure or algorithm | REQ-2515 | `tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs::classpath_package_members_obey_binary_kotlin_api_availability` |
//! | Nested erased Kotlin signature arguments retain metadata types while Java reads the raw signature of the same class file. | bytecode decoding | REQ-3011 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_supertype_projection.rs::compiler_nested_supertype_arguments_differ_by_language_view` |
//! | Nested argument recovery preserves written JVM references, raw Java types, star projections and enclosing types. | pure data structure or algorithm | REQ-3011 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_supertype_projection.rs::nested_supertype_arguments_restore_recursively_but_raw_java_types_remain_raw` |
//! | The Java bytecode view excludes Kotlin-only members while preserving member indices. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_bytecode_view_members.rs::bytecode_jvm_view_excludes_kotlin_only_members` |
//! | Annotation facts gate properties and preserve experimental APIs. | pure data structure or algorithm | REQ-2515 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_api_availability.rs::annotation_facts_gate_properties_and_preserve_experimental_apis` |
//! | A hidden property is unavailable to the uses its nearest deprecation covers, in source and in a class file. | pure data structure or algorithm | REQ-2515 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_api_availability.rs::a_hidden_property_is_unavailable_to_the_uses_its_annotation_covers` |
//! | The level of a deprecation reads the imports of its file once, and only when there is one. | pure data structure or algorithm | REQ-2515 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_api_import_work.rs::a_level_reads_the_imports_of_its_file_once_and_only_when_it_is_there` |
//! | Internal overload annotations resolve package identity through imports and aliases without matching user-declared classes. | pure data structure or algorithm | REQ-6054 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_internal_annotations.rs::internal_overload_annotations_resolve_identity_with_imports_and_aliases` |

pub mod actuals;
pub mod canonical;
pub mod decl_provider;
pub mod decl_queries;
pub mod declaration_resolver;
pub mod kotlin_internal_annotations;
pub mod source_callables;
pub mod source_nullability;

pub use canonical::{
    canonical_in_view, class_view_for_walk, has_reader_dependent_sources, resolve_binary_class,
    source_refs_depend_on_reader,
};
pub use decl_provider::{
    ClassWalk, ClassWalkEvent, DeclProvider, ErrorDecl, KotlinApiAvailability, KotlinApiUseSite,
    KotlinBuiltinDecl, MembersNamed, SchemaDecl, SinceKotlinVersion, SourceTypeDecl, TypeDecl,
    TypeDeclKind, class_member, compute_fqn, function_item, is_kotlin_builtin,
    kotlin_builtin_names, kotlin_builtin_type_id, kotlin_builtin_type_id_from,
    kotlin_builtin_type_id_in_view, navigate_class_item, script_property_api_availability,
    source_api_availability, source_property_api_availability, top_level_fn_api_availability,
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
    resolve_type_id, resolve_type_id_from, resolve_type_id_in_view, source_alias_type_param_owner,
    source_facade, source_facade_name, source_facade_parts, source_method_type_param_owner,
    type_decl, type_decl_from, type_decl_in, visible_types, workspace_type_index,
};
pub use declaration_resolver::{
    DeclarationResolver, DirectSupertypes, KotlinDecl, KotlinDefPort, SourceDeclarationsPort,
    TypeAliasLoc, TypeParameterScope, TypeScope, source_declarations,
};
pub use kotlin_internal_annotations::{
    has_low_priority_in_overload_resolution, has_only_input_types,
    has_overload_resolution_by_lambda_return_type,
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
pub use vlie_declaration_visibility::{
    archive_module_named, module_import_packages, owning_module_info_file, package_info_file,
};
pub use vlie_declaration_visibility::{module_imports, reads_from_source, source_path};
