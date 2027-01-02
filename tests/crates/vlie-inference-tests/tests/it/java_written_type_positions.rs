// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where inference reports the class that a type written in a Java
//! expression names, when nothing declares it: at javac 27.0.1.1's position,
//! the `.` before a qualified name's last name or the start of a simple one.

use std::collections::BTreeMap;

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind::{
    self, SourceFileWithoutClass as WithoutClass, UnresolvedTypeRef as Unresolved,
};
use vlie_salsa::{SourcePaths, TestDb};

/// Each class that `statement` names and nothing declares: the code, the
/// statement with `§` at the reported position, and the text covered. A
/// source path file `p/A.java` declares no class `p.A`, the package `u`
/// declares `Box`, and the file's own package declares the rest.
fn reported(statement: &str) -> Vec<(DiagnosticKind, String, String)> {
    let before = "class C<T> { void f(Obj x) { ";
    let source = format!("{before}{statement} }} }} class Obj {{}} interface I {{}}");
    let (mut db, file) = TestDb::single_java(&source);
    db.add_java("package u; public class Box<T> { public class In {} }");
    let (_, broken) = db.add_file_at("sp/p/A.java", "package q; class A {}", Language::Java);
    db.seal_workspace();
    let paths = SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(vec!["sp".into()]),
        [broken].into(),
    );
    db.db_mut().set_source_paths(paths);
    vlie_inference_bodies::type_diagnostics(db.db(), file)
        .iter()
        .filter(|d| matches!(d.kind, WithoutClass | Unresolved))
        .map(|d| {
            let mut marked = statement.to_owned();
            marked.insert(usize::from(d.reported_at()) - before.len(), '§');
            let covered = source[std::ops::Range::from(d.range)].to_owned();
            (d.kind, marked, covered)
        })
        .collect()
}

/// Checks the one report of each row, whose first text is a statement with
/// `§` where javac reports, and whose second is the covered text.
fn check(kind: DiagnosticKind, rows: &[(&str, &str)]) {
    let differing: Vec<_> = rows
        .iter()
        .map(|(marked, covered)| {
            let expected = vec![(kind, (*marked).to_owned(), (*covered).to_owned())];
            (reported(&marked.replace('§', "")), expected)
        })
        .filter(|(found, expected)| found != expected)
        .collect();
    assert!(differing.is_empty(), "found and expected: {differing:#?}");
}

#[test]
fn a_source_path_file_without_the_class_is_reported_at_the_last_dot() {
    check(
        WithoutClass,
        &[
            ("var v = (p§.A) x;", "p.A"),
            ("var v = (  p §. A  ) x;", "p . A"),
            ("var v = (p§.A[]) x;", "p.A"),
            ("var v = (p§.A<Obj>) x;", "p.A<Obj>"),
            ("var v = (I & p§.A) x;", "p.A"),
            ("var v = (p§.A & I) x;", "p.A"),
            ("var v = (I & p§.A<Obj>) x;", "p.A<Obj>"),
            ("var v = x instanceof p§.A;", "p.A"),
            ("var v = x instanceof p§.A[];", "p.A"),
            ("var v = x instanceof p§.A a;", "p.A"),
            ("var v = x instanceof final p§.A a;", "p.A"),
            ("var v = x instanceof p§.A(int i);", "p.A"),
            ("var v = p§.A.class;", "p.A"),
            ("var v = p§.A[][].class;", "p.A"),
            ("var v = new p§.A();", "p.A"),
            ("var v = new p§.A<Obj>();", "p.A<Obj>"),
            ("var v = new p§.A() {};", "p.A"),
            ("var v = new p§.A[1];", "p.A"),
            ("var v = new p§.A[1][];", "p.A"),
            ("var v = new p§.A[] {};", "p.A"),
            ("I i = p§.A::new;", "p.A"),
            ("I i = p§.A[]::new;", "p.A"),
            ("I i = p§.A<Obj>::f;", "p.A<Obj>"),
        ],
    );
}

#[test]
fn a_missing_class_of_a_known_package_is_reported_at_the_last_dot() {
    check(
        Unresolved,
        &[
            ("var v = (u§.Nope) x;", "u.Nope"),
            ("var v = (u§.Nope[]) x;", "u.Nope"),
            ("var v = (I & u§.Nope) x;", "u.Nope"),
            ("var v = x instanceof u§.Nope;", "u.Nope"),
            ("var v = x instanceof u§.Nope n;", "u.Nope"),
            ("var v = u§.Nope.class;", "u.Nope"),
            ("var v = new u§.Nope();", "u.Nope"),
            ("var v = new u§.Nope[1];", "u.Nope"),
            ("I i = u§.Nope::new;", "u.Nope"),
        ],
    );
}

#[test]
fn a_missing_simple_name_is_reported_at_its_start() {
    check(
        Unresolved,
        &[
            ("var v = (§Nope) x;", "Nope"),
            ("var v = (§Nope[]) x;", "Nope"),
            ("var v = (I & §Nope) x;", "Nope"),
            ("var v = x instanceof §Nope;", "Nope"),
            ("var v = x instanceof final §Nope n;", "Nope"),
            ("var v = §Nope.class;", "Nope"),
            ("var v = §Nope[].class;", "Nope"),
            ("var v = new §Nope();", "Nope"),
            ("var v = new §Nope[1];", "Nope"),
            ("var v = new §Nope[] {};", "Nope"),
            ("I i = §Nope::new;", "Nope"),
        ],
    );
}

/// A type argument is reported where declarations' types are, so the walk
/// reports it nowhere, and a type that names a class or a type variable is
/// no finding.
#[test]
fn a_declared_class_and_a_type_argument_are_reported_nowhere() {
    for statement in [
        "var v = (u.Box<p.A>) x;",
        "var v = new u.Box<Nope>();",
        "var v = (Obj) x;",
        "var v = (T) x;",
        "var v = (T[]) x;",
        "var v = (Obj & I) x;",
        "var v = (int[]) x;",
        "var v = x instanceof u.Box;",
        "var v = x instanceof u.Box.In[];",
        "var v = u.Box[].class;",
        "var v = int[].class;",
        "var v = new u.Box[1];",
        "var v = new int[1];",
        "class L {} var v = new L[1];",
        "I i = u.Box::new;",
        "I i = Obj[]::new;",
        "I i = u.Box.In::new;",
    ] {
        assert_eq!(reported(statement), [], "{statement}");
    }
}
