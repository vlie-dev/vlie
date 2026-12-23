// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin numeric literal tokens.
//!
//! The token shapes follow the Kotlin lexical grammar:
//!
//! ```text
//! IntegerLiteral = Digit (Digit | '_')* Suffix
//!                | '0' [xX] (HexDigit | '_')* Suffix
//!                | '0' [bB] (Digit | '_')* Suffix
//! Suffix         = [uU]? [lL]?
//! DoubleLiteral  = Digits? '.' Digits Exponent? [fF]?
//!                | Digits (Exponent [fF]? | [fF])
//! Exponent       = [eE] [+-]? (Digit | '_')*
//! ```
//!
//! A token keeps its full text even when it is malformed, and the lexer reports
//! one diagnostic for it. Underscores may separate digits anywhere, repeated
//! or not, but no digit group may start or end with one. Range checks belong to
//! the syntax analysis (`analysis/kotlin/literals.rs`).

use vlie_common::{DiagnosticKind, SyntaxKind};

use super::super::cursor::Cursor;

/// Lexes a numeric literal that starts with an ASCII digit.
pub(super) fn lex_number_kotlin(cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
    let start = cursor.remaining();
    if cursor.first() == '0' {
        match cursor.second() {
            'x' | 'X' => return lex_radix(cursor, start, Radix::Hex),
            'b' | 'B' => return lex_radix(cursor, start, Radix::Binary),
            _ => {}
        }
    }
    eat_digits(cursor);
    if cursor.first() == '.' && cursor.second().is_ascii_digit() {
        cursor.advance();
        return lex_fraction(cursor, start);
    }
    if matches!(cursor.first(), 'e' | 'E' | 'f' | 'F') {
        return lex_float_tail(cursor, start);
    }

    let digits = consumed(start, cursor);
    let (kind, suffix_diag) = lex_int_suffix(cursor);
    let text = consumed(start, cursor);
    let diag = if has_leading_zero(digits) {
        Some(DiagnosticKind::KLeadingZeroInDecimalLiteral)
    } else if int_has_illegal_underscore(text) {
        Some(DiagnosticKind::KNumericUnderscoreSequence)
    } else {
        suffix_diag
    };
    (kind, diag)
}

/// Lexes a floating-point literal that starts with `.`, as in `.5` or `.5e3f`.
pub(super) fn lex_number_after_dot(cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
    let start = cursor.remaining();
    cursor.advance(); // '.'
    lex_fraction(cursor, start)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Radix {
    Hex,
    Binary,
}

/// Consumes `Digit (Digit | '_')*` or nothing when no digit comes first.
fn eat_digits(cursor: &mut Cursor) {
    if cursor.first().is_ascii_digit() {
        cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
    }
}

/// Text consumed since `start`.
fn consumed<'a>(start: &'a str, cursor: &Cursor<'a>) -> &'a str {
    let len = start.len().saturating_sub(cursor.remaining().len());
    start.get(..len).unwrap_or(start)
}

/// Continues after the fractional `.`: digits, an optional exponent and suffix.
fn lex_fraction(cursor: &mut Cursor, start: &str) -> (SyntaxKind, Option<DiagnosticKind>) {
    eat_digits(cursor);
    lex_float_tail(cursor, start)
}

/// Consumes an optional exponent and `f` suffix and reports the first defect.
fn lex_float_tail(cursor: &mut Cursor, start: &str) -> (SyntaxKind, Option<DiagnosticKind>) {
    let mut exponent_diag = None;
    if matches!(cursor.first(), 'e' | 'E') {
        cursor.advance();
        if matches!(cursor.first(), '+' | '-') {
            cursor.advance();
        }
        let exponent_start = cursor.remaining();
        cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
        let exponent = consumed(exponent_start, cursor);
        if !exponent.bytes().any(|b| b.is_ascii_digit()) {
            exponent_diag = Some(DiagnosticKind::KExpectedDigit);
        }
    }
    let kind = if matches!(cursor.first(), 'f' | 'F') {
        cursor.advance();
        SyntaxKind::FLOAT_LITERAL
    } else {
        SyntaxKind::DOUBLE_LITERAL
    };
    let text = consumed(start, cursor);
    let diag = exponent_diag
        .or_else(|| float_has_illegal_underscore(text).then_some(DiagnosticKind::KMalformedFpLit));
    (kind, diag)
}

/// Lexes `0x…` or `0b…` with its integer suffix.
fn lex_radix(
    cursor: &mut Cursor,
    start: &str,
    radix: Radix,
) -> (SyntaxKind, Option<DiagnosticKind>) {
    cursor.advance(); // '0'
    cursor.advance(); // 'x' / 'b'
    let before = cursor.remaining().len();
    let mut illegal_binary_digit = false;
    match radix {
        Radix::Hex => cursor.eat_while(|c| c.is_ascii_hexdigit() || c == '_'),
        Radix::Binary => {
            while cursor.first().is_ascii_digit() || cursor.first() == '_' {
                illegal_binary_digit |= matches!(cursor.first(), '2'..='9');
                cursor.advance();
            }
        }
    }
    let digits_consumed = before > cursor.remaining().len();
    let (kind, suffix_diag) = lex_int_suffix(cursor);
    let text = consumed(start, cursor);

    if illegal_binary_digit {
        return (kind, Some(DiagnosticKind::KIllegalBinaryDigit));
    }
    if !digits_consumed {
        let next = cursor.first();
        if radix == Radix::Hex && (next.is_alphanumeric() || next == '_') {
            return (kind, Some(DiagnosticKind::KExpectedHexDigit));
        }
        return (kind, Some(DiagnosticKind::KInvalidNumericLiteral));
    }
    if int_has_illegal_underscore(text) {
        return (kind, Some(DiagnosticKind::KNumericUnderscoreSequence));
    }
    (kind, suffix_diag)
}

/// Consumes an integer suffix (`[uU]? [lL]?`) and classifies the literal.
///
/// Lowercase `l` is confusable with the digit `1`, so kotlinc rejects it
/// (`"Use 'L' instead of 'l'"`); [`DiagnosticKind::KWrongLongSuffix`] flags it
/// without changing the token kind.
fn lex_int_suffix(cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
    let unsigned = matches!(cursor.first(), 'u' | 'U');
    if unsigned {
        cursor.advance();
    }
    let long_diag = match cursor.first() {
        'l' => Some(Some(DiagnosticKind::KWrongLongSuffix)),
        'L' => Some(None),
        _ => None,
    };
    if long_diag.is_some() {
        cursor.advance();
    }
    let kind = match (unsigned, long_diag.is_some()) {
        (false, false) => SyntaxKind::INT_LITERAL,
        (false, true) => SyntaxKind::LONG_LITERAL,
        (true, false) => SyntaxKind::UINT_LITERAL,
        (true, true) => SyntaxKind::ULONG_LITERAL,
    };
    (kind, long_diag.flatten())
}

/// A decimal integer whose digits start with `0` and continue with more digits.
fn has_leading_zero(digits: &str) -> bool {
    let mut bytes = digits.bytes();
    bytes.next() == Some(b'0') && bytes.any(|b| b.is_ascii_digit())
}

/// kotlinc's integer underscore rule: after dropping a `0x`/`0b` prefix and one
/// trailing `l`/`L`, the text must neither start nor end with `_`.
fn int_has_illegal_underscore(text: &str) -> bool {
    let body = text
        .get(..2)
        .filter(|prefix| prefix.eq_ignore_ascii_case("0x") || prefix.eq_ignore_ascii_case("0b"))
        .and_then(|_| text.get(2..))
        .unwrap_or(text);
    let body = body.strip_suffix(['l', 'L']).unwrap_or(body);
    body.starts_with('_') || body.ends_with('_')
}

/// kotlinc's floating-point underscore rule: no digit group (whole part,
/// fraction or exponent) may start or end with `_`.
fn float_has_illegal_underscore(text: &str) -> bool {
    text.split(['.', 'e', 'E', '+', '-', 'f', 'F'])
        .any(|group| group.starts_with('_') || group.ends_with('_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(text: &str) -> (SyntaxKind, Option<DiagnosticKind>, usize) {
        let mut cursor = Cursor::new(text);
        let result = if text.starts_with('.') {
            lex_number_after_dot(&mut cursor)
        } else {
            lex_number_kotlin(&mut cursor)
        };
        (result.0, result.1, text.len() - cursor.remaining().len())
    }

    /// Token kinds and diagnostics recorded from kotlinc 2.4.20 verdicts:
    /// accepted literals carry no diagnostic.
    #[test]
    fn literal_shapes_match_kotlinc() {
        use DiagnosticKind as D;
        use SyntaxKind as K;
        let cases: &[(&str, K, Option<D>, usize)] = &[
            ("0123.5", K::DOUBLE_LITERAL, None, 6),
            ("01e5", K::DOUBLE_LITERAL, None, 4),
            ("01.5f", K::FLOAT_LITERAL, None, 5),
            ("1.0_5", K::DOUBLE_LITERAL, None, 5),
            ("0.5_5e1_0", K::DOUBLE_LITERAL, None, 9),
            (".5f", K::FLOAT_LITERAL, None, 3),
            (".5", K::DOUBLE_LITERAL, None, 2),
            (".5e", K::DOUBLE_LITERAL, Some(D::KExpectedDigit), 3),
            ("1E+", K::DOUBLE_LITERAL, Some(D::KExpectedDigit), 3),
            ("1.5_", K::DOUBLE_LITERAL, Some(D::KMalformedFpLit), 4),
            ("1_.5", K::DOUBLE_LITERAL, Some(D::KMalformedFpLit), 4),
            ("1_e5", K::DOUBLE_LITERAL, Some(D::KMalformedFpLit), 4),
            ("1e_5", K::DOUBLE_LITERAL, Some(D::KMalformedFpLit), 4),
            ("1.0_f", K::FLOAT_LITERAL, Some(D::KMalformedFpLit), 5),
            ("1__2", K::INT_LITERAL, None, 4),
            ("1_u", K::UINT_LITERAL, None, 3),
            ("1_000uL", K::ULONG_LITERAL, None, 7),
            ("0xFFU", K::UINT_LITERAL, None, 5),
            ("0xFFuL", K::ULONG_LITERAL, None, 6),
            ("7L", K::LONG_LITERAL, None, 2),
            ("7Ul", K::ULONG_LITERAL, Some(D::KWrongLongSuffix), 3),
            (
                "0x_FF",
                K::INT_LITERAL,
                Some(D::KNumericUnderscoreSequence),
                5,
            ),
            (
                "0xFF_",
                K::INT_LITERAL,
                Some(D::KNumericUnderscoreSequence),
                5,
            ),
            (
                "0b_1",
                K::INT_LITERAL,
                Some(D::KNumericUnderscoreSequence),
                4,
            ),
            (
                "1_L",
                K::LONG_LITERAL,
                Some(D::KNumericUnderscoreSequence),
                3,
            ),
            (
                "0123",
                K::INT_LITERAL,
                Some(D::KLeadingZeroInDecimalLiteral),
                4,
            ),
            (
                "0_1",
                K::INT_LITERAL,
                Some(D::KLeadingZeroInDecimalLiteral),
                3,
            ),
            (
                "00",
                K::INT_LITERAL,
                Some(D::KLeadingZeroInDecimalLiteral),
                2,
            ),
            ("0b", K::INT_LITERAL, Some(D::KInvalidNumericLiteral), 2),
            ("0bfoo", K::INT_LITERAL, Some(D::KInvalidNumericLiteral), 2),
            ("0b102", K::INT_LITERAL, Some(D::KIllegalBinaryDigit), 5),
            ("1..2", K::INT_LITERAL, None, 1),
            ("1.e5", K::INT_LITERAL, None, 1),
        ];
        for &(text, kind, diag, len) in cases {
            assert_eq!(lex(text), (kind, diag, len), "input: {text:?}");
        }
    }
}
