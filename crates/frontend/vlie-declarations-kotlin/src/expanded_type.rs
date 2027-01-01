// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a written Kotlin type is `Unit` or `Nothing` once its typealiases
//! are expanded, as kotlinc's `fullyExpandedType` sees it.
//!
//! The expansion and the name lookup are those of every declaration's types,
//! read from item trees, so a check on a function's written return type needs
//! neither a resolved model nor a syntax node.

use vlie_salsa::{Db, FileId, TypeId};

use vlie_declaration_index::decl_provider::expand_alias_in;
use vlie_declaration_index::decl_queries::{ClassViewKey, declared_nested_type_id_in};
use vlie_declaration_index::declaration_resolver::{TypeScope, class_named};
use vlie_declaration_index::kotlin_builtin_type_id_from;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::FileTypes;
use vlie_item_tree::ImportItem;
use vlie_item_tree::item_tree::{
    ClassItem, Item, ItemTree, MemberItem, Name, Nullability, TypeRef,
};
use vlie_item_tree::queries::item_tree;

/// What a written type is once its typealiases are expanded.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExpandedType {
    /// `kotlin.Unit`, not nullable.
    Unit,
    /// `kotlin.Nothing`, not nullable.
    Nothing,
    /// Any other type, a nullable one and one that doesn't resolve included.
    Other,
}

/// The names of the classes `loc` navigates to, outermost first.
/// Stops immediately if any outer or intermediate class has no name.
pub fn item_loc_class_path(tree: &ItemTree, loc: &ItemLoc) -> Vec<Name> {
    let mut path = Vec::new();
    let Some(Item::Class(first)) = tree.items.get(loc.top_level as usize) else {
        return path;
    };
    let Some(name) = &first.name else {
        return path;
    };
    let mut class: &ClassItem = first;
    path.push(name.clone());
    for &index in loc.nesting.iter() {
        match class.members.get(index as usize) {
            Some(MemberItem::Nested(nested)) => {
                let Some(name) = &nested.name else {
                    break;
                };
                class = nested;
                path.push(name.clone());
            }
            _ => break,
        }
    }
    path
}

/// Expand `ty`, written in `file` inside the classes `class_path` names
/// (outermost first), through typealiases of source and classpath.
///
/// A type is `Unit` or `Nothing` only when the expansion is non-null and names
/// it; a name that resolves to nothing is [`ExpandedType::Other`], never
/// guessed at.
pub fn expand_kotlin_type(
    db: &dyn Db,
    file: FileId,
    class_path: &[Name],
    ty: &TypeRef,
) -> ExpandedType {
    let written = peel(ty);
    let TypeRef::Named { .. } = written else {
        return ExpandedType::Other;
    };
    let Some(source) = db.lookup_file(file) else {
        return ExpandedType::Other;
    };
    let enclosing = enclosing_classes(db, file, item_tree(db, source), class_path);
    let scope = TypeScope::in_classes(db, file, &enclosing);
    if crate::type_aliases::type_parameter_shadows_type(db, scope, written) {
        return ExpandedType::Other;
    }
    let expanded = expand_alias_in(db, scope, written);
    let target = peel(expanded.as_ref().unwrap_or(written));
    if !matches!(target, TypeRef::Named { nullable, .. } if *nullable != Nullability::Nullable) {
        return ExpandedType::Other;
    }
    let Some(class) = class_named(db, scope, target)
        .or_else(|| unlisted_builtin(db, file, item_tree(db, source), target))
    else {
        return ExpandedType::Other;
    };
    let fqn = class.fqn(db);
    match (fqn.package.as_str(), &fqn.class_path[..]) {
        ("kotlin", [simple]) if simple.as_str() == "Unit" => ExpandedType::Unit,
        ("kotlin", [simple]) if simple.as_str() == "Nothing" => ExpandedType::Nothing,
        _ => ExpandedType::Other,
    }
}

/// The builtin `ty` names where no library declares the standard library's
/// classes: a simple name no import binds to something else, or one under
/// `kotlin`.
fn unlisted_builtin<'db>(
    db: &'db dyn Db,
    file: FileId,
    tree: &ItemTree,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty
    else {
        return None;
    };
    let imported = tree.imports.iter().any(|import| {
        matches!(import, ImportItem::Named { path, alias }
            if alias.as_ref().or(path.last()) == Some(name))
    });
    let under_kotlin = match &qualifier[..] {
        [] => !imported,
        [package] => package.as_str() == "kotlin",
        _ => false,
    };
    under_kotlin
        .then(|| kotlin_builtin_type_id_from(db, file, name.as_str()))
        .flatten()
}

/// The classes `class_path` names in `file`, innermost first, as far as they
/// resolve.
fn enclosing_classes<'db>(
    db: &'db dyn Db,
    file: FileId,
    tree: &ItemTree,
    class_path: &[Name],
) -> Vec<TypeId<'db>> {
    let view = ClassViewKey::of_file(db, file);
    let package = FileTypes::package(tree);
    let mut classes: Vec<TypeId<'db>> = Vec::new();
    for name in class_path {
        let next = match classes.last() {
            None => vlie_declaration_index::resolve_type_id_from(db, file, &package, name.as_str()),
            Some(&outer) => declared_nested_type_id_in(db, view, outer, name.as_str()),
        };
        let Some(next) = next else { break };
        classes.push(next);
    }
    classes.reverse();
    classes
}

/// The type under annotations and a definitely-non-null wrapper.
fn peel(mut ty: &TypeRef) -> &TypeRef {
    while let TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) = ty {
        ty = inner;
    }
    ty
}
