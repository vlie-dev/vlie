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
//! | Internal overload annotations resolve package identity through imports and aliases without matching user-declared classes. | pure data structure or algorithm | REQ-6054 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_internal_annotations.rs::internal_overload_annotations_resolve_identity_with_imports_and_aliases` |
//! | Class-file signatures and cross-archive member identity agree with the reader's declaration. | bytecode decoding | — | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/canonical.rs::ct_sym_member_identity_and_cross_archive_owner_agree` |
//! | A shared member copy and its method owner keep each reader's enclosing class identity. | bytecode decoding | REQ-7912 | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/canonical.rs::a_shared_member_keeps_each_readers_owner_identity` |
//! | A Java reader needs the member class file itself to complete a binary dependency. | bytecode decoding | — | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/class_loading.rs::a_java_reader_requires_the_nested_dependency_class_file` |
//! | A missing supertype is named, parameterized or not. | bytecode decoding | REQ-5864 | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/class_loading.rs::the_first_supertype_nothing_declares_is_missing` |
//! | Only a class of the JDK is proprietary. | bytecode decoding | REQ-5698 | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/class_loading.rs::only_the_runtime_image_has_proprietary_classes` |
//! | Local and anonymous classes of a library are no member types. | bytecode decoding | — | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/nested_types.rs::a_library_class_declares_the_member_classes_its_reader_has` |
//! | A reader of class files takes the platform's class over a dependency's. | pure data structure or algorithm | REQ-7912 | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/canonical.rs::a_reader_of_class_files_takes_the_platforms_class` |
//! | A patch replaces classes for its own compilation. | pure data structure or algorithm | REQ-7932 | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/canonical.rs::a_patch_replaces_classes_for_its_own_compilation` |
//! | A lookup follows any compilation graph, cycles included. | pure data structure or algorithm | REQ-7028 | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/compilation_graphs.rs::a_lookup_follows_any_graph` |
//! | Warm receiver tables equal new ones. | incremental recomputation | REQ-8538 | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/callable_edits.rs::a_warm_table_is_as_a_new_one` |
//! | A nullability annotation qualifies only the type it is written on. | pure data structure or algorithm | REQ-8463 | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/source_nullability.rs::an_annotation_qualifies_the_type_it_is_written_on` |
//! | An alias import replaces the annotation's own name. | pure data structure or algorithm | REQ-6054 | `tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/kotlin_internal_annotations.rs::an_alias_replaces_the_name_of_its_class` |
//! | A stated nullness wins over the default of the class. | bytecode decoding | REQ-3101 | `tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/bytecode_members.rs::a_stated_nullness_wins_over_the_default_of_the_class` |
//! | Java finds no member that only Kotlin can call. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/member_index.rs::java_finds_no_member_that_kotlin_alone_can_call` |
//! | Erased arguments return only where the signature lost them. | bytecode decoding | REQ-3011 | `tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/kotlin_types.rs::erased_arguments_come_back_only_where_the_signature_lost_them` |
//! | A merge keeps the stricter API bound. | pure data structure or algorithm | REQ-2515 | `tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/kotlin_api.rs::a_merge_keeps_the_stricter_bound_of_each_slot` |
//! | A schema without columns has no members. | pure data structure or algorithm | REQ-8491 | `tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/schema.rs::a_schema_without_columns_has_no_members` |
//! | A missing class is an error without members. | error path | — | `tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/error.rs::a_missing_class_is_an_error_without_members` |
//! | Each supertype clause names the class its reader has. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/source_supertypes.rs::each_clause_names_the_class_its_reader_has` |
//! | Type parameter bounds are read once in linear work. | incremental recomputation | — | `tests/crates/vlie-declaration-tests/tests/declaration_provider_work.rs::class_file_parameter_bounds_are_read_once_in_linear_work` |
//! | A qualified annotation reads no import. | incremental recomputation | — | `tests/crates/vlie-declaration-tests/tests/declaration_provider_work.rs::a_qualified_annotation_reads_no_import` |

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
    ClassWalk, ClassWalkEvent, DeclProvider, KotlinApiAvailability, KotlinApiUseSite, MembersNamed,
    SinceKotlinVersion, TypeDecl, class_member, compute_fqn, function_item, is_kotlin_builtin,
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
pub use source_callables::{
    SourceCallable, SourceTopLevel, SourceTypeAlias, class_source_name, receiver_key,
    source_callables_in, source_callables_named, source_callables_without_receiver,
    source_extensions_on, source_package_members, top_level_callable_is_represented,
};
pub use source_nullability::{
    normalize_java_class_declaration, normalize_java_member_declarations,
    normalized_java_declarations,
};
pub use vlie_declaration_visibility::{
    archive_module_named, module_import_packages, owning_module_info_file, package_info_file,
};
pub use vlie_declaration_visibility::{module_imports, reads_from_source, source_path};
