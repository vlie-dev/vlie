// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_test_mocks::TestDb;

use rowan::TextSize;
use vlie_ide_declaration_rendering::api_types::{type_at_offset, type_text};

/// A method's own type parameter has its name, as its class's has.
#[test]
fn a_type_parameter_of_a_method_keeps_its_name() {
    for (language, text) in [
        (
            Language::Java,
            "class C<A> { <T> T f(T x, A a) { return x; } }",
        ),
        (
            Language::Kotlin,
            "class C<A> { fun <T> f(x: T, a: A): T { return x } }",
        ),
        (Language::Kotlin, "fun <T> f(x: T): T { return x }"),
        (
            Language::Java,
            "class A { void f() { class L { <T> T g(T x) { return x; } } } }",
        ),
        (
            Language::Kotlin,
            "fun f() { class L { fun <T> g(x: T): T { return x } } }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let at = text.find("return x").unwrap() + "return ".len();
        let ty = type_at_offset(db.db(), file, TextSize::from(at as u32)).unwrap();
        assert_eq!(type_text(&ty, true), "T", "{text}");
    }
}
