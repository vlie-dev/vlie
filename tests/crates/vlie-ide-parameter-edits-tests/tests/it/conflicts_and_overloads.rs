// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `change_signature::conflicts`: Kotlin property getter/setter
//! clashes, `@JvmOverloads` + `WouldOverride`, constructor clashes, direct
//! unit tests for `methods`, `member_signatures`, `takes`, and
//! `rivals_of_family`, and sibling overloads with aliased imports and non-call
//! references.

use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_parameter_edits::change_signature::Refusal;
use vlie_ide_parameter_edits::change_signature::conflicts::{
    member_signatures, methods, rivals_of_family, takes,
};
use vlie_ide_symbol_queries::DefKind;
use vlie_ide_symbol_queries::navigation::symbol_view;
use vlie_parse_queries::queries::full_cst;

use crate::support::{
    REMOVE, RIGHT, added_at, call_syntax_nth, check, evaluation, refused, symbol_at_needle,
    workspace,
};

#[test]
fn kotlin_property_setter_clash_refuses_signature_taken() {
    refused(
        "a.kt",
        "class A {\n    var size: Int = 0\n    fun setSize(a: Int, unused: Int) { size = a }\n}",
        "unused: Int",
        REMOVE,
        &Refusal::SignatureTaken,
    );
}

#[test]
fn kotlin_property_getter_clash_refuses_signature_taken() {
    refused(
        "a.kt",
        "class A {\n    val size: Int = 0\n    fun getSize(unused: Int): Int = 1\n}",
        "unused: Int",
        REMOVE,
        &Refusal::SignatureTaken,
    );
}

#[test]
fn kotlin_extension_property_setter_and_getter_clash_refuse_signature_taken() {
    refused(
        "a.kt",
        "class Box\nvar Box.size: Int\n    get() = 0\n    set(v) {}\nfun Box.setSize(a: Int, unused: Int) { size = a }",
        "unused: Int",
        REMOVE,
        &Refusal::SignatureTaken,
    );
    refused(
        "a.kt",
        "class Box\nval Box.size: Int\n    get() = 0\nfun Box.getSize(unused: Int): Int = 1",
        "unused: Int",
        REMOVE,
        &Refusal::SignatureTaken,
    );
}

#[test]
fn java_record_component_accessor_clash_refuses_signature_taken() {
    refused(
        "A.java",
        "record A(int size) {\n    int size(int unused) { return 1; }\n}",
        "unused)",
        REMOVE,
        &Refusal::SignatureTaken,
    );
}

#[test]
fn jvm_overloads_would_override_supertype_and_subtype_methods() {
    // Removing `b` causes a generated overload `f(Int)` to override `Base.f(Int)`.
    refused(
        "a.kt",
        "open class Base { open fun f(a: Int) {} }\nclass Sub : Base() { @JvmOverloads fun f(a: Int, b: Int, c: Int = 1) { println(a); println(c) } }",
        "b: Int",
        REMOVE,
        &Refusal::WouldOverride,
    );

    // Adding a default parameter with `@JvmOverloads` causes a generated overload to clash with `Sub.f(Int)`.
    assert_eq!(
        added_at(
            "a.kt",
            "open class Base { @JvmOverloads open fun f(a: Int, b: Int): Int = a + b }\nclass Sub : Base() { fun f(a: Int, b: Int, c: Int): Int = a + b + c }",
            2,
            "c: Int = 1"
        ),
        Err(TransactionError::Refused(Refusal::WouldOverride))
    );

    // Supertype has `f(Int)`, subtype has `@JvmOverloads fun f(a: Int = 1, b: String)`:
    // removing `b` produces `f(Int)` which overrides `Base.f(Int)`.
    refused(
        "a.kt",
        "open class Base { open fun f(a: Int) {} }\nclass Sub : Base() { @JvmOverloads fun f(a: Int = 1, b: String) { println(a) } }",
        "b: String",
        REMOVE,
        &Refusal::WouldOverride,
    );
}

#[test]
fn kotlin_constructor_clashes_cover_primary_secondary_default_private_and_nested() {
    // Secondary constructor clash.
    refused(
        "a.kt",
        "class Foo(val x: Int) { constructor(a: String) : this(a.length) }\nfun Foo(a: String, unused: Int): Foo = Foo(a)",
        "unused: Int",
        REMOVE,
        &Refusal::SignatureTaken,
    );

    // Default no-arg constructor clash when class has no explicit constructor.
    refused(
        "a.kt",
        "class Foo\nfun Foo(unused: Int): Foo = Foo()",
        "unused: Int",
        REMOVE,
        &Refusal::SignatureTaken,
    );

    // Private constructor does NOT clash with factory function.
    check(
        "a.kt",
        "class Foo private constructor()\nfun Foo(unused: Int): Int = 1",
        "unused: Int",
        REMOVE,
        "class Foo private constructor()\nfun Foo(): Int = 1",
    );

    // Nested class constructor clash inside enclosing class.
    refused(
        "a.kt",
        "class Outer {\n    class Inner(val a: Int)\n    fun Inner(a: Int, unused: Int): Inner = Inner(a)\n}",
        "unused: Int",
        REMOVE,
        &Refusal::SignatureTaken,
    );

    // Enum class and annotation class are class-like; enum constructor is private so allowed.
    check(
        "a.kt",
        "enum class Color { RED }\nfun Color(unused: Int): Color = Color.RED",
        "unused: Int",
        REMOVE,
        "enum class Color { RED }\nfun Color(): Color = Color.RED",
    );

    // Annotation class primary constructor does not conflict with a regular function of the same arity.
    check(
        "a.kt",
        "annotation class Tag(val name: String)\nfun Tag(name: String, unused: Int): Int = name.length",
        "unused: Int",
        REMOVE,
        "annotation class Tag(val name: String)\nfun Tag(name: String): Int = name.length",
    );
}

#[test]
fn methods_lists_regular_local_and_anonymous_class_methods() {
    let java = workspace(
        "A.java",
        "class A {\n    void m(int a) {}\n    void m(String s) {}\n    void other() {\n        class Local { void m(int x) {} void n() {} }\n        Object o = new Object() { void m(int y) {} };\n    }\n}",
    );
    let db = java.test_db().db();
    let file = java.source_file(0);
    let view = symbol_view(db, file);

    let DefKind::Type(owner_a) = symbol_at_needle(db, file, "A {") else {
        panic!("expected Type A");
    };
    assert_eq!(methods(db, view, owner_a, "m").len(), 2);
    assert_eq!(methods(db, view, owner_a, "missing").len(), 0);

    let DefKind::Function(local_m) = symbol_at_needle(db, file, "m(int x)") else {
        panic!("expected local method m");
    };
    assert_eq!(methods(db, view, local_m.owner, "m").len(), 1);
    assert_eq!(methods(db, view, local_m.owner, "n").len(), 1);
    assert_eq!(methods(db, view, local_m.owner, "absent").len(), 0);

    let DefKind::Function(anon_m) = symbol_at_needle(db, file, "m(int y)") else {
        panic!("expected anon method m");
    };
    assert_eq!(methods(db, view, anon_m.owner, "m").len(), 1);
    assert_eq!(methods(db, view, anon_m.owner, "absent").len(), 0);
}

#[test]
fn member_signatures_projects_jvm_overloads_with_and_without_receiver() {
    let kotlin = workspace(
        "a.kt",
        "class A {\n    fun plain(a: Int, b: Int = 1) {}\n    @JvmOverloads fun ov(a: Int, b: Int = 1, c: String = \"x\") {}\n    @JvmOverloads fun String.ext(a: Int = 1, b: Int = 2) {}\n}",
    );
    let db = kotlin.test_db().db();
    let file = kotlin.source_file(0);
    let view = symbol_view(db, file);

    let DefKind::Function(plain) = symbol_at_needle(db, file, "plain(") else {
        panic!("expected plain");
    };
    assert_eq!(
        member_signatures(db, view, plain, vec!["a", "b"]),
        vec![vec!["a", "b"]]
    );

    let DefKind::Function(ov) = symbol_at_needle(db, file, "ov(") else {
        panic!("expected ov");
    };
    assert_eq!(
        member_signatures(db, view, ov, vec!["a", "b", "c"]),
        vec![vec!["a", "b", "c"], vec!["a", "b"], vec!["a"]]
    );

    let DefKind::Function(ext) = symbol_at_needle(db, file, "ext(") else {
        panic!("expected ext");
    };
    assert_eq!(
        member_signatures(db, view, ext, vec!["rx", "a", "b"]),
        vec![vec!["rx", "a", "b"], vec!["rx", "a"], vec!["rx"]]
    );
}

#[test]
fn takes_checks_fixed_vararg_and_optional_combinations_in_java_and_kotlin() {
    let kotlin = workspace(
        "a.kt",
        "class A {\n    fun fixed(a: Int, b: Int) {}\n    fun variadic(a: Int, vararg b: String) {}\n    fun opt(a: Int, b: Int = 1, c: Int = 2) {}\n    fun both(a: Int = 1, vararg b: String) {}\n}",
    );
    let db = kotlin.test_db().db();
    let file = kotlin.source_file(0);
    let view = symbol_view(db, file);

    let DefKind::Function(fixed) = symbol_at_needle(db, file, "fixed(") else {
        panic!("expected fixed");
    };
    assert!(!takes(db, view, fixed, 1, true));
    assert!(takes(db, view, fixed, 2, true));
    assert!(!takes(db, view, fixed, 3, true));
    assert!(takes(db, view, fixed, 2, false));

    let DefKind::Function(variadic) = symbol_at_needle(db, file, "variadic(") else {
        panic!("expected variadic");
    };
    assert!(!takes(db, view, variadic, 0, true));
    assert!(takes(db, view, variadic, 1, true));
    assert!(takes(db, view, variadic, 2, true));
    assert!(takes(db, view, variadic, 5, true));
    assert!(!takes(db, view, variadic, 0, false));
    assert!(takes(db, view, variadic, 1, false));
    assert!(takes(db, view, variadic, 4, false));

    let DefKind::Function(opt) = symbol_at_needle(db, file, "opt(") else {
        panic!("expected opt");
    };
    assert!(takes(db, view, opt, 1, true));
    assert!(takes(db, view, opt, 2, true));
    assert!(takes(db, view, opt, 3, true));
    assert!(!takes(db, view, opt, 4, true));
    // From Java without @JvmOverloads, optional defaults do not allow fewer args.
    assert!(!takes(db, view, opt, 1, false));
    assert!(takes(db, view, opt, 3, false));

    let DefKind::Function(both) = symbol_at_needle(db, file, "both(") else {
        panic!("expected both");
    };
    assert!(takes(db, view, both, 0, true));
    assert!(takes(db, view, both, 1, true));
    assert!(takes(db, view, both, 4, true));
}

#[test]
fn rivals_of_family_finds_overloads_renamed_rivals_and_sibling_constructors() {
    let java = workspace(
        "A.java",
        "class Base { void target(int x) {} }\nclass Sub extends Base {\n    Sub() {}\n    Sub(int a) {}\n    Sub(int a, int b) {}\n    void f(int a) {}\n    void f(int a, int b) {}\n    void g(Sub s) { s.f(1, 2); new Sub(1, 2); }\n}",
    );
    let db = java.test_db().db();
    let file = java.source_file(0);
    let root = full_cst(db, file).cst();
    let eval = evaluation(db, file, &root);

    let sym_f2 = symbol_at_needle(db, file, "f(int a, int b)");
    let call_f = call_syntax_nth(db, file, "f(1, 2)", 0);

    // Same name with 1 argument finds rival `f(int a)`.
    let rivals_same = rivals_of_family(db, &eval, &[sym_f2], &call_f, "f", false, 1).unwrap();
    assert_eq!(rivals_same.len(), 1);

    // Same name with 3 arguments finds no rival.
    let rivals_none = rivals_of_family(db, &eval, &[sym_f2], &call_f, "f", false, 3).unwrap();
    assert!(rivals_none.is_empty());

    // Renamed to `target` with 1 argument finds `Base.target(int x)` via supertype walk.
    let rivals_renamed =
        rivals_of_family(db, &eval, &[sym_f2], &call_f, "target", true, 1).unwrap();
    assert_eq!(rivals_renamed.len(), 1);

    // Constructor family finds sibling constructor with 1 argument.
    let sym_ctor2 = symbol_at_needle(db, file, "Sub(int a, int b)");
    let rivals_ctor = rivals_of_family(db, &eval, &[sym_ctor2], &call_f, "Sub", false, 1).unwrap();
    assert_eq!(rivals_ctor.len(), 1);
}

#[test]
fn sibling_overload_with_aliased_import_refuses_other_overload() {
    let source = "\
package p
fun f(a: Int, unused: Int): Int = a
fun f(a: String): Int = a.length
// file: u.kt
package q
import p.f as g
fun use() { g(\"hi\") }";
    refused(
        "a.kt",
        source,
        "unused: Int",
        REMOVE,
        &Refusal::OtherOverload("f".into()),
    );
}

#[test]
fn sibling_overload_with_only_non_call_reference_does_not_block_edit() {
    // A callable reference to the sibling overload is not a call, so `check_overload_calls`
    // skips it and allows removing `unused`.
    check(
        "a.kt",
        "fun f(a: Int, unused: Int): Int = a\nfun f(a: String): Int = a.length\nval r: (String) -> Int = ::f",
        "unused: Int",
        REMOVE,
        "fun f(a: Int): Int = a\nfun f(a: String): Int = a.length\nval r: (String) -> Int = ::f",
    );
}

#[test]
fn top_level_kotlin_facade_clashes_across_files_in_same_package_only() {
    // Same package: another file already defines `f(Int)` -> SignatureTaken.
    refused(
        "a.kt",
        "package p\nfun f(a: Int, unused: Int): Int = a\n// file: b.kt\npackage p\nfun f(a: Int): Int = a",
        "unused: Int",
        REMOVE,
        &Refusal::SignatureTaken,
    );

    // Different package: `q.f(Int)` does not clash with `p.f(Int)`.
    check(
        "a.kt",
        "package p\nfun f(a: Int, unused: Int): Int = a\n// file: b.kt\npackage q\nfun f(a: Int): Int = a",
        "unused: Int",
        REMOVE,
        "package p\nfun f(a: Int): Int = a\n// file: b.kt\npackage q\nfun f(a: Int): Int = a",
    );
}

#[test]
fn swapping_parameters_to_match_existing_overload_refuses_signature_taken() {
    refused(
        "A.java",
        "class A {\n    int f(int a, String b) { return a + b.length(); }\n    int f(String b, int a) { return a; }\n}",
        "a, ",
        RIGHT,
        &Refusal::SignatureTaken,
    );
}

#[test]
fn adding_default_parameter_that_clashes_with_sibling_overload_call_refuses() {
    let source = "\
fun f(a: Int): Int = a
fun f(a: Int, b: String): Int = a + b.length
fun use() { f(1, \"x\") }";
    assert_eq!(
        added_at("a.kt", source, 1, "b: Int = 0"),
        Err(TransactionError::Refused(Refusal::OtherOverload(
            "f".into()
        )))
    );
}

#[test]
fn java_sibling_overload_call_refuses_other_overload_when_arity_collides() {
    refused(
        "A.java",
        "class A {\n    int f(int a, int unused) { return a; }\n    int f(String s) { return s.length(); }\n    void use() { f(\"x\"); }\n}",
        "unused)",
        REMOVE,
        &Refusal::OtherOverload("f".into()),
    );
}

#[test]
fn java_sibling_overload_with_vararg_call_refuses_other_overload() {
    refused(
        "A.java",
        "class A {\n    int f(int a, int unused, String... xs) { return a + xs.length; }\n    int f(String s) { return s.length(); }\n    void use() { f(\"x\"); }\n}",
        "unused,",
        REMOVE,
        &Refusal::OtherOverload("f".into()),
    );
}
