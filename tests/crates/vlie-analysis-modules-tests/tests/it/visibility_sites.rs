// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places in a file that name a type or a package of another module:
//! each is one site, reported once (JLS 6.5.1, 7.7).

use vlie_diagnostics::DiagnosticKind::{PackageNotVisible, TypeNotVisibleAcrossModule};

use crate::project::{DiagnosticProject as _, Expected, Project};

/// The class file `text` of module `m`, which requires nothing, beside the
/// module `n` with the package `x.y`.
fn stranger(text: &str) -> Project {
    Project::new(&[
        ("m/module-info.java", "module m { }"),
        ("m/p/C.java", text),
        ("n/module-info.java", "module n { exports x.y; }"),
        (
            "n/x/y/T.java",
            "package x.y; public class T { public static int N; \
             public static void go() { } public static class In { } }",
        ),
        (
            "n/x/y/A.java",
            "package x.y; public @interface A { Class<?> value(); }",
        ),
        (
            "n/x/y/E.java",
            "package x.y; public class E extends Exception { }",
        ),
    ])
}

const UNREAD: &[&str] = &["x.y", "m", "n"];

/// Asserts that each text names `x.y` once, where `⟦` and `⟧` mark it.
fn expect_one_site(marked: &[&str]) {
    for marked in marked {
        let text = marked.replace(['⟦', '⟧'], "");
        stranger(&text).expect(marked, "m/p/C.java", &[(PackageNotVisible, marked, UNREAD)]);
    }
}

#[test]
fn an_import_names_the_package_of_its_type() {
    expect_one_site(&[
        "package p; ⟦import x.y.T;⟧ class C { T t; }",
        "package p; ⟦import x.y.T.In;⟧ class C { In t; }",
        "package p; ⟦import x.y.T.*;⟧ class C { In t; }",
        "package p; ⟦import static x.y.T.go;⟧ class C { { go(); } }",
        "package p; ⟦import static x.y.T.*;⟧ class C { { go(); } }",
        "package p; ⟦import x.y.*;⟧ class C { }",
    ]);
}

#[test]
fn a_qualified_name_names_its_package_where_a_type_stands() {
    expect_one_site(&[
        "package p; class C extends ⟦x.y.T⟧ { }",
        "package p; class C { ⟦x.y.T⟧ t; }",
        "package p; class C { void f(⟦x.y.T⟧ t) { } }",
        "package p; class C { void f() throws ⟦x.y.E⟧ { } }",
        "package p; class C { java.util.List<⟦x.y.T⟧> t; }",
        "package p; class C { Object o = new ⟦x.y.T⟧(); }",
        // One name, though each of its qualifiers is a type too.
        "package p; class C { ⟦x.y.T.In⟧ t; }",
        "package p; ⟦@x.y.A(C.class)⟧ class C { }",
        "package p; class C { Class<?> c = ⟦x.y.T.class⟧; }",
        "package p; class C { Runnable r = ⟦x.y.T⟧::new; }",
    ]);
}

#[test]
fn a_qualified_name_names_its_package_in_an_expression() {
    expect_one_site(&[
        "package p; class C { { ⟦x.y.T⟧.go(); } }",
        "package p; class C { int n = ⟦x.y.T⟧.N; }",
        "package p; class C { Runnable r = ⟦x.y.T⟧::go; }",
        "package p; class C { void f() { Class<?> c = ⟦x.y.T.In.class⟧; } }",
        "package p; @SuppressWarnings(⟦x.y.T⟧.N) class C { }",
    ]);
}

#[test]
fn a_name_without_a_package_or_of_no_type_is_no_site() {
    for text in [
        "package p; class C { T t; T.In i; }",
        "package p; class C { x.y.Gone t; @x.y.Lost int i; }",
        "package p; import x.y.Gone; import gone.*; class C { }",
        "package p; class C { { x.y.Gone.go(); } Object c = x.y.Gone.class; }",
        // A variable shadows the package it is named as.
        "package p; class C { static class X { Y y; } static class Y { int T; } \
         void f(X x) { int i = x.y.T; } }",
        "package p; class C { int[] a = new int[1]; Class<?> c = int.class; \
         java.util.function.Supplier<int[]> s = int[]::new; }",
        "package p; import module n.gone; class C { }",
    ] {
        let found = stranger(text).module_diagnostics("m/p/C.java");
        assert!(
            !found.iter().any(|d| d.kind == PackageNotVisible),
            "{text}: {found:?}"
        );
    }
}

/// Each place is judged on its own, in the order the kinds of place are
/// read.
#[test]
fn every_place_that_names_the_package_is_reported() {
    let text = "package p; import x.y.T; class C { T a; x.y.T b; { x.y.T.go(); } }";
    stranger(text).expect(
        text,
        "m/p/C.java",
        &[
            (PackageNotVisible, "⟦import x.y.T;⟧", UNREAD),
            (PackageNotVisible, "⟦x.y.T⟧ b", UNREAD),
            (PackageNotVisible, "⟦x.y.T⟧.go", UNREAD),
        ],
    );
}

#[test]
fn a_directive_names_the_packages_of_its_types() {
    let text = "module m { uses x.y.T; provides x.y.T with x.y.A, q.I; }";
    let project = |exports: &str| {
        Project::new(&[
            ("m/module-info.java", text),
            ("m/q/I.java", "package q; public class I { }"),
            ("n/module-info.java", &format!("module n {{ {exports} }}")),
            ("n/x/y/T.java", "package x.y; public class T { }"),
            ("n/x/y/A.java", "package x.y; public class A { }"),
        ])
    };
    let sites = ["uses ⟦x.y.T⟧", "provides ⟦x.y.T⟧", "⟦x.y.A⟧"];
    let expected: Vec<Expected<'_>> = sites
        .iter()
        .map(|site| (PackageNotVisible, *site, UNREAD))
        .collect();
    project("exports x.y;").expect(text, "m/module-info.java", &expected);
}

#[test]
fn a_directive_of_a_module_that_reads_the_package_needs_its_export() {
    let text = "module m { requires n; uses x.y.T; exports q; }";
    for (exports, expected) in [
        ("exports x.y;", &[] as &[Expected<'_>]),
        (
            "",
            &[(
                TypeNotVisibleAcrossModule,
                "⟦x.y.T⟧",
                &["T", "n", "x.y", "m"],
            )],
        ),
    ] {
        Project::new(&[
            ("m/module-info.java", text),
            ("m/q/I.java", "package q; public class I { }"),
            ("n/module-info.java", &format!("module n {{ {exports} }}")),
            ("n/x/y/T.java", "package x.y; public class T { }"),
        ])
        .expect(exports, "m/module-info.java", expected);
    }
}
