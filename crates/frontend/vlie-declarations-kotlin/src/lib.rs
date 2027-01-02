// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin type aliases, expanded alias types, JVM projection,
//! expect/actual index, and override visibility.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A class type parameter shadows a file alias across declaration edits. | incremental recomputation | REQ-6953 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_type_aliases.rs::declaration_alias_expansion_tracks_type_parameter_shadowing` |
//! | A nested alias RHS sees enclosing classifiers without capturing class parameters. | pure algorithm | REQ-6953 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_type_aliases.rs::nested_alias_rhs_uses_file_alias_across_enclosing_parameter` |
//! | A non-inner class boundary hides outer type parameters while retaining classifiers. | pure algorithm | REQ-6953 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_type_aliases.rs::class_alias_scope_respects_nested_capture_boundaries` |
//! | Class-header alias lookup respects outer capture and the header's own type parameters. | pure algorithm | REQ-6953 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_type_aliases.rs::class_header_alias_scope_respects_capture_boundaries` |
//! | Kotlin library alias declarations preserve metadata visibility. | bytecode decoding | — | `tests/crates/vlie-declaration-tests/tests/it/kotlin_type_aliases.rs::library_alias_declarations_preserve_metadata_visibility` |
//! | Library Kotlin metadata inner-class aliases preserve enclosing outer types and parameters. | bytecode decoding | REQ-6953 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_metadata_alias_lowering.rs::library_metadata_inner_class_alias_preserves_outer_type` |
//! | Library Kotlin metadata lowering decodes context parameters, rejects absent aliases, and propagates budget limits to the root. | bytecode decoding | REQ-6953 | `tests/crates/vlie-declaration-tests/tests/it/kotlin_metadata_alias_lowering.rs::library_metadata_context_params_absent_alias_and_budget_propagation` |
//! | Kotlin objects have one private constructor in the Java projection. | pure algorithm | REQ-3005 | `tests/crates/vlie-declaration-tests/tests/it/jvm_constructors.rs::an_object_has_one_private_constructor_for_java_alone` |
//! | Enum and sealed-class implicit private constructors appear in the Java view. | pure algorithm | REQ-3005 | `tests/crates/vlie-declaration-tests/tests/it/jvm_constructors.rs::a_class_kotlinc_gives_a_private_constructor_has_it_for_java` |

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
    companion_classifier_scope, declared_type_alias, enclosing_type_alias_in_scope,
    enclosing_type_alias_named, enclosing_type_alias_named_in_header, expand_enclosing_type_alias,
    expand_enclosing_type_alias_in_scope, expand_type_alias, expand_type_alias_loc,
    expand_type_alias_loc_resolved, expanded_alias_decl, lookup_kotlin_classifier,
    lookup_kotlin_classifier_including_inaccessible, lookup_kotlin_inherited_classifier,
    package_type_alias, resolve_kotlin_classifier, resolve_kotlin_classifier_with_imports,
    source_alias_at, source_alias_item, source_type_alias, star_imported_classifier,
    type_alias_api_availability, type_alias_decl, type_alias_in_declaration_scope,
    type_alias_in_scope, type_alias_name, type_alias_named, value_of_ambiguous_classifier,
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
