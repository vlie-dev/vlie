// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filtering and ordering declaration candidates in a reader's scope.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_declaration_visibility::{
    compilation_id_distance, compilation_of_file, filter_module_visible,
};
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use super::indexed_file_types;
use super::{ClassViewKey, class_item_for_fqn};

/// The candidates for one qualified name that a file in `from` sees, best
/// first (ADR-0387): its own module's declaration, then its dependencies' in
/// the order they are listed, then a declaration in a module whose edges are
/// unknown, which every module sees. A file whose own module has unknown
/// edges sees every candidate in index order, because nothing says what it
/// is compiled against. A Kotlin file sees no Kotlin source facade class,
/// which only Java names.
///
/// Where the file's compilation sees an `expect` class and its `actual`, the
/// `actual` alone is a candidate, as both declare one class.
pub fn visible_types<'db>(
    db: &'db dyn Db,
    from: FileId,
    candidates: &[TypeId<'db>],
) -> SmallVec<[TypeId<'db>; 1]> {
    let mut visible = visible_declarations(db, from, candidates);
    if visible.len() > 1 {
        let view = ClassViewKey::of_file(db, from);
        let all: FxHashSet<_> = visible.iter().copied().collect();
        visible.retain(|tid| {
            crate::actuals::actual_in_view(db, view, *tid)
                .is_none_or(|actual| !all.contains(&actual))
        });
    }
    visible
}

/// [`visible_types`] with an `expect` class beside its `actual`.
fn visible_declarations<'db>(
    db: &'db dyn Db,
    from: FileId,
    candidates: &[TypeId<'db>],
) -> SmallVec<[TypeId<'db>; 1]> {
    // A Kotlin source file's facade class is a name only Java sees, as
    // kotlinc resolves no `BoxKt` from Kotlin (SPC-0600).
    let named_by_kotlin: SmallVec<[TypeId<'db>; 1]>;
    let candidates = if is_kotlin_file(db, from) {
        let named: SmallVec<[TypeId<'db>; 1]> = candidates
            .iter()
            .copied()
            .filter(|&tid| !is_kotlin_source_facade(db, tid))
            .collect();
        // An internal class of a module this one is no friend of counts only
        // where nothing else has the name: it then resolves, and what uses it
        // reports the access. The written visibility is an index-level fact:
        // augmentation itself resolves annotation names through this filter.
        let readable: SmallVec<[TypeId<'db>; 1]> = named
            .iter()
            .copied()
            .filter(|&tid| match tid.origin(db) {
                DeclOrigin::Source(owner) => {
                    vlie_salsa::can_read_internal(db, from, owner)
                        || db.lookup_file(owner).is_none_or(|source| {
                            class_item_for_fqn(item_tree(db, source), tid.fqn_ref(db)).is_none_or(
                                |class| class.visibility != vlie_item_tree::Visibility::Internal,
                            )
                        })
                }
                _ => true,
            })
            .collect();
        named_by_kotlin = if readable.is_empty() { named } else { readable };
        &named_by_kotlin[..]
    } else {
        candidates
    };
    // ADR-0437: within one module, a file sees only its own compilation's
    // declarations and those of the compilations it depends on, preferring
    // its own file and closer compilations over dependencies (e.g., MR-JAR
    // overlay classes in `compile-java11` over `main`). A file no
    // compilation owns sees as the compilation its class view reads
    // through, so a lookup and a view of one file agree.
    let in_compilation: SmallVec<[TypeId<'db>; 1]>;
    let candidates = match db
        .file_compilations()
        .and_then(|compilations| Some((compilations, compilation_of_file(db, from)?)))
    {
        Some((compilations, from_comp)) => {
            let mut ranked: SmallVec<[((u32, u32), TypeId<'db>); 1]> = candidates
                .iter()
                .copied()
                .filter_map(|tid| match tid.origin(db) {
                    DeclOrigin::Source(file) => {
                        let dist = compilation_id_distance(db, compilations, &from_comp, file)?;
                        let file_rank = u32::from(!vlie_salsa::same_declaring_file(db, file, from));
                        Some(((dist, file_rank), tid))
                    }
                    _ => Some(((u32::MAX, 1), tid)),
                })
                .collect();
            if ranked.len() > 1 {
                ranked.sort_by_key(|(rank, _)| *rank);
            }
            in_compilation = ranked.into_iter().map(|(_, tid)| tid).collect();
            &in_compilation[..]
        }
        None => candidates,
    };
    let Some(module) = db
        .module_assignments()
        .and_then(|assignments| assignments.module_of(db, from))
    else {
        return candidates.iter().copied().collect();
    };
    let reader = compilation_of_file(db, from);
    filter_module_visible(db, &module, reader.as_ref(), candidates)
}

/// Whether `file` is Kotlin source, a script included.
fn is_kotlin_file(db: &dyn Db, file: FileId) -> bool {
    db.lookup_file(file).is_some_and(|sf| {
        matches!(
            sf.language(db),
            vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
        )
    })
}

/// Whether `tid` is the facade class of a Kotlin source file.
fn is_kotlin_source_facade(db: &dyn Db, tid: TypeId<'_>) -> bool {
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return false;
    };
    let Some(source) = db.lookup_file(file) else {
        return false;
    };
    if source.language(db) != vlie_salsa::Language::Kotlin {
        return false;
    }
    let [name] = &*tid.fqn_ref(db).class_path else {
        return false;
    };
    // Use the same raw names as the workspace index. Resolving a full type
    // here would re-enter declaration augmentation during annotation lookup.
    let types = indexed_file_types(db, source);
    types.kotlin_facade.as_ref() == Some(name) && !types.classes.contains(name)
}
