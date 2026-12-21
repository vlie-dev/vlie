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
fn is_trivia_only_change_true() {
    let tokens = vec![
        Token::new(SyntaxKind::WHITESPACE, 5),
        Token::new(SyntaxKind::NEWLINE, 1),
    ];
    assert!(is_trivia_only_change(&tokens, "", &[]));
}

#[test]
fn is_trivia_only_change_false() {
    let tokens = vec![
        Token::new(SyntaxKind::WHITESPACE, 5),
        Token::new(SyntaxKind::IDENT, 10),
    ];
    assert!(!is_trivia_only_change(&tokens, "", &[]));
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
fn find_resync_point_exact_match() {
    let old = [
        Token::new(SyntaxKind::PACKAGE_KW, 7),
        Token::new(SyntaxKind::WHITESPACE, 1),
        Token::new(SyntaxKind::IDENT, 5),
    ];
    let new = [
        Token::new(SyntaxKind::PACKAGE_KW, 7),
        Token::new(SyntaxKind::WHITESPACE, 1),
        Token::new(SyntaxKind::IDENT, 5),
    ];
    assert_eq!(find_resync_point(&old, &new), 3);
}

#[test]
fn find_resync_point_partial_match() {
    let old = [
        Token::new(SyntaxKind::PACKAGE_KW, 7),
        Token::new(SyntaxKind::WHITESPACE, 1),
        Token::new(SyntaxKind::IDENT, 5),
    ];
    let new = [
        Token::new(SyntaxKind::PACKAGE_KW, 7),
        Token::new(SyntaxKind::IDENT, 5),
    ];
    assert_eq!(find_resync_point(&old, &new), 1);
}

#[test]
fn find_resync_point_no_match() {
    let old = [
        Token::new(SyntaxKind::PACKAGE_KW, 7),
        Token::new(SyntaxKind::WHITESPACE, 1),
    ];
    let new = [
        Token::new(SyntaxKind::IDENT, 7),
        Token::new(SyntaxKind::IDENT, 1),
    ];
    assert_eq!(find_resync_point(&old, &new), 0);
}

#[test]
fn find_resync_point_empty_old() {
    let old: [Token; 0] = [];
    let new = [Token::new(SyntaxKind::IDENT, 7)];
    assert_eq!(find_resync_point(&old, &new), 0);
}

#[test]
fn find_resync_point_empty_new() {
    let old = [Token::new(SyntaxKind::IDENT, 7)];
    let new: [Token; 0] = [];
    assert_eq!(find_resync_point(&old, &new), 0);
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

fn edit(old_start: u32, old_end: u32, new_start: u32, new_len: u32) -> Edit {
    Edit {
        old_start,
        old_end,
        new_start,
        new_len,
    }
}
