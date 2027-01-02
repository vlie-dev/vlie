// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `cursor.rs` and `cursor_token.rs`: `KotlinScript` cursor
//! parsing, `CursorSyntax` fallback `detached_prefix`, `SourceOffsets`
//! projection, `written_range` overlap rejection, escaped `CHAR_LITERAL`,
//! Kotlin `DOC_COMMENT`, Javadoc tag positions/filtering/ranking, and
//! `typed_prefix` backtick stripping.

use rowan::{TextRange, TextSize};
use vlie_core::Language::{self, Java, KotlinScript};
use vlie_ide_completion::completion::cursor::{CursorSyntax, MARKER, SourceOffsets, parse_cursor};
use vlie_ide_completion::completion::cursor_token::{CursorToken, cursor_token, typed_prefix};
use vlie_ide_completion::completion::expected::expected_from_cursor;
use vlie_ide_completion::completion::{CompletionKind, Completions, completion};
use vlie_ide_symbol_queries::access::Access;
use vlie_parse_queries::queries::{full_cst, lexed};
use vlie_salsa::AvailabilityLevel::FullyParsed;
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
fn kotlin_script_parse_cursor_inserts_marker_and_completes() {
    let text = "fun runScript() {\n    val scriptCounter = 42\n    val next = scriptC|\n}";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_file_lang(&cleaned, KotlinScript).0;
    db.seal_workspace();

    let parse = full_cst(db.db(), file);
    let tokens = lexed(db.db(), file);
    let (marker, offsets) =
        parse_cursor(&parse, &tokens, offset).expect("KotlinScript must parse cursor");
    assert!(marker.text().ends_with(MARKER));
    assert!(matches!(offsets, SourceOffsets::Inserted(_)));

    let found = completion(db.db(), file, offset);
    assert!(
        labels(&found).contains(&"scriptCounter"),
        "{:?}",
        labels(&found)
    );
}

#[test]
fn source_offsets_project_handles_original_inserted_and_truncated() {
    let r = |a: u32, b: u32| TextRange::new(TextSize::from(a), TextSize::from(b));

    assert_eq!(SourceOffsets::Original.project(r(3, 8)), Some(r(3, 8)));

    let inserted = SourceOffsets::Inserted(r(10, 25));
    assert_eq!(inserted.project(r(2, 10)), Some(r(2, 10)));
    assert_eq!(inserted.project(r(25, 30)), Some(r(10, 15)));
    assert_eq!(inserted.project(r(5, 30)), Some(r(5, 15)));
    assert_eq!(inserted.project(r(12, 20)), None);
    assert_eq!(inserted.project(r(5, 15)), None);
    assert_eq!(inserted.project(r(15, 30)), None);

    let truncated = SourceOffsets::Truncated(TextSize::from(20));
    assert_eq!(truncated.project(r(0, 20)), Some(r(0, 20)));
    assert_eq!(truncated.project(r(5, 21)), None);
    assert_eq!(truncated.project(r(21, 25)), None);
}

#[test]
fn cursor_syntax_fallback_detached_prefix_after_many_parse_errors() {
    // More than MAX_ERRORS_BEFORE_CURSOR (3) syntax errors before cursor
    // triggers the Truncated fallback, which sets detached_prefix when
    // replace is non-empty.
    let text = "class A {\n\
        void broken1( { }\n\
        void broken2( { }\n\
        void broken3( { }\n\
        void broken4( { }\n\
        int targetVal = 1;\n\
        void f() {\n\
            int x = tar|\n\
        }\n\
    }";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    db.seal_workspace();

    let parse = full_cst(db.db(), file);
    let tokens = lexed(db.db(), file);
    let (_marker, offsets) =
        parse_cursor(&parse, &tokens, offset).expect("fallback parse succeeds");
    assert!(
        matches!(offsets, SourceOffsets::Truncated(_)),
        "4+ syntax errors before cursor should trigger Truncated fallback"
    );

    let root = parse.cst();
    let (prefix, replace) = typed_prefix(&root, offset);
    assert_eq!(prefix, "tar");
    assert!(!replace.is_empty());
    let cursor = CursorSyntax::new(&root, &parse, &tokens, replace);
    let access = Access::at(db.db(), file, &root, replace.start());
    // Should not panic and should still resolve expected type from the variable declaration.
    let _expected = expected_from_cursor(&access, &cursor, replace.start());
    let found = completion(db.db(), file, offset);
    assert!(
        labels(&found).contains(&"targetVal"),
        "{:?}",
        labels(&found)
    );
}

#[test]
fn written_range_rejects_marker_overlap_on_assignment_lhs() {
    // When cursor is inside the LHS of an assignment, `written_range` sees
    // the inserted marker overlapping the target range and returns None.
    let text = "class A {\n\
        int count;\n\
        void f() {\n\
            cou| = 1;\n\
        }\n\
    }";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    db.seal_workspace();

    let parse = full_cst(db.db(), file);
    let root = parse.cst();
    let tokens = lexed(db.db(), file);
    let (_, replace) = typed_prefix(&root, offset);
    let cursor = CursorSyntax::new(&root, &parse, &tokens, replace);
    let access = Access::at(db.db(), file, &root, replace.start());
    assert!(
        expected_from_cursor(&access, &cursor, replace.start()).is_none(),
        "assignment LHS must not produce an expected type"
    );
}

#[test]
fn char_literal_escaped_quotes_open_vs_closed() {
    let cases = [
        ("'\\''|", false),
        ("'\\\\'|", false),
        ("'\\'|", true),
        ("'a'|", false),
        ("'a|", true),
        ("'\\n'|", false),
        ("'\\\\\\'|", true),
    ];
    for (literal, open) in cases {
        let rest = if open { "" } else { ";\n }\n}" };
        let text = format!("class A {{ int count; void f() {{ char c = {literal}{rest}");
        let offset = TextSize::of(&text[..text.find('|').unwrap()]);
        let cleaned = text.replacen('|', "", 1);
        let mut db = TestDb::new();
        let file = db.add_java(&cleaned).0;
        db.seal_workspace();
        let parse = full_cst(db.db(), file);
        let root = parse.cst();
        let tokens = lexed(db.db(), file);
        let kind = cursor_token(&root, offset, &tokens);
        assert_eq!(
            matches!(kind, CursorToken::Text),
            open,
            "literal={literal}: expected open={open}"
        );
        let found = completion(db.db(), file, offset);
        assert_eq!(
            found.items.is_empty(),
            open,
            "literal={literal}: {:?}",
            labels(&found)
        );
    }
}

#[test]
fn string_literal_and_text_block_open_vs_closed_at_cursor() {
    for (expr, open) in [
        ("\"hello\"|", false),
        ("\"hello|", true),
        ("\"\"\"\nhello\n\"\"\"|", false),
        ("\"\"\"\nhello|", true),
    ] {
        let rest = if open { "" } else { ";\n }\n}" };
        let text = format!("class A {{ int count; void f() {{ String s = {expr}{rest}");
        let found = at_cursor(Java, &text);
        assert_eq!(
            found.items.is_empty(),
            open,
            "expr={expr}: {:?}",
            labels(&found)
        );
    }
}

#[test]
fn kotlin_doc_comment_is_text_and_offers_no_javadoc_tags() {
    for text in [
        "/** @| */\nclass A",
        "/** @par| */\nclass A",
        "/**\n * @ret|\n */\nclass A",
        "/** {@lin|} */\nclass A",
    ] {
        let offset = TextSize::of(&text[..text.find('|').unwrap()]);
        let cleaned = text.replacen('|', "", 1);
        let mut db = TestDb::new();
        let file = db.add_kotlin(&cleaned).0;
        db.seal_workspace();
        let parse = full_cst(db.db(), file);
        let root = parse.cst();
        let tokens = lexed(db.db(), file);
        assert!(
            matches!(cursor_token(&root, offset, &tokens), CursorToken::Text),
            "{text}: Kotlin doc comment must be CursorToken::Text"
        );
        let found = completion(db.db(), file, offset);
        assert!(found.items.is_empty(), "{text}: {:?}", labels(&found));
    }
}

#[test]
fn java_doc_tag_single_line_and_multiline_block_tags() {
    for (text, expected) in [
        ("/** @| */\nclass A {}", "param"),
        ("/** @par| */\nclass A {}", "param"),
        ("/**   @ret| */\nclass A {}", "return"),
        ("/**\n * @thr|\n */\nclass A {}", "throws"),
        ("/**\n *   @dep|\n */\nclass A {}", "deprecated"),
        ("/**\n *@sin|\n */\nclass A {}", "since"),
    ] {
        let found = at_cursor(Java, text);
        let names = labels(&found);
        assert!(
            names.contains(&expected),
            "{text}: expected {expected} in {names:?}"
        );
        assert!(
            found
                .items
                .iter()
                .all(|i| i.kind == CompletionKind::Keyword),
            "{text}: all doc tags must have Keyword kind"
        );
    }
}

#[test]
fn java_doc_tag_inline_tags_and_filtering_ranking() {
    let all_inline = at_cursor(Java, "/** {@|} */\nclass A {}");
    let names = labels(&all_inline);
    assert!(names.contains(&"code"), "{names:?}");
    assert!(names.contains(&"link"), "{names:?}");
    assert!(names.contains(&"linkplain"), "{names:?}");
    assert!(names.contains(&"inheritDoc"), "{names:?}");
    assert!(names.contains(&"systemProperty"), "{names:?}");
    assert!(
        !names.contains(&"param"),
        "block-only tag @param must not appear in inline tag: {names:?}"
    );

    // Exact match ranks above prefix match.
    let link = at_cursor(Java, "/** {@link|} */\nclass A {}");
    assert_eq!(labels(&link), ["link", "linkplain"]);

    // CamelCase matching works on inline tags and ranks camelCase ahead of subsequence matches.
    let camel = at_cursor(Java, "/** {@iD|} */\nclass A {}");
    assert_eq!(
        labels(&camel).first(),
        Some(&"inheritDoc"),
        "{:?}",
        labels(&camel)
    );

    let sys = at_cursor(Java, "/** {@sP|} */\nclass A {}");
    assert_eq!(
        labels(&sys).first(),
        Some(&"systemProperty"),
        "{:?}",
        labels(&sys)
    );

    // Block tag camelCase and prefix ranking.
    let serial = at_cursor(Java, "/**\n * @serial|\n */\nclass A {}");
    assert_eq!(labels(&serial), ["serial", "serialData", "serialField"]);
}

#[test]
fn java_doc_tag_rejects_mid_line_and_non_ascii_or_digit_tags() {
    let rejected = [
        "/** text @| */\nclass A {}",
        "/** text @par| */\nclass A {}",
        "/**\n * description @param|\n */\nclass A {}",
        "/** @über| */\nclass A {}",
        "/** @param1| */\nclass A {}",
        "/** @a_b| */\nclass A {}",
        "/** {@code1|} */\nclass A {}",
    ];
    for text in rejected {
        let offset = TextSize::of(&text[..text.find('|').unwrap()]);
        let cleaned = text.replacen('|', "", 1);
        let mut db = TestDb::new();
        let file = db.add_java(&cleaned).0;
        db.seal_workspace();
        let parse = full_cst(db.db(), file);
        let root = parse.cst();
        let tokens = lexed(db.db(), file);
        assert!(
            matches!(cursor_token(&root, offset, &tokens), CursorToken::Text),
            "{text}: must be rejected as CursorToken::Text"
        );
        let found = completion(db.db(), file, offset);
        assert!(found.items.is_empty(), "{text}: {:?}", labels(&found));
    }
}

#[test]
fn java_doc_tag_available_at_fully_parsed_as_incomplete() {
    let text = "/** @par| */\nclass A {}";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::at_availability(FullyParsed);
    let file = db.add_java(&cleaned).0;
    db.seal_workspace();
    let found = completion(db.db(), file, offset);
    assert!(found.incomplete);
    assert_eq!(labels(&found), ["param"]);
}

#[test]
fn typed_prefix_strips_leading_backtick_and_handles_word_tokens() {
    let kt = "fun f() { val x = `foo` }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(kt).0;
    db.seal_workspace();
    let root = full_cst(db.db(), file).cst();
    let at = TextSize::of(&kt[..kt.find("`foo`").unwrap() + 4]);
    let (prefix, range) = typed_prefix(&root, at);
    assert_eq!(prefix, "foo");
    assert_eq!(
        &kt[usize::from(range.start())..usize::from(range.end())],
        "`foo"
    );

    // Keywords and boolean/null literals are word tokens.
    let java = "class A { void f() { return true; } }";
    let jfile = db.add_java(java).0;
    let jroot = full_cst(db.db(), jfile).cst();
    let ret_end = TextSize::of(&java[..java.find("return").unwrap() + 6]);
    let (ret_prefix, _) = typed_prefix(&jroot, ret_end);
    assert_eq!(ret_prefix, "return");

    let true_end = TextSize::of(&java[..java.find("true").unwrap() + 4]);
    let (true_prefix, _) = typed_prefix(&jroot, true_end);
    assert_eq!(true_prefix, "true");

    // Non-word token (punctuation / whitespace) returns empty prefix and empty range.
    let brace_end = TextSize::of(&java[..java.find('{').unwrap() + 1]);
    let (empty_prefix, empty_range) = typed_prefix(&jroot, brace_end);
    assert!(empty_prefix.is_empty());
    assert_eq!(empty_range, TextRange::empty(brace_end));
}
