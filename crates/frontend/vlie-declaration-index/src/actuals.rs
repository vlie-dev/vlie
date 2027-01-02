// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `actual` class a compilation reads for an `expect` class.
//!
//! A common source set declares an `expect` class and each platform source
//! set that refines it supplies the `actual`. Both have the same qualified
//! name, and a compilation that sees the two reads the implementing class,
//! including the target class of an actual typealias,
//! wherever that name appears: in its own files and in the signatures of the
//! common declarations it reads. [`crate::canonical_in_view`] applies the
//! substitution.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::decl_queries::compilation_distance;
use crate::{ClassViewKey, workspace_type_index};
use vlie_declaration_types::TypeAliasLoc;
use vlie_item_tree::queries::item_tree;
use vlie_item_tree::{ClassItem, Item, Modifiers};
use vlie_workspace_type_index::source_package_aliases;

/// Files of a source set another compilation refines that declare a
/// top-level `expect` class. Empty in a workspace with no refinement edge,
/// which then reads no item tree here.
#[salsa::tracked(returns(ref))]
fn expect_class_files(db: &dyn Db) -> FxHashSet<FileId> {
    let (Some(workspace), Some(table)) = (db.workspace(), db.file_compilations()) else {
        return FxHashSet::default();
    };
    let refinement = table.refinement(db);
    if refinement.is_empty() {
        return FxHashSet::default();
    }
    let by_file = table.by_file(db);
    workspace
        .files(db)
        .iter()
        .copied()
        .filter(|file| by_file.get(file).is_some_and(|id| refinement.is_shared(id)))
        .filter(|&file| vlie_salsa::declaring_file(db, file) == file)
        .filter(|&file| {
            db.lookup_file(file).is_some_and(|source| {
                source.language(db).is_kotlin()
                    && item_tree(db, source).items.iter().any(|item| {
                        matches!(item, Item::Class(class)
                            if class.modifiers.contains(Modifiers::EXPECT))
                    })
            })
        })
        .collect()
}

/// Whether the workspace declares an `expect` class a platform compilation
/// may read as its `actual`.
pub fn has_expect_classes(db: &dyn Db) -> bool {
    !expect_class_files(db).is_empty()
}

/// The `actual` class `view`'s compilation reads for `tid`, or `None` when
/// it reads `tid` itself. Only a class of a file that declares an `expect`
/// class costs a memo.
pub(crate) fn actual_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let DeclOrigin::Source(file) = tid.origin_ref(db) else {
        return None;
    };
    if view.compilation(db).is_none() || !expect_class_files(db).contains(file) {
        return None;
    }
    actual_class(db, view.declared(), tid)
}

/// The class `view`'s compilation reads for the `expect` class `tid`, or for
/// a class nested in one: the nearest visible `actual` of the same name in a
/// source set that refines the `expect`'s, including an actual typealias
/// with a class target. `None` when `tid` is no such
/// class or the compilation sees no `actual`, as a common one doesn't.
#[salsa::tracked(returns(copy), cycle_result = cyclic_actual_class)]
fn actual_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let DeclOrigin::Source(expect_file) = tid.origin(db) else {
        return None;
    };
    let table = db.file_compilations()?;
    let reader = view.compilation(db)?;
    let owner = table.compilation_of(db, expect_file)?;
    let fqn = tid.fqn(db);
    let (top, nested) = fqn.class_path.split_first()?;
    let expected = class_with(db, expect_file, top, Modifiers::EXPECT)?;
    let refinement = table.refinement(db);
    let distance = |file| {
        let id = table.compilation_of(db, file)?;
        refinement.refines(&id, &owner).then_some(())?;
        compilation_distance(db, reader, file)
    };
    let index = workspace_type_index(db);
    let classes = index
        .lookup(&fqn.package, top)
        .iter()
        .filter_map(|&candidate| {
            let DeclOrigin::Source(file) = candidate.origin(db) else {
                return None;
            };
            class_with(db, file, top, Modifiers::ACTUAL)?;
            Some((distance(file)?, ActualClassifier::Class(candidate)))
        });
    let aliases = source_package_aliases(db, &fqn.package, top).filter_map(|alias| {
        let distance = distance(alias.file)?;
        let tree = item_tree(db, db.lookup_file(alias.file)?);
        let Item::TypeAlias(item) = tree.items.get(alias.item_index as usize)? else {
            return None;
        };
        if !item.modifiers.contains(Modifiers::ACTUAL)
            || item.type_params.len() != expected.type_params.len()
        {
            return None;
        }
        Some((distance, ActualClassifier::Alias(alias.loc())))
    });
    let (_, actual) = classes
        .chain(aliases)
        .min_by_key(|(distance, _)| *distance)?;
    let actual = match actual {
        ActualClassifier::Class(class) => class,
        ActualClassifier::Alias(alias) => {
            crate::declaration_resolver::actual_typealias_target(db, alias)?
        }
    };
    nested.iter().try_fold(actual, |outer, name| {
        crate::declared_nested_type_id_in(db, view, outer, name)
    })
}

enum ActualClassifier<'db> {
    Class(TypeId<'db>),
    Alias(TypeAliasLoc<'db>),
}

// A malformed actual alias can refer back to the expected classifier while
// its target is being resolved. There is no actual class on that cycle.
fn cyclic_actual_class<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _view: ClassViewKey<'db>,
    _tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    None
}

/// The top-level class with the given name and modifier in its own file.
fn class_with<'db>(
    db: &'db dyn Db,
    file: FileId,
    name: &str,
    modifier: Modifiers,
) -> Option<&'db ClassItem> {
    let tree = item_tree(db, db.lookup_file(file)?);
    tree.items.iter().find_map(|item| match item {
        Item::Class(class)
            if class.name.as_ref().is_some_and(|n| n.as_str() == name)
                && class.modifiers.contains(modifier) =>
        {
            Some(class.as_ref())
        }
        _ => None,
    })
}
