// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `actual` class a compilation reads for an `expect` class.
//!
//! A common source set declares an `expect` class and each platform source
//! set that refines it supplies the `actual`. Both have the same qualified
//! name, and a compilation that sees the two reads one class, the `actual`,
//! wherever that name appears: in its own files and in the signatures of the
//! common declarations it reads. [`crate::canonical_in_view`] applies the
//! substitution.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::decl_queries::compilation_distance;
use vlie_item_tree::queries::item_tree;
use crate::{ClassViewKey, workspace_type_index};
use vlie_item_tree::{Item, Modifiers};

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
pub(crate) fn has_expect_classes(db: &dyn Db) -> bool {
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
/// source set that refines the `expect`'s. `None` when `tid` is no such
/// class or the compilation sees no `actual`, as a common one doesn't.
#[salsa::tracked(returns(copy))]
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
    if !declares_class_with(db, expect_file, top, Modifiers::EXPECT) {
        return None;
    }
    let refinement = table.refinement(db);
    let (_, actual) = workspace_type_index(db)
        .lookup(&fqn.package, top)
        .iter()
        .filter_map(|&candidate| {
            let DeclOrigin::Source(file) = candidate.origin(db) else {
                return None;
            };
            let refines = table
                .compilation_of(db, file)
                .is_some_and(|id| refinement.refines(&id, &owner));
            if !refines || !declares_class_with(db, file, top, Modifiers::ACTUAL) {
                return None;
            }
            Some((compilation_distance(db, reader, file)?, candidate))
        })
        .min_by_key(|(distance, _)| *distance)?;
    nested.iter().try_fold(actual, |outer, name| {
        crate::declared_nested_type_id_in(db, view, outer, name)
    })
}

/// Whether `file` declares a top-level class `name` with `modifier`.
fn declares_class_with(db: &dyn Db, file: FileId, name: &str, modifier: Modifiers) -> bool {
    db.lookup_file(file).is_some_and(|source| {
        item_tree(db, source).items.iter().any(|item| {
            matches!(item, Item::Class(class)
                if class.name.as_ref().is_some_and(|n| n.as_str() == name)
                    && class.modifiers.contains(modifier))
        })
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use salsa::Setter;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, TestDb};

    use super::*;
    use crate::{ScopedTypeIndex, canonical_in_view};

    fn id(name: &str) -> CompilationId {
        CompilationId {
            module: "app".into(),
            name: name.into(),
        }
    }

    fn sets(jvm_refines: &[&str]) -> BTreeMap<CompilationId, Compilation> {
        let refining = |parents: &[&str]| Compilation {
            kmp_depends_on: parents.iter().map(|parent| id(parent)).collect(),
            ..Compilation::default()
        };
        BTreeMap::from([
            (id("common"), refining(&[])),
            (id("jvm"), refining(jvm_refines)),
            (id("native"), refining(&["common"])),
        ])
    }

    /// Each compilation's lookups and its reading of the `expect` class
    /// follow the refinement edges, before and after they change.
    #[test]
    fn a_compilation_reads_its_own_actual_while_it_refines_the_expect() {
        let mut fixture = TestDb::new();
        let (_, common) = fixture.add_kotlin("package p\nexpect class C { class N }");
        let (_, jvm) = fixture.add_kotlin("package p\nactual class C { actual class N }");
        let (_, native) = fixture.add_kotlin("package p\nactual class C { actual class N }");
        fixture.seal_workspace();
        let by_file = [
            (common, id("common")),
            (jvm, id("jvm")),
            (native, id("native")),
        ];
        let table = FileCompilations::new(fixture.db(), by_file.into(), sets(&["common"]));
        fixture.db_mut().set_file_compilations(table);
        let read = |db: &dyn Db, from: FileId| {
            let source = |tid: TypeId<'_>| match tid.origin(db) {
                DeclOrigin::Source(file) => file,
                origin => panic!("{origin:?}"),
            };
            let expect = workspace_type_index(db)
                .lookup("p", "C")
                .iter()
                .copied()
                .find(|&tid| source(tid) == common)
                .unwrap();
            let nested = crate::declared_nested_type_id(db, expect, "N").unwrap();
            let view = ClassViewKey::of_file(db, from);
            let visible = ScopedTypeIndex::new(db, from).lookup("p", "C");
            (
                visible.iter().map(|&tid| source(tid)).collect::<Vec<_>>(),
                source(canonical_in_view(db, view, expect)),
                source(canonical_in_view(db, view, nested)),
            )
        };
        assert_eq!(read(fixture.db(), common), (vec![common], common, common));
        assert_eq!(read(fixture.db(), jvm), (vec![jvm], jvm, jvm));
        assert_eq!(read(fixture.db(), native), (vec![native], native, native));

        table.set_compilations(fixture.db_mut()).to(sets(&[]));
        assert_eq!(read(fixture.db(), jvm), (vec![jvm], common, common));
        assert_eq!(read(fixture.db(), native), (vec![native], native, native));
    }

    #[test]
    fn java_files_in_shared_source_set_have_no_expect_classes() {
        let mut fixture = TestDb::new();
        let (_, common) = fixture.add_java("package p; public class C {}");
        let (_, jvm) = fixture.add_kotlin("package p\nclass D");
        fixture.seal_workspace();
        let by_file = [(common, id("common")), (jvm, id("jvm"))];
        let table = FileCompilations::new(fixture.db(), by_file.into(), sets(&["common"]));
        fixture.db_mut().set_file_compilations(table);
        assert!(!has_expect_classes(fixture.db()));
    }
}
