// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's files by module as files and modules come and go.

use std::collections::BTreeMap;
use std::sync::Arc;

use salsa::Setter as _;
use smol_str::SmolStr;
use vlie_item_tree::{SymbolUnit, symbol_units, unit_files};
use vlie_salsa::{Db, FileId, ModuleAssignments, TestDb, Workspace};

use super::Log;

/// A consumer of one module's files, as each per-module table is.
#[salsa::tracked(returns(copy))]
fn file_count<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> usize {
    unit_files(db, unit).len()
}

fn count(db: &dyn Db, module: &str) -> usize {
    file_count(db, SymbolUnit::new(db, SmolStr::new(module)))
}

/// Every module with its files, in the order the query gives them.
fn partition(db: &dyn Db) -> Vec<(String, Vec<u32>)> {
    symbol_units(db)
        .iter()
        .map(|&unit| {
            let files = unit_files(db, unit);
            let files = files.iter().map(|file| file.index()).collect();
            (unit.module(db).to_string(), files)
        })
        .collect()
}

fn modules(files: &[(FileId, &str)]) -> BTreeMap<FileId, SmolStr> {
    files
        .iter()
        .map(|(file, module)| (*file, (*module).into()))
        .collect()
}

fn expected(partition: &[(&str, &[u32])]) -> Vec<(String, Vec<u32>)> {
    partition
        .iter()
        .map(|(module, files)| ((*module).to_owned(), files.to_vec()))
        .collect()
}

#[test]
fn a_workspace_without_files_has_no_module() {
    let mut db = TestDb::new();
    assert!(symbol_units(db.db()).is_empty(), "no workspace");
    assert_eq!(count(db.db(), ""), 0);
    db.seal_workspace();
    assert!(symbol_units(db.db()).is_empty(), "no file");
    assert_eq!(count(db.db(), ""), 0);
}

/// Modules come in the order of their first file, and files in the order of
/// the workspace, also where the modules alternate.
#[test]
fn modules_and_files_keep_the_workspace_order() {
    let mut db = TestDb::new();
    let files: Vec<FileId> = (0..6).map(|_| db.add_java("class A {}").1).collect();
    db.seal_workspace();
    assert_eq!(
        partition(db.db()),
        expected(&[("", &[0, 1, 2, 3, 4, 5])]),
        "no module is assigned"
    );
    let assigned = modules(&[
        (files[0], "z"),
        (files[1], "a"),
        (files[3], "z"),
        (files[5], "a"),
    ]);
    let assignments = ModuleAssignments::new(db.db(), assigned, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    assert_eq!(
        partition(db.db()),
        expected(&[("z", &[0, 3]), ("a", &[1, 5]), ("", &[2, 4])])
    );
    assert_eq!(count(db.db(), "missing"), 0);
    // A module named for a file outside the workspace isn't there.
    let workspace: Workspace = db.db().workspace().unwrap();
    workspace
        .set_files(db.db_mut())
        .to(Arc::from([files[5], files[2]]));
    assert_eq!(partition(db.db()), expected(&[("a", &[5]), ("", &[2])]));
}

/// A file that comes or goes runs the tables of its own module and no other.
#[test]
fn a_file_that_comes_or_goes_reruns_its_own_module() {
    let log = Log::default();
    let mut db = log.database();
    let files: Vec<FileId> = (0..5).map(|_| db.add_kotlin("class A").1).collect();
    let assigned = modules(&[
        (files[0], "a"),
        (files[1], "b"),
        (files[2], "a"),
        (files[3], "b"),
    ]);
    let assignments = ModuleAssignments::new(db.db(), assigned, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    let workspace = Workspace::new(db.db(), Arc::from(&files[..3]));
    db.db_mut().set_workspace(workspace);

    let counts = |db: &TestDb| ["a", "b", ""].map(|module| count(db.db(), module));
    assert_eq!(counts(&db), [2, 1, 0]);
    for (case, held, expected, reran) in [
        ("added to b", vec![0, 1, 2, 3], [2, 2, 0], 1),
        ("added without a module", vec![0, 1, 2, 3, 4], [2, 2, 1], 1),
        ("removed from a", vec![1, 2, 3, 4], [1, 2, 1], 1),
        ("the last of a is gone", vec![1, 3, 4], [0, 2, 1], 1),
        ("a is back, b is gone", vec![0, 4], [1, 0, 1], 2),
        // The order within a module is part of what its tables read.
        ("nothing changed", vec![4, 0], [1, 0, 1], 0),
    ] {
        log.names();
        let held: Vec<FileId> = held.into_iter().map(|index: usize| files[index]).collect();
        workspace.set_files(db.db_mut()).to(held.into());
        assert_eq!(counts(&db), expected, "{case}");
        assert_eq!(log.take("file_count"), reran, "{case}");
    }
}

/// Clearing the assignments puts every file into the unnamed module, and
/// giving them back restores the partition.
#[test]
fn clearing_the_assignments_leaves_one_unnamed_module() {
    let log = Log::default();
    let mut db = log.database();
    let files: Vec<FileId> = (0..4).map(|_| db.add_java("class A {}").1).collect();
    db.seal_workspace();
    let assigned = modules(&[(files[0], "a"), (files[1], "b"), (files[2], "a")]);
    let assignments = ModuleAssignments::new(db.db(), assigned.clone(), BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    let split = expected(&[("a", &[0, 2]), ("b", &[1]), ("", &[3])]);
    assert_eq!(partition(db.db()), split);
    assert_eq!(count(db.db(), "b"), 1);

    assignments.set_by_file(db.db_mut()).to(BTreeMap::new());
    assert_eq!(partition(db.db()), expected(&[("", &[0, 1, 2, 3])]));
    assert_eq!(count(db.db(), "b"), 0);

    assignments.set_by_file(db.db_mut()).to(assigned);
    assert_eq!(partition(db.db()), split);
}

/// An edit to a file changes no module's files, so nothing of the partition
/// runs again.
#[test]
fn an_edit_leaves_the_partition_memoized() {
    let log = Log::default();
    let mut db = log.database();
    let (file, _) = db.add_java("class A {}");
    db.seal_workspace();
    assert_eq!(count(db.db(), ""), 1);
    log.names();
    db.set_file_text(file, "class A { int a; }");
    assert_eq!(count(db.db(), ""), 1);
    assert_eq!(log.names(), [""; 0]);
}
