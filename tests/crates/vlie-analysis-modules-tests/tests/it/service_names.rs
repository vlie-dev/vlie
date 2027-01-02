// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a `uses` or `provides` directive reports for a name of no type
//! (JLS 6.5.5, 7.7.3, 7.7.4).

use vlie_diagnostics::DiagnosticKind::{UnresolvedQualifierSegment, UnresolvedTypeRef};

use crate::project::{DiagnosticProject as _, Expected, Project, range_of};

/// A module with the package `p`, whose class `C` has the member type `N`.
fn module(text: &str) -> Project {
    Project::new(&[
        ("m/module-info.java", text),
        (
            "m/p/C.java",
            "package p; public class C { public static class N { } }",
        ),
        ("m/p/q/D.java", "package p.q; public class D { }"),
    ])
}

#[test]
fn an_unresolved_service_name_is_reported_at_the_part_that_names_nothing() {
    let cases: &[(&str, &str, &[Expected<'_>])] = &[
        (
            "a simple name",
            "module m { uses Gone; }",
            &[(UnresolvedTypeRef, "⟦Gone⟧", &["Gone"])],
        ),
        (
            "a type of a package that exists",
            "module m { uses p.Gone; }",
            &[(UnresolvedTypeRef, "⟦Gone⟧", &["Gone"])],
        ),
        (
            "a member of a type that exists",
            "module m { uses p.C.Gone; }",
            &[(UnresolvedTypeRef, "⟦Gone⟧", &["Gone"])],
        ),
        (
            "a member of a member type",
            "module m { uses p.C.N.Gone; }",
            &[(UnresolvedTypeRef, "⟦Gone⟧", &["Gone"])],
        ),
        (
            "a package that does not exist",
            "module m { uses x.y.Gone; }",
            &[(UnresolvedQualifierSegment, "⟦x.y⟧", &["x.y"])],
        ),
        (
            "a package that holds only a subpackage, below one of another name",
            "module m { uses p.r.Gone; }",
            &[(UnresolvedQualifierSegment, "⟦p.r⟧", &["p.r"])],
        ),
        // `Resolve.SymbolNotFoundError` names no package called `java`.
        (
            "the package java",
            "module m { uses java.Gone; }",
            &[(UnresolvedTypeRef, "⟦Gone⟧", &["Gone"])],
        ),
        (
            "every name of a provides",
            "module m { exports p; provides p.Gone with x.A, p.C, p.B; }",
            &[
                (UnresolvedTypeRef, "⟦Gone⟧", &["Gone"]),
                (UnresolvedQualifierSegment, "⟦x⟧.A", &["x"]),
                (UnresolvedTypeRef, "p.⟦B⟧", &["B"]),
            ],
        ),
    ];
    for (case, text, expected) in cases {
        module(text).expect(case, "m/module-info.java", expected);
    }
}

#[test]
fn a_name_of_a_type_and_the_names_of_other_directives_are_no_unresolved_service() {
    for text in [
        "module m { uses p.C; }",
        "module m { uses p.C.N; uses p.q.D; }",
        "import p.C; module m { uses C; }",
        "import p.*; module m { uses C.N; }",
        "module m { uses ; }",
        "module m { requires java.sql; }",
    ] {
        module(text).expect("resolved", "m/module-info.java", &[]);
    }
}

/// The position of javac's field-access tree is the `.` before its name.
#[test]
fn a_qualified_name_is_reported_at_its_last_dot() {
    for (text, at) in [
        ("module m { uses p.C.Gone; }", "⟦.⟧Gone"),
        ("module m { uses x.y.Gone; }", "⟦.⟧Gone"),
        ("module m { uses p . Gone; }", "⟦.⟧ Gone"),
        (
            "module m { exports p; provides p.C with x.y.A, p.Gone; }",
            "⟦.⟧Gone",
        ),
    ] {
        let found = module(text).module_diagnostics("m/module-info.java");
        let last = found.last().unwrap_or_else(|| panic!("nothing in {text}"));
        assert_eq!(last.reported_at(), range_of(text, at).start(), "{text}");
    }
}
