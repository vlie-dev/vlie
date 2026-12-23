// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a written Kotlin type is `Unit` or `Nothing` once its typealiases
//! are expanded, as kotlinc's `fullyExpandedType` sees it.
//!
//! The expansion and the name lookup are those of every declaration's types,
//! read from item trees, so a check on a function's written return type needs
//! neither a resolved model nor a syntax node.

use vlie_salsa::{Db, FileId, TypeId};

use crate::decl_provider::{expand_alias_in, resolve_type_ref_to_id};
use crate::decl_queries::{ClassViewKey, FileTypes, declared_nested_type_id_in, type_decl_in};
use crate::item_tree::{ClassItem, Item, ItemTree, MemberItem, Name, Nullability, TypeRef};
use crate::queries::{file_header, item_tree};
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
    let header = file_header(db, source);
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
    let expanded = expand_alias_in(db, &header, written, &enclosing);
    let target = peel(expanded.as_ref().unwrap_or(written));
    if !matches!(target, TypeRef::Named { nullable, .. } if *nullable != Nullability::Nullable) {
        return ExpandedType::Other;
    }
    let Some(class) = resolve_type_ref_to_id(db, &header, target, &enclosing)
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
    use crate::item_tree::{Item, ItemTree, MemberItem};
    use vlie_salsa::TestDb;

    /// The method `name` of the class `path` names.
    fn method_return(tree: &ItemTree, path: &[Name], name: &str) -> Option<TypeRef> {
        let mut members = None;
        for class_name in path {
            let class = match members {
                None => tree.items.iter().find_map(|item| match item {
                    Item::Class(class) if class.name.as_ref() == Some(class_name) => Some(class),
                    _ => None,
                }),
                Some(_) => None,
            };
            members = class.map(|class| &class.members);
        }
        members?.iter().find_map(|m| match m {
            MemberItem::Method(f) if f.name.as_str() == name => f.return_type.clone(),
            _ => None,
        })
    }

    /// The expansion of function `name`'s return type in the last file of
    /// `files`, which sit in one workspace.
    fn expansion(files: &[&str], name: &str, nested_in: &[&str]) -> ExpandedType {
        let mut db = TestDb::new();
        let mut last = None;
        for text in files {
            last = Some(db.add_kotlin(text));
        }
        db.seal_workspace();
        let (source, file) = last.expect("a file");
        let tree = item_tree(db.db(), source);
        let path: Vec<Name> = nested_in.iter().map(|n| Name::new(*n)).collect();
        let ret = tree
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name.as_str() == name => f.return_type.clone(),
                _ => None,
            })
            .or_else(|| method_return(tree, &path, name))
            .expect("a function with a return type");
        assert!(matches!(ret, TypeRef::Named { .. }));
        expand_kotlin_type(db.db(), file, &path, &ret)
    }

    #[test]
    fn an_alias_of_another_file_in_the_package_expands() {
        let aliases = "package p\ntypealias Done = Unit\ntypealias Gone = Nothing\n";
        let user = "package p\nfun f(): Done {}\nfun g(): Gone { while (true) {} }\n";
        assert_eq!(expansion(&[aliases, user], "f", &[]), ExpandedType::Unit);
        assert_eq!(expansion(&[aliases, user], "g", &[]), ExpandedType::Nothing);
    }

    #[test]
    fn an_imported_alias_expands_under_its_own_or_a_renamed_name() {
        let aliases = "package q\ntypealias Done = Unit\n";
        let user = "package p\nimport q.Done\nimport q.Done as Complete\n\
                    fun f(): Done {}\nfun g(): Complete {}\nfun h(): q.Done {}\n";
        for name in ["f", "g", "h"] {
            assert_eq!(expansion(&[aliases, user], name, &[]), ExpandedType::Unit);
        }
        let star = "package p\nimport q.*\nfun f(): Done {}\n";
        assert_eq!(expansion(&[aliases, star], "f", &[]), ExpandedType::Unit);
    }

    #[test]
    fn a_nested_alias_or_class_of_the_same_name_is_scoped() {
        let source = "class A { typealias R = Unit\n fun f(): R {} }\n\
                      class B { typealias R = Int\n fun f(): R { return 1 } }\n\
                      typealias Res = Unit\n\
                      class K { class Res\n fun f(): Res {} }\n";
        assert_eq!(expansion(&[source], "f", &["A"]), ExpandedType::Unit);
        assert_eq!(expansion(&[source], "f", &["B"]), ExpandedType::Other);
        assert_eq!(expansion(&[source], "f", &["K"]), ExpandedType::Other);
    }

    #[test]
    fn nullable_generic_and_cyclic_aliases() {
        let source = "typealias Maybe = Unit?\ntypealias Gen<T> = Unit\n\
                      typealias Param<T> = T\ntypealias Loop = Cycle\ntypealias Cycle = Loop\n\
                      fun a(): Maybe {}\nfun b(): Gen<Int> {}\nfun c(): Param<Unit> {}\n\
                      fun d(): Loop {}\n";
        assert_eq!(expansion(&[source], "a", &[]), ExpandedType::Other);
        assert_eq!(expansion(&[source], "b", &[]), ExpandedType::Unit);
        assert_eq!(expansion(&[source], "c", &[]), ExpandedType::Unit);
        assert_eq!(expansion(&[source], "d", &[]), ExpandedType::Other);
    }
}
