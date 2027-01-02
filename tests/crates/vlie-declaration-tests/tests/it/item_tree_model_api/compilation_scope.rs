// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A file's compilation scope as the project model changes.

use std::collections::BTreeMap;

use salsa::Setter as _;
use vlie_item_tree::{CompilationScope, same_compilation};
use vlie_salsa::{
    Compilation, CompilationId, Db, FileCompilations, FileId, ModuleAssignments, SourceFile,
};

use super::Log;

fn id(module: &str, name: &str) -> CompilationId {
    CompilationId {
        module: module.into(),
        name: name.into(),
    }
}

/// A consumer of one file's scope.
#[salsa::tracked(returns(clone))]
fn scope_of(db: &dyn Db, file: SourceFile) -> CompilationScope {
    CompilationScope::of(db, file.file_id(db))
}

#[salsa::tracked(returns(copy))]
fn is_workspace(db: &dyn Db, file: SourceFile) -> bool {
    scope_of(db, file) == CompilationScope::Workspace
}

/// A scope follows the model as the model learns more about the file, and a
/// file the model says nothing about has the whole workspace.
#[test]
fn a_scope_is_the_narrowest_the_model_knows() {
    let log = Log::default();
    let mut db = log.database();
    let (file, a) = db.add_java("class A {}");
    let (other, b) = db.add_kotlin("class B");
    db.seal_workspace();
    assert_eq!(scope_of(db.db(), file), CompilationScope::Workspace);

    let modules = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(a, ":app".into())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(modules);
    let module = CompilationScope::BuildModule(":app".into());
    assert_eq!(scope_of(db.db(), file), module);
    assert_eq!(scope_of(db.db(), other), CompilationScope::Workspace);

    // A model with compilations that don't hold the file leaves its module.
    let main = id(":app", "main");
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(b, main.clone())]),
        BTreeMap::from([(main.clone(), Compilation::default())]),
    );
    db.db_mut().set_file_compilations(compilations);
    assert_eq!(scope_of(db.db(), file), module);
    assert_eq!(
        scope_of(db.db(), other),
        CompilationScope::Compilation(main.clone())
    );
    assert!(
        !same_compilation(db.db(), a, b),
        "a module isn't its own compilation"
    );

    compilations
        .set_by_file(db.db_mut())
        .to(BTreeMap::from([(a, main.clone()), (b, main.clone())]));
    assert_eq!(scope_of(db.db(), file), CompilationScope::Compilation(main));
    assert!(same_compilation(db.db(), a, b));
}

/// One name in two modules is two compilations.
#[test]
fn compilations_are_told_apart_by_module_and_name() {
    let mut db = vlie_salsa::TestDb::new();
    let files: Vec<FileId> = (0..4).map(|_| db.add_java("class A {}").1).collect();
    db.seal_workspace();
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (files[0], id(":a", "main")),
            (files[1], id(":a", "test")),
            (files[2], id(":b", "main")),
            (files[3], id(":a", "main")),
        ]),
        BTreeMap::new(),
    );
    db.db_mut().set_file_compilations(compilations);
    let same: Vec<bool> = files
        .iter()
        .map(|&file| same_compilation(db.db(), files[0], file))
        .collect();
    assert_eq!(same, [true, false, false, true]);
}

/// Moving one file leaves the other's scope equal, so what reads that scope
/// doesn't run again.
#[test]
fn a_moved_file_leaves_other_scopes_alone() {
    let log = Log::default();
    let mut db = log.database();
    let (moved, a) = db.add_java("class A {}");
    let (still, b) = db.add_java("class B {}");
    db.seal_workspace();
    let modules = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(a, ":app".into()), (b, ":lib".into())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(modules);
    assert!(!is_workspace(db.db(), moved));
    assert!(!is_workspace(db.db(), still));
    log.names();

    modules
        .set_by_file(db.db_mut())
        .to(BTreeMap::from([(b, ":lib".into())]));
    assert!(!is_workspace(db.db(), still));
    assert_eq!(log.take("is_workspace"), 0);
    assert!(is_workspace(db.db(), moved));
    assert_eq!(log.take("is_workspace"), 1);
}
