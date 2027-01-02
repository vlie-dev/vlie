// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The warning for a class of an exported package that leaves its
//! constructor to the compiler (JLS 8.8.9), under `-Xlint:missing-explicit-ctor`.

use vlie_diagnostics::DiagnosticKind::MissingExplicitConstructor;

use crate::project::{DiagnosticProject as _, Expected, Project};

const LINT: &[&str] = &["-Xlint:missing-explicit-ctor"];

/// The class file `p/C.java` with `text` in a module of `directives`.
fn in_module(directives: &str, text: &str) -> Project {
    Project::new(&[
        (
            "m/module-info.java",
            &format!("module m.n {{ {directives} }}"),
        ),
        ("m/p/C.java", text),
    ])
}

fn expect_all(cases: &[(&str, &[Expected<'_>])]) {
    for (text, expected) in cases {
        in_module("exports p;", text)
            .javac(LINT)
            .expect(text, "m/p/C.java", expected);
    }
}

#[test]
fn a_class_a_client_sees_writes_its_constructor() {
    expect_all(&[
        (
            "package p; public final class C { }",
            &[(MissingExplicitConstructor, "⟦class⟧ C", &["C", "p", "m.n"])],
        ),
        ("package p; public class C { private C(int x) { } }", &[]),
        ("package p; class C { }", &[]),
        // A method named as a class is, and a constructor of another class.
        (
            "package p; public class C { void C() { } class D { D() { } } }",
            &[(MissingExplicitConstructor, "⟦class⟧ C", &["C", "p", "m.n"])],
        ),
    ]);
}

#[test]
fn a_member_class_is_seen_through_every_class_around_it() {
    expect_all(&[
        (
            "package p; public class C { C() { } protected static class D { } }",
            &[(MissingExplicitConstructor, "⟦class⟧ D", &["D", "p", "m.n"])],
        ),
        (
            "package p; public class C { C() { } class D { } private class E { } }",
            &[],
        ),
        ("package p; class C { public class D { } }", &[]),
        // Members of an interface are public unwritten.
        (
            "package p; public interface C { class D { } }",
            &[(MissingExplicitConstructor, "⟦class⟧ D", &["D", "p", "m.n"])],
        ),
        (
            "package p; public @interface C { class D { class E { } } }",
            &[(MissingExplicitConstructor, "⟦class⟧ D", &["D", "p", "m.n"])],
        ),
        (
            "package p; public enum C { A; public static class D { } }",
            &[(MissingExplicitConstructor, "⟦class⟧ D", &["D", "p", "m.n"])],
        ),
        (
            "package p; public record C() { public static class D { } }",
            &[(MissingExplicitConstructor, "⟦class⟧ D", &["D", "p", "m.n"])],
        ),
    ]);
}

#[test]
fn a_type_that_is_no_class_of_its_own_writes_no_constructor() {
    expect_all(&[
        ("package p; public enum C { A }", &[]),
        ("package p; public record C(int x) { }", &[]),
        ("package p; public interface C { }", &[]),
        (
            "package p; public class C { C() { } public void f() { class L { } \
             new Object() { public class M { } }; } }",
            &[],
        ),
        ("package p; public class { }", &[]),
    ]);
}

#[test]
fn only_a_package_exported_to_every_module_is_an_api() {
    let text = "package p; public class C { }";
    let missing: &[Expected<'_>] = &[(MissingExplicitConstructor, "⟦class⟧", &["C", "p", "m.n"])];
    for (directives, expected) in [
        ("exports p;", missing),
        ("exports q; exports p;", missing),
        ("exports p to java.sql;", &[]),
        ("opens p;", &[]),
        ("exports p.q;", &[]),
        ("", &[]),
    ] {
        in_module(directives, text)
            .javac(LINT)
            .expect(directives, "m/p/C.java", expected);
    }
    // Outside a module nothing is exported.
    Project::new(&[("m/p/C.java", text)])
        .javac(LINT)
        .expect("no module", "m/p/C.java", &[]);
    // A file with no package is in no exported one.
    in_module("exports p;", "public class C { }")
        .javac(LINT)
        .expect("no package", "m/p/C.java", &[]);
}

#[test]
fn the_warning_runs_only_under_its_lint() {
    let text = "package p; public class C { }";
    for (args, count) in [
        (&["-Xlint:missing-explicit-ctor"] as &[&str], 1),
        (&["-Xlint:all"], 1),
        (&[], 0),
        (&["-Xlint:all", "-Xlint:-missing-explicit-ctor"], 0),
        (&["-Xlint:missing-explicit-ctor", "-nowarn"], 0),
    ] {
        let project = in_module("exports p;", text).javac(args);
        let found = project.module_diagnostics("m/p/C.java");
        assert_eq!(found.len(), count, "{args:?}: {found:?}");
    }
}
