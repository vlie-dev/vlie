// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The known direct subtypes of a type: those the workspace declares, those
//! among the library classes the workspace reaches, and whether there can be
//! any other.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::DeclKind;
use vlie_item_tree::{ClassKind, Modifiers, Visibility};
use vlie_name_resolution::ImportTarget;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

use crate::supertypes::direct_supertypes;

pub mod workspace;

pub use workspace::workspace_named_subtypes_in_view;
pub use workspace::{file_named_types, warm_subtypes, workspace_subtypes};

/// The named subclasses of a sealed type available in a Kotlin compilation.
pub struct KotlinSealedSubtypes<'db> {
    /// Resolved direct subclasses.
    pub types: Vec<TypeId<'db>>,
    /// Whether every direct subclass is known in the Kotlin compilation.
    pub complete: bool,
    /// A concrete Java sealed class can itself be instantiated.
    pub includes_self: bool,
}

/// Kotlin source hierarchies use the named subtype index, without reading
/// bodies. Kotlin binaries use metadata, and Java types use permits.
pub fn kotlin_sealed_subtypes<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    tid: TypeId<'db>,
) -> Option<KotlinSealedSubtypes<'db>> {
    let view = ClassViewKey::of_file(db, from);
    let tid = vlie_declaration_index::canonical_in_view(db, view, tid);
    let decl = vlie_declaration_index::type_decl_in(db, view, tid);
    let (types, complete) = if let Some(types) = decl.kotlin_sealed_subtypes(db) {
        let complete = decl
            .kotlin_class_info()
            .is_some_and(|info| types.len() == info.sealed_subclasses.len());
        (types, complete)
    } else if let DeclOrigin::Source(file) = tid.origin(db)
        && db
            .lookup_file(file)
            .is_some_and(|source| source.language(db).is_kotlin())
    {
        if !decl.modifiers(db).is_sealed() {
            return None;
        }
        let types = workspace_named_subtypes_in_view(db, view, tid)
            .into_iter()
            .filter(|sub| match sub.origin_ref(db) {
                DeclOrigin::Source(file) => {
                    vlie_declaration_index::compilation_sees(db, from, *file)
                }
                _ => false,
            })
            .collect();
        (types, true)
    } else {
        vlie_name_resolution::permitted_subtypes_with_completeness(db, tid, from)?
    };
    Some(KotlinSealedSubtypes {
        types: types
            .into_iter()
            .map(|id| vlie_declaration_index::canonical_in_view(db, view, id))
            .collect(),
        complete: complete && !decl.modifiers(db).contains(Modifiers::EXPECT),
        includes_self: vlie_declaration_index::declaring_language(db, view, tid)
            == Some(vlie_salsa::Language::Java)
            && decl.kind(db) == DeclKind::Class
            && !decl.modifiers(db).contains(Modifiers::ABSTRACT),
    })
}

/// What [`known_subtypes`] answers about one type.
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct KnownSubtypes<'db> {
    /// The workspace's direct subtypes, as [`workspace_subtypes`] lists them.
    pub workspace: Arc<[TypeId<'db>]>,
    /// The direct subtypes among the library classes whose stubs the
    /// workspace's declarations load, and those a sealed library class
    /// permits.
    pub classpath: Arc<[TypeId<'db>]>,
    /// Whether no direct subtype can exist beyond the listed ones. A walk
    /// down a hierarchy is complete only if every type it visits is closed.
    pub closed: bool,
}

/// The direct subtypes of `tid` in the workspace and on the classpath, and
/// whether they are all there can be.
///
/// The library part holds the classes that the workspace's single-type
/// imports name and that its declared types extend or implement, with every
/// supertype of each. A method body adds none, so editing one doesn't run
/// this query again.
///
/// It reads the whole workspace, so a diagnostic calls it only from a check
/// that `vlie_salsa::check_enabled` let through.
#[salsa::tracked(returns(clone))]
pub fn known_subtypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> KnownSubtypes<'db> {
    // Nothing can name an anonymous class, so no index is built for one.
    if matches!(tid.origin(db), DeclOrigin::Anonymous { .. }) {
        return KnownSubtypes {
            workspace: Arc::from([]),
            classpath: Arc::from([]),
            closed: true,
        };
    }
    let mut classpath = classpath_subtypes(db)
        .get(&tid)
        .cloned()
        .unwrap_or_default();
    if matches!(tid.origin(db), DeclOrigin::Bytecode)
        && let Some(permitted) =
            vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, tid).permitted_subtypes(db)
    {
        for &sub in permitted.iter() {
            // A name the workspace also declares resolves to its source.
            if matches!(sub.origin(db), DeclOrigin::Bytecode) && !classpath.contains(&sub) {
                classpath.push(sub);
            }
        }
    }
    KnownSubtypes {
        workspace: workspace_subtypes(db, tid).into(),
        classpath: classpath.into(),
        closed: is_closed(db, tid),
    }
}

/// Whether every direct subtype `tid` can have is in the workspace or
/// listed by the class itself.
fn is_closed<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    match tid.origin(db) {
        DeclOrigin::Anonymous { .. } => true,
        DeclOrigin::Source(file) => db
            .lookup_file(file)
            .is_some_and(|source| is_closed_source(db, source, tid)),
        DeclOrigin::Bytecode => is_closed_library(db, tid),
        _ => false,
    }
}

fn is_closed_source<'db>(db: &'db dyn Db, file: SourceFile, tid: TypeId<'db>) -> bool {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let Some(class) = vlie_declaration_index::locate_class_path(tree, &tid.fqn(db).class_path)
        .and_then(|loc| vlie_declaration_index::navigate_class_item(tree, &loc))
    else {
        return false;
    };
    let modifiers = class.modifiers;
    if modifiers.contains(Modifiers::EXPECT) {
        return false;
    }
    let sealed_closed = modifiers.is_sealed()
        && (file.language(db).is_kotlin()
            || vlie_name_resolution::permitted_subtypes_with_completeness(
                db,
                tid,
                file.file_id(db),
            )
            .is_some_and(|(_, complete)| complete));
    match class.kind {
        // A class can implement an annotation interface (JLS 9.6).
        ClassKind::AnnotationDecl => false,
        // An enum's only subclasses are its constants' bodies, which the
        // body search lists.
        ClassKind::Enum | ClassKind::Record | ClassKind::Object | ClassKind::CompanionObject => {
            true
        }
        // A lambda can implement an interface that only its modifiers hide.
        ClassKind::Interface => sealed_closed,
        ClassKind::Class => {
            sealed_closed
                || modifiers.contains(Modifiers::FINAL)
                // Only its own file can extend a private class.
                || class.visibility == Visibility::Private
                || (file.language(db).is_kotlin()
                    && !modifiers.contains(Modifiers::OPEN)
                    && !modifiers.contains(Modifiers::ABSTRACT))
        }
    }
}

fn is_closed_library<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    let decl = vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, tid);
    let modifiers = decl.modifiers(db);
    match decl.kind(db) {
        DeclKind::AnnotationDecl | DeclKind::Error => false,
        _ if modifiers.is_sealed() => decl.permitted_subtypes(db).is_some(),
        DeclKind::Record | DeclKind::Object | DeclKind::CompanionObject => true,
        _ => modifiers.contains(Modifiers::FINAL),
    }
}

/// The library types `file`'s declarations load: those a single-type import
/// names and the direct supertypes of its named types.
#[salsa::tracked(returns(clone))]
fn file_library_types<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<[TypeId<'db>]> {
    let imports = vlie_name_resolution::file_import_map(db, file);
    let mut types: Vec<TypeId<'db>> = imports
        .explicit
        .values()
        .flatten()
        .filter_map(|target| match target {
            ImportTarget::Type(tid) => Some(*tid),
            _ => None,
        })
        .collect();
    types.extend(
        workspace::file_named_edges(db, file)
            .iter()
            .map(|(sup, _)| *sup),
    );
    types.retain(|tid| matches!(tid.origin_ref(db), DeclOrigin::Bytecode));
    // The imports come from a hash map, so their order says nothing.
    types.sort_unstable_by(|a, b| {
        let (af, bf) = (a.fqn_ref(db), b.fqn_ref(db));
        (af.package.as_str(), &af.class_path).cmp(&(bf.package.as_str(), &bf.class_path))
    });
    types.dedup();
    types.into()
}

/// The reverse of the supertype edges among the library classes the
/// workspace loads.
#[salsa::tracked(returns(clone))]
fn classpath_subtypes<'db>(db: &'db dyn Db) -> Arc<FxHashMap<TypeId<'db>, Vec<TypeId<'db>>>> {
    let files = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    let mut queue: Vec<TypeId<'db>> = Vec::new();
    for source in files.into_iter().filter_map(|file| db.lookup_file(file)) {
        queue.extend(file_library_types(db, source).iter().copied());
    }
    let mut seen: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut index: FxHashMap<TypeId<'db>, Vec<TypeId<'db>>> = FxHashMap::default();
    while let Some(sub) = queue.pop() {
        db.unwind_if_revision_cancelled();
        if !seen.insert(sub) {
            continue;
        }
        let mut seen_supers: FxHashSet<TypeId<'db>> = FxHashSet::default();
        for sup in direct_supertypes(db, ClassViewKey::POOL, sub) {
            if matches!(sup.origin_ref(db), DeclOrigin::Bytecode) && seen_supers.insert(sup) {
                index.entry(sup).or_default().push(sub);
                queue.push(sup);
            }
        }
    }
    Arc::new(index)
}
