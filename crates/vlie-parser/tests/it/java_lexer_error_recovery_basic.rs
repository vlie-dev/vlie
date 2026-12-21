// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Comprehensive test suite for the Java 21 lexer.
//!
//! This file covers: error recovery for malformed numeric literals, invalid
//! escape sequences, expected-digit diagnostics, unterminated strings, text
//! blocks, char literals, block comments, unexpected characters, and the
//! is_erroneous() helper.

use vlie_parser::lexer::java::token_stream;

// =============================================================================
// Error Recovery — Malformed Numeric Literals
// =============================================================================

#[test]
fn number_hex_no_digits() {
    // 0x without hex digits — one INT_LITERAL "0x" with an invalid-literal diagnostic
    let output = token_stream("0x");
    assert_eq!(output.tokens.len(), 1);
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JInvalidNumericLiteral
    );
}

#[test]
fn number_hex_partial_digits() {
    // 0xG — G is not hex, lexer produces 0x (INT) + G (IDENT)
    let output = token_stream("0xG");
    assert_eq!(output.tokens.len(), 2);
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
    assert_eq!(output.tokens[1].kind, vlie_common::SyntaxKind::IDENT);
}

#[test]
fn number_binary_no_digits() {
    // 0b without binary digits — lexer produces INT_LITERAL "0b"
    let output = token_stream("0b");
    assert_eq!(output.tokens.len(), 1);
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
}

#[test]
fn zero_o_lexes_as_zero_then_identifier() {
    let output = token_stream("0o");
    assert_eq!(output.tokens.len(), 2);
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
    assert_eq!(output.tokens[1].kind, vlie_common::SyntaxKind::IDENT);
}

#[test]
fn number_double_dot() {
    // 1.2.3 — the lexer takes 1.2 as one literal and .3 as another
    let output = token_stream("1.2.3");
    let kinds: Vec<_> = output.tokens.iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        vec![
            vlie_common::SyntaxKind::DOUBLE_LITERAL,
            vlie_common::SyntaxKind::DOUBLE_LITERAL
        ]
    );
}

#[test]
fn number_underscore_end() {
    // Number ending with underscore: 123_ — lexer accepts without warning
    let output = token_stream("123_");
    assert_eq!(output.tokens.len(), 1);
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
}

#[test]
fn number_leading_underscore() {
    // _123 is not a number, it's IDENT
    let output = token_stream("_123");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::IDENT);
}

#[test]
fn number_hex_underscore_end() {
    // 0xFF_ — lexer accepts without warning
    let output = token_stream("0xFF_");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
}

// =============================================================================
// Error Recovery — Invalid Escape Sequences
// =============================================================================

#[test]
fn string_invalid_escape_q() {
    // \q is not a valid escape
    let output = token_stream(r#""hello\qworld""#);
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JInvalidEscape
    );
}

#[test]
fn string_invalid_unicode_escape() {
    // \uZZZZ is invalid if Z is not hex digit → InvalidUnicodeEscape
    let output = token_stream(r#""\uGGGG""#);
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JInvalidUnicodeEscape
    );
}

#[test]
fn string_incomplete_unicode_escape() {
    // \u12 without 4 hex digits → LexerInvalidHexDigits (E0107)
    let output = token_stream(r#""\u12""#);
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JLexerInvalidHexDigits
    );
}

#[test]
fn char_invalid_escape() {
    // '\q' is invalid
    let output = token_stream("'\\q'");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JInvalidEscape
    );
}

#[test]
fn string_escape_at_end_of_input() {
    // Trailing backslash at EOF
    let output = token_stream(r#""hello\"#);
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert!(!output.diagnostics.is_empty());
}

// =============================================================================
// Error Recovery — Expected Digit
// =============================================================================

#[test]
fn float_missing_exponent_digits() {
    let output = token_stream("1.e");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::DOUBLE_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JExpectedDigit
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00013");
}

#[test]
fn float_missing_exponent_digits_after_sign() {
    let output = token_stream("1.e+");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::DOUBLE_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JExpectedDigit
    );
}

#[test]
fn hex_float_missing_exponent_digits() {
    let output = token_stream("0x1.p");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::DOUBLE_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JExpectedDigit
    );
}

// =============================================================================
// Error Recovery — Unterminated Strings
// =============================================================================

#[test]
fn string_unterminated_at_eof() {
    let output = token_stream("\"hello world");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedString
    );
}

#[test]
fn string_unterminated_at_newline() {
    let output = token_stream("\"hello\nworld\"");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedString
    );
}

#[test]
fn string_unterminated_cr() {
    let output = token_stream("\"hello\rworld\"");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedString
    );
}

// =============================================================================
// Error Recovery — Unterminated Text Block
// =============================================================================

#[test]
fn text_block_unterminated_eof() {
    let output = token_stream("\"\"\"\nhello");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::TEXT_BLOCK);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedTextBlock
    );
}

#[test]
fn text_block_incomplete_close() {
    // """" is a valid empty text block, but """"x is not
    // So just """ with no closing """ is unterminated
    let output = token_stream("\"\"\"\nhello\"\"");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::TEXT_BLOCK);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedTextBlock
    );
}

// =============================================================================
// Error Recovery — Unterminated Char Literal
// =============================================================================

#[test]
fn char_unterminated_eof() {
    let output = token_stream("'a");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedString
    );
}

#[test]
fn char_unterminated_newline() {
    let output = token_stream("'a\n");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedString
    );
}

#[test]
fn char_single_quote_at_eof() {
    // Lone ' at EOF — lexer handles gracefully
    let output = token_stream("'");
    assert!(
        output.tokens.is_empty() || output.tokens[0].kind == vlie_common::SyntaxKind::CHAR_LITERAL
    );
}

// =============================================================================
// Error Recovery — Unterminated Block Comment
// =============================================================================

#[test]
fn block_comment_unterminated_eof() {
    let output = token_stream("/* comment");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::BLOCK_COMMENT
    );
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedBlockComment
    );
}

#[test]
fn doc_comment_unterminated_eof() {
    let output = token_stream("/** doc");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::DOC_COMMENT);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedBlockComment
    );
}

#[test]
fn block_comment_unterminated_multiline() {
    let output = token_stream("/* line1\nline2\nline3");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::BLOCK_COMMENT
    );
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnterminatedBlockComment
    );
}

// =============================================================================
// Error Recovery — Unexpected Characters
// =============================================================================

#[test]
fn error_ctrl_char() {
    // Ctrl characters (except tab, newline, cr) are illegal
    for c in ['\x01', '\x02', '\x03', '\x1f'] {
        let input = c.to_string();
        let output = token_stream(&input);
        assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::ERROR);
        assert_eq!(
            output.diagnostics[0].kind,
            vlie_parser::DiagnosticKind::JIllegalChar
        );
    }
}

#[test]
fn error_high_unicode() {
    // High unicode that is not valid identifier start
    let output = token_stream("\u{FFFE}x");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::ERROR);
    assert_eq!(output.tokens[0].len, 3);
}

#[test]
fn error_at_sign_valid_annotation() {
    // @ is a valid Java annotation marker, not an error
    let output = token_stream("@Override");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::AT);
    assert_eq!(output.tokens[1].kind, vlie_common::SyntaxKind::IDENT);
}

#[test]
fn error_dollar_valid_ident_char() {
    // $ is a valid Java identifier character (not an error)
    let output = token_stream("a$b");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::IDENT);
    assert_eq!(output.tokens[0].len, 3);
}

#[test]
fn error_hash_not_identifier() {
    // # is not valid in Java identifiers, produces ERROR
    let output = token_stream("a#b");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::IDENT); // "a"
    assert_eq!(output.tokens[1].kind, vlie_common::SyntaxKind::ERROR); // "#"
    assert_eq!(output.tokens[2].kind, vlie_common::SyntaxKind::IDENT); // "b"
}

#[test]
fn multiple_errors_recovery() {
    // Multiple errors in sequence — lexer should continue
    let output = token_stream("#\x01\x02\x03");
    assert_eq!(output.tokens.len(), 4);
    for token in &output.tokens {
        assert_eq!(token.kind, vlie_common::SyntaxKind::ERROR);
    }
}

// =============================================================================
// Error Recovery — is_erroneous() Helper
// =============================================================================

#[test]
fn token_is_erroneous_error_token() {
    let token = vlie_common::SyntaxKind::ERROR;
    let t = vlie_parser::lexer::Token::new(token, 1);
    assert!(t.is_erroneous());
}

#[test]
fn token_is_erroneous_normal_ident() {
    let output = token_stream("hello");
    assert!(!output.tokens[0].is_erroneous());
}

#[test]
fn token_is_erroneous_keyword() {
    let output = token_stream("class");
    assert!(!output.tokens[0].is_erroneous());
}

#[test]
fn token_is_erroneous_normal_string() {
    let output = token_stream("\"hello\"");
    assert!(!output.tokens[0].is_erroneous());
}

#[test]
fn token_is_erroneous_normal_number() {
    let output = token_stream("123");
    assert!(!output.tokens[0].is_erroneous());
}

#[test]
fn token_is_erroneous_unterminated_string_still_not_erroneous_kind() {
    // Unterminated strings are STRING_LITERAL kind (not ERROR), so is_erroneous() is false.
    // The parser should consult diagnostics to detect unterminated strings.
    let output = token_stream("\"hello");
    assert!(!output.tokens[0].is_erroneous());
    assert!(!output.diagnostics.is_empty());
}

#[test]
fn token_is_erroneous_error_kind_all_cases() {
    // All single-byte invalid chars produce ERROR with is_erroneous() = true
    for c in ['\x00', '\x01', '\x04', '\x1f'] {
        let input = c.to_string();
        let output = token_stream(&input);
        assert!(
            output.tokens[0].is_erroneous(),
            "char {:?} should be erroneous",
            c
        );
    }
}
