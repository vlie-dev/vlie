// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A type's direct subtypes in the workspace: named ones from item trees,
//! and anonymous and local classes from bodies.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::Expr;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId};
use vlie_source_index::subtype_edges::{Subtype, file_type_edges, simple_name};
use vlie_source_index::word_filter::may_spell;

use crate::supertypes::direct_supertypes;

/// The workspace types that name `tid` as a direct supertype, anonymous
/// and local classes included (REQ-9850). The subtype edges select the files that
/// spell `tid`'s name as a supertype, which a warm start reads from the
/// store, and only their edges are resolved. A library type and the root of
/// a hierarchy, as `java.lang.Object` is, can also be the supertype of a class
/// that spells none, so their named subtypes come from every file's resolved
/// edges.
pub fn workspace_subtypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    if matches!(
        tid.origin_ref(db),
        DeclOrigin::Anonymous { .. } | DeclOrigin::Error
    ) {
        return Vec::new();
    }
    let mut found = workspace_named_subtypes_of(db, tid);
    found.extend(body_subtypes(db, tid).iter().copied());
    found
}

/// The named direct subtypes, without reading any function bodies.
pub fn workspace_named_subtypes_of<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    workspace_named_subtypes_in_view(db, ClassViewKey::POOL, tid)
}

/// The named direct subtypes whose supertype canonicalizes to `tid` in `view`,
/// without reading any function bodies.
pub fn workspace_named_subtypes_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let mut found = Vec::new();
    if matches!(
        tid.origin_ref(db),
        DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. } | DeclOrigin::Error
    ) {
        return found;
    }
    let matches_tid = |sup: TypeId<'db>| {
        sup == tid
            || (view != ClassViewKey::POOL
                && vlie_declaration_index::canonical_in_view(db, view, sup) == tid)
    };
    if let Some(name) = tid.fqn_ref(db).class_path.last()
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
                    .filter(|(sup, _)| matches_tid(*sup))
                    .map(|(_, sub)| *sub),
            );
        }
    } else if view == ClassViewKey::POOL {
        found.extend(workspace_named_subtypes(db).get(&tid).into_iter().flatten());
    } else {
        for (&sup, subs) in workspace_named_subtypes(db).iter() {
            if matches_tid(sup) {
                found.extend(subs.iter().copied());
            }
        }
    }
    found
}

/// The anonymous and local classes that extend or implement `tid`. The
/// stored edges leave them out, since only a full parse finds them
/// (REQ-1007).
#[salsa::tracked(returns(clone))]
fn body_subtypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Arc<[TypeId<'db>]> {
    let mut found = Vec::new();
    for &source in body_subtype_files(db, tid).iter() {
        found.extend(
            file_body_edges(db, source)
                .iter()
                .filter(|(sup, _)| *sup == tid)
                .map(|(_, sub)| *sub),
        );
    }
    found.into()
}

/// The files whose word filter holds the name of `tid`, whose bodies can
/// declare a subtype of it. It is a query of its own, so an edit that leaves
/// the list equal doesn't run its readers again.
#[salsa::tracked(returns(clone))]
fn body_subtype_files<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Arc<[SourceFile]> {
    let Some(name) = tid.fqn(db).class_path.last().cloned() else {
        return Arc::from([]);
    };
    // A body can name the supertype through a Kotlin typealias declared in
    // another file, so a file that spells an alias of the name is read too.
    let spelled = workspace_spelled_subtypes(db);
    let names = spellings_through_aliases(&spelled, name);
    spelled
        .sources
        .iter()
        .copied()
        .filter(|&source| may_spell(db, source, &names))
        .collect()
}

/// Whether every subtype of `tid` spells it: a workspace type that isn't an
/// implicit root.
fn is_spelled<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    matches!(
        tid.origin(db),
        DeclOrigin::Source(_) | DeclOrigin::Local { .. }
    ) && !is_implicit_root(&tid.fqn(db))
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
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    seen.insert(name.clone());
    let mut names = vec![name];
    let mut at = 0;
    while let Some(aliases) = names.get(at).map(|name| spelled.aliases.get(name)) {
        for alias in aliases.into_iter().flatten() {
            if seen.insert(alias.clone()) {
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
    for aliases in spelled.aliases.values_mut() {
        aliases.sort_unstable();
        aliases.dedup();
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
pub(super) fn file_named_edges<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> Arc<[(TypeId<'db>, TypeId<'db>)]> {
    edges_of(db, file_named_types(db, file))
}

/// The named types declared by a workspace file, including nested types.
pub fn file_named_types<'db>(db: &'db dyn Db, file: SourceFile) -> Vec<TypeId<'db>> {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let file_id = file.file_id(db);
    let package = file_package(tree);
    let mut steps: Vec<_> = tree
        .items
        .iter()
        .rev()
        .filter_map(|item| match item {
            vlie_item_tree::Item::Class(class) => Some((class.as_ref(), Vec::<SmolStr>::new())),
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
                    vlie_item_tree::MemberItem::Nested(nested) => {
                        Some((nested.as_ref(), path.clone()))
                    }
                    _ => None,
                }),
        );
    }
    types
}

/// The `(supertype, subtype)` edges of the anonymous and local classes in
/// `file`'s bodies: those of its functions, constructors, property values,
/// accessors and class initializations at any depth, its Java field
/// initializers and its annotations' element values.
#[salsa::tracked(returns(clone))]
fn file_body_edges<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<[(TypeId<'db>, TypeId<'db>)]> {
    let mut bodies = vlie_hir_queries::file_functions(db, file);
    bodies.extend(vlie_hir_queries::file_field_initializers(db, file));
    bodies.extend(vlie_hir_queries::file_annotation_bodies(db, file));
    let mut types = Vec::new();
    for func in bodies {
        let body = vlie_hir_queries::function_body(db, func);
        for (_, expr) in body.body.exprs.iter() {
            if let Expr::NewAnonymous {
                anonymous_type_id, ..
            } = expr
            {
                types.push(*anonymous_type_id);
            }
        }
        types.extend(
            (0u32..)
                .take(body.body.local_classes.len())
                .filter_map(|at| vlie_hir_queries::local_class_type_id(db, &body.body, func, at)),
        );
    }
    edges_of(db, types)
}

/// The package `tree` declares, dotted.
fn file_package(tree: &vlie_item_tree::ItemTree) -> SmolStr {
    let segments = tree.package.iter().flat_map(|package| package.segments());
    segments
        .map(|name| name.as_str())
        .collect::<Vec<_>>()
        .join(".")
        .into()
}

fn edges_of<'db>(db: &'db dyn Db, types: Vec<TypeId<'db>>) -> Arc<[(TypeId<'db>, TypeId<'db>)]> {
    let mut edges = Vec::new();
    for sub in types {
        let mut seen_supers = FxHashSet::default();
        for sup in direct_supertypes(db, ClassViewKey::POOL, sub) {
            if seen_supers.insert(sup) {
                edges.push((sup, sub));
            }
        }
    }
    edges.into()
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

#[cfg(test)]
mod tests {
    use vlie_salsa::{Language, TestDb};

    use super::*;

    /// A Kotlin typealias of a name spells it too.
    #[test]
    fn a_typealias_spells_its_type() {
        let mut db = TestDb::new();
        let text = "package p\ninterface Callback\ntypealias Handler = Callback\n";
        db.add_file_at("src/p/Decl.kt", text, Language::Kotlin);
        db.seal_workspace();
        let spelled = workspace_spelled_subtypes(db.db());
        assert_eq!(
            spellings_through_aliases(&spelled, "Callback".into()),
            ["Callback", "Handler"]
        );
    }
}
