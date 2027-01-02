// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_test_mocks::TestDb;
use {
    vlie_ide_symbol_queries::document::SyntaxDocument,
    vlie_ide_symbol_queries::structure::selection_ranges,
};

fn java(text: &str) -> (TestDb, SyntaxDocument) {
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    (db, SyntaxDocument::File(file))
}

fn offset(text: &str, needle: &str) -> TextSize {
    TextSize::from(text.find(needle).unwrap() as u32)
}

/// REQ-9846: each range strictly contains the one before it.
#[test]
fn selection_ranges_grow_strictly() {
    let text = "  class A { void f() { int x = 1 + 2; } }\n";
    let (db, file) = java(text);
    let chains = selection_ranges(db.db(), &file, &[offset(text, "1 +")]);
    let chain = &chains[0];
    assert_eq!(&text[chain[0]], "1");
    for pair in chain.windows(2) {
        assert!(pair[1].contains_range(pair[0]) && pair[1] != pair[0]);
    }
    assert_eq!(&text[*chain.last().unwrap()], text);
}

/// BUG-0923: a position in a comment gets ranges that each contain it,
/// the comment first (REQ-9846).
#[test]
fn a_selection_in_a_comment_contains_the_position() {
    let text = "class A {\n  /** Runs it. */\n  void run() {}\n  // note\n  int x;\n}";
    let (db, file) = java(text);
    for needle in ["Runs", "note"] {
        let at = offset(text, needle);
        let chain = &selection_ranges(db.db(), &file, &[at])[0];
        assert!(text[chain[0]].contains(needle), "{needle}: {chain:?}");
        for pair in chain.windows(2) {
            assert!(pair[1].contains_range(pair[0]) && pair[1] != pair[0]);
        }
        assert!(chain.iter().all(|r| r.contains(at)), "{needle}: {chain:?}");
    }
}

/// REQ-9846: the outermost range keeps the file's own trivia.
#[test]
fn the_outermost_selection_keeps_file_trivia() {
    let text = "\n// head\nclass A {}\n\n";
    let (db, file) = java(text);
    let chain = &selection_ranges(db.db(), &file, &[offset(text, "A {")])[0];
    assert_eq!(&text[*chain.last().unwrap()], text);
}

/// REQ-9846: Kotlin ranges grow strictly from the token to the file.
#[test]
fn kotlin_selections_grow_strictly() {
    let text = "// head\nclass A {\n  fun f() { val x = listOf(1, 2).map { it + 1 } }\n}\n";
    let mut db = TestDb::new();
    let file = SyntaxDocument::File(db.add_file_at("A.kt", text, Language::Kotlin).0);
    let chain = &selection_ranges(db.db(), &file, &[offset(text, "+ 1")])[0];
    assert_eq!(&text[chain[0]], "+");
    assert!(chain.len() > 4, "{chain:?}");
    for pair in chain.windows(2) {
        assert!(pair[1].contains_range(pair[0]) && pair[1] != pair[0]);
    }
    assert!(chain.iter().any(|r| text[*r].starts_with("it + 1")));
    assert_eq!(&text[*chain.last().unwrap()], text);
}
