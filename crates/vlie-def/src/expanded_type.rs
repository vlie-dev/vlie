// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a written Kotlin type is `Unit` or `Nothing` once its typealiases
//! are expanded, as kotlinc's `fullyExpandedType` sees it.
//!
//! The expansion and the name lookup are those of every declaration's types,
//! read from item trees, so a check on a function's written return type needs
//! neither a resolved model nor a syntax node.

use vlie_salsa::{Db, FileId, TypeId};

use crate::decl_provider::expand_alias_in;
use crate::decl_queries::{ClassViewKey, FileTypes, declared_nested_type_id_in, type_decl_in};
use crate::declaration_resolver::class_named;
use crate::item_tree::{ClassItem, Item, ItemTree, MemberItem, Name, Nullability, TypeRef};
use crate::queries::item_tree;
use crate::{ImportItem, ItemLoc, kotlin_builtin_type_id_from};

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
pub fn item_loc_class_path(tree: &ItemTree, loc: &ItemLoc) -> Vec<Name> {
    let mut path = Vec::new();
    let Some(Item::Class(first)) = tree.items.get(loc.top_level as usize) else {
        return path;
    };
    let mut class: &ClassItem = first;
    path.extend(class.name.clone());
    for &index in loc.nesting.iter() {
        match class.members.get(index as usize) {
            Some(MemberItem::Nested(nested)) => {
                class = nested;
                path.extend(class.name.clone());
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
    let TypeRef::Named {
        qualifier, name, ..
    } = written
    else {
        return ExpandedType::Other;
    };
    let Some(source) = db.lookup_file(file) else {
        return ExpandedType::Other;
    };
    let enclosing = enclosing_classes(db, file, item_tree(db, source), class_path);
    // A type parameter of an enclosing class shadows the file's names.
    let view = ClassViewKey::of_file(db, file);
    if qualifier.is_empty()
        && crate::enclosing_type_alias_named(db, file, &enclosing, written).is_none()
        && enclosing.iter().any(|&class| {
            let parameters = type_decl_in(db, view, class).type_params(db);
            parameters.iter().any(|p| p.name.as_str() == name.as_str())
        })
    {
        return ExpandedType::Other;
    }
    let expanded = expand_alias_in(db, file, written, &enclosing);
    let target = peel(expanded.as_ref().unwrap_or(written));
    if !matches!(target, TypeRef::Named { nullable, .. } if *nullable != Nullability::Nullable) {
        return ExpandedType::Other;
    }
    let Some(class) = class_named(db, file, &enclosing, target)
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
            None => crate::resolve_type_id_from(db, file, &package, name.as_str()),
            Some(&outer) => declared_nested_type_id_in(db, view, outer, name.as_str()),
        };
        let Some(next) = next else { break };
        classes.push(next);
    }
    classes.reverse();
    classes
}

/// The type under annotations and a definitely-non-null wrapper.
fn peel(ty: &TypeRef) -> &TypeRef {
    match ty {
        TypeRef::Annotated { inner, .. } => peel(inner),
        TypeRef::DefinitelyNonNull(inner) => peel(inner),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    /// The expansion of function `name`'s return type in the last file of
    /// `files`, which sit in one workspace.
    fn expansion(files: &[&str], name: &str) -> ExpandedType {
        let mut db = TestDb::new();
        let mut last = None;
        for text in files {
            last = Some(db.add_kotlin(text));
        }
        db.seal_workspace();
        let (source, file) = last.expect("a file");
        let tree = item_tree(db.db(), source);
        let ret = tree
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name.as_str() == name => f.return_type.clone(),
                _ => None,
            })
            .expect("a function with a return type");
        assert!(matches!(ret, TypeRef::Named { .. }));
        expand_kotlin_type(db.db(), file, &[], &ret)
    }

    #[test]
    fn an_invalid_nothing_return_alias_expands_for_recovery() {
        let aliases = "package p\ntypealias Gone = Nothing\n";
        let user = "package p\nfun g(): Gone { while (true) {} }\n";
        assert_eq!(expansion(&[aliases, user], "g"), ExpandedType::Nothing);
    }

    #[test]
    fn invalid_parameter_alias_expands_and_a_cycle_terminates() {
        let source = "typealias Param<T> = T\ntypealias Loop = Cycle\ntypealias Cycle = Loop\n\
                      fun c(): Param<Unit> {}\nfun d(): Loop {}\n";
        assert_eq!(expansion(&[source], "c"), ExpandedType::Unit);
        assert_eq!(expansion(&[source], "d"), ExpandedType::Other);
    }
}
