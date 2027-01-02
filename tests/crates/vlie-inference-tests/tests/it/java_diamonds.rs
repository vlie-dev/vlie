// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A diamond infers a thrown class parameter by how the compilation reads the
//! class: from source, or from a class file (REQ-5888).

use std::collections::{BTreeMap, BTreeSet};

use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, FileId, ModuleAssignments, SourceFile,
    SourcePaths,
};
use vlie_test_mocks::TestDb;

const PLATFORM: [&str; 5] = [
    "package java.lang; public class Object {}",
    "package java.lang; public class Throwable extends Object {}",
    "package java.lang; public class Exception extends Throwable {}",
    "package java.lang; public class RuntimeException extends Exception {}",
    "package java.lang; public final class String extends Object {}",
];
const RUNNER: &str = "package p; public class Runner {\
     public static <X extends Exception> void run(Op<X> op) throws X { op.call(); }\
 }";
const OP: &str = "package p; public interface Op<X extends Exception> { void call() throws X; }";

fn id(name: &str) -> CompilationId {
    CompilationId {
        module: ":app".into(),
        name: name.into(),
    }
}

fn caller(class: &str) -> String {
    format!(
        "package p; class {class} {{ void m() {{\
             Runner.run(new Op<>() {{ public void call() {{}} }});\
         }} }}"
    )
}

fn kinds(db: &TestDb, file: SourceFile) -> Vec<DiagnosticKind> {
    vlie_inference_bodies::type_diagnostics(db.db(), file)
        .iter()
        .map(|d| d.kind)
        .collect()
}

/// `test` depends on `main`, and `by_file` gives each file its compilation.
fn compile(db: &mut TestDb, by_file: BTreeMap<FileId, CompilationId>) {
    let test = Compilation {
        depends_on: vec![id("main")],
        ..Default::default()
    };
    let compilations = FileCompilations::new(
        db.db(),
        by_file,
        BTreeMap::from([(id("main"), Compilation::default()), (id("test"), test)]),
    );
    db.db_mut().set_file_compilations(compilations);
}

#[test]
fn another_compilations_class_infers_its_thrown_parameter_unchecked() {
    let mut db = TestDb::new();
    let declarations: Vec<FileId> = PLATFORM
        .into_iter()
        .chain([OP, RUNNER])
        .map(|source| db.add_java(source).1)
        .collect();
    let (within, within_id) = db.add_java(&caller("Within"));
    let (across, across_id) = db.add_java(&caller("Across"));
    db.seal_workspace();
    let by_file = declarations
        .into_iter()
        .chain([within_id])
        .map(|file| (file, id("main")))
        .chain([(across_id, id("test"))])
        .collect();
    compile(&mut db, by_file);
    assert_eq!(
        kinds(&db, within),
        [DiagnosticKind::UnreportedCheckedException]
    );
    assert_eq!(kinds(&db, across), []);
}

/// A class no compilation compiles is source to the compilation whose own
/// source path holds it, and a class file to one that reads it from the
/// output of a compilation it depends on.
#[test]
fn a_source_path_class_is_source_only_to_the_compilation_that_reads_it_there() {
    let mut db = TestDb::new();
    let declarations: Vec<FileId> = PLATFORM
        .into_iter()
        .chain([RUNNER])
        .map(|source| db.add_java(source).1)
        .collect();
    let (_, op) = db.add_file_at("sp/p/Op.java", OP, vlie_core::Language::Java);
    let (within, within_id) = db.add_java(&caller("Within"));
    let (across, across_id) = db.add_java(&caller("Across"));
    db.seal_workspace();
    let by_file: BTreeMap<FileId, CompilationId> = declarations
        .into_iter()
        .chain([within_id])
        .map(|file| (file, id("main")))
        .chain([(across_id, id("test"))])
        .collect();
    let modules = by_file
        .keys()
        .copied()
        .chain([op])
        .map(|file| (file, ":app".into()))
        .collect();
    compile(&mut db, by_file);
    let assignments = ModuleAssignments::new(db.db(), modules, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    let paths = SourcePaths::builder(BTreeMap::new(), None, BTreeSet::from([op]))
        .by_compilation(BTreeMap::from([(id("main"), Some(vec!["sp".into()]))]))
        .new(db.db());
    db.db_mut().set_source_paths(paths);
    assert_eq!(
        kinds(&db, within),
        [DiagnosticKind::UnreportedCheckedException]
    );
    assert_eq!(kinds(&db, across), []);
}
