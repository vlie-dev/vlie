// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_ide_symbol_queries::access::*;
use vlie_item_tree::Visibility;
use vlie_test_mocks::TestDb;

/// The end of a class body is outside the class, and a class without its
/// closing brace holds what follows it.
#[test]
fn a_position_after_a_class_body_is_outside_the_class() {
    for (language, text, classes) in [
        (Language::Java, "class A { class B { }| }", 1),
        (Language::Java, "class A { class B { |} }", 2),
        (Language::Java, "class A { class B { void f() { }|", 2),
        (Language::Kotlin, "class A { class B { }| }", 1),
        (Language::Kotlin, "class A { class B| }", 2),
    ] {
        let at = TextSize::of(text.split('|').next().unwrap());
        let mut db = TestDb::new();
        let file = db.add_file_lang(&text.replace('|', ""), language).0;
        db.seal_workspace();
        let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
        let access = Access::at(db.db(), file, &root, at);
        assert_eq!(access.classes.len(), classes, "{text}");
    }
}

/// A private member of a class that a body declares is reachable in the
/// top-level class around it in Java (JLS 6.6.1), and in Kotlin inside
/// the class alone.
#[test]
fn a_private_member_of_a_body_class_is_visible_where_its_language_says() {
    let java = Language::Java;
    let kotlin = Language::Kotlin;
    for (language, text, visible) in [
        (
            java,
            "class A { void f() { class L { int x; } } void g() { | } }",
            true,
        ),
        (
            java,
            "class A { void f() { class L { int x; } } } class B { | }",
            false,
        ),
        (
            kotlin,
            "fun f() { class L { val x = 1; fun g() { | } } }",
            true,
        ),
        (kotlin, "fun f() { class L { val x = 1 }; | }", false),
        (kotlin, "fun f() { class L { val x = 1 }| }", false),
    ] {
        let at = TextSize::of(text.split('|').next().unwrap());
        let mut db = TestDb::new();
        let file = db.add_file_lang(&text.replace('|', ""), language).0;
        db.seal_workspace();
        let db = db.db();
        let func = vlie_hir_queries::file_functions(db, file)[0];
        let body = &vlie_hir_queries::function_body(db, func).body;
        let local = vlie_hir_queries::local_class_type_id(db, body, func, 0).unwrap();
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let access = Access::at(db, file, &root, at);
        assert_eq!(
            access.visible(local, Visibility::Private, None),
            visible,
            "{text}"
        );
    }
}
