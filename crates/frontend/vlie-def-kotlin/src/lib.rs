// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin-specific declaration semantics: type alias expansion, expanded types,
//! JVM projection, and override visibility for the Vlie platform.

#[cfg(test)]
use vlie_test_support as _;

pub(crate) use vlie_def_model::*;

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
) -> &std::sync::Arc<vlie_def_item_tree::ItemTree> {
    &jvm_projection::jvm_projection(db, file).tree
}

fn jvm_projection_kotlin_decl(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    class: &vlie_def_model::ItemLoc,
    member_index: u32,
) -> vlie_def_model::KotlinDecl {
    jvm_projection::jvm_projection(db, file).kotlin_decl(class, member_index)
}

fn expand_alias_in_impl<'db>(
    db: &'db dyn vlie_salsa::Db,
    scope: vlie_def_model::TypeScope<'_, 'db>,
    ty: &vlie_def_item_tree::TypeRef,
) -> Option<vlie_def_item_tree::TypeRef> {
    let alias = type_aliases::type_alias_in_declaration_scope(db, scope, ty)?;
    type_aliases::expand_type_alias_loc(db, scope.file, alias, ty)
}

inventory::submit! {
    vlie_def_model::KotlinDefPort {
        jvm_projection_tree,
        jvm_projection_kotlin_decl,
        expand_alias_in: expand_alias_in_impl,
    }
}
