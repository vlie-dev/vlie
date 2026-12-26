// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A type's direct subtypes in the workspace, named and anonymous.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_hir::Expr;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId};

use super::supertypes;
use crate::subtype_edges::{Subtype, file_type_edges, simple_name};

/// The workspace types that name `tid` as a direct supertype, anonymous
/// classes included (REQ-9850). The subtype edges select the files that
/// spell `tid`'s name as a supertype, which a warm start reads from the
/// store, and only their edges are resolved. A library type and the root of
/// a hierarchy, as `java.lang.Object` is, can also be the supertype of a class
/// that spells none, so their named subtypes come from every file's resolved
/// edges.
pub fn subtypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    let mut found = Vec::new();
    if let Some(name) = tid.fqn(db).class_path.last()
        && is_spelled(db, tid)
    {
        let spelled = workspace_spelled_subtypes(db);
        let names = spellings_through_aliases(&spelled, name.clone());
        let mut files: Vec<u32> = names
            .iter()
            .filter_map(|name| spelled.files.get(name))
            .flatten()
            .copied()
            .collect();
        files.sort_unstable();
        files.dedup();
        for source in files
            .iter()
            .filter_map(|&at| spelled.sources.get(at as usize))
        {
            found.extend(
                file_named_edges(db, *source)
                    .iter()
                    .filter(|(sup, _)| *sup == tid)
                    .map(|(_, sub)| *sub),
            );
        }
    } else {
        found.extend(workspace_named_subtypes(db).get(&tid).into_iter().flatten());
    }
    found.extend(anonymous_subtypes(db, tid).iter().copied());
    found
}

/// The anonymous classes that extend or implement `tid`, from the bodies
/// of the files whose word filter holds its name. The stored edges leave
/// anonymous classes out, since only a full parse finds them (REQ-1007).
#[salsa::tracked(returns(clone))]
fn anonymous_subtypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Arc<[TypeId<'db>]> {
    let Some(name) = tid.fqn(db).class_path.last().cloned() else {
        return Arc::from([]);
    };
    // An object expression can name the supertype through a Kotlin
    // typealias declared in another file, so a file that spells an alias of
    // the name is read too.
    let spelled = workspace_spelled_subtypes(db);
    let names = spellings_through_aliases(&spelled, name);
    let mut found = Vec::new();
    for &source in &spelled.sources {
        if !crate::word_filter::may_spell(db, source, &names) {
            continue;
        }
        found.extend(
            file_anonymous_edges(db, source)
                .iter()
                .filter(|(sup, _)| *sup == tid)
                .map(|(_, sub)| *sub),
        );
    }
    found.into()
}

/// Whether every subtype of `tid` spells it: a workspace type that isn't an
/// implicit root.
fn is_spelled<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    matches!(tid.origin(db), DeclOrigin::Source(_)) && !is_implicit_root(&tid.fqn(db))
}

/// Whether a class that names no such supertype can still extend the class
/// `fqn` names: the root of the Java and Kotlin hierarchies, and what every
/// enum, record and annotation extends (JLS 8.1.4, 8.9, 8.10, 9.6). A
/// workspace that holds a class library's sources declares these itself.
fn is_implicit_root(fqn: &FqName) -> bool {
    let [name] = &*fqn.class_path else {
        return false;
    };
    matches!(
        (fqn.package.as_str(), name.as_str()),
        ("java.lang", "Object" | "Enum" | "Record")
            | ("java.lang.annotation", "Annotation")
            | ("kotlin", "Any" | "Enum" | "Annotation")
    )
}

/// `name` and every Kotlin typealias that names it, directly or through
/// another alias, by the simple name the alias's type spells. The match is
/// by name, so it can take in an alias of another type of that name; the
/// edges read from the files it selects still compare resolved types.
fn spellings_through_aliases(spelled: &SpelledSubtypes, name: SmolStr) -> Vec<SmolStr> {
    let mut names = vec![name];
    let mut at = 0;
    while let Some(aliases) = names.get(at).map(|name| spelled.aliases.get(name)) {
        for alias in aliases.into_iter().flatten() {
            if !names.contains(alias) {
                names.push(alias.clone());
            }
        }
        at += 1;
    }
    names
}

/// The workspace's subtype edges by the simple name each supertype is
/// spelled with.
#[derive(Default, PartialEq, Eq)]
struct SpelledSubtypes {
    /// The workspace's files, in its order.
    sources: Vec<SourceFile>,
    /// The positions in `sources` of the files with a named type that spells
    /// the supertype.
    files: FxHashMap<SmolStr, Vec<u32>>,
    /// The Kotlin type aliases, nested ones included, that name it.
    aliases: FxHashMap<SmolStr, Vec<SmolStr>>,
}

/// Join every file's subtype edges by supertype, reading no body.
#[salsa::tracked(returns(clone))]
fn workspace_spelled_subtypes(db: &dyn Db) -> Arc<SpelledSubtypes> {
    let mut spelled = SpelledSubtypes {
        sources: db
            .workspace()
            .map(|w| w.files(db).to_vec())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|file| db.lookup_file(file))
            .collect(),
        ..SpelledSubtypes::default()
    };
    for (at, &source) in (0u32..).zip(&spelled.sources) {
        for edges in file_type_edges(db, source).iter() {
            for supertype in &edges.supertypes {
                match &edges.subtype {
                    Subtype::Alias(alias) => spelled
                        .aliases
                        .entry(supertype.clone())
                        .or_default()
                        .push(simple_name(alias).into()),
                    Subtype::Class(_) => {
                        let files = spelled.files.entry(supertype.clone()).or_default();
                        if files.last() != Some(&at) {
                            files.push(at);
                        }
                    }
                }
            }
        }
    }
    Arc::new(spelled)
}

/// Build the index of the workspace's named subtypes, which
/// implementations, the type hierarchy and the implementations lens read.
pub fn warm_subtypes(db: &dyn Db) {
    workspace_spelled_subtypes(db);
    workspace_named_subtypes(db);
}

/// The `(supertype, subtype)` edges of the named types `file` declares,
/// nested ones included, from its item tree.
#[salsa::tracked(returns(clone))]
fn file_named_edges<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<[(TypeId<'db>, TypeId<'db>)]> {
    edges_of(db, file_named_types(db, file))
}

/// The named types declared by a workspace file, including nested types.
pub(crate) fn file_named_types<'db>(db: &'db dyn Db, file: SourceFile) -> Vec<TypeId<'db>> {
    let tree = vlie_def::queries::item_tree(db, file);
    let file_id = file.file_id(db);
    let package = crate::navigation::file_package(db, file);
    let mut steps: Vec<_> = tree
        .items
        .iter()
        .rev()
        .filter_map(|item| match item {
            vlie_def::Item::Class(class) => Some((class.as_ref(), Vec::<SmolStr>::new())),
            _ => None,
        })
        .collect();
    let mut types = Vec::new();
    while let Some((class, mut path)) = steps.pop() {
        let Some(name) = &class.name else { continue };
        path.push(name.as_str().into());
        let fqn = FqName::new(package.clone(), path.clone().into_boxed_slice());
        types.push(TypeId::new(db, DeclOrigin::Source(file_id), fqn));
        steps.extend(
            class
                .members
                .iter()
                .rev()
                .filter_map(|member| match member {
                    vlie_def::MemberItem::Nested(nested) => Some((nested.as_ref(), path.clone())),
                    _ => None,
                }),
        );
    }
    types
}

/// The `(supertype, subtype)` edges of the anonymous classes in `file`'s
/// bodies, Java field initializers included, which lowering every body
/// finds, a Kotlin property initializer's, accessor's, `init` block's and
/// default value's included.
#[salsa::tracked(returns(clone))]
fn file_anonymous_edges<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> Arc<[(TypeId<'db>, TypeId<'db>)]> {
    let mut types = Vec::new();
    // Every body: a method's, and a Java field's initializer, which can hold
    // an anonymous class too.
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        for (_, expr) in body.body.exprs.iter() {
            if let Expr::NewAnonymous {
                anonymous_type_id, ..
            } = expr
            {
                types.push(*anonymous_type_id);
            }
        }
    }
    edges_of(db, types)
}

fn edges_of<'db>(db: &'db dyn Db, types: Vec<TypeId<'db>>) -> Arc<[(TypeId<'db>, TypeId<'db>)]> {
    types
        .into_iter()
        .flat_map(|sub| supertypes(db, sub).into_iter().map(move |sup| (sup, sub)))
        .collect()
}

/// Every named workspace type's direct subtypes, by supertype: the reverse
/// of the item trees' supertype edges. An edit recomputes the edited file's
/// edges and this join.
#[salsa::tracked(returns(clone))]
fn workspace_named_subtypes<'db>(db: &'db dyn Db) -> Arc<FxHashMap<TypeId<'db>, Vec<TypeId<'db>>>> {
    let mut index: FxHashMap<TypeId<'db>, Vec<TypeId<'db>>> = FxHashMap::default();
    let files = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    for file in files {
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        for &(sup, sub) in file_named_edges(db, source).iter() {
            index.entry(sup).or_default().push(sub);
        }
    }
    Arc::new(index)
}

/// [`spellings_through_aliases`] over the workspace's edges.
#[cfg(test)]
pub(super) fn spellings_of(db: &dyn Db, name: SmolStr) -> Vec<SmolStr> {
    spellings_through_aliases(&workspace_spelled_subtypes(db), name)
}
