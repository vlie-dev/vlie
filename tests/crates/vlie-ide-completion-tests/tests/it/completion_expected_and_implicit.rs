// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `expected.rs` and `implicit.rs`: `throw` expected type,
//! `return` inside lambdas/anonymous functions/getters/setters, assignment
//! LHS/RHS `expression_type` for `Local`/`Captured`/`Member`, classpath
//! `type_name_match`, library enum `score_member`, nested lambda capture
//! chains, and `@DslMarker` hiding enclosing classes and outer lambdas.

use std::sync::atomic::{AtomicU64, Ordering};

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, Completions, completion};
use vlie_ide_tests::library_jar::{class_file, jar_of};
use vlie_salsa::{ClasspathInput, TestDb};

static JAR_SEQ: AtomicU64 = AtomicU64::new(0);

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

fn first_label(found: &Completions) -> &str {
    found
        .items
        .first()
        .map(|i| i.label.as_str())
        .unwrap_or_else(|| panic!("expected at least one completion item"))
}

fn item_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| panic!("expected {label:?} in {:?}", labels(found)))
}

fn unique_jar_path(tag: &str) -> std::path::PathBuf {
    let id = JAR_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "vlie-completion-expected-{tag}-{}-{id}.jar",
        std::process::id()
    ))
}

fn enum_class_bytes(binary: &str, constants: &[&str]) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let descriptor = format!("L{binary};");
    let mut pool = vec![
        utf8(binary),
        vec![7, 0, 1],
        utf8("java/lang/Enum"),
        vec![7, 0, 3],
        utf8(&descriptor),
    ];
    for constant in constants {
        pool.push(utf8(constant));
    }
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
    out.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in &pool {
        out.extend(entry);
    }
    // ACC_PUBLIC | ACC_FINAL | ACC_SUPER | ACC_ENUM
    out.extend(0x4031u16.to_be_bytes());
    out.extend([0, 2, 0, 4, 0, 0]);
    out.extend((constants.len() as u16).to_be_bytes());
    for i in 0..constants.len() {
        let name_idx = (6 + i) as u16;
        // ACC_PUBLIC | ACC_STATIC | ACC_FINAL | ACC_ENUM
        out.extend(0x4019u16.to_be_bytes());
        out.extend(name_idx.to_be_bytes());
        out.extend(5u16.to_be_bytes());
        out.extend([0, 0]);
    }
    // methods_count = 0, attributes_count = 0
    out.extend([0, 0, 0, 0]);
    out
}

#[test]
fn java_throw_statement_expects_throwable() {
    let throwable = "package java.lang;\npublic class Throwable {}\npublic class RuntimeException extends Throwable {}";
    let text = "class A {\n\
        void f(int valA, RuntimeException valB) {\n\
            throw val|\n\
        }\n\
    }";
    let found = at_cursor(Java, &[(Java, throwable)], text);
    assert_eq!(first_label(&found), "valB", "{:?}", labels(&found));
    assert!(
        item_named(&found, "valB").score > item_named(&found, "valA").score,
        "Throwable subtype must outscore int at throw position"
    );
}

#[test]
fn kotlin_throw_expression_expects_throwable() {
    let throwable = "package kotlin\nopen class Throwable\nclass AppError : Throwable()";
    let text = "fun f(valA: Int, valB: AppError) {\n\
        throw val|\n\
    }";
    let found = at_cursor(Kotlin, &[(Kotlin, throwable)], text);
    assert_eq!(first_label(&found), "valB", "{:?}", labels(&found));
}

#[test]
fn return_inside_java_lambda_does_not_expect_enclosing_method_return_type() {
    let text = "class Token {}\n\
        interface Fn { void run(); }\n\
        class A {\n\
            Token f(int valA, Token valB) {\n\
                Fn r = () -> { return val|; };\n\
                return valB;\n\
            }\n\
        }";
    let found = at_cursor(Java, &[], text);
    // Alphabetical tie-break puts valA before valB when neither gets expected-type bonus.
    assert_eq!(first_label(&found), "valA", "{:?}", labels(&found));
    assert_eq!(
        item_named(&found, "valA").score,
        item_named(&found, "valB").score
    );
}

#[test]
fn return_inside_kotlin_anonymous_fun_getter_setter_does_not_inherit_outer_return_type() {
    let cases = [
        "class Token\n\
         fun f(valA: Int, valB: Token): Token {\n\
             val fn = fun() { return val| }\n\
             return valB\n\
         }",
        "class Token\n\
         class Host(val valA: Int, val valB: Token) {\n\
             val prop: Int\n\
                 get() { return val| }\n\
         }",
        "class Token\n\
         class Host(val valA: Int, val valB: Token) {\n\
             var prop: Token = valB\n\
                 set(v) { return val| }\n\
         }",
    ];
    for text in cases {
        let found = at_cursor(Kotlin, &[], text);
        assert_eq!(
            item_named(&found, "valA").score,
            item_named(&found, "valB").score,
            "{text}: return inside anonymous fun / getter / setter must not boost outer type"
        );
    }
}

#[test]
fn assignment_lhs_does_not_boost_expected_type_while_rhs_does() {
    let java_lhs = "class Token {}\n\
        class A {\n\
            int valA;\n\
            Token valB;\n\
            void f() {\n\
                val| = new Token();\n\
            }\n\
        }";
    let found_lhs = at_cursor(Java, &[], java_lhs);
    assert_eq!(
        item_named(&found_lhs, "valA").score,
        item_named(&found_lhs, "valB").score
    );

    let java_rhs = "class Token {}\n\
        class A {\n\
            Token target;\n\
            void f(int valA, Token valB) {\n\
                target = val|;\n\
            }\n\
        }";
    let found_rhs = at_cursor(Java, &[], java_rhs);
    assert_eq!(first_label(&found_rhs), "valB", "{:?}", labels(&found_rhs));
}

#[test]
fn expression_type_resolves_captured_and_member_targets_in_assignments() {
    // Captured variable from outer Kotlin function assigned inside nested lambda.
    let kotlin_captured = "class Token\n\
        fun f(valA: Int, valB: Token) {\n\
            var slot: Token = valB\n\
            val block = {\n\
                slot = val|\n\
            }\n\
        }";
    let found_captured = at_cursor(Kotlin, &[], kotlin_captured);
    assert_eq!(
        first_label(&found_captured),
        "valB",
        "captured assignment target must rank matching type first: {:?}",
        labels(&found_captured)
    );

    // Member property of enclosing Kotlin class assigned inside method.
    let kotlin_member = "class Token\n\
        class Host {\n\
            var fieldSlot: Token = Token()\n\
            fun f(valA: Int, valB: Token) {\n\
                fieldSlot = val|\n\
            }\n\
        }";
    let found_member = at_cursor(Kotlin, &[], kotlin_member);
    assert_eq!(
        first_label(&found_member),
        "valB",
        "member assignment target must rank matching type first: {:?}",
        labels(&found_member)
    );

    // Member field of enclosing Java class assigned inside method.
    let java_member = "class Token {}\n\
        class Host {\n\
            Token fieldSlot;\n\
            void f(int valA, Token valB) {\n\
                fieldSlot = val|;\n\
            }\n\
        }";
    let found_java_member = at_cursor(Java, &[], java_member);
    assert_eq!(
        first_label(&found_java_member),
        "valB",
        "{:?}",
        labels(&found_java_member)
    );
}

#[test]
fn type_name_match_boosts_expected_classpath_type_in_new_position() {
    let jar_path = unique_jar_path("type-name-match");
    let alpha = class_file("lib/AlphaItem", 61);
    let beta = class_file("lib/BetaItem", 61);
    let entry = jar_of(
        jar_path.clone(),
        &[
            ("lib/AlphaItem.class", &alpha),
            ("lib/BetaItem.class", &beta),
        ],
    );
    let text = "package app;\n\
        import lib.AlphaItem;\n\
        import lib.BetaItem;\n\
        class Host {\n\
            void f() {\n\
                BetaItem x = new |;\n\
            }\n\
        }";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    let classpath = ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let found = completion(db.db(), file, offset);
    let alpha_score = item_named(&found, "AlphaItem").score;
    let beta_score = item_named(&found, "BetaItem").score;
    assert!(
        beta_score >= alpha_score + 100,
        "expected classpath type BetaItem ({beta_score}) must outrank AlphaItem ({alpha_score})"
    );
    drop(db);
    let _ = std::fs::remove_file(&jar_path);
}

#[test]
fn score_member_boosts_library_enum_constants_matching_expected_type() {
    let jar_path = unique_jar_path("enum-const");
    let color = enum_class_bytes("lib/Color", &["RED", "BLUE"]);
    let entry = jar_of(jar_path.clone(), &[("lib/Color.class", &color)]);
    let text = "package app;\n\
        import lib.Color;\n\
        class Host {\n\
            void f() {\n\
                Color c = Color.|;\n\
            }\n\
        }";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    let classpath = ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let found = completion(db.db(), file, offset);
    let red = item_named(&found, "RED");
    let blue = item_named(&found, "BLUE");
    assert!(
        red.score >= 140 && blue.score >= 140,
        "library enum constants must receive +100 expected type bonus: RED={}, BLUE={}",
        red.score,
        blue.score
    );
    drop(db);
    let _ = std::fs::remove_file(&jar_path);
}

#[test]
fn score_untyped_boosts_inferred_kotlin_expression_body_member() {
    let text = "class Token\n\
        class Host {\n\
            fun alpha() = 1\n\
            fun beta() = Token()\n\
            fun blockVoid() {}\n\
            fun f() {\n\
                val x: Token = this.|\n\
            }\n\
        }";
    let found = at_cursor(Kotlin, &[], text);
    assert_eq!(first_label(&found), "beta", "{:?}", labels(&found));
    assert!(
        item_named(&found, "beta").score > item_named(&found, "alpha").score,
        "expression-body function returning Token must outscore Int one"
    );
    assert!(
        item_named(&found, "beta").score > item_named(&found, "blockVoid").score,
        "block-body function without return type must not get Token bonus"
    );
}

#[test]
fn implicit_lambda_receiver_survives_nested_local_class_object_and_function() {
    let text = "class Builder {\n\
            fun addTag() {}\n\
            val tagCount: Int = 0\n\
        }\n\
        fun build(block: Builder.() -> Unit) {}\n\
        fun run() {\n\
            build {\n\
                fun localHelper() {\n\
                    addT|\n\
                }\n\
            }\n\
        }";
    let found_fun = at_cursor(Kotlin, &[], text);
    assert!(
        labels(&found_fun).contains(&"addTag"),
        "outer lambda receiver must be visible inside local function: {:?}",
        labels(&found_fun)
    );

    let text_local_class = "class Builder {\n\
            fun addTag() {}\n\
        }\n\
        fun build(block: Builder.() -> Unit) {}\n\
        fun run() {\n\
            build {\n\
                class Inner {\n\
                    fun work() {\n\
                        addT|\n\
                    }\n\
                }\n\
            }\n\
        }";
    let found_class = at_cursor(Kotlin, &[], text_local_class);
    assert!(
        labels(&found_class).contains(&"addTag"),
        "outer lambda receiver must be visible inside local class: {:?}",
        labels(&found_class)
    );

    let text_anon_object = "class Builder {\n\
            fun addTag() {}\n\
        }\n\
        fun build(block: Builder.() -> Unit) {}\n\
        fun run() {\n\
            build {\n\
                val obj = object {\n\
                    fun work() {\n\
                        addT|\n\
                    }\n\
                }\n\
            }\n\
        }";
    let found_obj = at_cursor(Kotlin, &[], text_anon_object);
    assert!(
        labels(&found_obj).contains(&"addTag"),
        "outer lambda receiver must be visible inside anonymous object: {:?}",
        labels(&found_obj)
    );
}

#[test]
fn dsl_marker_hides_outer_enclosing_class_members_not_just_outer_lambda() {
    let dsl_marker = "package kotlin\nannotation class DslMarker";
    let text = "@DslMarker\n\
        annotation class HtmlDsl\n\
        @HtmlDsl\n\
        class InnerTag {\n\
            fun innerAction() {}\n\
        }\n\
        fun inner(block: InnerTag.() -> Unit) {}\n\
        @HtmlDsl\n\
        class OuterPage {\n\
            fun outerPageAction() {}\n\
            fun render() {\n\
                inner {\n\
                    |\n\
                }\n\
            }\n\
        }";
    let found = at_cursor(Kotlin, &[(Kotlin, dsl_marker)], text);
    let names = labels(&found);
    assert!(names.contains(&"innerAction"), "{names:?}");
    assert!(
        !names.contains(&"outerPageAction"),
        "@DslMarker on inner lambda receiver must hide outer enclosing class members: {names:?}"
    );
}

#[test]
fn distinct_dsl_markers_do_not_hide_each_other() {
    let dsl_marker = "package kotlin\nannotation class DslMarker";
    let text = "@DslMarker annotation class FirstDsl\n\
        @DslMarker annotation class SecondDsl\n\
        @FirstDsl class OuterScope { fun outerOnly() {} }\n\
        @SecondDsl class InnerScope { fun innerOnly() {} }\n\
        fun outer(block: OuterScope.() -> Unit) {}\n\
        fun inner(block: InnerScope.() -> Unit) {}\n\
        fun run() {\n\
            outer {\n\
                inner {\n\
                    |\n\
                }\n\
            }\n\
        }";
    let found = at_cursor(Kotlin, &[(Kotlin, dsl_marker)], text);
    let names = labels(&found);
    assert!(names.contains(&"innerOnly"), "{names:?}");
    assert!(
        names.contains(&"outerOnly"),
        "different @DslMarker annotations must not hide each other: {names:?}"
    );
}

#[test]
fn nullable_lambda_receiver_does_not_expose_bare_members() {
    let text = "class Box { fun openBox() {} }\n\
        fun withMaybe(block: Box?.() -> Unit) {}\n\
        fun run() {\n\
            withMaybe {\n\
                openB|\n\
            }\n\
        }";
    let found = at_cursor(Kotlin, &[], text);
    assert!(
        !labels(&found).contains(&"openBox"),
        "nullable lambda receiver must not expose bare members: {:?}",
        labels(&found)
    );
}
