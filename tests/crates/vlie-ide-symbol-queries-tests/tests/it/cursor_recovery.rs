// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_ide_symbol_queries::cursor_scope::{NamePlace, cursor_scope, unclosed_around};
use vlie_ide_symbol_queries::symbol_at;
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

fn check_scope(language: Language, marked: &str, visible: &[&str], hidden: &[&str]) {
    let offset = TextSize::of(&marked[..marked.find('|').unwrap()]);
    let text = marked.replace('|', "");
    let mut fixture = TestDb::new();
    let (file, _) = fixture.add_file_lang(&text, language);
    fixture.seal_workspace();
    let db = fixture.db();
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let before = vlie_parse_queries::positioning::significant_token_before(&root, offset).unwrap();
    let gap = TextRange::new(before.text_range().end(), offset);
    let cursor = cursor_scope(db, file, &root, gap)
        .unwrap_or_else(|| panic!("cursor outside body: {marked}"));
    for name in visible {
        assert!(
            cursor
                .body
                .scopes
                .variables_named(cursor.scope, name)
                .next()
                .is_some(),
            "missing {name}: {marked}"
        );
    }
    for name in hidden {
        assert!(
            cursor
                .body
                .scopes
                .variables_named(cursor.scope, name)
                .next()
                .is_none(),
            "unexpected {name}: {marked}"
        );
    }
}

#[test]
fn java_declaration_gaps_keep_preceding_locals_without_future_declarations() {
    for (text, visible, hidden) in [
        (
            "class A { void f(int p) { int first=1; | int later=2; } }",
            &["p", "first"][..],
            &["later"][..],
        ),
        (
            "class A { void f() { int first=1; { int inner=2; | } } }",
            &["first", "inner"][..],
            &[][..],
        ),
        (
            "class A { void f() { int first=1; { int inner=2; } | int later=3; } }",
            &["first"][..],
            &["inner", "later"][..],
        ),
        (
            "class A { void f() { int first=1, second=2; | } }",
            &["first", "second"][..],
            &[][..],
        ),
        (
            "class A { void f() { int first=1, | second=2; } }",
            &["first"][..],
            &["second"][..],
        ),
    ] {
        check_scope(Language::Java, text, visible, hidden);
    }
}

#[test]
fn java_loop_and_catch_gaps_drop_the_constructs_scopes_after_its_body() {
    for (text, visible, hidden) in [
        (
            "class A { void f() { int before=0; for(int i=0;i<2;i++) { | } } }",
            &["before", "i"][..],
            &[][..],
        ),
        (
            "class A { void f() { int before=0; for(int i=0, | j=i;i<2;i++) {} } }",
            &["before", "i"][..],
            &["j"][..],
        ),
        (
            "class A { void f() { int before=0; for(int i=0;i<2;i++) {} | int later=1; } }",
            &["before"][..],
            &["i", "later"][..],
        ),
        (
            "class A { void f() { int before=0; try {} catch(Exception error) { | } } }",
            &["before", "error"][..],
            &[][..],
        ),
        (
            "class A { void f() { int before=0; try {} catch(Exception error) {} | int later=1; } }",
            &["before"][..],
            &["error", "later"][..],
        ),
    ] {
        check_scope(Language::Java, text, visible, hidden);
    }
}

#[test]
fn java_switch_colon_groups_carry_declarations_forward_without_nested_locals() {
    let text = "class A { void f(int n) { switch(n) { case 1: int carried=1; { int nested=2; } case 2: | int later=3; break; default: break; } } }";
    check_scope(
        Language::Java,
        text,
        &["n", "carried"],
        &["nested", "later"],
    );
    check_scope(
        Language::Java,
        "class A { void f(int n) { switch(n) { case 1: int first=1, | second=first; break; default: break; } } }",
        &["n", "first"],
        &["second"],
    );
}

#[test]
fn kotlin_declaration_and_lambda_gaps_keep_only_the_lexical_scopes() {
    for (text, visible, hidden) in [
        (
            "fun f(p: Int) { val first=1; | val later=2 }",
            &["p", "first"][..],
            &["later"][..],
        ),
        (
            "fun f() { val first=1; if(true) { val inner=2; | } }",
            &["first", "inner"][..],
            &[][..],
        ),
        (
            "fun f() { val first=1; if(true) { val inner=2 }; | val later=3 }",
            &["first"][..],
            &["inner", "later"][..],
        ),
        (
            "fun f() { val first=1; val callback = { x: Int -> val inner=x; | }; val later=2 }",
            &["first", "x", "inner"][..],
            &["callback", "later"][..],
        ),
        (
            "fun f() { val first=1; val callback = { x: Int -> x }; | val later=2 }",
            &["first", "callback"][..],
            &["x", "later"][..],
        ),
        (
            "fun f() { val first=1; for(i in 0..2) { | } }",
            &["first", "i"][..],
            &[][..],
        ),
        (
            "fun f() { val first=1; for(i in 0..2) {}; | val later=2 }",
            &["first"][..],
            &["i", "later"][..],
        ),
    ] {
        check_scope(Language::Kotlin, text, visible, hidden);
    }
}

#[test]
fn incomplete_blocks_keep_enclosing_declarations_to_the_last_cursor() {
    for (language, text) in [
        (
            Language::Java,
            "class A { void f(int p) { int outer=1; if(true) { int inner=2;  |",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int) { val outer=1; if(true) { val inner=2;  |",
        ),
    ] {
        check_scope(language, text, &["p", "outer", "inner"], &["missing"]);
        let content = text.replace('|', "").trim_end().to_owned();
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_file_lang(&content, language);
        let root = vlie_parse_queries::queries::full_cst(fixture.db(), file).cst();
        let token = vlie_parse_queries::positioning::significant_token_before(
            &root,
            TextSize::of(content.as_str()),
        )
        .unwrap();
        assert!(unclosed_around(&token).count() > 0, "{language:?}");
    }
}

#[test]
fn a_cursor_between_class_members_has_no_enclosing_function_body() {
    for (language, marked) in [
        (Language::Java, "class A { void f() {} | void g() {} }"),
        (Language::Kotlin, "class A { fun f() {} | fun g() {} }"),
    ] {
        let at = TextSize::of(&marked[..marked.find('|').unwrap()]);
        let text = marked.replace('|', "");
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_file_lang(&text, language);
        fixture.seal_workspace();
        let root = vlie_parse_queries::queries::full_cst(fixture.db(), file).cst();
        let before = vlie_parse_queries::positioning::significant_token_before(&root, at).unwrap();
        assert!(
            cursor_scope(
                fixture.db(),
                file,
                &root,
                TextRange::new(before.text_range().end(), at)
            )
            .is_none(),
            "{marked}"
        );
    }
}

fn name_place<'db>(
    fixture: &'db TestDb,
    file: SourceFile,
    text: &str,
    anchor: &str,
    verify: impl FnOnce(NamePlace<'_, 'db>),
) {
    let db = fixture.db();
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let at = TextSize::of(&text[..text.find(anchor).unwrap()]);
    let token = vlie_parse_queries::positioning::token_at_offset(&root, at)
        .right_biased()
        .unwrap();
    let imports = vlie_name_resolution::file_import_map(db, file);
    verify(NamePlace {
        db,
        file,
        map: &imports,
        root: &root,
        token: &token,
    });
}

#[test]
fn hidden_imported_types_and_shadowing_type_parameters_have_distinct_package_rules() {
    for (language, library, user) in [
        (
            Language::Java,
            "package p; public class Item {}",
            "package q; import p.Item; class A<Item, ScopeName> { void f() { int marker=1; } }",
        ),
        (
            Language::Kotlin,
            "package p\nclass Item",
            "package q\nimport p.Item\nclass A<Item, ScopeName> { fun f() { val marker=1 } }",
        ),
    ] {
        let mut fixture = TestDb::new();
        let (lib, _) = fixture.add_file_lang(library, language);
        let (file, _) = fixture.add_file_lang(user, language);
        fixture.seal_workspace();
        let offset = TextSize::of(&library[..library.find("Item").unwrap()]);
        let DefKind::Type(imported) = symbol_at(fixture.db(), lib, offset).unwrap() else {
            panic!("expected class");
        };
        name_place(&fixture, file, user, "marker", |place| {
            assert!(!place.names_type("Item", imported));
            assert!(!place.leaves_name_to("Item", "p.Item"));
            assert_eq!(
                place.names_package("ScopeName", true),
                language == Language::Kotlin
            );
        });
    }
}

#[test]
fn local_classes_shadow_an_import_at_body_and_member_positions() {
    for (language, library, user) in [
        (
            Language::Java,
            "package p; public class Item {}",
            "package q; import p.Item; class A { void f() { class Item { int member; void g(){ int inner=1; } }; int marker=1; } }",
        ),
        (
            Language::Kotlin,
            "package p\nclass Item",
            "package q\nimport p.Item\nfun f() { class Item { val member=1; fun g(){val inner=1} }; val marker=1 }",
        ),
    ] {
        let mut fixture = TestDb::new();
        let (lib, _) = fixture.add_file_lang(library, language);
        let (file, _) = fixture.add_file_lang(user, language);
        fixture.seal_workspace();
        let offset = TextSize::of(&library[..library.find("Item").unwrap()]);
        let DefKind::Type(imported) = symbol_at(fixture.db(), lib, offset).unwrap() else {
            panic!("expected class");
        };
        for anchor in ["marker", "inner", "member"] {
            name_place(&fixture, file, user, anchor, |place| {
                assert!(
                    !place.names_type("Item", imported),
                    "{language:?}: {anchor}"
                );
                assert!(
                    !place.leaves_name_to("Item", "p.Item"),
                    "{language:?}: {anchor}"
                );
                assert!(!place.names_package("Item", true));
            });
        }
    }
}

#[test]
fn incompletely_typed_initializers_keep_only_preceding_declarations() {
    for (language, text) in [
        (
            Language::Java,
            "class A { void f(int p) { int first=1; int pending =  |",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int) { val first=1; val pending =  |",
        ),
        (
            Language::Java,
            "class A { void f(int p) { int first=1; int pending =  |; } }",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int) { val first=1; val pending =  | }",
        ),
    ] {
        check_scope(language, text, &["p", "first"], &["pending"]);
    }
}

#[test]
fn a_cursor_at_the_end_of_an_unclosed_lambda_keeps_its_last_local_binding() {
    check_scope(
        Language::Kotlin,
        "fun f(p: Int) { val first=1; val callback = { x: Int -> val inner=x;  |",
        &["p", "first", "x", "inner"],
        &["callback"],
    );
}

#[test]
fn incomplete_nested_constructs_keep_only_their_open_lexical_scopes() {
    for (language, text, visible, hidden) in [
        (
            Language::Java,
            "class A { void f(int p) { int before=1; for(int i=0;i<2;i++) { int inner=2; int pending = |",
            &["p", "before", "i", "inner"][..],
            &["pending"][..],
        ),
        (
            Language::Java,
            "class A { void f(int p) { int before=1; try {} catch(Exception failure) { int inner=2; int pending = |",
            &["p", "before", "failure", "inner"][..],
            &["pending"][..],
        ),
        (
            Language::Kotlin,
            "fun f(p: Int) { val before=1; val callback={ x: Int -> val inner=x; val pending = |",
            &["p", "before", "x", "inner"][..],
            &["callback", "pending"][..],
        ),
        (
            Language::Kotlin,
            "fun f(p: Int) { val before=1; for(i in 0..2) { val inner=2; val pending = |",
            &["p", "before", "i", "inner"][..],
            &["pending"][..],
        ),
    ] {
        check_scope(language, text, visible, hidden);
    }
}
