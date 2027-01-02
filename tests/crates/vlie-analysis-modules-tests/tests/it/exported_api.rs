// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which names of an exported class are its API, and what the `exports` lint
//! says of a type of the same module there, as javac's
//! `Check.checkLeaksNotAccessible` reads the class.

use vlie_diagnostics::DiagnosticKind::{
    ExportedApiTypeNotAccessible, ExportedApiTypeNotExported, ExportedApiTypeQualifiedExport,
};

use crate::archives::Archives;
use crate::project::{DiagnosticProject as _, Expected, Project};

/// The class file `p/C.java` of module `m`, which exports `p` to all modules,
/// `r` to one, and `q` to none.
fn exported(text: &str) -> Project {
    Project::new(&[
        (
            "m/module-info.java",
            "module m { exports p; exports r to java.sql; }",
        ),
        ("m/p/C.java", text),
        (
            "m/p/Hidden.java",
            "package p; class Hidden { public static class N { } }",
        ),
        ("m/p/A.java", "package p; public class A { }"),
        (
            "m/q/Q.java",
            "package q; public interface Q { interface N { } }",
        ),
        (
            "m/q/X.java",
            "package q; public class X extends Exception { }",
        ),
        ("m/r/R.java", "package r; public class R { }"),
        ("m/q/Plain.java", "package q; public @interface Plain { }"),
        (
            "m/q/Doc.java",
            "package q; import java.lang.annotation.*; @Documented public @interface Doc { }",
        ),
        (
            "m/q/Written.java",
            "package q; @java.lang.annotation.Documented public @interface Written { }",
        ),
        // Annotated by an annotation that is only named `Documented`.
        (
            "m/q/Other.java",
            "package q; @Other.Documented public @interface Other { @interface Documented { } }",
        ),
        (
            "m/q/OnParameter.java",
            "package q; import java.lang.annotation.*; @Documented \
             @Target(ElementType.PARAMETER) public @interface OnParameter { }",
        ),
        (
            "m/q/OnUse.java",
            "package q; import java.lang.annotation.*; @Documented \
             @Target({ElementType.FIELD, ElementType.TYPE_USE}) public @interface OnUse { }",
        ),
        (
            "m/q/OnMethod.java",
            "package q; import java.lang.annotation.*; @Documented \
             @Target(ElementType.METHOD) public @interface OnMethod { }",
        ),
    ])
    .with_archives(Archives::new().standard_jdk())
    .javac(&["-Xlint:exports"])
}

/// Asserts that each class names `q.Q` in its API once, and nothing else
/// that its clients can't use.
fn expect_q(classes: &[&str]) {
    for class in classes {
        exported(&format!("package p; {class}")).expect(
            class,
            "m/p/C.java",
            &[(
                ExportedApiTypeNotExported,
                "q⟦.Q⟧",
                &["interface", "q.Q", "module 'm'"],
            )],
        );
    }
}

fn expect_none(classes: &[&str]) {
    for class in classes {
        exported(&format!("package p; {class}")).expect(class, "m/p/C.java", &[]);
    }
}

#[test]
fn every_type_of_a_class_header_is_its_api() {
    expect_q(&[
        "public class C implements q.Q { }",
        "public interface C extends q.Q { }",
        "public enum C implements q.Q { A }",
        "public class C<T extends q.Q> { }",
        "public class C<T extends A & q.Q> { }",
        "public class C implements java.util.List<q.Q> { }",
        "public record C(q.Q x) { }",
        "public record C(java.util.List<q.Q[]> x) { }",
    ]);
}

#[test]
fn every_type_of_a_member_a_client_sees_is_the_api_of_its_class() {
    expect_q(&[
        "public class C { public q.Q f; }",
        "public class C { protected static q.Q f = null, g; }",
        "public class C { public q.Q f() { return null; } }",
        "public class C { protected void f(int a, q.Q b) { } }",
        "public class C { public void f(q.Q... a) { } }",
        "public class C { public <T extends q.Q> void f() { } }",
        "public class C { public C(q.Q a) { } }",
        "public class C { public <T extends q.Q> C() { } }",
        "public interface C { q.Q f(); }",
        "public interface C { q.Q F = null; }",
        "public interface C { default q.Q f() { return null; } }",
        "public enum C { A; public q.Q f() { return null; } }",
        "public class C { public static class D { public q.Q f; } }",
        "public @interface C { Class<?> value() default q.Q.class; }",
        "public @interface C { Class<?>[] value() default {A.class, q.Q.class}; }",
    ]);
}

#[test]
fn an_exception_a_member_throws_is_its_api() {
    for member in ["void f() throws q.X { }", "C() throws q.X { }"] {
        let text = format!("package p; public class C {{ public {member} }}");
        exported(&text).expect(
            &text,
            "m/p/C.java",
            &[(
                ExportedApiTypeNotExported,
                "q⟦.X⟧",
                &["class", "q.X", "module 'm'"],
            )],
        );
    }
}

#[test]
fn a_type_nested_in_another_type_of_the_api_is_named_too() {
    expect_q(&[
        "public class C { public q.Q[][] f; }",
        "public class C { public java.util.List<q.Q> f; }",
        "public class C { public java.util.List<? extends q.Q> f; }",
        "public class C { public java.util.List<? super q.Q[]> f; }",
        "public class C { public java.util.List<java.util.List<q.Q>> f; }",
    ]);
}

#[test]
fn what_a_client_cannot_name_is_no_api() {
    expect_none(&[
        "class C { public q.Q f; }",
        "public class C { q.Q f; private q.Q g; }",
        "public class C { q.Q f() { return null; } private void g(q.Q x) { } }",
        "public class C { C(q.Q x) { } }",
        "public class C { public void f() { q.Q x = null; } { q.Q y = null; } }",
        "public class C { class D { public q.Q f; } }",
        "public interface C { private q.Q f() { return null; } }",
        // An enum's constructors are private.
        "public enum C { A(null); C(q.Q x) { } }",
        "public @interface C { Class<?> value() default A.class; }",
        "public class C { public int f; public void g(C this, A a) { } }",
    ]);
}

/// A name that is a type variable where it stands is no class, though an
/// import gives a class that name.
#[test]
fn a_type_variable_is_no_type_of_the_api() {
    exported("package p; import q.Q; public class C<Q> { public Q f; }").expect(
        "of the class",
        "m/p/C.java",
        &[],
    );
    exported("package p; import q.Q; public class C { public <Q> void f(Q x) { } public Q g; }")
        .expect(
            "of one method",
            "m/p/C.java",
            &[(
                ExportedApiTypeNotExported,
                "⟦Q⟧ g",
                &["interface", "q.Q", "module 'm'"],
            )],
        );
}

/// The qualifier is the type a client reaches first.
#[test]
fn a_nested_type_is_checked_at_its_qualifier() {
    for (text, at, name) in [
        (
            "import q.Q; public class C { public Q.N f; }",
            "⟦Q⟧.N",
            "q.Q",
        ),
        ("public class C { public q.Q.N f; }", "q⟦.Q⟧.N", "q.Q"),
        (
            "import q.Q.N; public class C { public N f; }",
            "⟦N⟧ f",
            "q.Q.N",
        ),
    ] {
        let text = format!("package p; {text}");
        exported(&text).expect(
            &text,
            "m/p/C.java",
            &[(
                ExportedApiTypeNotExported,
                at,
                &["interface", name, "module 'm'"],
            )],
        );
    }
}

#[test]
fn a_type_of_the_module_is_accessible_to_a_client() {
    let hidden: &[&str] = &["class", "p.Hidden", "m"];
    let cases: &[(&str, &[Expected<'_>])] = &[
        (
            "public class C { public Hidden f; }",
            &[(ExportedApiTypeNotAccessible, "⟦Hidden⟧", hidden)],
        ),
        // Its qualifier is no type a client can name.
        (
            "public class C { public Hidden.N f; }",
            &[(ExportedApiTypeNotAccessible, "⟦Hidden⟧.N", hidden)],
        ),
        // A supertype is exempt, and its arguments are not.
        ("public class C extends Hidden { }", &[]),
        (
            "public class C implements java.util.List<Hidden> { }",
            &[(ExportedApiTypeNotAccessible, "⟦Hidden⟧", hidden)],
        ),
        (
            "public class C { public D d; class D { } }",
            &[(
                ExportedApiTypeNotAccessible,
                "⟦D⟧ d",
                &["class", "p.C.D", "m"],
            )],
        ),
        (
            "public class C { protected E e; private enum E { } }",
            &[(
                ExportedApiTypeNotAccessible,
                "⟦E⟧ e",
                &["enum", "p.C.E", "m"],
            )],
        ),
        (
            "public class C { public R r; record R() { } }",
            &[(
                ExportedApiTypeNotAccessible,
                "⟦R⟧ r",
                &["record", "p.C.R", "m"],
            )],
        ),
        (
            "public class C { public I i; interface I { } }",
            &[(
                ExportedApiTypeNotAccessible,
                "⟦I⟧ i",
                &["interface", "p.C.I", "m"],
            )],
        ),
        (
            "public class C { public D d; protected static class D { } }",
            &[],
        ),
        // A member of an interface is public unwritten.
        ("public interface C { D f(); class D { } }", &[]),
        ("public class C { public A a; }", &[]),
    ];
    for (class, expected) in cases {
        exported(&format!("package p; {class}")).expect(class, "m/p/C.java", expected);
    }
}

/// A client reads the class file of a Kotlin class: `internal` is `public`
/// there, and a `private` top-level class is package-private.
#[test]
fn a_kotlin_type_has_the_access_of_its_class_file() {
    let hidden: &[&str] = &["class", "p.K", "m"];
    let cases: &[(&str, &[Expected<'_>])] = &[
        ("class K", &[]),
        ("internal class K", &[]),
        (
            "private class K",
            &[(ExportedApiTypeNotAccessible, "⟦K⟧ f", hidden)],
        ),
    ];
    for (class, expected) in cases {
        Project::new(&[
            ("m/module-info.java", "module m { exports p; }"),
            ("m/p/C.java", "package p; public class C { public K f; }"),
            ("m/p/K.kt", &format!("package p\n{class}")),
        ])
        .javac(&["-Xlint:exports"])
        .expect(class, "m/p/C.java", expected);
    }
}

/// kotlinc writes `@MustBeDocumented` as `@Documented`.
#[test]
fn a_kotlin_annotation_is_documented_by_its_own_annotation() {
    let report: &[Expected<'_>] = &[(
        ExportedApiTypeNotExported,
        "q⟦.Note⟧",
        &["class", "q.Note", "module 'm'"],
    )];
    for (annotation, expected) in [
        ("@MustBeDocumented annotation class Note", report),
        (
            "import kotlin.annotation.MustBeDocumented as Show\n@Show annotation class Note",
            report,
        ),
        ("annotation class Note", &[]),
        (
            "annotation class MustBeDocumented\n@q.MustBeDocumented annotation class Note",
            &[],
        ),
    ] {
        Project::new(&[
            ("m/module-info.java", "module m { exports p; }"),
            ("m/p/C.java", "package p; @q.Note public class C { }"),
            ("m/q/Note.kt", &format!("package q\n{annotation}")),
            (
                "stdlib/Annotations.kt",
                "package kotlin.annotation\nannotation class MustBeDocumented",
            ),
        ])
        .javac(&["-Xlint:exports"])
        .expect(annotation, "m/p/C.java", expected);
    }
}

#[test]
fn a_package_exported_to_some_modules_is_closed_to_the_others() {
    exported("package p; public class C { public r.R f; }").expect(
        "qualified export",
        "m/p/C.java",
        &[(
            ExportedApiTypeQualifiedExport,
            "r⟦.R⟧",
            &["class", "r.R", "m"],
        )],
    );
}

#[test]
fn a_documented_annotation_is_part_of_the_api_it_annotates() {
    let doc: &[&str] = &["class", "q.Doc", "module 'm'"];
    for class in [
        "@q.Doc public class C { }",
        "public class C { @q.Doc public int f; }",
        "public class C { @q.Doc public void f() { } }",
        "public class C { @q.Doc public C() { } }",
        "public class C { public void f(@q.Doc int x) { } }",
        "public class C { public java.util.List<@q.Doc A> f; }",
        "public class C { public int @q.Doc [] f; }",
        "public class C { public int f @q.Doc []; }",
        "public class C { public int a, f @q.Doc [] = null; }",
        "public class C { public int f() @q.Doc [] { return null; } }",
        "public class C { public void f(int @q.Doc ... a) { } }",
        "public class C { public void f(int a @q.Doc []) { } }",
        "public class C { public void f(@q.Doc C this) { } }",
        "public class C { public java.util.List<@q.Doc ? extends A> f; }",
        "public class C { public java.util.List<? extends @q.Doc A> f; }",
        "public class C<@q.Doc T> { }",
        "public class C { public <@q.Doc T> void f() { } }",
        "public record C(@q.Doc int x) { }",
    ] {
        exported(&format!("package p; {class}")).expect(
            class,
            "m/p/C.java",
            &[(ExportedApiTypeNotExported, "q⟦.Doc⟧", doc)],
        );
    }
    exported("package p; @q.Written(1) public class C { }").expect(
        "documented by a qualified name",
        "m/p/C.java",
        &[(
            ExportedApiTypeNotExported,
            "q⟦.Written⟧",
            &["class", "q.Written", "module 'm'"],
        )],
    );
    expect_none(&[
        "@q.Plain public class C { }",
        "@q.Other public class C { }",
        "@Gone public class C { }",
        "@q.Q public class C { }",
        "public class C { @q.Doc int f; }",
    ]);
}

/// The annotations of a component are on the constructor parameter javac
/// generates only where their `@Target` admits one (JLS 9.7.4).
#[test]
fn an_annotation_of_a_record_component_counts_where_it_reaches_the_constructor() {
    for (name, reaches) in [("OnParameter", true), ("OnUse", true), ("OnMethod", false)] {
        let text = format!("package p; public record C(@q.{name} int x) {{ }}");
        let at = format!("q⟦.{name}⟧");
        let full = format!("q.{name}");
        let args: &[&str] = &["class", &full, "module 'm'"];
        let reported: &[Expected<'_>] = &[(ExportedApiTypeNotExported, &at, args)];
        exported(&text).expect(&text, "m/p/C.java", if reaches { reported } else { &[] });
    }
}

/// An explicit canonical constructor is the one read, a compact one is not,
/// and another constructor leaves the header in the API (JLS 8.10.4).
#[test]
fn a_record_header_is_read_unless_its_constructor_is_written_out() {
    let q: &[&str] = &["interface", "q.Q", "module 'm'"];
    for (body, at) in [
        ("public C(q.Q y) { this.x = y; }", "C(q⟦.Q⟧ y)"),
        ("public C { }", "C(q⟦.Q⟧ x)"),
        ("public C(int y) { this(null); }", "C(q⟦.Q⟧ x)"),
        ("public C(int y, int z) { this(null); }", "C(q⟦.Q⟧ x)"),
    ] {
        let text = format!("package p; public record C(q.Q x) {{ {body} }}");
        exported(&text).expect(&text, "m/p/C.java", &[(ExportedApiTypeNotExported, at, q)]);
    }
    // Another type may be the component's while one of them is unresolved.
    exported("package p; public record C(q.Q x) { public C(Gone y) { } }").expect(
        "an unresolved parameter",
        "m/p/C.java",
        &[],
    );
}

#[test]
fn a_class_of_no_exported_package_has_no_api() {
    for (path, text) in [
        ("m/q/D.java", "package q; public class D { public Q f; }"),
        ("m/r/D.java", "package r; public class D { public q.Q f; }"),
        ("m/D.java", "public class D { public q.Q f; }"),
    ] {
        Project::new(&[
            (
                "m/module-info.java",
                "module m { exports p; exports r to java.sql; }",
            ),
            (path, text),
            ("m/q/Q.java", "package q; public interface Q { }"),
        ])
        .javac(&["-Xlint:exports"])
        .expect(text, path, &[]);
    }
    Project::new(&[
        ("m/p/C.java", "package p; public class C { public q.Q f; }"),
        ("m/q/Q.java", "package q; public interface Q { }"),
    ])
    .javac(&["-Xlint:exports"])
    .expect("in no module", "m/p/C.java", &[]);
}

#[test]
fn the_api_is_read_only_under_its_lint() {
    let text = "package p; public class C { public q.Q f; }";
    for (args, count) in [
        (&["-Xlint:exports"] as &[&str], 1),
        (&["-Xlint:all,-missing-explicit-ctor"], 1),
        (&[], 0),
        (&["-Xlint:all,-missing-explicit-ctor,-exports"], 0),
        (&["-Xlint:exports", "-nowarn"], 0),
    ] {
        let found = exported(text).javac(args).module_diagnostics("m/p/C.java");
        assert_eq!(found.len(), count, "{args:?}: {found:?}");
    }
}
