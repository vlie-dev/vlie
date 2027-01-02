// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exhaustive unit tests for `cursor_token.rs`: all 16 Javadoc block tags,
//! all 12 Javadoc inline tags, CRLF line endings, `replace` range precision,
//! `CursorToken` classification for comments/literals/templates, and
//! `typed_prefix` edge cases.

use rowan::{TextRange, TextSize};
use vlie_core::Language::{Java, Kotlin};
use vlie_ide_completion::completion::cursor_token::{CursorToken, cursor_token, typed_prefix};
use vlie_ide_completion::completion::{CompletionKind, Completions, completion};
use vlie_parse_queries::queries::{full_cst, lexed};
use vlie_salsa::TestDb;

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_cursor(text: &str) -> (String, TextSize, Completions) {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    db.seal_workspace();
    let found = completion(db.db(), file, offset);
    (cleaned, offset, found)
}

#[test]
fn javadoc_block_tags_contain_all_sixteen_jdk_tags_in_sorted_order() {
    let expected = [
        "author",
        "deprecated",
        "exception",
        "hidden",
        "param",
        "provides",
        "return",
        "see",
        "serial",
        "serialData",
        "serialField",
        "since",
        "spec",
        "throws",
        "uses",
        "version",
    ];
    let (_, offset, found) = at_cursor("/**\n * @|\n */\nclass A {}");
    assert_eq!(labels(&found), expected);
    assert_eq!(found.replace, TextRange::empty(offset));
    assert!(!found.incomplete);
    assert!(
        found
            .items
            .iter()
            .all(|i| i.kind == CompletionKind::Keyword)
    );
}

#[test]
fn javadoc_inline_tags_contain_all_twelve_jdk_tags_in_sorted_order() {
    let expected = [
        "code",
        "docRoot",
        "index",
        "inheritDoc",
        "link",
        "linkplain",
        "literal",
        "return",
        "snippet",
        "summary",
        "systemProperty",
        "value",
    ];
    let (_, offset, found) = at_cursor("/**\n * See {@|}.\n */\nclass A {}");
    assert_eq!(labels(&found), expected);
    assert_eq!(found.replace, TextRange::empty(offset));
    assert!(!found.incomplete);
}

#[test]
fn javadoc_block_tag_handles_crlf_line_endings_and_multiple_leading_stars() {
    let crlf = "/**\r\n * @retu|\r\n */\r\nclass A {}";
    let (cleaned, offset, found) = at_cursor(crlf);
    assert_eq!(labels(&found), ["return"]);
    assert_eq!(
        &cleaned[usize::from(found.replace.start())..usize::from(found.replace.end())],
        "retu"
    );
    assert_eq!(found.replace.end(), offset);

    let multi_star = "/**\n ***   @ver|\n */\nclass A {}";
    let (_, _, found_star) = at_cursor(multi_star);
    assert_eq!(labels(&found_star), ["version"]);
}

#[test]
fn javadoc_inline_tag_replaces_only_typed_prefix_after_at_sign() {
    let text = "/** Uses {@linkp|} here. */\nclass A {}";
    let (cleaned, offset, found) = at_cursor(text);
    assert_eq!(labels(&found), ["linkplain"]);
    assert_eq!(
        &cleaned[usize::from(found.replace.start())..usize::from(found.replace.end())],
        "linkp"
    );
    assert_eq!(found.replace.end(), offset);
}

#[test]
fn javadoc_block_tag_with_no_matching_prefix_returns_empty_list() {
    let (_, _, found) = at_cursor("/** @zzz| */\nclass A {}");
    assert!(found.items.is_empty());
    assert!(!found.incomplete);
}

#[test]
fn cursor_token_classifies_line_comment_open_at_eof_and_code_after_newline() {
    let eof_comment = "class A { int count; void f() { // comment";
    let mut db = TestDb::new();
    let file = db.add_java(eof_comment).0;
    db.seal_workspace();
    let parse = full_cst(db.db(), file);
    let root = parse.cst();
    let tokens = lexed(db.db(), file);
    let end = TextSize::from(eof_comment.len() as u32);
    assert!(matches!(
        cursor_token(&root, end, &tokens),
        CursorToken::Text
    ));

    let after_newline = "class A { int count; void f() { // comment\ncou } }";
    db.set_file_text(file, after_newline);
    let parse2 = full_cst(db.db(), file);
    let root2 = parse2.cst();
    let tokens2 = lexed(db.db(), file);
    let at_cou = TextSize::from((after_newline.find("cou").unwrap() + 3) as u32);
    assert!(matches!(
        cursor_token(&root2, at_cou, &tokens2),
        CursorToken::Code
    ));
}

#[test]
fn cursor_token_classifies_kotlin_triple_quoted_strings_and_templates() {
    let cases = [
        ("val x = \"\"\"hello |\"\"\"", true),
        ("val x = \"\"\"hello ${count}|\"\"\"", true),
        ("val x = \"\"\"hello ${cou|}\"\"\"", false),
        ("val x = \"\"\"hello\"\"\"|", false),
    ];
    for (expr, is_text) in cases {
        let text = format!("class A {{ val count = 1\n fun f() {{ {expr} }} }}");
        let offset = TextSize::of(&text[..text.find('|').unwrap()]);
        let cleaned = text.replacen('|', "", 1);
        let mut db = TestDb::new();
        let file = db.add_file_lang(&cleaned, Kotlin).0;
        db.seal_workspace();
        let parse = full_cst(db.db(), file);
        let root = parse.cst();
        let tokens = lexed(db.db(), file);
        let tok = cursor_token(&root, offset, &tokens);
        assert_eq!(
            matches!(tok, CursorToken::Text),
            is_text,
            "{expr}: expected is_text={is_text}"
        );
    }
}

#[test]
fn typed_prefix_handles_null_false_and_cursor_inside_identifier() {
    let java = "class A { void f() { Object a = null; boolean b = false; int alphaBeta = 0; } }";
    let mut db = TestDb::new();
    let file = db.add_file_lang(java, Java).0;
    db.seal_workspace();
    let root = full_cst(db.db(), file).cst();

    let null_end = TextSize::from((java.find("null").unwrap() + 4) as u32);
    assert_eq!(typed_prefix(&root, null_end).0, "null");

    let false_end = TextSize::from((java.find("false").unwrap() + 5) as u32);
    assert_eq!(typed_prefix(&root, false_end).0, "false");

    // Cursor mid-identifier returns only the prefix before cursor.
    let mid_ident = TextSize::from((java.find("alphaBeta").unwrap() + 5) as u32);
    let (prefix, range) = typed_prefix(&root, mid_ident);
    assert_eq!(prefix, "alpha");
    assert_eq!(range.len(), TextSize::from(5));
}
