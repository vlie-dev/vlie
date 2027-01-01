// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration regressions for [`vlie_parse_queries::token_cache::TokenCache`].

use std::ops::Range;
use std::sync::Arc;

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_parse_queries::token_cache::{
    CHECKPOINT_INTERVAL, Edit, EditResult, TokenCache, token_stream_in_range,
};

const LANGUAGES: [Language; 2] = [Language::Java, Language::Kotlin];

fn edit(old_start: u32, old_end: u32, new_start: u32, new_len: u32) -> Edit {
    Edit {
        old_start,
        old_end,
        new_start,
        new_len,
    }
}

fn assert_matches_fresh_lex(cache: &TokenCache, expected_source: &str) {
    let language = cache.language();
    assert_eq!(cache.source(), expected_source, "{language:?}");
    let Some(lexed) = token_stream_in_range(language, expected_source, 0..expected_source.len())
    else {
        assert!(cache.tokens().is_empty());
        assert!(cache.offsets().is_empty());
        assert!(cache.diagnostics().is_empty());
        return;
    };

    let mut expected_offsets = Vec::with_capacity(lexed.tokens.len());
    let mut offset = 0u32;
    for tok in &lexed.tokens {
        expected_offsets.push(offset);
        offset += tok.len;
    }

    assert_eq!(
        cache.tokens(),
        lexed.tokens.as_slice(),
        "{language:?} {expected_source:?}"
    );
    assert_eq!(
        cache.offsets(),
        expected_offsets.as_slice(),
        "{language:?} {expected_source:?}"
    );
    assert_eq!(
        cache.diagnostics(),
        lexed.diagnostics.as_slice(),
        "{language:?} {expected_source:?}"
    );
}

fn apply_edits(language: Language, old: &str, new: &str, edits: &[Edit]) -> EditResult {
    let mut cache = TokenCache::new(language, Arc::from(old));
    let before = Arc::clone(cache.snapshot());
    let result = cache.edit(Arc::from(new), edits);
    assert_matches_fresh_lex(&cache, new);
    assert_eq!(before.source(), old);
    result
}

fn apply_java(old: &str, new: &str, e: Edit) -> EditResult {
    apply_edits(Language::Java, old, new, &[e])
}

fn splice_check(old: &str, range: Range<usize>, text: &str) -> [EditResult; 2] {
    let mut new = String::with_capacity(old.len() - (range.end - range.start) + text.len());
    new.push_str(&old[..range.start]);
    new.push_str(text);
    new.push_str(&old[range.end..]);
    let e = edit(
        range.start as u32,
        range.end as u32,
        range.start as u32,
        text.len() as u32,
    );
    [
        apply_edits(Language::Java, old, &new, std::slice::from_ref(&e)),
        apply_edits(Language::Kotlin, old, &new, std::slice::from_ref(&e)),
    ]
}

#[test]
fn empty_stale_and_overlapping_edits_fall_back_safely() {
    let mut cache = TokenCache::new(Language::Java, Arc::from("class A {}"));
    assert_eq!(
        cache.edit(Arc::from("class A {}"), &[]),
        EditResult::Unchanged
    );
    assert_eq!(
        cache.edit(Arc::from("class B {}"), &[]),
        EditResult::FallbackFullLex
    );
    assert_matches_fresh_lex(&cache, "class B {}");

    // Stale outside-span edit, stale internal gap, overlap, and UTF-8 split.
    assert_eq!(
        apply_java(
            "class A { int x = 1; }",
            "class B { int x = 2; }",
            edit(18, 19, 18, 1)
        ),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_edits(
            Language::Java,
            "a b c; d e f g h;",
            "x Z y; d e f g h;",
            &[edit(0, 1, 0, 1), edit(4, 5, 4, 1)],
        ),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_edits(
            Language::Java,
            "class A { int abcd = 1; }",
            "class A { int xyzw = 1; }",
            &[edit(14, 17, 14, 3), edit(16, 18, 16, 2)],
        ),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_java(
            "class A { int α = 1; }",
            "class A { int β = 1; }",
            edit(15, 16, 15, 1)
        ),
        EditResult::FallbackFullLex
    );
}

#[test]
fn single_token_fast_path_and_trivia_classification() {
    assert_eq!(
        apply_java(
            "class A { int foo; int bar; }",
            "class A { int foobar; int bar; }",
            edit(14, 17, 14, 6)
        ),
        EditResult::Replaced {
            old_range: 14..17,
            new_range: 14..20,
        }
    );
    assert_eq!(
        apply_java(
            "class A { int foo; }",
            "class A { int bar; }",
            edit(14, 17, 14, 3)
        ),
        EditResult::Replaced {
            old_range: 14..17,
            new_range: 14..17,
        }
    );

    assert_eq!(
        apply_java(
            "class A { int  a; }",
            "class A { int   a; }",
            edit(14, 14, 14, 1)
        ),
        EditResult::Trivial
    );
    for res in splice_check("class A { // hello\n int x; }", 13..18, "world!") {
        assert_eq!(res, EditResult::Trivial);
    }
    for res in splice_check("class A { /* hello */ int x; }", 13..18, "world!") {
        assert_eq!(res, EditResult::Trivial);
    }
    for res in splice_check("class A { /** hello */ int x; }", 14..19, "world!") {
        assert_eq!(res, EditResult::Trivial);
    }
}

#[test]
fn java_ctrl_z_whitespace_isolation_regressions() {
    // Replacing leading space in `" ;"` with U+001A must emit ERROR + JIllegalChar, never Trivial.
    let res = apply_java(" ;", "\u{001A};", edit(0, 1, 0, 1));
    assert_ne!(res, EditResult::Trivial);

    // Replacing trailing Ctrl-Z in `" \u{001A}"` with space must merge into one WHITESPACE token.
    let mut cache = TokenCache::new(Language::Java, Arc::from(" \u{001A}"));
    assert_eq!(cache.tokens().len(), 2);
    let _ = cache.edit(Arc::from("  "), &[edit(1, 2, 1, 1)]);
    assert_matches_fresh_lex(&cache, "  ");
    assert_eq!(cache.tokens().len(), 1);
}

#[test]
fn half_token_threshold_one_token_and_exact_half_req_1652() {
    assert_eq!(
        apply_java("a", "b", edit(0, 1, 0, 1)),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_java("     ", "      ", edit(0, 5, 0, 6)),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_java("a;", "b;", edit(0, 1, 0, 1)),
        EditResult::Replaced {
            old_range: 0..1,
            new_range: 0..1,
        }
    );
    assert_eq!(
        apply_java("  a", "   a", edit(0, 2, 0, 3)),
        EditResult::Trivial
    );
    assert_eq!(
        apply_java("a;", "xy", edit(0, 2, 0, 2)),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_java("a;b;", "x;b;", edit(0, 2, 0, 2)),
        EditResult::Replaced {
            old_range: 0..2,
            new_range: 0..2,
        }
    );
    assert_eq!(
        apply_java("a;b;", "x;y;", edit(0, 3, 0, 3)),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_java("a b c d e f g h i j", "x g h i j", edit(0, 11, 0, 1)),
        EditResult::FallbackFullLex
    );
}

#[test]
fn single_token_deletion_and_reinsertion_in_both_languages() {
    for language in LANGUAGES {
        let mut cache = TokenCache::new(language, Arc::from("a"));
        assert_eq!(
            cache.edit(Arc::from(""), &[edit(0, 1, 0, 0)]),
            EditResult::FallbackFullLex
        );
        assert_matches_fresh_lex(&cache, "");
        assert_eq!(cache.snapshot().checkpoint_count(), 0);

        assert_eq!(
            cache.edit(Arc::from("b"), &[edit(0, 0, 0, 1)]),
            EditResult::FallbackFullLex
        );
        assert_matches_fresh_lex(&cache, "b");
        assert_eq!(cache.snapshot().checkpoint_count(), 1);
    }
}

#[test]
fn unsupported_language_and_string_template_guards() {
    let mut cache = TokenCache::new(Language::Groovy, Arc::from("def x = 1"));
    assert!(cache.tokens().is_empty());
    assert_eq!(
        cache.edit(Arc::from("def x = 2"), &[edit(8, 9, 8, 1)]),
        EditResult::FallbackFullLex
    );
    assert!(token_stream_in_range(Language::Groovy, "abc", 0..3).is_none());

    assert_eq!(
        apply_java(
            "class A { String s = \"hello\"; int x = 1; }",
            "class A { String s = \"world\"; int x = 1; }",
            edit(22, 27, 22, 5)
        ),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_java(
            "class A { String s = \"\"\"\nhi\n\"\"\"; int x = 1; }",
            "class A { String s = \"\"\"\nby\n\"\"\"; int x = 1; }",
            edit(25, 27, 25, 2)
        ),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_java(
            "class A { String s = \"hi\"; int x = 1; int y = 2; }",
            "class A { String s = null; int x = 1; int y = 2; }",
            edit(21, 25, 21, 4)
        ),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_edits(
            Language::Kotlin,
            "val s = $$\"hello $$x\" ; val a = 1; val b = 2",
            "val s = $$\"world $$x\" ; val a = 1; val b = 2",
            &[edit(11, 16, 11, 5)]
        ),
        EditResult::FallbackFullLex
    );
    assert_eq!(
        apply_edits(
            Language::Kotlin,
            "val s = $$\"hello $$x\" ; val a = 1; val b = 2",
            "val s = $$$\"hello $$x\" ; val a = 1; val b = 2",
            &[edit(8, 10, 8, 3)]
        ),
        EditResult::FallbackFullLex
    );
}

#[test]
fn deletions_token_joins_and_char_literal_boundaries() {
    assert_ne!(
        apply_java(
            "class A { int a; }",
            "class A { inta; }",
            edit(13, 14, 13, 0)
        ),
        EditResult::Trivial
    );
    for language in LANGUAGES {
        apply_edits(language, "class A {}", "", &[edit(0, 10, 0, 0)]);
    }

    let prefix = "a;".repeat(64);
    let old = format!("{prefix}1.a; int z = 0;");
    let new = format!("{prefix}1.5; int z = 0;");
    let pos = prefix.len() + 2;
    for language in LANGUAGES {
        apply_edits(
            language,
            &old,
            &new,
            &[edit(pos as u32, (pos + 1) as u32, pos as u32, 1)],
        );
    }

    apply_edits(
        Language::Kotlin,
        "val x = y as ? Int; val z = 1",
        "val x = y as? Int; val z = 1",
        &[edit(12, 13, 12, 0)],
    );
    apply_edits(
        Language::Kotlin,
        "val x = a ?: b; val z = 1",
        "val x = a ?:: b; val z = 1",
        &[edit(12, 12, 12, 1)],
    );
    splice_check("class A {\r\n int x;\r\n}", 10..11, "");
    splice_check("class A {\r int x;\r\n}", 10..10, "\n");

    splice_check("val c = 'q'; val d = 1;", 10..10, ".");
    splice_check("val c = 'q'; val d = 1;", 10..11, "");
    splice_check("val c = q; val d = 1;", 8..8, "'");
}

#[test]
fn comment_boundaries_and_surviving_suffix_resync() {
    for res in splice_check("a / b; c;\nz;", 3..3, "/") {
        assert_eq!(
            res,
            EditResult::Replaced {
                old_range: 0..9,
                new_range: 0..10,
            }
        );
    }
    splice_check("class A { int a; int b; }", 17..17, "//");

    let old = "class A { /* a */ int x; /* b */ }";
    for res in splice_check(old, 15..16, "") {
        assert_ne!(res, EditResult::Trivial);
    }
    splice_check(old, 13..13, "/*");
    for res in splice_check(old, 13..13, "*/") {
        assert_ne!(res, EditResult::Trivial);
    }
    splice_check("class A { /* a */ int x; }", 12..12, "*");
    assert_ne!(
        apply_java(
            "class A { /* a */ int x; }",
            "class A { /* \\u12 */ int x; }",
            edit(13, 14, 13, 4)
        ),
        EditResult::Trivial
    );
}

#[test]
fn resync_budget_exhaustion_with_surviving_suffix_falls_back_req_8018() {
    // 1. Java: deleting `/* ` emits > 256 new tokens before reaching `*/` with a surviving suffix.
    let body = "a;".repeat(160);
    let old = format!("/* {body}*/ int tail = 1;");
    let new = format!("{body}*/ int tail = 1;");
    assert_eq!(
        apply_java(&old, &new, edit(0, 3, 0, 0)),
        EditResult::FallbackFullLex
    );

    // 2. Java & Kotlin: inserting `//` displaces > 256 old tokens before surviving `\nint tail = 2;`.
    let line = "a;".repeat(160);
    let old_line = format!("{line}\nint tail = 2;");
    let new_line = format!("//{line}\nint tail = 2;");
    for language in LANGUAGES {
        assert_eq!(
            apply_edits(language, &old_line, &new_line, &[edit(0, 0, 0, 2)]),
            EditResult::FallbackFullLex
        );
    }

    // 3. Kotlin: deleting `{` mismatches brace_depth across > 256 tokens before `}"\nval tail = 1;`.
    let kt_old = format!("val s = \"${{ {}\"\nval tail = 1;", "{ a ".repeat(140));
    let open = kt_old.find("{ a ").unwrap();
    let mut kt_new = kt_old.clone();
    kt_new.remove(open);
    assert_eq!(
        apply_edits(
            Language::Kotlin,
            &kt_old,
            &kt_new,
            &[edit(open as u32, (open + 1) as u32, open as u32, 0)]
        ),
        EditResult::FallbackFullLex
    );

    // 4. Unclosed block comment swallowing the rest of the file to EOF: both from byte 0
    // and from past a non-initial checkpoint (> 256 displaced old tokens) must fall back.
    let many = "int x = 1; ".repeat(200);
    let from_start = format!("/* {many}");
    let mid_byte = "int x = 1; ".len() * 80;
    let mut from_mid = many.clone();
    from_mid.insert_str(mid_byte, "/* ");
    for language in LANGUAGES {
        assert_eq!(
            apply_edits(language, &many, &from_start, &[edit(0, 0, 0, 3)]),
            EditResult::FallbackFullLex
        );
        assert_eq!(
            apply_edits(
                language,
                &many,
                &from_mid,
                &[edit(mid_byte as u32, mid_byte as u32, mid_byte as u32, 3)]
            ),
            EditResult::FallbackFullLex
        );
    }

    // 5. Non-initial checkpoint restart reaching EOF within the 256-token budget reuses the
    // prefix and returns Replaced.
    let near_end = "a;".repeat(80);
    let appended = format!("{near_end}b;");
    let eof = near_end.len() as u32;
    for language in LANGUAGES {
        let res = apply_edits(language, &near_end, &appended, &[edit(eof, eof, eof, 2)]);
        let EditResult::Replaced {
            old_range,
            new_range,
        } = res
        else {
            panic!("expected prefix-reusing Replaced near EOF for {language:?}, got {res:?}");
        };
        assert!(old_range.start > 0 && old_range.end == eof);
        assert_eq!(new_range.start, old_range.start);
        assert_eq!(new_range.end, appended.len() as u32);
    }
}

#[test]
fn unbounded_lookahead_shebang_checkpoint_and_batch_regressions() {
    apply_java("int a;\u{001A}", "int a;\u{001A};", edit(7, 7, 7, 1));

    let tb_body = format!("\"\"\"\n{}", "a; ".repeat(80));
    let end = tb_body.len();
    apply_java(
        &format!("{tb_body}x;"),
        &format!("{tb_body}\"\"\";"),
        edit(end as u32, (end + 1) as u32, end as u32, 3),
    );

    let kt_body = format!("`{}", "a ".repeat(80));
    let kt_end = kt_body.len();
    apply_edits(
        Language::Kotlin,
        &format!("{kt_body}x"),
        &format!("{kt_body}`"),
        &[edit(kt_end as u32, (kt_end + 1) as u32, kt_end as u32, 1)],
    );

    let dollars = "$".repeat(10);
    let d_pos = 8 + dollars.len();
    apply_edits(
        Language::Kotlin,
        &format!("val x = {dollars}a; val y = 1"),
        &format!("val x = {dollars}\"a\"; val y = 1"),
        &[edit(d_pos as u32, (d_pos + 1) as u32, d_pos as u32, 3)],
    );
    apply_edits(
        Language::Kotlin,
        "#!/usr/bin/env kotlin\nval a = 1; val b = 2;",
        " #!/usr/bin/env kotlin\nval a = 1; val b = 2;",
        &[edit(0, 0, 0, 1)],
    );
    apply_edits(
        Language::Kotlin,
        " #!/usr/bin/env kotlin\nval a = 1; val b = 2;",
        "#!/usr/bin/env kotlin\nval a = 1; val b = 2;",
        &[edit(0, 1, 0, 0)],
    );

    let cp_src = "a;".repeat(70);
    let at = TokenCache::new(Language::Java, Arc::from(cp_src.as_str())).offsets()
        [CHECKPOINT_INTERVAL] as usize;
    for res in splice_check(&cp_src, at + 1..at + 1, "b") {
        assert!(matches!(res, EditResult::Replaced { .. }));
    }
    splice_check(&cp_src, at..at, "b");

    let tail = " int z = 0;".repeat(80);
    let batch_res = apply_edits(
        Language::Java,
        &format!("class A {{ int a; int b;{tail} }}"),
        &format!("class A {{ int a1; int b1;{tail} }}"),
        &[edit(15, 15, 15, 1), edit(22, 22, 23, 1)],
    );
    assert!(matches!(batch_res, EditResult::Replaced { .. }));

    // Suffix `JIllegalTextBlockOpen` rebases both `range` and `reported_at`.
    let tb_old = "class A { int x = 1; String s = \"\"\"bad\n\"\"\"; }";
    let tb_new = "class A { int xxx = 1; String s = \"\"\"bad\n\"\"\"; }";
    let mut tb_cache = TokenCache::new(Language::Java, Arc::from(tb_old));
    assert!(
        tb_cache
            .diagnostics()
            .iter()
            .any(|d| d.kind == DiagnosticKind::JIllegalTextBlockOpen)
    );
    assert!(matches!(
        tb_cache.edit(Arc::from(tb_new), &[edit(14, 15, 14, 3)]),
        EditResult::Replaced { .. }
    ));
    assert_matches_fresh_lex(&tb_cache, tb_new);
}
