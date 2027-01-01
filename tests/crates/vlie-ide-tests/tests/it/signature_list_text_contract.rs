// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_parse_queries::ParseMode;
use vlie_syntax_kind::SyntaxKind::PARAM_LIST;

use vlie_ide_change_signature::refactor_signature::list_text::{Item, replace_items};
use vlie_ide_parameter_edits::change_signature::{edits::Edits, list::List};

/// The list `old` with the items at `order`, and `int z` for each `None`.
fn relisted(old: &str, order: &[Option<usize>]) -> String {
    let source = format!("class A {{ void f({old}) {{}} }}");
    let parse =
        vlie_parse_queries::parse_text("A.java", &source, Language::Java, ParseMode::Full);
    assert!(parse.errors.is_empty(), "{source}");
    let node = parse
        .cst()
        .descendants()
        .find(|n| n.kind() == PARAM_LIST)
        .expect("a parameter list");
    let list = List::of(&node).expect("both parentheses");
    let items: Vec<Item> = order
        .iter()
        .map(|&old| Item {
            old,
            text: old.map_or("int z".to_owned(), |index| {
                source[list.item(index)].to_owned()
            }),
        })
        .collect();
    let mut edits = Edits::default();
    replace_items(&node, &source, &items, &mut edits).expect("both parentheses");
    edits.into_edits().remove(0).1
}

#[test]
fn items_keep_their_comments_and_the_list_its_lines() {
    let lines = "\n    int a, // first\n    /* pre */ int b // second\n";
    for (old, order, new) in [
        ("int a, int b", &[Some(1), Some(0)][..], "int b, int a"),
        ("int a, int b", &[Some(0)], "int a"),
        ("int a", &[], ""),
        ("", &[None], "int z"),
        ("/* none */", &[None], "/* none */ int z"),
        (
            "int a /* one */, int b",
            &[Some(1), Some(0)],
            "int b, int a /* one */",
        ),
        (
            lines,
            &[Some(1), Some(0)],
            "\n    /* pre */ int b, // second\n    int a // first\n",
        ),
        (
            lines,
            &[Some(0), Some(1), None],
            "\n    int a, // first\n    /* pre */ int b, // second\n    int z\n",
        ),
        (lines, &[Some(1)], "\n    /* pre */ int b // second\n"),
        ("int a, // first\n  int b", &[Some(0)], "int a // first\n"),
        (
            "int a // first\n  , int b",
            &[Some(0), Some(1)],
            "int a, // first\n int b",
        ),
        (
            "int a,int b",
            &[Some(1), Some(0), None],
            "int b,int a,int z",
        ),
    ] {
        assert_eq!(relisted(old, order), new, "{old:?} as {order:?}");
    }
}
