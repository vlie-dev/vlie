// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct unit tests of `vlie_ide_source_generation::types::scope::NameScope`
//! and scoping/visibility invariants across Java and Kotlin.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_source_generation::types::scope::NameScope;
use vlie_ide_source_generation::types::{Scope, Slot, Unrepresentable, type_node};
use vlie_salsa::{FqName, SourceFile, TestDb};

const STUBS: &[(Language, &str)] = &[
    (Language::Java, "package java.lang; public class Object {}"),
    (
        Language::Java,
        "package java.lang; public final class String {}",
    ),
    (
        Language::Java,
        "package java.lang; public @interface Override {}",
    ),
    (
        Language::Java,
        "package java.util; public interface List<E> {}",
    ),
    (
        Language::Kotlin,
        "package kotlin\nclass Any\nclass String\nclass Int",
    ),
];

fn setup(others: &[(Language, &str)], lang: Language, main: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for &(l, text) in STUBS.iter().chain(others) {
        db.add_file_lang(text, l);
    }
    let file = db.add_file_lang(main, lang).0;
    db.seal_workspace();
    (db, file)
}

fn marker(db: &TestDb, file: SourceFile, needle: &str) -> TextSize {
    let offset = file.content(db.db()).find(needle).expect("marker");
    TextSize::try_from(offset).expect("offset")
}

fn write_expr(
    others: &[(Language, &str)],
    lang: Language,
    main: &str,
) -> Result<(String, Vec<String>), Unrepresentable> {
    let (db, file) = setup(others, lang, main);
    let text = file.content(db.db());
    let start = text.find("/*<*/").expect("start") + "/*<*/".len();
    let end = text.find("/*>*/").expect("end");
    let range = TextRange::new(
        TextSize::try_from(start).expect("start"),
        TextSize::try_from(end).expect("end"),
    );
    let ty = vlie_ide_symbol_queries::expression_types::expression_type(db.db(), file, range)
        .expect("expression type");
    let scope = Scope {
        at: marker(&db, file, "/*^*/"),
        slot: Slot::Other,
    };
    type_node(db.db(), file, scope, ty).map(|n| {
        (
            n.syntax.syntax().text().to_string(),
            n.imports.iter().map(ToString::to_string).collect(),
        )
    })
}

#[test]
fn name_scope_spelling_uses_simple_for_java_lang_and_qualified_for_unimported_types() {
    let (db, file) = setup(
        &[(Language::Java, "package q; public class Foo {}")],
        Language::Java,
        "package p; class C { void f() { /*^*/ } }",
    );
    let scope = NameScope::new(db.db(), file, marker(&db, file, "/*^*/"));

    // Implicit `java.lang.Override` spells simply when unshadowed.
    let ovr = FqName::from_segments("java.lang", &["Override"]);
    assert_eq!(scope.spelling(&ovr).as_deref(), Some("Override"));

    // Unimported `q.Foo` is NOT in `java.lang`, so `spelling` must qualify it
    // as `q.Foo` (never bare `Foo` without an import).
    let q_foo = FqName::from_segments("q", &["Foo"]);
    assert_eq!(scope.spelling(&q_foo).as_deref(), Some("q.Foo"));

    // Same-package `p.C` spells simply.
    let p_c = FqName::from_segments("p", &["C"]);
    assert_eq!(scope.spelling(&p_c).as_deref(), Some("C"));

    // Nested class of `java.lang` is NOT implicitly simple.
    let nested_jl = FqName::from_segments("java.lang", &["Outer", "Inner"]);
    assert_eq!(
        scope.spelling(&nested_jl).as_deref(),
        Some("java.lang.Outer.Inner")
    );
}

#[test]
fn name_scope_spelling_qualifies_shadowed_java_lang_and_returns_none_when_package_shadowed() {
    let (db, file) = setup(
        &[],
        Language::Java,
        "package p; class C { static class Override {} void f() { /*^*/ } }",
    );
    let scope = NameScope::new(db.db(), file, marker(&db, file, "/*^*/"));
    let ovr = FqName::from_segments("java.lang", &["Override"]);
    assert_eq!(scope.spelling(&ovr).as_deref(), Some("java.lang.Override"));

    // When both `Override` and `java` are shadowed, no spelling reaches it.
    let (db2, file2) = setup(
        &[],
        Language::Java,
        "package p; class C { static class Override {} static class java {} void f() { /*^*/ } }",
    );
    let scope2 = NameScope::new(db2.db(), file2, marker(&db2, file2, "/*^*/"));
    assert_eq!(scope2.spelling(&ovr), None);

    // Unnamed-package class cannot be qualified when shadowed.
    let (db3, file3) = setup(
        &[(Language::Java, "public class Top {}")],
        Language::Java,
        "package p; class C { static class Top {} void f() { /*^*/ } }",
    );
    let scope3 = NameScope::new(db3.db(), file3, marker(&db3, file3, "/*^*/"));
    let unnamed = FqName::from_segments("", &["Top"]);
    assert_eq!(scope3.spelling(&unnamed), None);
}

#[test]
fn name_scope_spelling_for_kotlin_implicit_and_unimported_types_and_eof_clamping() {
    let (db, file) = setup(
        &[(Language::Kotlin, "package q\nclass Foo")],
        Language::Kotlin,
        "package p\nclass C { fun f() { /*^*/ } }\n",
    );
    let scope = NameScope::new(db.db(), file, marker(&db, file, "/*^*/"));

    let kt_str = FqName::from_segments("kotlin", &["String"]);
    assert_eq!(scope.spelling(&kt_str).as_deref(), Some("String"));

    let q_foo = FqName::from_segments("q", &["Foo"]);
    assert_eq!(scope.spelling(&q_foo).as_deref(), Some("q.Foo"));

    // Offset past EOF is clamped without panicking.
    let past_eof = TextSize::of(file.content(db.db()).as_ref()) + TextSize::from(500);
    let eof_scope = NameScope::new(db.db(), file, past_eof);
    assert_eq!(eof_scope.spelling(&kt_str).as_deref(), Some("String"));
    assert_eq!(eof_scope.spelling(&q_foo).as_deref(), Some("q.Foo"));
}

#[test]
fn named_kotlin_object_does_not_shadow_enclosing_class_scope_unlike_companion_object() {
    // Named nested `object Helper { class Foo }` is NOT a companion object, so
    // `p.C.Helper.Foo` is NOT in unqualified scope inside `C`.
    let named_obj = "package p\n\
                     class C {\n\
                         object Helper { class Foo }\n\
                         fun f() { /*^*/ }\n\
                     }\n";
    let (db, file) = setup(&[], Language::Kotlin, named_obj);
    let scope = NameScope::new(db.db(), file, marker(&db, file, "/*^*/"));
    let helper_foo = FqName::from_segments("p", &["C", "Helper", "Foo"]);
    assert_eq!(
        scope.spelling(&helper_foo).as_deref(),
        Some("p.C.Helper.Foo")
    );

    // By contrast, `companion object { class Foo }` DOES bring `Foo` into `C`'s
    // scope, so `p.C.Companion.Foo` spells as `Foo`.
    let companion_obj = "package p\n\
                         class C {\n\
                             companion object { class Foo }\n\
                             fun f() { /*^*/ }\n\
                         }\n";
    let (db, file) = setup(&[], Language::Kotlin, companion_obj);
    let scope = NameScope::new(db.db(), file, marker(&db, file, "/*^*/"));
    let comp_foo = FqName::from_segments("p", &["C", "Companion", "Foo"]);
    assert_eq!(scope.spelling(&comp_foo).as_deref(), Some("Foo"));
}

#[test]
fn java_static_initializer_and_static_contexts_block_outer_type_parameters() {
    // Static initializer `static { ... }` blocks outer class type param `T`.
    let static_init = "package p;\n\
                       class C<T> {\n\
                           T field;\n\
                           void f() { Object o = /*<*/field/*>*/; }\n\
                           static { /*^*/ }\n\
                       }\n";
    assert_eq!(
        write_expr(&[], Language::Java, static_init),
        Err(Unrepresentable::OutOfScope)
    );

    // Instance initializer `{ ... }` DOES see outer class type param `T`.
    let inst_init = "package p;\n\
                     class C<T> {\n\
                         T field;\n\
                         void f() { Object o = /*<*/field/*>*/; }\n\
                         { /*^*/ }\n\
                     }\n";
    assert_eq!(
        write_expr(&[], Language::Java, inst_init),
        Ok(("T".to_owned(), Vec::new()))
    );

    // Nested static class, interface, enum, and record all block outer `T`.
    for nested in [
        "static class Nested { void g() { /*^*/ } }",
        "interface Iface { default void g() { /*^*/ } }",
        "enum Kind { A; void g() { /*^*/ } }",
        "record Rec(int x) { void g() { /*^*/ } }",
    ] {
        let main = format!(
            "package p; class C<T> {{ T field; void f() {{ Object o = /*<*/field/*>*/; }} {nested} }}"
        );
        assert_eq!(
            write_expr(&[], Language::Java, &main),
            Err(Unrepresentable::OutOfScope),
            "{nested}"
        );
    }

    // Non-static inner class DOES see outer `T`.
    let inner = "package p;\n\
                 class C<T> {\n\
                     T field;\n\
                     void f() { Object o = /*<*/field/*>*/; }\n\
                     class Inner { void g() { /*^*/ } }\n\
                 }\n";
    assert_eq!(
        write_expr(&[], Language::Java, inner),
        Ok(("T".to_owned(), Vec::new()))
    );
}

#[test]
fn kotlin_nested_class_and_object_block_outer_type_param_while_inner_class_sees_it() {
    let non_inner = "package p\n\
                     class C<T>(val t: T) {\n\
                         fun f() { val x = /*<*/t/*>*/ }\n\
                         class Nested { fun g() { /*^*/ } }\n\
                     }\n";
    assert_eq!(
        write_expr(&[], Language::Kotlin, non_inner),
        Err(Unrepresentable::OutOfScope)
    );

    let nested_obj = "package p\n\
                      class C<T>(val t: T) {\n\
                          fun f() { val x = /*<*/t/*>*/ }\n\
                          object Obj { fun g() { /*^*/ } }\n\
                      }\n";
    assert_eq!(
        write_expr(&[], Language::Kotlin, nested_obj),
        Err(Unrepresentable::OutOfScope)
    );

    let inner = "package p\n\
                 class C<T>(val t: T) {\n\
                     fun f() { val x = /*<*/t/*>*/ }\n\
                     inner class Inner { fun g() { /*^*/ } }\n\
                 }\n";
    assert_eq!(
        write_expr(&[], Language::Kotlin, inner),
        Ok(("T".to_owned(), Vec::new()))
    );
}

#[test]
fn kotlin_private_and_protected_nested_class_visibility_checks() {
    // Kotlin `private` nested class is visible ONLY inside its declaring class,
    // NOT in the enclosing outer class!
    let kt_private_outer = "package p\n\
                            class Outer {\n\
                                class Mid {\n\
                                    private class Secret\n\
                                    fun make(): Secret = Secret()\n\
                                }\n\
                                fun f(m: Mid) { /*^*/ val x = /*<*/m.make()/*>*/ }\n\
                            }\n";
    assert_eq!(
        write_expr(&[], Language::Kotlin, kt_private_outer),
        Err(Unrepresentable::Inaccessible)
    );

    // Inside `Mid` itself, `Secret` IS visible.
    let kt_private_inside = "package p\n\
                             class Outer {\n\
                                 class Mid {\n\
                                     private class Secret\n\
                                     fun make(): Secret = Secret()\n\
                                     fun f() { /*^*/ val x = /*<*/make()/*>*/ }\n\
                                 }\n\
                             }\n";
    assert_eq!(
        write_expr(&[], Language::Kotlin, kt_private_inside),
        Ok(("Secret".to_owned(), Vec::new()))
    );

    // Kotlin `protected` nested class is NOT visible to a same-package non-subclass,
    // but IS visible inside a subclass.
    let base = "package p\nopen class Base { protected class Prot\n fun make(): Prot = TODO() }\n";
    let same_pkg_non_sub =
        "package p\nclass Other { fun f(b: Base) { /*^*/ val x = /*<*/b.make()/*>*/ } }\n";
    assert_eq!(
        write_expr(
            &[(Language::Kotlin, base)],
            Language::Kotlin,
            same_pkg_non_sub
        ),
        Err(Unrepresentable::Inaccessible)
    );

    let sub = "package q\nimport p.Base\nclass Sub : Base() { fun f() { /*^*/ val x = /*<*/make()/*>*/ } }\n";
    assert_eq!(
        write_expr(&[(Language::Kotlin, base)], Language::Kotlin, sub),
        Ok(("Prot".to_owned(), Vec::new()))
    );
}

#[test]
fn kotlin_top_level_typealias_shadows_simple_name_and_forces_qualification() {
    let lib = "package lib\nclass Foo\nfun get(): Foo = TODO()\n";
    let main = "package p\n\
                import lib.get\n\
                typealias Foo = String\n\
                fun f() { /*^*/ val x = /*<*/get()/*>*/ }\n";
    assert_eq!(
        write_expr(&[(Language::Kotlin, lib)], Language::Kotlin, main),
        Ok(("lib.Foo".to_owned(), Vec::new()))
    );
}

#[test]
fn local_class_before_declaration_is_not_in_scope_and_after_declaration_is_in_scope() {
    let before = "package p; class C { void f() { int a = /*^*/0; class L {} Object o = /*<*/new L()/*>*/; } }";
    assert_eq!(
        write_expr(&[], Language::Java, before),
        Err(Unrepresentable::OutOfScope)
    );

    let after =
        "package p; class C { void f() { class L {} Object o = /*^*/ /*<*/new L()/*>*/; } }";
    assert_eq!(
        write_expr(&[], Language::Java, after),
        Ok(("L".to_owned(), Vec::new()))
    );
}
