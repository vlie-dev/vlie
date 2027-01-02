// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_test_mocks::TestDb;
use {
    vlie_ide_symbol_queries::document::SyntaxDocument,
    vlie_ide_symbol_queries::structure::linked_label_ranges,
};

fn at(text: &str, needle: &str) -> usize {
    text.find(needle).unwrap()
}

use vlie_core::Language;

fn java(text: &str) -> (TestDb, SyntaxDocument) {
    let mut db = TestDb::new();
    let file = SyntaxDocument::File(db.add_java(text).0);
    (db, file)
}

fn kotlin(name: &str, text: &str) -> (TestDb, SyntaxDocument) {
    let mut db = TestDb::new();
    let language = if name.ends_with(".kts") {
        Language::KotlinScript
    } else {
        Language::Kotlin
    };
    let file = SyntaxDocument::File(db.add_file_at(name, text, language).0);
    (db, file)
}

/// The linked ranges at the first occurrence of `needle`, as the start
/// offsets of each.
fn linked(db: &TestDb, file: &SyntaxDocument, text: &str, needle: &str) -> Vec<usize> {
    linked_label_ranges(db.db(), file, TextSize::from(at(text, needle) as u32))
        .into_iter()
        .map(|r| usize::from(r.start()))
        .collect()
}

/// REQ-9851: a value named like the label is not a use of the label, and
/// sequential same-named Java labels stay apart.
#[test]
fn labels_ignore_same_named_values_and_separate_siblings() {
    let text = "fun f(x: Int) { x@ run { return@x x } }";
    let (db, file) = kotlin("A.kt", text);
    assert_eq!(
        linked(&db, &file, text, "x@"),
        [at(text, "x@"), at(text, "x x")]
    );
    let text = "class A { void f() { a: for (;;) { break a; } a: for (;;) { continue a; } } }";
    let (db, file) = java(text);
    assert_eq!(
        linked(&db, &file, text, "a:"),
        [at(text, "a:"), at(text, "a; }")]
    );
}

/// REQ-9851: `this@label` is a use of the labeled lambda, across the
/// functions between them; a class receiver is not.
#[test]
fn this_with_a_label_links_to_its_lambda() {
    let text = "fun f() { with(1) w@{ fun g() = this@w.toString()\nreturn@w } }";
    let (db, file) = kotlin("A.kt", text);
    let found = linked(&db, &file, text, "w@");
    assert_eq!(
        found,
        [at(text, "w@"), at(text, "w.toString"), at(text, "w }")]
    );
    assert_eq!(linked(&db, &file, text, "w.toString"), found);
    let text = "class C { fun f() = this@C }";
    let (db, file) = kotlin("A.kt", text);
    assert!(linked(&db, &file, text, "C }").is_empty());
}

/// REQ-9851: nested Kotlin labels of one name bind to the innermost.
#[test]
fn shadowed_kotlin_labels_bind_to_the_innermost() {
    let text = "fun f() { a@ while (true) { a@ while (true) { break@a }; break@a } }";
    let (db, file) = kotlin("A.kt", text);
    let inner = at(text, "a@ while (true) { break");
    let jump = at(text, "a }; break");
    assert_eq!(linked(&db, &file, text, "a }; break"), [inner, jump]);
    let outer = at(text, "a@");
    assert_eq!(linked(&db, &file, text, "a@"), [outer, at(text, "a } }")]);
}

/// REQ-9851: property accessors, anonymous functions and init blocks
/// are their own label scopes.
#[test]
fn kotlin_accessors_and_anonymous_functions_bind_their_own_jumps() {
    let text = "class A {\n  val p: Int get() { a@ while (true) { break@a }; return 1 }\n  fun f() = fun() { a@ while (true) { continue@a } }\n}";
    let (db, file) = kotlin("A.kt", text);
    for needle in ["a@ while (true) { break", "a@ while (true) { continue"] {
        let found = linked(&db, &file, text, needle);
        assert_eq!(found.len(), 2, "{needle}: {found:?}");
        assert_eq!(found[0], at(text, needle));
    }
}

/// REQ-9851: a Java compact constructor is a label scope.
#[test]
fn compact_constructors_bind_their_own_jumps() {
    let text = "record R(int x) { R { a: { if (x > 0) break a; } } }";
    let (db, file) = java(text);
    assert_eq!(
        linked(&db, &file, text, "a:"),
        [at(text, "a:"), at(text, "a; }")]
    );
}

/// REQ-9851: top-level script statements bind labels as those of a
/// function do.
#[test]
fn script_labels_bind_at_the_top_level() {
    let text = "a@ while (true) { break@a }\na@ for (i in 1..2) { continue@a }\nval a = 1\n";
    let (db, file) = kotlin("s.kts", text);
    let first = at(text, "a@");
    let jump = at(text, "a }\n");
    assert_eq!(linked(&db, &file, text, "a@"), [first, jump]);
    assert_eq!(linked(&db, &file, text, "a }\n"), [first, jump]);
    assert_eq!(
        linked(&db, &file, text, "a@ for"),
        [
            at(text, "a@ for"),
            at(text, "continue@a") + "continue@".len()
        ]
    );
    assert!(linked(&db, &file, text, "a = 1").is_empty());
}
