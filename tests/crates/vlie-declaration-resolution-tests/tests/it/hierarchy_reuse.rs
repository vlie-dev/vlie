// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which edits run the supertypes query again, and what two compilations
//! read of one class.

use std::sync::Arc;

use crate::common::{ClassFile, Recorded, class, jar_of, own_supertypes_line, supertypes_line, ty};
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Compilation, CompilationId, FileId, TestDb};

/// The supertypes of `p.C` in `file` and how often the query ran for them.
fn ask(recorded: &Recorded, file: FileId) -> (String, usize) {
    let db = recorded.db.db();
    let line = own_supertypes_line(db, file, ty(db, "p", "C"));
    (line, recorded.runs_of("source_supertypes"))
}

#[test]
fn an_edit_outside_the_header_of_a_java_class_runs_no_supertypes_query() {
    let original = "package p; import q.Base; class C extends Base { void f() { int x = 1; } }";
    for (what, text, runs) in [
        (
            "a statement",
            "package p; import q.Base; class C extends Base { void f() { int x = 2; g(); } }",
            0,
        ),
        (
            "a comment in the body",
            "package p; import q.Base; class C extends Base { void f() { /* c */ int x = 1; } }",
            0,
        ),
        (
            "the import",
            "package p; import r.Base; class C extends Base { void f() { int x = 1; } }",
            1,
        ),
        (
            "the clause",
            "package p; import q.Base; class C extends r.Base { void f() { int x = 1; } }",
            1,
        ),
    ] {
        let mut recorded = Recorded::new();
        recorded.db.add_java("package q; public class Base {}");
        recorded.db.add_java("package r; public class Base {}");
        let (source, file) = recorded.db.add_java(original);
        recorded.db.seal_workspace();
        assert_eq!(ask(&recorded, file), ("q.Base".to_owned(), 1), "{what}");
        assert_eq!(ask(&recorded, file).1, 0, "asking again");
        recorded.db.set_file_text(source, text);
        let expected = if runs == 0 { "q.Base" } else { "r.Base" };
        let (line, ran) = ask(&recorded, file);
        assert_eq!(line, expected, "{what}");
        assert_eq!(ran > 0, runs > 0, "{what}: {ran} runs");
    }
}

#[test]
fn an_edit_outside_the_header_of_a_kotlin_class_runs_no_supertypes_query() {
    let text = |import: &str, body: &str| {
        format!("package p\nimport {import}\nclass C : Base() {{ fun f() {{ {body} }} }}")
    };
    let mut recorded = Recorded::new();
    recorded.db.add_kotlin("package q\nopen class Base");
    recorded.db.add_kotlin("package r\nopen class Base");
    let (source, file) = recorded.db.add_kotlin(&text("q.Base", ""));
    recorded.db.seal_workspace();
    assert_eq!(ask(&recorded, file).0, "q.Base");
    recorded
        .db
        .set_file_text(source, &text("q.Base", "val x = 1 // c"));
    assert_eq!(ask(&recorded, file), ("q.Base".to_owned(), 0), "a body");
    recorded
        .db
        .set_file_text(source, &text("r.Base", "val x = 1 // c"));
    let (line, runs) = ask(&recorded, file);
    assert_eq!(line, "r.Base", "the import");
    assert!(runs > 0, "the import");
}

#[test]
fn a_change_in_another_file_reaches_the_clauses_that_name_it() {
    let mut recorded = Recorded::new();
    let (base, _) = recorded
        .db
        .add_java("package q; public class Base { void f() {} }");
    let (_, file) = recorded
        .db
        .add_java("package p; import q.*; class C extends Base {}");
    recorded.db.seal_workspace();
    assert_eq!(ask(&recorded, file).0, "q.Base");
    recorded.db.set_file_text(
        base,
        "package q; public class Base { void f() { int x = 1; } }",
    );
    assert_eq!(
        ask(&recorded, file),
        ("q.Base".to_owned(), 0),
        "a body in the superclass"
    );
    recorded.db.set_file_text(
        base,
        "package q; public class Base { void f() {} void added() {} }",
    );
    assert_eq!(
        ask(&recorded, file).0,
        "q.Base",
        "a new member of the superclass"
    );
    recorded
        .db
        .set_file_text(base, "package q; public class Renamed {}");
    assert_eq!(ask(&recorded, file).0, "- ?", "the superclass is gone");
    recorded.db.set_file_text(base, "package q; class Base {}");
    assert_eq!(
        ask(&recorded, file).0,
        "- ?",
        "the superclass is no longer public"
    );
}

fn id(module: &str) -> CompilationId {
    CompilationId {
        module: module.into(),
        name: "main".into(),
    }
}

#[test]
fn each_compilation_reads_the_supertypes_of_its_own_copy_of_a_library_class() {
    let dir = tempfile::tempdir().expect("a directory for the archives");
    let extends = |superclass| ClassFile {
        superclass,
        ..ClassFile::class("lib/T")
    };
    let old = jar_of(
        &dir.path().join("old.jar"),
        &[extends("lib/Old"), ClassFile::class("lib/Old")],
    );
    let new = jar_of(
        &dir.path().join("new.jar"),
        &[extends("lib/New"), ClassFile::class("lib/New")],
    );
    let mut db = TestDb::new();
    let pool = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([old.clone(), new.clone()]));
    db.db_mut().set_classpath(pool);
    let (_, reads_old) = db.add_java("package a; class A extends lib.T {}");
    let (_, reads_new) = db.add_java("package b; class B extends lib.T {}");
    db.seal_workspace();
    let over = |jar: &vlie_salsa::JarEntry| Compilation {
        archives: Some(Arc::from([jar.path.clone()])),
        ..Default::default()
    };
    let compilations = vlie_salsa::FileCompilations::new(
        db.db(),
        [(reads_old, id("old")), (reads_new, id("new"))].into(),
        [(id("old"), over(&old)), (id("new"), over(&new))].into(),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();
    let library = class(db, "lib.T");
    for (view, expected) in [
        (ClassViewKey::of_file(db, reads_old), "lib.Old"),
        (ClassViewKey::of_file(db, reads_new), "lib.New"),
        (ClassViewKey::POOL, "lib.Old"),
    ] {
        assert_eq!(supertypes_line(db, view, library), expected, "{view:?}");
    }
    for (path, file) in [("a.A", reads_old), ("b.B", reads_new)] {
        assert_eq!(
            own_supertypes_line(db, file, class(db, path)),
            "lib.T",
            "{path} names the one class both copies are"
        );
    }
}
