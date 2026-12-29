// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Comprehensive test suite for the Java 21 lexer.
//!
//! This file covers: losslessness with errors, the diagnostic each malformed
//! literal reports, and property-based recovery tests.

use proptest::prelude::*;

use vlie_parser::lexer::java::token_stream;

// =============================================================================
// Error Recovery — Losslessness with Errors
// =============================================================================

#[test]
fn lossless_with_error_tokens() {
    let inputs = ["#", "@", "\x01", "\x1f"];
    for input in inputs {
        let output = token_stream(input);
        let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
        assert_eq!(total, input.len(), "input: {:?}", input.as_bytes());
    }
}

#[test]
fn lossless_with_unterminated_string() {
    let input = "\"hello\nworld";
    let output = token_stream(input);
    let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
    assert_eq!(total, input.len());
}

#[test]
fn lossless_with_unterminated_block_comment() {
    let input = "/* comment";
    let output = token_stream(input);
    let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
    assert_eq!(total, input.len());
}

#[test]
fn lossless_with_malformed_number() {
    let input = "0x";
    let output = token_stream(input);
    let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
    assert_eq!(total, input.len());
}

// =============================================================================
// Diagnostic Code Tests
// =============================================================================

// =============================================================================
// Newly Implemented Diagnostics
// =============================================================================

#[test]
fn number_hex_no_digits_emits_invalid_numeric_literal() {
    let output = token_stream("0x");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JInvalidNumericLiteral
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00011");
}

#[test]
fn number_binary_no_digits_emits_invalid_numeric_literal() {
    let output = token_stream("0b");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JInvalidNumericLiteral
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00011");
}

#[test]
fn zero_o_is_a_zero_literal_then_an_identifier() {
    // JLS 3.10.1 has no `0o` prefix, so the lexer reports nothing and leaves
    // the identifier to the parser, as javac does.
    let output = token_stream("0o17");
    let kinds: Vec<_> = output.tokens.iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        vec![
            vlie_common::SyntaxKind::INT_LITERAL,
            vlie_common::SyntaxKind::IDENT
        ]
    );
    assert!(output.diagnostics.is_empty());
}

/// javac 25 reports the malformed escape, `illegal.unicode.esc`, beside
/// whatever the literal's own shape breaks, so the escape is one diagnostic
/// among several.
#[test]
fn char_invalid_unicode_escape_emits_code() {
    let output = token_stream("'\\uGG'");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    let kinds: Vec<_> = output.diagnostics.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&vlie_parser::DiagnosticKind::JInvalidUnicodeEscape),
        "{kinds:?}"
    );
}

/// javac 25 reports both `illegal.unicode.esc` and `illegal.text.block.open`
/// for content on the opener's line.
#[test]
fn text_block_content_on_same_line_as_opener() {
    let output = token_stream("\"\"\"\\uGG\"\"\"");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::TEXT_BLOCK);
    let kinds: Vec<_> = output.diagnostics.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&vlie_parser::DiagnosticKind::JIllegalTextBlockOpen)
            && kinds.contains(&vlie_parser::DiagnosticKind::JInvalidUnicodeEscape),
        "{kinds:?}"
    );
}

// =============================================================================
// Error Recovery — New Diagnostics Tests
// =============================================================================

// IllegalLineEndInCharLit
// A char literal contains actual newline (not escaped) immediately after opening quote.

#[test]
fn char_literal_newline_immediately_after_opening_quote() {
    let output = token_stream("'\n");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JIllegalLineEndInCharLit
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00009");
}

#[test]
fn char_literal_cr_immediately_after_opening_quote() {
    let output = token_stream("'\r");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JIllegalLineEndInCharLit
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00009");
}

// MultipleSurrogates
// A char literal contains a supplementary Unicode character requiring 2 UTF-16 code units.

#[test]
fn char_literal_normal_ascii_no_multiple_surrogates() {
    let output = token_stream("'a'");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    assert_eq!(output.diagnostics.len(), 0);
}

// MalformedFpLit
// Multiple dots in a float (e.g., 1.2.3)

#[test]
fn float_multiple_dots_emits_malformed_fp_lit() {
    let output = token_stream("1.2.3");
    let has_malformed = output
        .diagnostics
        .iter()
        .any(|d| matches!(d.kind, vlie_parser::DiagnosticKind::JMalformedFpLit));
    assert!(has_malformed, "Expected MalformedFpLit for 1.2.3");
    let diag = output
        .diagnostics
        .iter()
        .find(|d| matches!(d.kind, vlie_parser::DiagnosticKind::JMalformedFpLit))
        .unwrap();
    assert_eq!(diag.kind.code(), "J00017");
}

#[test]
fn float_single_dot_no_malformed_fp_lit() {
    let output = token_stream("1.5");
    let has_malformed = output
        .diagnostics
        .iter()
        .any(|d| matches!(d.kind, vlie_parser::DiagnosticKind::JMalformedFpLit));
    assert!(!has_malformed, "Should not have MalformedFpLit for 1.5");
}

// Octal escapes end at the first character that can't extend them (JLS
// 3.10.7), so an `8` or `9` after one is an ordinary character.

#[test]
fn string_octal_escape_ends_before_digit_8() {
    let output = token_stream("\"\\78\"");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert!(output.diagnostics.is_empty());
}

#[test]
fn char_octal_escape_then_digit_8_is_two_characters() {
    // `'\78'` holds `\7` and `8`, two characters, which javac reports as an
    // unclosed character literal, and then reads the last quote as another.
    let output = token_stream("'\\78'");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    let kinds: Vec<_> = output.diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [vlie_common::DiagnosticKind::JUnterminatedString; 2]);
}

#[test]
fn octal_escape_takes_three_digits_only_below_four() {
    for (source, ok) in [("\"\\377\"", true), ("\"\\477\"", true), ("\"\\08\"", true)] {
        let output = token_stream(source);
        assert_eq!(output.diagnostics.is_empty(), ok, "{source}");
    }
}

// UnsupportedHexEscape
// \x without 2 hex digits following

#[test]
fn string_unsupported_hex_escape_single_digit() {
    let output = token_stream("\"\\x1\"");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnsupportedHexEscape
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00024");
}

#[test]
fn string_unsupported_hex_escape_no_digits() {
    let output = token_stream("\"\\x\"");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnsupportedHexEscape
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00024");
}

#[test]
fn string_unsupported_hex_escape_two_digits() {
    let output = token_stream("\"\\x1F\"");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnsupportedHexEscape
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00024");
}

// LexerInvalidHexDigits
// \x with non-hex digits

#[test]
fn string_unsupported_hex_escape_non_hex_digit() {
    let output = token_stream("\"\\xGH\"");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JUnsupportedHexEscape
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00024");
}

// =============================================================================
// Invalid digit diagnostics
// =============================================================================

#[test]
fn binary_literal_with_invalid_digit_reports_illegal_binary_digit() {
    // 0b012 — '2' is not a valid binary digit, but 0b0 is consumed
    let output = token_stream("0b012");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JIllegalBinaryDigit
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00015");
}

#[test]
fn octal_literal_with_invalid_digit_reports_illegal_octal_digit() {
    // 078 — '8' is not an octal digit of a leading-zero literal (JLS 3.10.1).
    let output = token_stream("078");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JIllegalOctalDigit
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00016");
}

// =============================================================================
// Char literal diagnostics
// =============================================================================

#[test]
fn empty_char_literal_reports_empty_char_literal() {
    let output = token_stream("''");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::JEmptyCharLiteral
    );
    assert_eq!(output.diagnostics[0].kind.code(), "J00008");
}

// =============================================================================
// Escape diagnostics
// =============================================================================

#[test]
fn single_digit_hex_escape_reports_unsupported_hex_escape() {
    // "\x1" — hex escape requires 2 digits
    let output = token_stream("\"\\x1\"");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert!(!output.diagnostics.is_empty());
    let has_hex_diag = output
        .diagnostics
        .iter()
        .any(|d| matches!(d.kind, vlie_parser::DiagnosticKind::JUnsupportedHexEscape));
    assert!(has_hex_diag, "Should have UnsupportedHexEscape for \\x1");
}

#[test]
fn unicode_escape_with_non_hex_digit_reports_invalid_unicode_escape() {
    // "\uGGGG" — G is not a hex digit
    let output = token_stream("\"\\uGGGG\"");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_LITERAL
    );
    assert!(!output.diagnostics.is_empty());
    let has_unicode_diag = output
        .diagnostics
        .iter()
        .any(|d| matches!(d.kind, vlie_parser::DiagnosticKind::JInvalidUnicodeEscape));
    assert!(
        has_unicode_diag,
        "Should have InvalidUnicodeEscape for \\uGGGG"
    );
}

// =============================================================================
// Error Recovery — Recovery does not panic
// =============================================================================

proptest! {
    #[test]
    fn prop_no_panic_on_all_ascii_bytes(input in "[\\x00-\\x7f]{0,200}") {
        let _ = token_stream(&input);
    }

    #[test]
    fn prop_lossless_with_error_any_ascii(input in "[\\x00-\\x7f]{0,200}") {
        let output = token_stream(&input);
        prop_assert!(output.tokens.iter().all(|t| t.len > 0));
        let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
        prop_assert_eq!(total, input.len());
    }

    #[test]
    fn prop_lossless_progress_on_utf8(input in "\\PC{0,120}") {
        let output = token_stream(&input);
        prop_assert!(output.tokens.iter().all(|t| t.len > 0));
        let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
        prop_assert_eq!(total, input.len());
    }

    #[test]
    fn prop_is_erroneous_no_panic(input in "[\\x00-\\x7f]{0,100}") {
        let output = token_stream(&input);
        for token in &output.tokens {
            // Should not panic
            let _ = token.is_erroneous();
        }
    }
}
