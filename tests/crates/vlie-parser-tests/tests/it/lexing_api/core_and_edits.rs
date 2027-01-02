// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie-lexing` core types, counters, `TextEdit`, `Cursor`,
//! `float_literal`, `java_cursor`, and `java_literal`.

use std::sync::Arc;

use rowan::TextRange;
use vlie_core::{JvmString, Language};
use vlie_lexing::counters::{FILES_LEXED, TOKENS_LEXED, snapshot as counter_snapshot};
use vlie_lexing::lexer::cursor::Cursor;
use vlie_lexing::lexer::float_literal::{double_literal_value, float_literal_value};
use vlie_lexing::lexer::java;
use vlie_lexing::lexer::java_cursor::{JavaCursor, JavaLexerState, translate_unicode_escapes};
use vlie_lexing::lexer::java_literal::{
    indent, is_blank, is_white, java_char_value, java_string_value, text_block_content,
};
use vlie_lexing::lexer::kotlin;
use vlie_lexing::lexer::{LexOutput, Lexed, token_offsets};
use vlie_lexing::token_cache::{Edit, EditResult, TokenCache, TokenSnapshot};
use vlie_lexing::{TextEdit, Token, apply_edits};
use vlie_syntax_kind::SyntaxKind;

#[test]
fn counters_track_full_and_incremental_lexes_separately() {
    let before_snap = counter_snapshot();
    assert_eq!(before_snap.len(), 2);
    assert_eq!(before_snap[0].name, "files_lexed");
    assert_eq!(before_snap[1].name, "tokens_lexed");

    let files_before = FILES_LEXED.get();
    let tokens_before = TOKENS_LEXED.get();
    let out = java::token_stream("int a = 1;");
    assert!(FILES_LEXED.get() >= files_before + 1);
    assert!(TOKENS_LEXED.get() >= tokens_before + out.tokens.len() as u64);

    let kt_files_before = FILES_LEXED.get();
    let kt_out = kotlin::token_stream("val a = 1");
    assert!(FILES_LEXED.get() >= kt_files_before + 1);
    assert!(!kt_out.tokens.is_empty());

    // Build a multi-token cache and perform a single-token incremental edit:
    // the edit stays on the incremental splice path (re-lexing strictly fewer
    // tokens than the full file) and advances `TOKENS_LEXED` by at least the
    // spliced token count. Exact `FILES_LEXED` equality is not asserted because
    // global work counters are shared across parallel tests in the same binary.
    let src = "int alpha = 1; int beta = 2; int gamma = 3; int delta = 4;";
    let mut cache = TokenCache::new(Language::Java, Arc::from(src));
    let total_tokens = cache.tokens().len();
    let new_src = src.replace("beta", "bexx");
    let pos = src.find("beta").unwrap() as u32;
    let tok_before = TOKENS_LEXED.get();
    let res = cache.edit(
        Arc::from(new_src),
        &[Edit {
            old_start: pos,
            old_end: pos + 4,
            new_start: pos,
            new_len: 4,
        }],
    );
    let EditResult::Replaced {
        old_range,
        new_range,
    } = res
    else {
        panic!("expected incremental EditResult::Replaced, got {res:?}");
    };
    let relexed_tokens = cache
        .offsets()
        .iter()
        .filter(|&&off| off >= new_range.start && off < new_range.end)
        .count();
    assert!(!new_range.is_empty() && (new_range.len() as usize) < src.len());
    assert!((old_range.len() as usize) < src.len());
    assert!(relexed_tokens > 0 && relexed_tokens < total_tokens);
    assert!(TOKENS_LEXED.get() >= tok_before + relexed_tokens as u64);
}

#[test]
fn apply_edits_handles_empty_unsorted_adjacent_insert_delete_and_utf8() {
    assert_eq!(apply_edits("hello", &[]), "hello");

    // Unsorted non-overlapping edits are applied in source order.
    let unsorted = [
        TextEdit::new(TextRange::new(4.into(), 5.into()), "!"),
        TextEdit::new(TextRange::new(0.into(), 1.into()), "H"),
    ];
    assert_eq!(apply_edits("hello", &unsorted), "Hell!");

    // Zero-length insertions at start, middle, and end.
    let inserts = [
        TextEdit::new(TextRange::empty(0.into()), "["),
        TextEdit::new(TextRange::empty(2.into()), "-"),
        TextEdit::new(TextRange::empty(4.into()), "]"),
    ];
    assert_eq!(apply_edits("abcd", &inserts), "[ab-cd]");

    // Pure deletion of entire string.
    let clear = [TextEdit::new(TextRange::new(0.into(), 4.into()), "")];
    assert_eq!(apply_edits("abcd", &clear), "");

    // Adjacent touching ranges.
    let adjacent = [
        TextEdit::new(TextRange::new(0.into(), 2.into()), "AA"),
        TextEdit::new(TextRange::new(2.into(), 4.into()), "BB"),
    ];
    assert_eq!(apply_edits("wxyz", &adjacent), "AABB");

    // Multi-byte UTF-8 replacement.
    let utf8 = "aé🦀z";
    let start = utf8.find('🦀').unwrap() as u32;
    let end = start + '🦀'.len_utf8() as u32;
    let replaced = apply_edits(
        utf8,
        &[TextEdit::new(
            TextRange::new(start.into(), end.into()),
            "中",
        )],
    );
    assert_eq!(replaced, "aé中z");
}

#[test]
fn lexed_constructors_and_token_offsets() {
    let empty = Lexed::empty();
    assert!(empty.tokens.is_empty());
    assert!(empty.offsets.is_empty());
    assert!(empty.diagnostics.is_empty());

    assert_eq!(token_offsets(&[]), Vec::<u32>::new());
    let sample = [
        Token::new(SyntaxKind::INT_KW, 3),
        Token::new(SyntaxKind::WHITESPACE, 1),
        Token::new(SyntaxKind::IDENT, 4),
    ];
    assert_eq!(token_offsets(&sample), vec![0, 3, 4]);

    let out = LexOutput {
        tokens: sample.to_vec(),
        diagnostics: Vec::new(),
    };
    let from_out = Lexed::from(out);
    assert_eq!(from_out.tokens.as_ref(), &sample);
    assert_eq!(from_out.offsets.as_ref(), &[0, 3, 4]);
    assert!(from_out.diagnostics.is_empty());

    let snap = TokenSnapshot::lex(Language::Java, Arc::from("int x;"));
    let shared = Lexed::from_snapshot(&snap);
    assert!(Arc::ptr_eq(&shared.tokens, snap.tokens_arc()));
    assert!(Arc::ptr_eq(&shared.offsets, snap.offsets_arc()));
    assert!(Arc::ptr_eq(&shared.diagnostics, snap.diagnostics_arc()));
}

#[test]
fn cursor_remaining_clone_eat_while_and_four_byte_utf8() {
    let mut cursor = Cursor::new("a🦀b");
    assert_eq!(cursor.remaining(), "a🦀b");
    assert_eq!(cursor.first(), 'a');
    assert_eq!(cursor.second(), '🦀');
    assert_eq!(cursor.third(), 'b');

    let cloned = cursor.clone();
    assert_eq!(cursor.advance(), 'a');
    assert_eq!(cursor.pos_within_token(), 1);
    assert_eq!(cursor.remaining(), "🦀b");
    assert_eq!(cloned.remaining(), "a🦀b");

    assert_eq!(cursor.advance(), '🦀');
    assert_eq!(cursor.pos_within_token(), 5);
    assert_eq!(cursor.remaining(), "b");

    cursor.eat_while(|c| c == 'z');
    assert_eq!(cursor.remaining(), "b");
    cursor.eat_while(|_| true);
    assert!(cursor.is_eof());
    assert_eq!(cursor.remaining(), "");
    assert_eq!(cursor.first(), '\0');
    assert_eq!(cursor.second(), '\0');
    assert_eq!(cursor.third(), '\0');
}

#[test]
#[should_panic(expected = "cursor advanced past EOF")]
fn cursor_advance_panics_at_eof() {
    let mut cursor = Cursor::new("");
    let _ = cursor.advance();
}

#[test]
fn float_literal_hex_and_decimal_edge_cases() {
    // Uppercase prefixes, exponent signs, suffixes, hex without dot.
    assert_eq!(double_literal_value("0X1p0"), Some(1.0));
    assert_eq!(double_literal_value("0xFp+2D"), Some(60.0));
    assert_eq!(double_literal_value("0xFp-2d"), Some(3.75));
    assert_eq!(float_literal_value("0X10P+1F"), Some(32.0f32));
    assert_eq!(float_literal_value("0xFp-2f"), Some(3.75f32));

    // >16 hex digits in whole part (triggers shift + sticky bit) and fraction part.
    assert_eq!(
        double_literal_value("0x10000000000000001p0"),
        Some((1u128 << 64) as f64)
    );
    assert_eq!(double_literal_value("0x1.00000000000000001p0"), Some(1.0));

    // Tie-to-even rounding UP when kept LSB is odd (vs down when even).
    assert_eq!(
        double_literal_value("0x1.00000000000018p0"),
        Some(f64::from_bits(0x3ff0_0000_0000_0002))
    );
    assert_eq!(
        float_literal_value("0x1.000003p0f"),
        Some(f32::from_bits(0x3f80_0002))
    );

    // Subnormal half-ULP boundary (drop == 64): exact tie rounds to 0.0, sticky rounds up to min subnormal.
    assert_eq!(double_literal_value("0x1p-1075"), Some(0.0));
    assert_eq!(
        double_literal_value("0x1.0000000000000001p-1075"),
        Some(f64::from_bits(1))
    );
    assert_eq!(float_literal_value("0x1p-150f"), Some(0.0f32));
    assert_eq!(
        float_literal_value("0x1.000001p-150f"),
        Some(f32::from_bits(1))
    );

    // Extreme exponents overflowing i64.
    assert_eq!(
        double_literal_value("0x1p99999999999999999999999"),
        Some(f64::INFINITY)
    );
    assert_eq!(
        double_literal_value("0x1p-99999999999999999999999"),
        Some(0.0)
    );
    assert_eq!(
        double_literal_value("0x0p-99999999999999999999999"),
        Some(0.0)
    );
    assert_eq!(
        float_literal_value("0x1p99999999999999999999999f"),
        Some(f32::INFINITY)
    );
    assert_eq!(
        float_literal_value("0x1p-99999999999999999999999f"),
        Some(0.0f32)
    );

    // Decimal exponents, underscores, overflow/underflow.
    assert_eq!(double_literal_value("1_000.5_0e+2D"), Some(100_050.0));
    assert_eq!(float_literal_value("1E-5f"), Some(1e-5f32));
    assert_eq!(double_literal_value("1e400"), Some(f64::INFINITY));
    assert_eq!(double_literal_value("1e-400"), Some(0.0));
    assert_eq!(float_literal_value("1e50f"), Some(f32::INFINITY));
    assert_eq!(float_literal_value("1e-50f"), Some(0.0f32));

    // Invalid inputs return None.
    for bad in [
        "",
        "abc",
        "0x1.5",
        "0x1g.0p0",
        "0x1.gp0",
        "0x1.2.3p0",
        "0x.p0",
    ] {
        assert_eq!(double_literal_value(bad), None, "double: {bad:?}");
        assert_eq!(float_literal_value(bad), None, "float: {bad:?}");
    }
}

#[test]
fn translate_unicode_escapes_and_java_cursor_boundaries() {
    let (chars, offsets) = translate_unicode_escapes("");
    assert!(chars.is_empty());
    assert_eq!(offsets, vec![0]);

    // Surrogate pair decodes to single scalar covering all 12 bytes.
    let (chars, offsets) = translate_unicode_escapes("\\uD83D\\uDE00x");
    assert_eq!(chars, vec!['😀', 'x']);
    assert_eq!(offsets, vec![0, 12, 13]);

    // High surrogate followed by non-low surrogate stays literal; following valid escape decodes.
    let (chars, offsets) = translate_unicode_escapes("\\uD83D\\u0041");
    assert_eq!(chars, vec!['\\', 'u', 'D', '8', '3', 'D', 'A']);
    assert_eq!(offsets, vec![0, 1, 2, 3, 4, 5, 6, 12]);

    // Lone low surrogate stays literal.
    let (chars, offsets) = translate_unicode_escapes("\\uDC00");
    assert_eq!(chars, vec!['\\', 'u', 'D', 'C', '0', '0']);
    assert_eq!(offsets, vec![0, 1, 2, 3, 4, 5, 6]);

    // Multi-u escape and backslash pairing (matching javac 27).
    let (chars, offsets) = translate_unicode_escapes("\\\\u0041");
    assert_eq!(chars, vec!['\\', '\\', 'u', '0', '0', '4', '1']);
    assert_eq!(offsets.last(), Some(&7));
    let (chars, _) = translate_unicode_escapes("\\\\\\u0041");
    assert_eq!(chars, vec!['\\', '\\', 'A']);
    let (chars, _) = translate_unicode_escapes("\\u005c\\u0041");
    assert_eq!(chars, vec!['\\', 'A']);
    let (chars, _) = translate_unicode_escapes("\\u005c\\\\u0041");
    assert_eq!(chars, vec!['\\', '\\', 'A']);

    // Malformed \u with 0..3 hex digits or '+' sign stays raw.
    for raw in ["\\u", "\\uZ", "\\u1", "\\u12", "\\u123", "\\u+001"] {
        let (chars, offsets) = translate_unicode_escapes(raw);
        let expected: Vec<char> = raw.chars().collect();
        assert_eq!(chars, expected, "raw: {raw:?}");
        assert_eq!(offsets.last(), Some(&(raw.len() as u32)));
    }

    // JavaLexerState::is_restartable depends strictly on in_escape_tail.
    assert!(JavaLexerState::INITIAL.is_restartable());
    for wb in [false, true] {
        for wu in [false, true] {
            for tail in [false, true] {
                let st = JavaLexerState {
                    was_backslash: wb,
                    was_unicode_escape: wu,
                    in_escape_tail: tail,
                };
                assert_eq!(st.is_restartable(), !tail, "{st:?}");
            }
        }
    }

    // JavaCursor lookahead at 0, 1, 2, 3 chars with multi-byte UTF-8 + escape.
    let mut cur = JavaCursor::new("é\\u0041🦀");
    cur.start_token();
    assert_eq!(cur.first(), 'é');
    assert_eq!(cur.second(), 'A');
    assert_eq!(cur.third(), '🦀');
    assert_eq!(cur.advance(), 'é');
    assert_eq!(cur.advance(), 'A');
    assert_eq!(cur.first(), '🦀');
    assert_eq!(cur.second(), '\0');
    assert_eq!(cur.third(), '\0');
    assert_eq!(cur.advance(), '🦀');
    assert!(cur.is_eof());
    assert_eq!(cur.pos_within_token(), 2 + 6 + 4);
    assert_eq!(cur.token_decoded_text(), "éA🦀");
}

#[test]
fn java_literal_whitespace_indent_text_block_and_escapes() {
    // Java Character.isWhitespace exact set vs non-breaking spaces.
    for ch in [
        '\t', '\n', '\u{000B}', '\u{000C}', '\r', '\u{001C}', '\u{001D}', '\u{001E}', '\u{001F}',
        ' ', '\u{1680}', '\u{2000}', '\u{2006}', '\u{2008}', '\u{200A}', '\u{2028}', '\u{2029}',
        '\u{205F}', '\u{3000}',
    ] {
        assert!(
            is_white(ch),
            "expected Java whitespace: U+{:04X}",
            ch as u32
        );
    }
    for ch in ['\u{00A0}', '\u{2007}', '\u{202F}', '\u{FEFF}', 'a', '0'] {
        assert!(!is_white(ch), "not Java whitespace: U+{:04X}", ch as u32);
    }

    assert!(is_blank(""));
    assert!(is_blank(" \t\u{3000}"));
    assert!(!is_blank("  x"));
    assert_eq!(indent(""), 0);
    assert_eq!(indent("  \tx"), 3);
    assert_eq!(indent("x"), 0);

    // text_block_content normalizes CRLF and CR to LF and rejects malformed blocks.
    assert_eq!(
        text_block_content("\"\"\"\r\n  a\r  b\r\n\"\"\""),
        Some("  a\n  b\n".to_string())
    );
    assert_eq!(text_block_content("\"\"\"no newline\"\"\""), None);
    assert_eq!(text_block_content("\"\"\"\nunclosed"), None);

    // Escapes: \b, \f, \r, 2-digit octal 4..=7, unknown escape, trailing \, CRLF text block,
    // deeper closing delimiter, malformed text block fallback.
    assert_eq!(
        java_string_value(SyntaxKind::STRING_LITERAL, r#""\b\f\r\400\77""#),
        JvmString::from("\u{0008}\u{000C}\r 0?")
    );
    assert_eq!(
        java_string_value(SyntaxKind::STRING_LITERAL, r#""\q""#),
        JvmString::from(r"\q")
    );
    assert_eq!(
        java_string_value(SyntaxKind::STRING_LITERAL, "\"abc\\"),
        JvmString::from("abc\\")
    );
    assert_eq!(
        java_string_value(SyntaxKind::TEXT_BLOCK, "\"\"\"\r\n  hi\r\n    \"\"\""),
        JvmString::from("hi\n")
    );
    assert_eq!(
        java_string_value(SyntaxKind::TEXT_BLOCK, "\"\"\"unterminated"),
        JvmString::from("unterminated")
    );

    // java_char_value edge cases.
    assert_eq!(java_char_value(r"'\b'"), 0x08);
    assert_eq!(java_char_value(r"'\f'"), 0x0C);
    assert_eq!(java_char_value(r"'\r'"), b'\r' as u16);
    assert_eq!(java_char_value(r"'\s'"), b' ' as u16);
    assert_eq!(java_char_value(r"'\''"), b'\'' as u16);
    assert_eq!(java_char_value(r#"'\"'"#), b'"' as u16);
    assert_eq!(java_char_value(r"'\\'"), b'\\' as u16);
    assert_eq!(java_char_value("'ab'"), b'a' as u16);
    assert_eq!(java_char_value("'😀'"), 0xD83D);
    assert_eq!(java_char_value("'a"), b'a' as u16);
    assert_eq!(java_char_value("'"), 0);
}
