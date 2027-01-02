// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for cursor recovery across incomplete Java and Kotlin syntactic
//! constructs and incremental `set_file_text` edits.

use rowan::{TextRange, TextSize};
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{Completions, completion};
use vlie_salsa::TestDb;

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_cursor(language: Language, text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
}

#[test]
fn java_recovery_in_incomplete_control_flow_and_try_catch_blocks() {
    let cases = [
        "class A { void f(int seedVal) { if (seed|) ",
        "class A { void f(int seedVal) { while (seed|) ",
        "class A { void f(int seedVal) { switch (seed|) ",
        "class A { void f(int seedVal) { try { int x = seed| } catch (Exception e) {} } }",
        "class A { void f(int seedVal) { try {} catch (Exception e) { int x = seed| } } }",
        "class A { void f(int seedVal) { try {} finally { int x = seed| } } }",
        "class A { int seedVal; A() { int x = seed| } }",
        "class A { int seedVal; { int x = seed| } }",
    ];
    for text in cases {
        let found = at_cursor(Java, text);
        assert!(
            labels(&found).contains(&"seedVal"),
            "{text}: expected seedVal in {:?}",
            labels(&found)
        );
    }
}

#[test]
fn kotlin_recovery_in_incomplete_control_flow_when_and_try_catch_blocks() {
    let cases = [
        "fun f(seedVal: Int) { if (seed| ",
        "fun f(seedVal: Int) { while (seed| ",
        "fun f(seedVal: Int) { when (seed| ",
        "fun f(seedVal: Int) { when (seedVal) { 1 -> seed| } }",
        "fun f(seedVal: Int) { try { val x = seed| } catch (e: Exception) {} }",
        "fun f(seedVal: Int) { try {} catch (e: Exception) { val x = seed| } }",
        "fun f(seedVal: Int) { try {} finally { val x = seed| } }",
        "class A(val seedVal: Int) { init { val x = seed| } }",
    ];
    for text in cases {
        let found = at_cursor(Kotlin, text);
        assert!(
            labels(&found).contains(&"seedVal"),
            "{text}: expected seedVal in {:?}",
            labels(&found)
        );
    }
}

#[test]
fn java_and_kotlin_recovery_with_trailing_comma_in_call_arguments() {
    let java = "class Item {}\n\
        class Host {\n\
            void send(int a, Item b) {}\n\
            void f(int firstArg, Item secondArg) {\n\
                send(firstArg, sec|\n\
            }\n\
        }";
    let found_java = at_cursor(Java, java);
    assert_eq!(
        labels(&found_java).first(),
        Some(&"secondArg"),
        "{:?}",
        labels(&found_java)
    );

    let kotlin = "class Item\n\
        class Host {\n\
            fun send(a: Int, b: Item) {}\n\
            fun f(firstArg: Int, secondArg: Item) {\n\
                send(firstArg, sec|\n\
            }\n\
        }";
    let found_kt = at_cursor(Kotlin, kotlin);
    assert_eq!(
        labels(&found_kt).first(),
        Some(&"secondArg"),
        "{:?}",
        labels(&found_kt)
    );
}

#[test]
fn incremental_keystroke_edits_narrow_prefix_and_update_replace_range() {
    let mut db = TestDb::new();
    let base = "class Box {\n\
        int alphaOne;\n\
        int alphaTwo;\n\
        int betaOne;\n\
        void f() {\n\
            this.|\n\
        }\n\
    }";
    let dot_end = base.find('|').unwrap();
    let (file, _) = db.add_java(&base.replace('|', ""));
    db.seal_workspace();

    let steps: &[(&str, &[&str], &[&str])] = &[
        ("", &["alphaOne", "alphaTwo", "betaOne"], &[]),
        ("al", &["alphaOne", "alphaTwo"], &["betaOne"]),
        ("alpha", &["alphaOne", "alphaTwo"], &["betaOne"]),
        ("alphaOn", &["alphaOne"], &["alphaTwo", "betaOne"]),
        ("alphaOne", &["alphaOne"], &["alphaTwo", "betaOne"]),
        ("alpha", &["alphaOne", "alphaTwo"], &["betaOne"]),
    ];

    for &(typed, expected, excluded) in steps {
        let updated = base.replace('|', typed);
        db.set_file_text(file, &updated);
        let cursor = TextSize::from((dot_end + typed.len()) as u32);
        let found = completion(db.db(), file, cursor);
        assert_eq!(
            found.replace,
            TextRange::new(TextSize::from(dot_end as u32), cursor),
            "typed={typed:?}"
        );
        let names = labels(&found);
        for &want in expected {
            assert!(
                names.contains(&want),
                "typed={typed:?}: missing {want} in {names:?}"
            );
        }
        for &forbid in excluded {
            assert!(
                !names.contains(&forbid),
                "typed={typed:?}: unexpected {forbid} in {names:?}"
            );
        }
    }
}

#[test]
fn incremental_edit_opening_and_closing_comment_toggles_completions() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class A { int value; void f() { val } }");
    db.seal_workspace();

    let open_comment = "class A { int value; void f() { /* val";
    db.set_file_text(file, open_comment);
    let end_open = TextSize::from(open_comment.len() as u32);
    assert!(completion(db.db(), file, end_open).items.is_empty());

    let closed_comment = "class A { int value; void f() { /* ok */ val } }";
    db.set_file_text(file, closed_comment);
    let at_val = TextSize::from((closed_comment.find("val").unwrap() + 3) as u32);
    let found = completion(db.db(), file, at_val);
    assert!(labels(&found).contains(&"value"), "{:?}", labels(&found));
}

#[test]
fn incremental_edit_in_kotlin_string_template_toggles_code_vs_text() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin("class A { val metric = 1\n fun f() = \"\" }");
    db.seal_workspace();

    let inside_template = "class A { val metric = 1\n fun f() = \"val=${met}\" }";
    db.set_file_text(file, inside_template);
    let at_met = TextSize::from((inside_template.find("met").unwrap() + 3) as u32);
    let found_in = completion(db.db(), file, at_met);
    assert!(
        labels(&found_in).contains(&"metric"),
        "{:?}",
        labels(&found_in)
    );

    let after_template = "class A { val metric = 1\n fun f() = \"val=${metric} met\" }";
    db.set_file_text(file, after_template);
    let at_text = TextSize::from((after_template.rfind("met").unwrap() + 3) as u32);
    assert!(completion(db.db(), file, at_text).items.is_empty());
}

#[test]
fn java_and_kotlin_empty_file_and_whitespace_only_file_do_not_panic() {
    for language in [Java, Kotlin] {
        for text in ["", "   ", "\n\n"] {
            let mut db = TestDb::new();
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let found = completion(db.db(), file, TextSize::from(0));
            assert_eq!(found.replace, TextRange::empty(TextSize::from(0)));
        }
    }
}

#[test]
fn java_annotation_argument_value_completes_constants_and_classes() {
    let text = "enum Kind { FAST, SLOW }\n\
        @interface Config { Kind value(); }\n\
        @Config(Kind.|)\n\
        class Host {}";
    let found = at_cursor(Java, text);
    let names = labels(&found);
    assert!(names.contains(&"FAST"), "{names:?}");
    assert!(names.contains(&"SLOW"), "{names:?}");
}

#[test]
fn kotlin_annotation_on_function_property_and_parameter_completes_annotation_classes() {
    let decls = "annotation class Tracked\nclass PlainNotAnn\n";
    let cases = [
        "@Track|\nfun f() {}",
        "class A { @Track|\n val x = 1 }",
        "fun f(@Track| x: Int) {}",
    ];
    for case in cases {
        let text = format!("{decls}{case}");
        let found = at_cursor(Kotlin, &text);
        let names = labels(&found);
        assert!(names.contains(&"Tracked"), "{case}: {names:?}");
        assert!(!names.contains(&"PlainNotAnn"), "{case}: {names:?}");
    }
}
