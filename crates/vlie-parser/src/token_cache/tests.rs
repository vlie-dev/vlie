// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_common::SyntaxKind;

fn make_tokens(kind: SyntaxKind, lens: &[u32]) -> (Vec<Token>, Vec<u32>) {
    let mut tokens = Vec::new();
    let mut offsets = Vec::new();
    let mut offset = 0u32;
    for len in lens {
        tokens.push(Token::new(kind, *len));
        offsets.push(offset);
        offset += *len;
    }
    (tokens, offsets)
}

#[test]
fn checkpoint_interval() {
    assert_eq!(CHECKPOINT_INTERVAL, 128);
}

#[test]
fn token_cache_new() {
    let tokens = vec![
        Token::new(SyntaxKind::PACKAGE_KW, 7),
        Token::new(SyntaxKind::WHITESPACE, 1),
        Token::new(SyntaxKind::IDENT, 10),
    ];
    let offsets = vec![0, 7, 8];
    let cache = TokenCache::new(Language::Java, Arc::from("package foo;"), tokens, offsets);
    assert_eq!(cache.tokens().len(), 3);
    assert_eq!(cache.language(), Language::Java);
}

#[test]
fn combine_edits_empty() {
    let combined = combine_edits(&[]);
    assert!(combined.is_empty());
}

#[test]
fn combine_edits_single() {
    let edits = [Edit {
        old_start: 10,
        old_end: 15,
        new_start: 10,
        new_len: 5,
    }];
    let combined = combine_edits(&edits);
    assert_eq!(combined.len(), 1);
}

#[test]
fn combine_edits_merge_overlapping() {
    let edits = [
        Edit {
            old_start: 10,
            old_end: 20,
            new_start: 10,
            new_len: 15,
        },
        Edit {
            old_start: 15,
            old_end: 25,
            new_start: 15,
            new_len: 20,
        },
    ];
    let combined = combine_edits(&edits);
    assert_eq!(combined.len(), 1);
    assert_eq!(combined[0].old_start, 10);
    assert_eq!(combined[0].new_start, 10);
}

#[test]
fn combine_edits_multiple_non_overlapping() {
    let edits = [
        Edit {
            old_start: 0,
            old_end: 5,
            new_start: 0,
            new_len: 5,
        },
        Edit {
            old_start: 100,
            old_end: 110,
            new_start: 100,
            new_len: 10,
        },
    ];
    let combined = combine_edits(&edits);
    assert_eq!(combined.len(), 2);
}

#[test]
fn compute_dirty_range_empty() {
    let range = compute_dirty_range(&[], 100);
    assert_eq!(range, 0..0);
}

#[test]
fn compute_dirty_range_single_edit() {
    let edits = [Edit {
        old_start: 5,
        old_end: 10,
        new_start: 5,
        new_len: 8,
    }];
    let range = compute_dirty_range(&edits, 100);
    assert_eq!(range, 5..10);
}

#[test]
fn compute_dirty_range_multiple_edits() {
    let edits = [
        Edit {
            old_start: 5,
            old_end: 10,
            new_start: 5,
            new_len: 8,
        },
        Edit {
            old_start: 20,
            old_end: 30,
            new_start: 25,
            new_len: 5,
        },
    ];
    let range = compute_dirty_range(&edits, 100);
    assert_eq!(range, 5..30);
}

#[test]
fn edit_result_clone() {
    use EditResult::*;
    let result = Replaced {
        old_range: 0..10,
        new_range: 0..8,
    };
    let cloned = result.clone();
    assert_eq!(result, cloned);
}

#[test]
fn edit_clone() {
    let edit = Edit {
        old_start: 10,
        old_end: 20,
        new_start: 10,
        new_len: 15,
    };
    let cloned = edit.clone();
    assert_eq!(edit.old_start, cloned.old_start);
    assert_eq!(edit.old_end, cloned.old_end);
}

#[test]
fn byte_range_empty() {
    let (tokens, offsets) = make_tokens(SyntaxKind::EOF, &[]);
    let cache = TokenCache::new(Language::Java, Arc::from(""), tokens, offsets);
    assert_eq!(cache.byte_range(), 0..0);
}

#[test]
fn byte_range_single_token() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[10]);
    let cache = TokenCache::new(Language::Java, Arc::from("0123456789"), tokens, offsets);
    assert_eq!(cache.byte_range(), 0..10);
}

#[test]
fn byte_range_multiple_tokens() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[5, 3, 7]);
    let cache = TokenCache::new(Language::Java, Arc::from("1234567890123"), tokens, offsets);
    assert_eq!(cache.byte_range(), 0..15);
}

#[test]
fn token_at_offset_exact() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[5, 3, 7]);
    let cache = TokenCache::new(Language::Java, Arc::from("1234567890123"), tokens, offsets);
    let result = cache.token_at_offset(5);
    assert!(result.is_some());
    let (idx, tok) = result.unwrap();
    assert_eq!(idx, 1);
    assert_eq!(tok.kind, SyntaxKind::IDENT);
}

#[test]
fn token_at_offset_middle() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[5, 3, 7]);
    let cache = TokenCache::new(Language::Java, Arc::from("1234567890123"), tokens, offsets);
    let result = cache.token_at_offset(6);
    assert!(result.is_some());
    let (idx, _) = result.unwrap();
    assert_eq!(idx, 1);
}

#[test]
fn token_at_offset_end() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[5, 3, 7]);
    let cache = TokenCache::new(Language::Java, Arc::from("1234567890123"), tokens, offsets);
    let result = cache.token_at_offset(14);
    assert!(result.is_some());
    let (idx, _) = result.unwrap();
    assert_eq!(idx, 2);
}

#[test]
fn token_at_offset_before_start() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[5, 3, 7]);
    let cache = TokenCache::new(Language::Java, Arc::from("1234567890123"), tokens, offsets);
    let result = cache.token_at_offset(0);
    assert!(result.is_some());
    let (idx, _) = result.unwrap();
    assert_eq!(idx, 0);
}

#[test]
fn token_at_offset_after_end() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[5, 3, 7]);
    let cache = TokenCache::new(Language::Java, Arc::from("1234567890123"), tokens, offsets);
    let result = cache.token_at_offset(15);
    assert!(result.is_none());
}

#[test]
fn token_offset_valid() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[5, 3, 7]);
    let cache = TokenCache::new(Language::Java, Arc::from("1234567890123"), tokens, offsets);
    assert_eq!(cache.token_offset(0), 0);
    assert_eq!(cache.token_offset(1), 5);
    assert_eq!(cache.token_offset(2), 8);
}

#[test]
fn edit_empty_result() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[10]);
    let mut cache = TokenCache::new(Language::Java, Arc::from("0123456789"), tokens, offsets);
    let result = cache.edit(Arc::from("0123456789"), &[]);
    assert_eq!(result, EditResult::Unchanged);
}

#[test]
fn edit_trivial_whitespace() {
    let (tokens, offsets) = make_tokens(SyntaxKind::WHITESPACE, &[5]);
    let mut cache = TokenCache::new(Language::Java, Arc::from("     "), tokens, offsets);
    let result = cache.edit(Arc::from("      "), &[edit(0, 5, 0, 6)]);
    assert_eq!(result, EditResult::Trivial);
}

#[test]
fn edit_fallback_over_half_tokens() {
    let lens: Vec<u32> = (0..10).map(|i| i + 1).collect();
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &lens);
    let source: String = (0..55).map(|i| (b'a' + i as u8) as char).collect();
    let mut cache = TokenCache::new(Language::Java, Arc::from(source), tokens, offsets);

    let result = cache.edit(Arc::from("abcdefghij"), &[edit(0, 27, 0, 10)]);
    assert_eq!(result, EditResult::FallbackFullLex);
}

#[test]
fn edit_without_a_lexer_falls_back_to_full_lex() {
    let (tokens, offsets) = make_tokens(SyntaxKind::IDENT, &[3, 3, 3, 3]);
    let mut cache = TokenCache::new(Language::Groovy, Arc::from("abcdefghijkl"), tokens, offsets);
    let result = cache.edit(Arc::from("abcxefghijkl"), &[edit(3, 4, 3, 1)]);
    assert_eq!(result, EditResult::FallbackFullLex);
    assert!(token_stream_in_range(Language::Groovy, "abc", 0..3).is_none());
}

const LANGUAGES: [Language; 2] = [Language::Java, Language::Kotlin];

fn fresh_cache(language: Language, source: &str) -> TokenCache {
    let lexed = token_stream_in_range(language, source, 0..source.len()).unwrap();
    let mut offsets = Vec::new();
    let mut offset = 0u32;
    for token in &lexed.tokens {
        offsets.push(offset);
        offset += token.len;
    }
    TokenCache::new(language, Arc::from(source), lexed.tokens, offsets)
}

/// Apply `edits` and assert the cache matches a fresh lex of `new` unless the
/// result is `FallbackFullLex`; returns the result.
fn apply_edits(language: Language, old: &str, new: &str, edits: &[Edit]) -> EditResult {
    let mut cache = fresh_cache(language, old);
    let result = cache.edit(Arc::from(new), edits);
    if result != EditResult::FallbackFullLex {
        let expected = fresh_cache(language, new);
        assert_eq!(cache.source(), new, "{language:?} {old:?} -> {new:?}");
        assert_eq!(
            cache.tokens(),
            expected.tokens(),
            "{language:?} {old:?} -> {new:?}"
        );
        assert_eq!(
            cache.offsets(),
            expected.offsets(),
            "{language:?} {old:?} -> {new:?}"
        );
    }
    result
}

fn apply_and_compare(old: &str, new: &str, edit: Edit) -> EditResult {
    apply_edits(Language::Java, old, new, &[edit])
}

/// Replace `old[range]` with `text` and check both languages.
fn splice_check(old: &str, range: Range<usize>, text: &str) -> Vec<EditResult> {
    let mut new = String::from(&old[..range.start]);
    new.push_str(text);
    new.push_str(&old[range.end..]);
    let e = edit(
        range.start as u32,
        range.end as u32,
        range.start as u32,
        text.len() as u32,
    );
    LANGUAGES
        .iter()
        .map(|&language| apply_edits(language, old, &new, std::slice::from_ref(&e)))
        .collect()
}

#[test]
fn line_comment_insertion_relexes_rest_of_line() {
    let old = "class A { int a; int b; }";
    splice_check(old, 17..17, "//");
    splice_check("val x = 4 / 2", 10..10, "/");
}

#[test]
fn unterminated_and_nested_block_comments_never_stay_trivial() {
    let old = "class A { /* a */ int x; /* b */ }";
    for result in splice_check(old, 15..16, "") {
        assert_ne!(result, EditResult::Trivial);
    }
    splice_check(old, 13..13, "/*");
    splice_check("val c = 'q'", 10..10, ".");
}

#[test]
fn lookahead_change_past_window_is_not_stale() {
    splice_check("x = b.c(a); y = 1;", 4..5, "0");
}

#[test]
fn edit_at_checkpoint_boundary_merges_left_neighbor() {
    let mut source = String::new();
    for _ in 0..70 {
        source.push_str("a;");
    }
    let tokens = fresh_cache(Language::Java, &source).tokens().len();
    assert!(tokens > CHECKPOINT_INTERVAL);
    // The identifier at token index CHECKPOINT_INTERVAL starts at byte 128.
    let at = fresh_cache(Language::Java, &source).offsets()[CHECKPOINT_INTERVAL] as usize;
    for result in splice_check(&source, at + 1..at + 1, "b") {
        assert!(matches!(result, EditResult::Replaced { .. }));
    }
    splice_check(&source, at..at, "b");
}

#[test]
fn insertion_into_empty_file_falls_back() {
    for language in LANGUAGES {
        let mut cache = fresh_cache(language, "");
        let result = cache.edit(Arc::from("x"), &[edit(0, 0, 0, 1)]);
        assert_eq!(result, EditResult::FallbackFullLex);
    }
}

#[test]
fn edit_batches_match_a_fresh_lex() {
    let old = "class A { int a; int b; }";
    let new = "class A { int xx yy int b; }";
    for language in LANGUAGES {
        apply_edits(
            language,
            old,
            new,
            &[edit(14, 15, 14, 2), edit(15, 16, 16, 2)],
        );
    }
    apply_edits(
        Language::Java,
        old,
        "class A { int a1; int b1; }",
        &[edit(15, 15, 15, 1), edit(22, 22, 23, 1)],
    );
}

#[test]
fn kotlin_template_entry_is_not_resynchronized_in_isolation() {
    let mut source = String::from("val s = \"${");
    for _ in 0..140 {
        source.push_str("a ");
    }
    source.push_str("}\"");
    let at = source.len() - 2;
    splice_check(&source, at..at, "}");
}

#[test]
fn randomized_edits_match_a_fresh_lex() {
    const PIECES: [&str; 14] = [
        "a", "b1", "int ", " ", "  ", "\n", "//", "/*", "*/", "/", ";", "{ ", "} ", "'",
    ];
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound as u64) as usize
    };
    let mut incremental = 0;
    for _ in 0..600 {
        let mut old = String::new();
        for _ in 0..next(60) {
            old.push_str(PIECES[next(PIECES.len())]);
        }
        let start = next(old.len() + 1);
        let end = (start + next(4)).min(old.len());
        let text = PIECES[next(PIECES.len())];
        let text = if next(3) == 0 { "" } else { text };
        incremental += splice_check(&old, start..end, text)
            .iter()
            .filter(|r| **r != EditResult::FallbackFullLex)
            .count();
    }
    assert!(incremental > 100, "only {incremental} incremental results");
}

#[test]
fn insertion_into_whitespace_keeps_new_source() {
    let result = apply_and_compare(
        "class A { int  a; }",
        "class A { int x a; }",
        edit(14, 14, 14, 1),
    );
    assert_ne!(result, EditResult::Trivial);
}

#[test]
fn insertion_appending_to_identifier_keeps_new_source() {
    let result = apply_and_compare(
        "class A { int a; }",
        "class A { int ab; }",
        edit(15, 15, 15, 1),
    );
    assert_ne!(result, EditResult::Trivial);
}

#[test]
fn replacing_whitespace_with_operator_keeps_new_source() {
    let result = apply_and_compare(
        "class A { int a = 1 ; }",
        "class A { int a = 1+; }",
        edit(19, 20, 19, 1),
    );
    assert_ne!(result, EditResult::Trivial);
}

#[test]
fn growing_whitespace_updates_tokens_offsets_and_source() {
    let result = apply_and_compare(
        "class A { int  a; }",
        "class A { int   a; }",
        edit(14, 14, 14, 1),
    );
    assert_eq!(result, EditResult::Trivial);
}

#[test]
fn deleting_whitespace_between_tokens_merges_them() {
    let result = apply_and_compare(
        "class A { int a; }",
        "class A { inta; }",
        edit(13, 14, 13, 0),
    );
    assert_ne!(result, EditResult::Trivial);
}

fn edit(old_start: u32, old_end: u32, new_start: u32, new_len: u32) -> Edit {
    Edit {
        old_start,
        old_end,
        new_start,
        new_len,
    }
}
