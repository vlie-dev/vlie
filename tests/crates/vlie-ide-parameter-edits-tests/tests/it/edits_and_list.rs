// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct unit tests for `change_signature::edits::Edits` and
//! `change_signature::list::List`, plus end-to-end layout tests for removal
//! and swapping.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_parameter_edits::change_signature::edits::Edits;
use vlie_ide_parameter_edits::change_signature::list::List;
use vlie_parse_queries::{ParseMode, SyntaxNode, parse_text};
use vlie_syntax_kind::SyntaxKind;

use crate::support::{LEFT, REMOVE, RIGHT, check};

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::from(start), TextSize::from(end))
}

fn apply_edits(source: &str, edits: Edits) -> String {
    let mut out = source.to_owned();
    let mut list = edits.into_edits();
    list.sort_by_key(|(r, _)| std::cmp::Reverse(r.start()));
    for (r, text) in list {
        let start = usize::from(r.start());
        let end = usize::from(r.end());
        out.replace_range(start..end, &text);
    }
    out
}

fn parse_list(source: &str, lang: Language, kind: SyntaxKind) -> (SyntaxNode, List) {
    let parse = parse_text("test", source, lang, ParseMode::Full);
    let root = parse.cst();
    let node = root
        .descendants()
        .find(|n| n.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?} in `{source}`"));
    let list = List::of(&node).unwrap_or_else(|| panic!("List::of returned None for `{source}`"));
    (node, list)
}

#[test]
fn edits_empty_returns_original_text_and_no_edits() {
    let edits = Edits::default();
    let source = "hello world";
    assert_eq!(edits.text(source, range(0, 11)), "hello world");
    assert_eq!(edits.text(source, range(6, 11)), "world");
    assert!(edits.into_edits().is_empty());
}

#[test]
fn edits_replace_orders_non_overlapping_ranges() {
    let mut edits = Edits::default();
    let source = "alpha beta gamma";
    edits.replace(range(11, 16), "GAMMA");
    edits.replace(range(0, 5), "ALPHA");
    assert_eq!(edits.text(source, range(0, 16)), "ALPHA beta GAMMA");
    let raw = edits.into_edits();
    assert_eq!(
        raw,
        vec![
            (range(0, 5), "ALPHA".to_owned()),
            (range(11, 16), "GAMMA".to_owned()),
        ]
    );
}

#[test]
fn edits_replace_supersedes_nested_replaces_and_inserts() {
    let mut edits = Edits::default();
    let source = "f(g(1, 2), h(3))";
    edits.replace(range(4, 5), "10");
    edits.insert(TextSize::from(7), "20 + ");
    assert_eq!(edits.text(source, range(2, 9)), "g(10, 20 + 2)");

    // Replacing `g(1, 2)` supersedes both inner edits.
    edits.replace(range(2, 9), "replacement");
    assert_eq!(edits.text(source, range(0, 16)), "f(replacement, h(3))");
    assert_eq!(
        edits.into_edits(),
        vec![(range(2, 9), "replacement".to_owned())]
    );
}

#[test]
fn edits_replace_keeps_adjacent_and_outside_edits() {
    let mut edits = Edits::default();
    let source = "aabbcc";
    edits.replace(range(0, 2), "AA");
    edits.replace(range(2, 4), "BB");
    edits.replace(range(4, 6), "CC");
    edits.replace(range(2, 4), "XX");
    assert_eq!(edits.text(source, range(0, 6)), "AAXXCC");
    assert_eq!(
        edits.into_edits(),
        vec![
            (range(0, 2), "AA".to_owned()),
            (range(2, 4), "XX".to_owned()),
            (range(4, 6), "CC".to_owned()),
        ]
    );
}

#[test]
fn edits_multiple_inserts_at_same_offset_preserve_order() {
    let mut edits = Edits::default();
    let source = "call()";
    edits.insert(TextSize::from(0), "first(); ");
    edits.insert(TextSize::from(0), "second(); ");
    edits.insert(TextSize::from(0), "third(); ");
    assert_eq!(
        edits.text(source, range(0, 6)),
        "first(); second(); third(); call()"
    );
    assert_eq!(
        edits.into_edits(),
        vec![(range(0, 0), "first(); second(); third(); ".to_owned())]
    );
}

#[test]
fn edits_text_ignores_edits_outside_queried_range() {
    let mut edits = Edits::default();
    let source = "one two three";
    edits.replace(range(0, 3), "ONE");
    edits.replace(range(8, 13), "THREE");
    assert_eq!(edits.text(source, range(4, 7)), "two");
    assert_eq!(edits.text(source, range(0, 7)), "ONE two");
    assert_eq!(edits.text(source, range(4, 13)), "two THREE");
}

#[test]
fn edits_swap_carries_inner_edits_along_with_swapped_ranges() {
    let mut edits = Edits::default();
    let source = "f(g(1, 2), h(3, 4))";
    // Inner edit inside `g(1, 2)` and inside `h(3, 4)`.
    edits.replace(range(4, 5), "X");
    edits.replace(range(13, 14), "Y");
    // Now swap `g(1, 2)` (2..9) and `h(3, 4)` (11..18).
    edits.swap(source, &[(range(2, 9), range(11, 18))]);
    assert_eq!(apply_edits(source, edits), "f(h(Y, 4), g(X, 2))");
}

#[test]
fn edits_swap_multiple_pairs_applies_each_pair() {
    let mut edits = Edits::default();
    let source = "a /*1*/, b /*2*/";
    edits.swap(
        source,
        &[(range(0, 1), range(9, 10)), (range(1, 7), range(10, 16))],
    );
    assert_eq!(apply_edits(source, edits), "b /*2*/, a /*1*/");
}

#[test]
fn list_of_returns_none_when_parentheses_are_missing() {
    let parse_no_close = parse_text(
        "t.java",
        "class A { void f(int a, int b { } }",
        Language::Java,
        ParseMode::Full,
    );
    let param_list = parse_no_close
        .cst()
        .descendants()
        .find(|n| n.kind() == SyntaxKind::PARAM_LIST)
        .unwrap();
    assert!(List::of(&param_list).is_none());

    let parse_not_list = parse_text("t.kt", "fun f() = 1", Language::Kotlin, ParseMode::Full);
    assert!(List::of(&parse_not_list.cst()).is_none());
}

#[test]
fn list_empty_and_single_and_trailing_comma_counts() {
    let (_, empty) = parse_list("fun f() {}", Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(empty.end(), empty.open);

    let (node_one, one) = parse_list(
        "fun f(a: Int) {}",
        Language::Kotlin,
        SyntaxKind::KT_PARAM_LIST,
    );
    assert!(!one.is_empty());
    assert_eq!(one.len(), 1);
    assert_eq!(
        &node_one.text().to_string()[usize::from(
            one.item(0).start() - node_one.text_range().start()
        )
            ..usize::from(one.item(0).end() - node_one.text_range().start())],
        "a: Int"
    );

    let (_, trailing) = parse_list(
        "fun f(a: Int, b: Int,) {}",
        Language::Kotlin,
        SyntaxKind::KT_PARAM_LIST,
    );
    assert_eq!(trailing.len(), 2);
}

#[test]
fn list_comment_after_open_paren_preserved_on_emptying() {
    let source = "fun f( // open note\n    a: Int\n) {}";
    let (_, list) = parse_list(source, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    assert_eq!(list.len(), 1);
    let mut edits = Edits::default();
    for r in list.removal(&(0..1)) {
        edits.replace(r, "");
    }
    assert_eq!(
        apply_edits(source, edits),
        "fun f( // open note\n    \n) {}"
    );
}

#[test]
fn list_comment_before_close_paren_shifts_close_and_stays_preserved() {
    let source = "fun f(a: Int /* keep */) {}";
    let (_, list) = parse_list(source, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    assert_eq!(list.len(), 1);
    // Block comment on same line as item belongs to item, so test a comment on next line before `)`.
    let multi = "fun f(\n    a: Int\n    /* keep */\n) {}";
    let (_, multi_list) = parse_list(multi, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    let mut edits = Edits::default();
    for r in multi_list.removal(&(0..1)) {
        edits.replace(r, "");
    }
    assert_eq!(apply_edits(multi, edits), "fun f(\n    /* keep */\n) {}");
}

#[test]
fn list_removal_multi_item_runs_at_start_middle_end_and_all() {
    let source = "fun g() { f(a, b, c, d) }";
    let (_, list) = parse_list(source, Language::Kotlin, SyntaxKind::KT_VALUE_ARG_LIST);
    assert_eq!(list.len(), 4);

    let apply_run = |run: std::ops::Range<usize>| {
        let mut edits = Edits::default();
        for r in list.removal(&run) {
            edits.replace(r, "");
        }
        apply_edits(source, edits)
    };

    assert_eq!(apply_run(0..2), "fun g() { f(c, d) }");
    assert_eq!(apply_run(1..3), "fun g() { f(a, d) }");
    assert_eq!(apply_run(2..4), "fun g() { f(a, b) }");
    assert_eq!(apply_run(0..4), "fun g() { f() }");
}

#[test]
fn list_removal_preserves_trailing_comma_and_previous_line_note() {
    let trailing = "fun f(\n    a: Int,\n    b: Int,\n) {}";
    let (_, list) = parse_list(trailing, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    let mut edits = Edits::default();
    for r in list.removal(&(1..2)) {
        edits.replace(r, "");
    }
    assert_eq!(apply_edits(trailing, edits), "fun f(\n    a: Int,\n) {}");

    let noted = "fun f(\n    a: Int, // first\n    b: Int\n) {}";
    let (_, noted_list) = parse_list(noted, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    let mut edits = Edits::default();
    for r in noted_list.removal(&(1..2)) {
        edits.replace(r, "");
    }
    assert_eq!(
        apply_edits(noted, edits),
        "fun f(\n    a: Int // first\n) {}"
    );
}

#[test]
fn list_swaps_moves_line_notes_when_both_items_end_lines() {
    let both = "fun f(\n    a: Int, // first\n    b: Int // second\n) {}";
    let (_, list) = parse_list(both, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    let mut edits = Edits::default();
    edits.swap(both, &list.swaps(0));
    assert_eq!(
        apply_edits(both, edits),
        "fun f(\n    b: Int, // second\n    a: Int // first\n) {}"
    );

    let one_side = "fun f(\n    a: Int, // first\n    b: Int\n) {}";
    let (_, one_list) = parse_list(one_side, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    let mut edits = Edits::default();
    edits.swap(one_side, &one_list.swaps(0));
    assert_eq!(
        apply_edits(one_side, edits),
        "fun f(\n    b: Int,\n    a: Int // first\n) {}"
    );

    let second_only = "fun f(\n    a: Int,\n    b: Int // second\n) {}";
    let (_, second_list) = parse_list(second_only, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    let mut edits = Edits::default();
    edits.swap(second_only, &second_list.swaps(0));
    assert_eq!(
        apply_edits(second_only, edits),
        "fun f(\n    b: Int, // second\n    a: Int\n) {}"
    );
}

#[test]
fn list_swaps_single_line_does_not_swap_notes() {
    let source = "fun f(a: Int, b: Int) {}";
    let (_, list) = parse_list(source, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    assert_eq!(list.swaps(0).len(), 1);
    let mut edits = Edits::default();
    edits.swap(source, &list.swaps(0));
    assert_eq!(apply_edits(source, edits), "fun f(b: Int, a: Int) {}");
}

#[test]
fn list_insert_at_and_append_on_empty_and_non_empty_lists() {
    let empty_src = "fun f() {}";
    let (_, empty_list) = parse_list(empty_src, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    let mut edits = Edits::default();
    empty_list.insert_at(&mut edits, 0, "a: Int = 1");
    assert_eq!(apply_edits(empty_src, edits), "fun f(a: Int = 1) {}");

    let pair_src = "fun f(a: Int, c: Int) {}";
    let (_, pair_list) = parse_list(pair_src, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);

    let mut edits_start = Edits::default();
    pair_list.insert_at(&mut edits_start, 0, "x: Int = 0");
    assert_eq!(
        apply_edits(pair_src, edits_start),
        "fun f(x: Int = 0, a: Int, c: Int) {}"
    );

    let mut edits_mid = Edits::default();
    pair_list.insert_at(&mut edits_mid, 1, "b: Int = 1");
    assert_eq!(
        apply_edits(pair_src, edits_mid),
        "fun f(a: Int, b: Int = 1, c: Int) {}"
    );

    let mut edits_end = Edits::default();
    pair_list.insert_at(&mut edits_end, 2, "d: Int = 2");
    assert_eq!(
        apply_edits(pair_src, edits_end),
        "fun f(a: Int, c: Int, d: Int = 2) {}"
    );

    let trailing_src = "fun f(a: Int,) {}";
    let (_, trailing_list) = parse_list(trailing_src, Language::Kotlin, SyntaxKind::KT_PARAM_LIST);
    let mut edits_trailing = Edits::default();
    trailing_list.append(&mut edits_trailing, "b: Int = 1");
    assert_eq!(
        apply_edits(trailing_src, edits_trailing),
        "fun f(a: Int, b: Int = 1,) {}"
    );
}

#[test]
fn remove_vararg_run_at_start_middle_and_end_of_kotlin_calls() {
    check(
        "a.kt",
        "fun f(vararg a: Int, b: Int): Int = b\nfun g() { f(1, 2, 3, b = 4) }",
        "vararg a",
        REMOVE,
        "fun f(b: Int): Int = b\nfun g() { f(b = 4) }",
    );
    check(
        "a.kt",
        "fun f(x: Int, vararg a: Int, b: Int): Int = x + b\nfun g() { f(0, 1, 2, b = 4) }",
        "vararg a",
        REMOVE,
        "fun f(x: Int, b: Int): Int = x + b\nfun g() { f(0, b = 4) }",
    );
    check(
        "a.kt",
        "fun f(x: Int, vararg a: Int): Int = x\nfun g() { f(0, 1, 2, 3) }",
        "vararg a",
        REMOVE,
        "fun f(x: Int): Int = x\nfun g() { f(0) }",
    );
}

#[test]
fn remove_vararg_only_parameter_empties_java_call() {
    check(
        "A.java",
        "class A {\n    void f(String... a) {}\n    void g() { f(\"x\", \"y\", \"z\"); f(); }\n}",
        "a)",
        REMOVE,
        "class A {\n    void f() {}\n    void g() { f(); f(); }\n}",
    );
}

#[test]
fn swap_multiline_parameters_with_line_note_on_one_side_only() {
    check(
        "a.kt",
        "fun f(\n    a: Int, // note on a\n    b: String\n): Int = a + b.length\nfun g() { f(\n    1, // arg a\n    \"x\"\n) }",
        "a: Int",
        RIGHT,
        "fun f(\n    b: String,\n    a: Int // note on a\n): Int = a + b.length\nfun g() { f(\n    \"x\",\n    1 // arg a\n) }",
    );
}

#[test]
fn swap_multiline_parameters_with_line_notes_on_both_sides() {
    check(
        "A.java",
        "class A {\n    int f(\n        int a, // first\n        String b // second\n    ) { return a + b.length(); }\n    void g() { f(\n        1, // one\n        \"x\" // two\n    ); }\n}",
        "a, ",
        RIGHT,
        "class A {\n    int f(\n        String b, // second\n        int a // first\n    ) { return a + b.length(); }\n    void g() { f(\n        \"x\", // two\n        1 // one\n    ); }\n}",
    );
}

#[test]
fn swap_left_preserves_block_comments_attached_to_items() {
    check(
        "A.java",
        "class A {\n    int f(/* first */ int a, /* second */ String b) { return a + b.length(); }\n    void g() { f(/* 1 */ 1, /* 2 */ \"x\"); }\n}",
        "b)",
        LEFT,
        "class A {\n    int f(/* second */ String b, /* first */ int a) { return a + b.length(); }\n    void g() { f(/* 2 */ \"x\", /* 1 */ 1); }\n}",
    );
}

#[test]
fn remove_parameter_with_comment_after_open_paren_keeps_comment() {
    check(
        "a.kt",
        "fun f( // params\n    a: Int\n) {}\nfun g() { f( // args\n    1\n) }",
        "a: Int",
        REMOVE,
        "fun f( // params\n    \n) {}\nfun g() { f( // args\n    \n) }",
    );
}

#[test]
fn remove_last_parameter_with_trailing_comma_keeps_trailing_comma_in_kotlin() {
    check(
        "a.kt",
        "fun f(\n    a: Int,\n    b: Int,\n): Int = a\nfun g() { f(\n    1,\n    2,\n) }",
        "b: Int",
        REMOVE,
        "fun f(\n    a: Int,\n): Int = a\nfun g() { f(\n    1,\n) }",
    );
}

#[test]
fn remove_middle_parameter_in_multiline_list_preserves_indentation_and_notes() {
    check(
        "A.java",
        "class A {\n    int f(\n        int a, // keep a\n        int b, // drop b\n        int c // keep c\n    ) { return a + c; }\n    void g() { f(\n        1, // arg a\n        2, // arg b\n        3 // arg c\n    ); }\n}",
        "b, ",
        REMOVE,
        "class A {\n    int f(\n        int a, // keep a\n        int c // keep c\n    ) { return a + c; }\n    void g() { f(\n        1, // arg a\n        3 // arg c\n    ); }\n}",
    );
}
