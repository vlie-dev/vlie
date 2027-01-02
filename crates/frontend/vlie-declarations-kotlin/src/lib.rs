// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin type aliases, expanded alias types, JVM projection,
//! expect/actual index, and override visibility.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A class type parameter shadows a file alias across declaration edits. | incremental recomputation | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/kotlin_type_aliases.rs::declaration_alias_expansion_tracks_type_parameter_shadowing` |
//! | A nested alias RHS sees enclosing classifiers without capturing class parameters. | pure algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/kotlin_type_aliases.rs::nested_alias_rhs_uses_file_alias_across_enclosing_parameter` |
//! | A non-inner class boundary hides outer type parameters while retaining classifiers. | pure algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/kotlin_type_aliases.rs::class_alias_scope_respects_nested_capture_boundaries` |
//! | Class-header alias lookup respects outer capture and the header's own type parameters. | pure algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/kotlin_type_aliases.rs::class_header_alias_scope_respects_capture_boundaries` |
//! | Kotlin library alias declarations preserve metadata visibility. | bytecode decoding | — | `tests/crates/vlie-declarations-kotlin-tests/tests/it/kotlin_type_aliases.rs::library_alias_declarations_preserve_metadata_visibility` |
//! | Library Kotlin metadata inner-class aliases preserve enclosing outer types and parameters. | bytecode decoding | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/kotlin_metadata_alias_lowering.rs::library_metadata_inner_class_alias_preserves_outer_type` |
//! | Library Kotlin metadata lowering decodes context parameters, rejects absent aliases, and propagates budget limits to the root. | bytecode decoding | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/kotlin_metadata_alias_lowering.rs::library_metadata_context_params_absent_alias_and_budget_propagation` |
//! | Classifier lookup respects lexical and inherited scope priority. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_classifier_lookup.rs::a_class_body_looks_from_its_parameters_out_to_its_superclasses` |
//! | An alias declaration preserves its parameters, expanded type, and visibility. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_declarations.rs::an_alias_declares_its_parameters_its_type_and_its_visibility` |
//! | Inherited inner-class aliases receive the enclosing Java type arguments. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_enclosing_scopes.rs::an_inherited_inner_class_takes_the_arguments_of_a_java_extends_clause` |
//! | Source positions and stable identities resolve to the same alias. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_identity.rs::a_position_and_an_identity_name_the_same_alias` |
//! | A missing alias identity returns no declaration or name. | error path that no source file can reach | — | `tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_identity.rs::an_identity_without_an_alias_has_no_item_and_no_name` |
//! | Protected library aliases are visible from subclasses. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_visibility.rs::subclasses_reach_the_protected_members_of_a_library_class` |
//! | Expanded builtin identities account for aliases and nullability. | pure data structure or algorithm | — | `tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_kotlin_type.rs::a_builtin_counts_by_every_name_and_only_when_not_null` |
//! | Metadata alias expansion preserves type arguments and nullability. | bytecode decoding | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_library_metadata.rs::a_class_keeps_its_arguments_and_its_nullability` |
//! | Alias reference expansion observes the node budget. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_limits.rs::a_written_type_holds_at_most_the_node_limit` |
//! | An ambiguous written alias type retains its error location. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_source_aliases.rs::a_name_without_one_meaning_is_an_error_at_its_place` |
//! | Expanded type equality and hashing account for all type components. | pure data structure or algorithm | — | `tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_structure.rs::equality_and_hash_read_each_part_of_a_type` |
//! | Substitution shares repeated occurrences of a type argument. | pure data structure or algorithm | — | `tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_substitution.rs::each_place_of_a_parameter_shares_the_argument` |
//! | Substitution preserves variance projections on type arguments. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_type_references.rs::an_argument_brings_its_projection_to_the_position_it_replaces` |
//! | An actual declaration receives default parameters from its expect declaration. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_actuals.rs::an_actual_declaration_has_the_defaults_of_its_expect_one` |
//! | An implicit Kotlin constructor is visible in the JVM view. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_classes.rs::a_class_with_no_written_constructor_keeps_the_implicit_one` |
//! | Companion fields belong to their enclosing JVM class. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_companions.rs::a_class_holds_its_companions_fields` |
//! | Top-level Kotlin functions appear as static facade members. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_facades.rs::top_level_declarations_are_static_members_of_the_facade` |
//! | Compiled value classes are unboxed in applicable JVM signatures. | bytecode decoding | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_library.rs::a_compiled_value_class_is_unboxed` |
//! | JVM function projection preserves Kotlin modality and visibility. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_members.rs::a_function_has_kotlins_modality_and_visibility` |
//! | Body-only changes preserve a projected declaration tree for its readers. | incremental recomputation | REQ-6216 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_recomputation.rs::an_edit_that_changes_no_declaration_reaches_no_reader` |
//! | An appended JVM member retains the identity of its source member. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_slots.rs::an_appended_member_leads_to_the_member_it_is_made_of` |
//! | Nullable primitive types use the JVM reference representation. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_types.rs::a_primitive_is_a_jvm_primitive_only_where_it_cant_be_null` |
//! | Value-class nullability determines whether boxing is required. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_value_classes.rs::a_nullable_value_class_is_boxed_only_over_what_has_its_own_null` |
//! | Declaration-site variance and finality determine parameter wildcards. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_wildcards.rs::a_parameter_takes_a_wildcard_for_each_type_that_has_subtypes` |
//! | Override visibility uses the matching erased signature. | pure data structure or algorithm | — | `tests/crates/vlie-declarations-kotlin-tests/tests/it/override_signatures.rs::an_overloads_visibility_is_not_the_overrides` |
//! | Override visibility indexes generated and nested source members. | pure data structure or algorithm | — | `tests/crates/vlie-declarations-kotlin-tests/tests/it/override_visibility_index.rs::a_member_is_found_among_generated_and_nested_ones` |
//! | Qualified builtin and alias names survive parameter shadowing. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_types.rs::qualified_builtin_and_alias_ignore_same_named_type_parameter` |
//! | JVM projection reads the class header and body scopes separately. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_types.rs::class_header_and_body_use_distinct_classifier_scopes` |
//! | Alias expansion follows the ranked declaration identity. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_visibility.rs::hidden_declarations_rank_below_inaccessible_ones` |
//! | Value-class projection defers unused arguments across wrapper layers. | generated-input properties | REQ-9889 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_value_class_wrappers.rs::value_class_unboxing_defers_unused_generic_arguments` |
//! | Mutually recursive value-class representations terminate. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_value_class_wrappers.rs::mutually_recursive_value_class_representation_terminates` |
//! | Repeated wrapper applications match the compiler ABI. | pure data structure or algorithm | — | `tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_value_class_wrappers.rs::repeated_value_class_applications_keep_the_compiler_representation` |

pub mod expanded_type;
pub mod jvm_projection;
pub mod override_visibility;
pub mod type_aliases;

pub use expanded_type::{ExpandedType, expand_kotlin_type, item_loc_class_path};
pub use override_visibility::OverrideVisibilityIndex;
pub use type_aliases::{
    AliasError, ClassifierLookup, ClassifierScope, ExpandedAlias, ExpandedAliasType,
    ExpandedFunctionType, ExpandedTypeArg, MAX_ALIAS_EXPANSION_DEPTH, MAX_ALIAS_EXPANSION_NODES,
    MAX_TYPE_REF_NODES, TypeAliasDecl, TypeAliasLoc, alias_on_cycle, aliased_type,
    aliased_with_params, class_and_enclosing, classifier_in_declaration_scope,
    companion_classifier_scope, declared_type_alias, declared_type_alias_names,
    enclosing_type_alias_at, enclosing_type_alias_in_scope, enclosing_type_alias_named,
    enclosing_type_alias_named_in_header, expand_enclosing_type_alias, expand_type_alias,
    expand_type_alias_loc, expanded_alias_decl, hidden_type_alias_visibility, imported_type_alias,
    lookup_kotlin_classifier, lookup_kotlin_inherited_classifier, package_type_alias,
    resolve_kotlin_classifier, resolve_kotlin_classifier_with_imports, source_alias_at,
    source_alias_item, star_imported_classifier, type_alias_api_availability, type_alias_decl,
    type_alias_in_declaration_scope, type_alias_in_scope, type_alias_name, type_alias_named,
    value_of_ambiguous_classifier,
};

fn jvm_projection_tree(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> &std::sync::Arc<vlie_item_tree::ItemTree> {
    &jvm_projection::jvm_projection(db, file).tree
}

fn jvm_projection_kotlin_decl(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    class: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> vlie_declaration_index::KotlinDecl {
    jvm_projection::jvm_projection(db, file).kotlin_decl(class, member_index)
}

fn expand_alias_in_impl<'db>(
    db: &'db dyn vlie_salsa::Db,
    scope: vlie_declaration_index::TypeScope<'_, 'db>,
    ty: &vlie_item_tree::TypeRef,
) -> Option<vlie_item_tree::TypeRef> {
    let alias = type_aliases::type_alias_in_declaration_scope(db, scope, ty)?;
    type_aliases::expand_type_alias_loc(db, scope.file, alias, ty)
}

inventory::submit! {
    vlie_declaration_index::KotlinDefPort {
        jvm_projection_tree,
        jvm_projection_kotlin_decl,
        expand_alias_in: expand_alias_in_impl,
    }
}
