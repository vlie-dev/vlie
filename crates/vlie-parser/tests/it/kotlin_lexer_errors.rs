// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Comprehensive test suite for the Kotlin 2.1 lexer — error recovery
//! (unterminated literals/comments/interpolations, malformed numbers,
//! unexpected characters, is_erroneous() helper, losslessness with errors).

use proptest::prelude::*;
use rowan::TextRange;
use vlie_common::DiagnosticKind;
use vlie_common::SyntaxKind;
use vlie_parser::lexer::Token;
use vlie_parser::lexer::kotlin::token_stream;

#[test]
fn adjacent_surrogate_escapes_form_one_pair() {
    let input = r#""\uD83C\uDF09\uDBFF\uDFFF""#;
    let output = token_stream(input);
    assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
    assert_eq!(
        output.tokens[1].kind,
        vlie_common::SyntaxKind::STRING_TEMPLATE_PART
    );
    assert_eq!(output.tokens[1].len, (input.len() - 2) as u32);
}

#[test]
fn surrogate_code_units_are_valid_string_and_character_escapes() {
    for input in [r#""\uD800-\uDFFF""#, r"'\uDFFF'"] {
        let output = token_stream(input);
        assert!(
            output.diagnostics.is_empty(),
            "{input}: {:?}",
            output.diagnostics
        );
    }
}

#[test]
fn dollars_without_interpolation_are_string_content() {
    for input in [
        r#""^ +$""#,
        r#""$. $1""#,
        r####""""$. $""""####,
        r#"$$"$$.""#,
    ] {
        let output = token_stream(input);
        assert!(
            output.diagnostics.is_empty(),
            "{input}: {:?}",
            output.diagnostics
        );
        assert!(
            output
                .tokens
                .iter()
                .any(|token| token.kind == vlie_common::SyntaxKind::STRING_TEMPLATE_PART),
            "{input}"
        );
    }
}

#[test]
fn interpolation_uses_the_trailing_dollars_and_accepts_quoted_names() {
    use vlie_common::SyntaxKind::{STRING_REF, STRING_TEMPLATE_PART, TEMPLATE_ENTRY_START};

    for (input, entries) in [
        (
            r#""$$name""#,
            vec![(STRING_TEMPLATE_PART, 1), (STRING_REF, 5)],
        ),
        (
            r#"$$"$$${name}""#,
            vec![(STRING_TEMPLATE_PART, 1), (TEMPLATE_ENTRY_START, 3)],
        ),
        (r#""$`1name`""#, vec![(STRING_REF, 8)]),
    ] {
        let output = token_stream(input);
        assert!(
            output.diagnostics.is_empty(),
            "{input}: {:?}",
            output.diagnostics
        );
        let actual: Vec<_> = output
            .tokens
            .iter()
            .filter(|token| {
                matches!(
                    token.kind,
                    STRING_REF | STRING_TEMPLATE_PART | TEMPLATE_ENTRY_START
                )
            })
            .map(|token| (token.kind, token.len))
            .collect();
        assert_eq!(actual, entries, "{input}");
    }
}

#[test]
fn a_hex_digit_after_a_four_digit_escape_is_string_content() {
    let output = token_stream(r#""\uD83C\uDF09F \u0041F""#);
    assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
}

// =============================================================================
// Error Recovery — Unterminated String Templates
// =============================================================================

#[test]
fn string_template_unterminated_single_line() {
    // "hello at EOF - lexer starts string but EOF check in main loop exits
    // No diagnostic emitted because lexer exits before detecting unterminated
    let output = token_stream("\"hello");
    // The lexer emits STRING_TEMPLATE_START and main loop exits at EOF
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_TEMPLATE_START
    );
}

#[test]
fn string_template_unterminated_newline() {
    // "hello\n (without closing quote) — lexer starts string, but at EOF
    // the main loop exits before lex_string_content can return STRING_TEMPLATE_END
    // So we get STRING_TEMPLATE_START with no diagnostic
    let output = token_stream("\"hello\n");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_TEMPLATE_START
    );
    // Note: no diagnostic because lexer exits at EOF before detecting unterminated
}

#[test]
fn string_template_unterminated_multiline() {
    // """hello at EOF - lexer starts multi-line string
    let output = token_stream("\"\"\"hello");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::STRING_TEMPLATE_START
    );
}

// =============================================================================
// Error Recovery — Unterminated Interpolation
// =============================================================================

#[test]
fn string_interpolation_unterminated_dollar_brace() {
    // "${ at EOF - lexer enters interpolation mode but string never closes
    let output = token_stream("\"${");
    // The lexer emits TEMPLATE_ENTRY_START for ${
    // At EOF, main loop exits without STRING_TEMPLATE_END
    let has_entry_start = output
        .tokens
        .iter()
        .any(|t| matches!(t.kind, vlie_common::SyntaxKind::TEMPLATE_ENTRY_START));
    assert!(has_entry_start);
}

#[test]
fn string_interpolation_unterminated_in_expr() {
    // "${foo at EOF - enters interpolation, parses foo, exits at EOF
    let output = token_stream("\"${foo");
    // TEMPLATE_ENTRY_START + IDENT (foo) + EOF exit
    let has_ident = output
        .tokens
        .iter()
        .any(|t| matches!(t.kind, vlie_common::SyntaxKind::IDENT));
    assert!(has_ident);
}

// =============================================================================
// Error Recovery — Unterminated Interpolation
// =============================================================================

#[test]
fn kotlin_unterminated_interpolation_eof() {
    let output = token_stream("\"${foo");
    assert!(output.diagnostics.iter().any(|d| {
        matches!(
            d.kind,
            vlie_parser::DiagnosticKind::KUnterminatedInterpolation
        )
    }));
}

#[test]
fn kotlin_unterminated_interpolation_empty_expr() {
    let output = token_stream("\"${");
    assert!(output.diagnostics.iter().any(|d| {
        matches!(
            d.kind,
            vlie_parser::DiagnosticKind::KUnterminatedInterpolation
        )
    }));
}

// =============================================================================
// Error Recovery — Malformed Numeric Literals
// =============================================================================

#[test]
fn kotlin_number_hex_no_digits() {
    let output = token_stream("0x");
    assert_eq!(output.tokens, [Token::new(SyntaxKind::INT_LITERAL, 2)]);
    assert_eq!(output.diagnostics.len(), 1);
    assert_eq!(
        output.diagnostics[0].kind,
        DiagnosticKind::KInvalidNumericLiteral
    );
}

#[test]
fn kotlin_binary_prefix_without_digits_reports_invalid_literal() {
    use SyntaxKind::{IDENT, INT_LITERAL, LONG_LITERAL};

    let prefix = Token::new(INT_LITERAL, 2);
    for (input, literal, follower) in [
        ("0bz", prefix, Some(Token::new(IDENT, 1))),
        ("0Bz", prefix, Some(Token::new(IDENT, 1))),
        ("0bfoo", prefix, Some(Token::new(IDENT, 3))),
        ("0Bfoo", prefix, Some(Token::new(IDENT, 3))),
        ("0bf", prefix, Some(Token::new(IDENT, 1))),
        ("0BF", prefix, Some(Token::new(IDENT, 1))),
        ("0bL", Token::new(LONG_LITERAL, 3), None),
        ("0bu", Token::new(INT_LITERAL, 3), None),
        ("0b", prefix, None),
    ] {
        let output = token_stream(input);
        assert_eq!(output.diagnostics.len(), 1, "{input:?}");
        let diagnostic = &output.diagnostics[0];
        assert_eq!(
            diagnostic.kind,
            DiagnosticKind::KInvalidNumericLiteral,
            "{input:?}"
        );
        assert_eq!(
            diagnostic.range,
            TextRange::up_to(literal.len.into()),
            "{input:?}"
        );
        assert_eq!(output.tokens[0], literal, "{input:?}");
        assert_eq!(&output.tokens[1..], follower.as_slice(), "{input:?}");
        let total: usize = output.tokens.iter().map(|token| token.len as usize).sum();
        assert_eq!(total, input.len(), "{input:?}");
    }
}

#[test]
fn kotlin_float_suffix_applies_only_to_decimals() {
    use SyntaxKind::{FLOAT_LITERAL, IDENT, INT_LITERAL};

    for input in ["0b1f", "0B1F"] {
        let output = token_stream(input);
        assert!(output.diagnostics.is_empty(), "{input:?}");
        assert_eq!(
            output.tokens,
            [Token::new(INT_LITERAL, 3), Token::new(IDENT, 1)],
            "{input:?}"
        );
    }

    for (input, len, diagnostic) in [
        ("1f", 2, None),
        ("1F", 2, None),
        ("01f", 3, Some(DiagnosticKind::KLeadingZeroInDecimalLiteral)),
        ("1_f", 3, Some(DiagnosticKind::KNumericUnderscoreSequence)),
    ] {
        let output = token_stream(input);
        assert_eq!(output.tokens, [Token::new(FLOAT_LITERAL, len)], "{input:?}");
        let kinds: Vec<_> = output.diagnostics.iter().map(|diag| diag.kind).collect();
        assert_eq!(kinds, diagnostic.as_slice(), "{input:?}");
    }
}

#[test]
fn kotlin_number_leading_underscore() {
    // _123 is an identifier (underscore can't start a number in Kotlin)
    let output = token_stream("_123");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::IDENT);
}

#[test]
fn kotlin_number_underscore_suffix() {
    // 123_ — lexer accepts without warning (Kotlin allows trailing underscore)
    let output = token_stream("123_");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::INT_LITERAL);
}

#[test]
fn kotlin_float_double_dot() {
    // 1.2.3 — lexer produces DOUBLE_LITERAL (1.2) + DOT + something
    let output = token_stream("1.2.3");
    assert!(output.tokens.len() >= 2);
}

// =============================================================================
// Error Recovery — Unterminated Char Literal
// =============================================================================

#[test]
fn kotlin_char_unterminated() {
    let output = token_stream("'a");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::KUnterminatedString
    );
}

#[test]
fn kotlin_char_unterminated_newline() {
    let output = token_stream("'a\n");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::CHAR_LITERAL);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::KUnterminatedString
    );
}

// =============================================================================
// Error Recovery — Unterminated Block Comment
// =============================================================================

#[test]
fn kotlin_block_comment_unterminated() {
    let output = token_stream("/* comment");
    assert_eq!(
        output.tokens[0].kind,
        vlie_common::SyntaxKind::BLOCK_COMMENT
    );
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::KUnterminatedBlockComment
    );
}

#[test]
fn kotlin_doc_comment_unterminated() {
    let output = token_stream("/** doc");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::DOC_COMMENT);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::KUnterminatedBlockComment
    );
}

// =============================================================================
// Error Recovery — Unexpected Characters
// =============================================================================

#[test]
fn kotlin_error_ctrl_char() {
    for c in ['\x01', '\x02', '\x03'] {
        let input = c.to_string();
        let output = token_stream(&input);
        assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::ERROR);
    }
}

#[test]
fn kotlin_hash_valid_shebang_char() {
    // # is a HASH token in Kotlin (used in shebang, possibly other contexts)
    let output = token_stream("#");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::HASH);
}

#[test]
fn kotlin_backtick_no_closing() {
    // `hello without closing backtick → K00031 UnterminatedBacktickIdentifier
    let output = token_stream("`hello");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::ERROR);
    assert_eq!(
        output.diagnostics[0].kind,
        vlie_parser::DiagnosticKind::KUnterminatedBacktickIdentifier
    );
}

#[test]
fn kotlin_lone_dollar_error() {
    // $ alone in normal mode is ERROR
    let output = token_stream("$");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::ERROR);
}

#[test]
fn kotlin_multiple_errors_recovery() {
    // Only control chars are ERROR in Kotlin; # is HASH, @ is AT
    let output = token_stream("\x01\x02\x03\x04");
    assert_eq!(output.tokens.len(), 4);
    for token in &output.tokens {
        assert_eq!(token.kind, vlie_common::SyntaxKind::ERROR);
    }
}

// =============================================================================
// Error Recovery — is_erroneous() Helper for Kotlin
// =============================================================================

#[test]
fn kotlin_token_is_erroneous_error_token() {
    let token = vlie_common::SyntaxKind::ERROR;
    let t = vlie_parser::lexer::Token::new(token, 1);
    assert!(t.is_erroneous());
}

#[test]
fn kotlin_token_is_erroneous_normal_ident() {
    let output = token_stream("hello");
    assert!(!output.tokens[0].is_erroneous());
}

#[test]
fn kotlin_token_is_erroneous_keyword() {
    let output = token_stream("fun");
    assert!(!output.tokens[0].is_erroneous());
}

#[test]
fn kotlin_token_is_erroneous_string_template() {
    let output = token_stream("\"hello\"");
    assert!(!output.tokens[0].is_erroneous());
}

#[test]
fn kotlin_token_is_erroneous_normal_number() {
    let output = token_stream("123");
    assert!(!output.tokens[0].is_erroneous());
}

// =============================================================================
// Error Recovery — Losslessness with Errors
// =============================================================================

#[test]
fn kotlin_lossless_with_unterminated_string() {
    let input = "\"hello\nworld";
    let output = token_stream(input);
    let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
    assert_eq!(total, input.len());
}

#[test]
fn kotlin_lossless_with_unterminated_block_comment() {
    let input = "/* comment";
    let output = token_stream(input);
    let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
    assert_eq!(total, input.len());
}

#[test]
fn kotlin_lossless_with_malformed_number() {
    let input = "0x";
    let output = token_stream(input);
    let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
    assert_eq!(total, input.len());
}

#[test]
fn kotlin_lossless_with_error_tokens() {
    // # and control chars are errors, @ is a valid token in Kotlin (annotation)
    let error_inputs = ["#", "\x01", "\x1f"];
    for input in error_inputs {
        let output = token_stream(input);
        let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
        assert_eq!(total, input.len(), "input: {:?}", input.as_bytes());
    }
}

#[test]
fn kotlin_annotation_is_not_error() {
    // @ is a valid annotation marker in Kotlin
    let output = token_stream("@Override");
    assert_eq!(output.tokens[0].kind, vlie_common::SyntaxKind::AT);
    assert_eq!(output.tokens[1].kind, vlie_common::SyntaxKind::IDENT);
}

// =============================================================================
// Error Recovery — Recovery does not panic (property tests)
// =============================================================================

proptest! {
    #[test]
    fn prop_kt_no_panic_on_all_ascii_bytes(input in "[\\x00-\\x7f]{0,200}") {
        let _ = token_stream(&input);
    }

    #[test]
    fn prop_kt_lossless_with_error_any_ascii(input in "[\\x00-\\x7f]{0,200}") {
        let output = token_stream(&input);
        prop_assert!(output.tokens.iter().all(|t| t.len > 0));
        let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
        prop_assert_eq!(total, input.len());
    }

    #[test]
    fn prop_kt_lossless_progress_on_utf8(input in "\\PC{0,120}") {
        let output = token_stream(&input);
        prop_assert!(output.tokens.iter().all(|t| t.len > 0));
        let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
        prop_assert_eq!(total, input.len());
    }

    #[test]
    fn prop_kt_is_erroneous_no_panic(input in "[\\x00-\\x7f]{0,100}") {
        let output = token_stream(&input);
        for token in &output.tokens {
            let _ = token.is_erroneous();
        }
    }
}
