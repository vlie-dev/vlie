// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `context.rs`: Java and Kotlin type positions, supertype
//! lists, `import static`, `statement_start` keyword reservation, safe-access
//! nullability stripping, and array method references.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::ranking::LIMIT;
use vlie_ide_completion::completion::{CompletionKind, Completions, completion};
use vlie_ide_tests::test_jar::classpath_of;
use vlie_salsa::TestDb;

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_cursor(language: Language, others: &[(Language, &str)], text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    for &(lang, src) in others {
        db.add_file_lang(src, lang);
    }
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
}

#[test]
fn java_import_static_offers_packages_and_types() {
    let target = "package p.sub;\npublic class Tools { public static class Nested {} }";
    let pkg = at_cursor(Java, &[(Java, target)], "import static p.|");
    let pkg_names = labels(&pkg);
    assert!(pkg_names.contains(&"sub"), "{pkg_names:?}");

    let types = at_cursor(Java, &[(Java, target)], "import static p.sub.|");
    let type_names = labels(&types);
    assert!(type_names.contains(&"Tools"), "{type_names:?}");

    let root = at_cursor(Java, &[(Java, target)], "import static |");
    let root_names = labels(&root);
    assert!(root_names.contains(&"p"), "{root_names:?}");
}

#[test]
fn java_extends_implements_throws_instanceof_are_type_positions() {
    let decls = "class BaseClass {}\n\
        interface MyIface {}\n\
        class MyError extends Exception {}\n\
        class Helper {}";
    let cases = [
        ("class Sub extends My|", "MyIface", "myLocal"),
        ("class Sub implements My|", "MyIface", "myLocal"),
        (
            "class Host { int myLocal; void f() throws My| {} }",
            "MyError",
            "myLocal",
        ),
        (
            "class Host { void f(Object o) { int myLocal = 0; if (o instanceof My|) {} } }",
            "MyIface",
            "myLocal",
        ),
        (
            "class Host { void f() { int myLocal = 0; Object x = new My|; } }",
            "MyError",
            "myLocal",
        ),
    ];
    for (text, expected_type, forbidden_value) in cases {
        let found = at_cursor(Java, &[(Java, decls)], text);
        let names = labels(&found);
        assert!(
            names.contains(&expected_type),
            "{text}: expected {expected_type} in {names:?}"
        );
        assert!(
            !names.contains(&forbidden_value),
            "{text}: unexpected value {forbidden_value} in {names:?}"
        );
    }
}

#[test]
fn kotlin_is_as_safe_as_are_type_positions() {
    let decls = "class TargetModel";
    let cases = [
        "fun f(x: Any) { val targetLocal = 1\n if (x is Tar|) {} }",
        "fun f(x: Any) { val targetLocal = 1\n val y = x as Tar| }",
        "fun f(x: Any) { val targetLocal = 1\n val y = x as? Tar| }",
    ];
    for text in cases {
        let found = at_cursor(Kotlin, &[(Kotlin, decls)], text);
        let names = labels(&found);
        assert!(names.contains(&"TargetModel"), "{text}: {names:?}");
        assert!(
            !names.contains(&"targetLocal"),
            "{text}: value must not appear in type position: {names:?}"
        );
    }
}

#[test]
fn kotlin_colon_on_fun_property_param_are_type_positions() {
    let decls = "class ResultData";
    let cases = [
        "class Host { val resultLocal = 1\n fun build(): Res| }",
        "class Host { val resultLocal = 1\n val item: Res| }",
        "class Host { val resultLocal = 1\n fun take(arg: Res|) {} }",
    ];
    for text in cases {
        let found = at_cursor(Kotlin, &[(Kotlin, decls)], text);
        let names = labels(&found);
        assert!(names.contains(&"ResultData"), "{text}: {names:?}");
        assert!(
            !names.contains(&"resultLocal"),
            "{text}: value must not appear in type position: {names:?}"
        );
    }
}

#[test]
fn kotlin_supertype_list_on_class_object_interface_are_type_positions() {
    let decls = "open class BaseService\ninterface ServiceContract";
    let cases = [
        ("class Impl : Base|", "BaseService"),
        ("object Singleton : Base|", "BaseService"),
        ("interface SubContract : Service|", "ServiceContract"),
        ("class Impl : |", "BaseService"),
        ("object Singleton : |", "ServiceContract"),
    ];
    for (text, expected) in cases {
        let found = at_cursor(Kotlin, &[(Kotlin, decls)], text);
        let names = labels(&found);
        assert!(
            names.contains(&expected),
            "{text}: expected {expected} in {names:?}"
        );
        assert!(
            !names.contains(&"return"),
            "{text}: expression keywords must not appear in supertype list: {names:?}"
        );
        assert!(
            !names.contains(&"val"),
            "{text}: statement keywords must not appear in supertype list: {names:?}"
        );
    }
}

#[test]
fn kotlin_supertype_list_with_primary_constructor_is_type_position() {
    let decls = "open class BaseRecord(val id: Int)";
    let text = "val baseLocal = 1\nclass Child(id: Int) : Base|";
    let found = at_cursor(Kotlin, &[(Kotlin, decls)], text);
    let names = labels(&found);
    assert!(names.contains(&"BaseRecord"), "{names:?}");
    assert!(!names.contains(&"baseLocal"), "{names:?}");
}

#[test]
fn java_statement_start_reserves_keywords_under_classpath_flood() {
    let flood: Vec<String> = (0..LIMIT + 40).map(|n| format!("z/Re{n:04}")).collect();
    let entries: Vec<&str> = flood.iter().map(String::as_str).collect();
    let cases = [
        "package p; class A { void f(boolean b) { if (b) re| } }",
        "package p; class A { void f(boolean b) { if (b) {} else re| } }",
        "package p; class A { void f(boolean b) { do re| while (b); } }",
        "package p; class A { void f(boolean b) { while (b) re| } }",
        "package p; class A { void f() { for (int i = 0; i < 1; i++) re| } }",
        "package p; class A { void f(int[] a) { for (int x : a) re| } }",
        "package p; class A { void f(int x) { switch (x) { case 1 -> re| } } }",
        "package p; class A { void f(int x) { switch (x) { case 1: re| } } }",
        "package p; class A { void f() { int a = 1; re| } }",
        "package p; class A { void f() { { int a = 1; } re| } }",
    ];
    for text in cases {
        let offset = TextSize::of(&text[..text.find('|').unwrap()]);
        let cleaned = text.replacen('|', "", 1);
        let mut db = TestDb::new();
        let file = db.add_java(&cleaned).0;
        let _jar = classpath_of(&mut db, &entries);
        db.seal_workspace();
        let found = completion(db.db(), file, offset);
        let names = labels(&found);
        assert!(
            names.contains(&"return"),
            "{text}: statement keyword 'return' must survive cap: {names:?}"
        );
    }
}

#[test]
fn kotlin_statement_start_reserves_keywords_under_classpath_flood() {
    let flood: Vec<String> = (0..LIMIT + 40).map(|n| format!("z/Re{n:04}")).collect();
    let entries: Vec<&str> = flood.iter().map(String::as_str).collect();
    let cases = [
        "package p\nfun f(b: Boolean) { if (b) re| }",
        "package p\nfun f(b: Boolean) { if (b) {} else re| }",
        "package p\nfun f(b: Boolean) { do re| while (b) }",
        "package p\nfun f(b: Boolean) { while (b) re| }",
        "package p\nfun f(xs: List<Int>) { for (x in xs) re| }",
        "package p\nfun f(x: Int) { when (x) { 1 -> re| } }",
        "package p\nfun f() { val fn = { x: Int -> re| } }",
        "package p\nfun f() { val fn = { re| } }",
        "package p\nfun f() {\n    val a = 1\n    re|\n}",
    ];
    for text in cases {
        let offset = TextSize::of(&text[..text.find('|').unwrap()]);
        let cleaned = text.replacen('|', "", 1);
        let mut db = TestDb::new();
        let file = db.add_kotlin(&cleaned).0;
        let _jar = classpath_of(&mut db, &entries);
        db.seal_workspace();
        let found = completion(db.db(), file, offset);
        let names = labels(&found);
        assert!(
            names.contains(&"return"),
            "{text}: statement keyword 'return' must survive cap: {names:?}"
        );
    }
}

#[test]
fn kotlin_same_line_after_statement_without_newline_is_not_statement_start() {
    // After an expression on the same line (e.g. `val x = 1 + |`), it is not a statement start.
    let flood: Vec<String> = (0..LIMIT + 40).map(|n| format!("z/Aa{n:04}")).collect();
    let entries: Vec<&str> = flood.iter().map(String::as_str).collect();
    let text = "package p\nfun f() { val x = 1 + | }";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_kotlin(&cleaned).0;
    let _jar = classpath_of(&mut db, &entries);
    db.seal_workspace();
    let found = completion(db.db(), file, offset);
    assert_eq!(found.items.len(), LIMIT);
    assert!(found.incomplete);
}

#[test]
fn kotlin_safe_access_strips_nullability_for_extensions() {
    let text = "class Box { fun open() {} }\n\
        fun Box.nonNullExt() {}\n\
        fun Box?.nullableExt() {}\n\
        fun use(box: Box?) { box?.| }";
    let found = at_cursor(Kotlin, &[], text);
    let names = labels(&found);
    assert!(names.contains(&"open"), "{names:?}");
    assert!(
        names.contains(&"nonNullExt"),
        "safe access `?.` must treat receiver as non-null for extensions: {names:?}"
    );
}

#[test]
fn java_array_method_reference_offers_object_methods_not_length() {
    let object = "package java.lang;\n\
        public class Object {\n\
            public String toString() { return null; }\n\
            public int hashCode() { return 0; }\n\
        }";
    let text = "class A { void f(int[] arr) { Object x = arr::|; } }";
    let found = at_cursor(Java, &[(Java, object)], text);
    let names = labels(&found);
    assert!(names.contains(&"toString"), "{names:?}");
    assert!(names.contains(&"hashCode"), "{names:?}");
    assert!(
        !names.contains(&"length"),
        "array:: must only offer methods, not field length: {names:?}"
    );
}

#[test]
fn java_qualified_type_position_distinguishes_member_types_from_packages() {
    let decls = "package p.sub;\n\
        public class Outer {\n\
            public static class Inner {}\n\
            public static int VALUE = 1;\n\
        }";
    let member = at_cursor(
        Java,
        &[(Java, decls)],
        "import p.sub.Outer;\nclass A { Outer.| x; }",
    );
    assert_eq!(labels(&member), ["Inner"]);

    let pkg = at_cursor(Java, &[(Java, decls)], "class A { p.sub.| x; }");
    assert_eq!(labels(&pkg), ["Outer"]);

    let new_member = at_cursor(
        Java,
        &[(Java, decls)],
        "import p.sub.Outer;\nclass A { void f() { Object x = new Outer.|; } }",
    );
    assert_eq!(labels(&new_member), ["Inner"]);
}

#[test]
fn kotlin_qualified_package_in_expression_vs_type_position() {
    let lib = "package demo.pkg\n\
        class Widget\n\
        typealias WidgetAlias = Widget\n\
        fun makeWidget(): Widget = Widget()\n\
        val defaultWidget: Widget = Widget()";

    let expr = at_cursor(
        Kotlin,
        &[(Kotlin, lib)],
        "package app\nfun f() { val x = demo.pkg.| }",
    );
    let expr_names = labels(&expr);
    assert!(expr_names.contains(&"Widget"), "{expr_names:?}");
    assert!(expr_names.contains(&"WidgetAlias"), "{expr_names:?}");
    assert!(expr_names.contains(&"makeWidget"), "{expr_names:?}");
    assert!(expr_names.contains(&"defaultWidget"), "{expr_names:?}");

    let ty = at_cursor(
        Kotlin,
        &[(Kotlin, lib)],
        "package app\nfun f(x: demo.pkg.|) {}",
    );
    let ty_names = labels(&ty);
    assert!(ty_names.contains(&"Widget"), "{ty_names:?}");
    assert!(ty_names.contains(&"WidgetAlias"), "{ty_names:?}");
    assert!(
        !ty_names.contains(&"makeWidget"),
        "type position after package must not offer functions: {ty_names:?}"
    );
    assert!(
        !ty_names.contains(&"defaultWidget"),
        "type position after package must not offer properties: {ty_names:?}"
    );
}

#[test]
fn java_untyped_receiver_after_dot_returns_empty_list() {
    let text = "class A { void f() { unknownValue.| } }";
    let found = at_cursor(Java, &[], text);
    assert!(found.items.is_empty(), "{:?}", labels(&found));
}

#[test]
fn kotlin_unqualified_callable_reference_offers_functions_and_properties() {
    let text = "package p\n\
        fun helper(): Int = 1\n\
        val topProp: Int = 2\n\
        class Host {\n\
            fun memberFn() {}\n\
            fun run() {\n\
                val localVal = 3\n\
                fun localFn() {}\n\
                val r = ::|\n\
            }\n\
        }";
    let found = at_cursor(Kotlin, &[], text);
    let names = labels(&found);
    assert!(names.contains(&"helper"), "{names:?}");
    assert!(names.contains(&"topProp"), "{names:?}");
    assert!(names.contains(&"memberFn"), "{names:?}");
    assert!(names.contains(&"localFn"), "{names:?}");
    assert!(
        !names.contains(&"localVal"),
        "local variables cannot be referenced with ::: {names:?}"
    );
    for item in &found.items {
        assert_eq!(item.snippet, None, "callable reference has no call snippet");
        assert!(
            matches!(
                item.kind,
                CompletionKind::Function | CompletionKind::Method | CompletionKind::Property
            ),
            "unexpected kind for {}: {:?}",
            item.label,
            item.kind
        );
    }
}
