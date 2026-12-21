// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_common::{DiagnosticKind, SyntaxKind};

use super::super::cursor::Cursor;

pub(super) fn lex_number_kotlin(cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
    let mut leading_zero = false;
    if cursor.first() == '0' {
        leading_zero = true;
        cursor.advance();
        match cursor.first() {
            'x' | 'X' => return lex_kotlin_hex(cursor),
            'b' | 'B' => return lex_kotlin_bin(cursor),
            _ => {}
        }
    } else {
        cursor.advance();
    }

    // Decimal whole-part digits with underscore tracking
    let (us_bad, more_whole_digits) = consume_int_digits(cursor);
    // A leading zero directly followed by more decimal digits looks like an
    // octal literal — Kotlin has no octal literals, so this is always illegal
    // (`0123`), regardless of whether the literal turns out to be an int or a
    // float (`0123.5`).
    let leading_zero_bad = leading_zero && more_whole_digits;

    // Float: decimal point followed by digit
    if cursor.first() == '.' && cursor.second().is_ascii_digit() {
        cursor.advance(); // '.'
        let frac_has_us = consume_frac_digits(cursor);
        let exp_diag = lex_kotlin_exponent(cursor);
        let kind = lex_kotlin_float_suffix(cursor);
        if leading_zero_bad {
            return (kind, Some(DiagnosticKind::KLeadingZeroInDecimalLiteral));
        }
        if frac_has_us {
            return (kind, Some(DiagnosticKind::KMalformedFpLit));
        }
        return (kind, exp_diag);
    }

    // Float: exponent without decimal point
    if cursor.first() == 'e' || cursor.first() == 'E' {
        let exp_diag = lex_kotlin_exponent(cursor);
        let kind = lex_kotlin_float_suffix(cursor);
        if leading_zero_bad {
            return (kind, Some(DiagnosticKind::KLeadingZeroInDecimalLiteral));
        }
        return (kind, exp_diag);
    }

    // Kotlin's FloatLiteral grammar allows a float suffix only on decimal numbers.
    let (kind, suffix_diag) = match cursor.first() {
        'f' | 'F' => {
            cursor.advance();
            (SyntaxKind::FLOAT_LITERAL, None)
        }
        _ => lex_kotlin_int_suffix(cursor),
    };
    if leading_zero_bad {
        (kind, Some(DiagnosticKind::KLeadingZeroInDecimalLiteral))
    } else if us_bad {
        (kind, Some(DiagnosticKind::KNumericUnderscoreSequence))
    } else {
        (kind, suffix_diag)
    }
}

/// Consume decimal digits + underscores. Returns `(bad_underscores,
/// saw_digit)`: `bad_underscores` is true for consecutive or trailing
/// underscores (E0086); `saw_digit` is true if at least one decimal digit
/// (not just underscores) was consumed.
fn consume_int_digits(cursor: &mut Cursor) -> (bool, bool) {
    let mut prev_us = false;
    let mut bad = false;
    let mut saw_digit = false;
    loop {
        match cursor.first() {
            '_' => {
                if prev_us {
                    bad = true;
                }
                prev_us = true;
                cursor.advance();
            }
            c if c.is_ascii_digit() => {
                prev_us = false;
                saw_digit = true;
                cursor.advance();
            }
            _ => break,
        }
    }
    if prev_us {
        bad = true; // trailing underscore
    }
    (bad, saw_digit)
}

/// Consume fractional digits + underscores. Returns true if ANY underscore present (E0085).
fn consume_frac_digits(cursor: &mut Cursor) -> bool {
    let mut has_us = false;
    loop {
        match cursor.first() {
            '_' => {
                has_us = true;
                cursor.advance();
            }
            c if c.is_ascii_digit() => {
                cursor.advance();
            }
            _ => break,
        }
    }
    has_us
}

fn lex_kotlin_hex(cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
    cursor.advance(); // consume 'x'/'X'
    let before = cursor.remaining().len();

    let mut prev_us = false;
    let mut us_bad = false;
    loop {
        match cursor.first() {
            '_' => {
                if prev_us {
                    us_bad = true;
                }
                prev_us = true;
                cursor.advance();
            }
            c if c.is_ascii_hexdigit() => {
                prev_us = false;
                cursor.advance();
            }
            _ => break,
        }
    }
    if prev_us {
        us_bad = true;
    }

    let digits_consumed = before > cursor.remaining().len();
    let (kind, suffix_diag) = lex_kotlin_int_suffix(cursor);

    if !digits_consumed {
        let next = cursor.first();
        if next.is_alphanumeric() || next == '_' {
            // Non-hex letter/digit after 0x prefix: E0081; remaining chars become separate tokens
            return (kind, Some(DiagnosticKind::KExpectedHexDigit));
        }
        return (kind, Some(DiagnosticKind::KInvalidNumericLiteral));
    }
    if us_bad {
        return (kind, Some(DiagnosticKind::KNumericUnderscoreSequence));
    }
    (kind, suffix_diag)
}

fn lex_kotlin_bin(cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
    cursor.advance(); // consume 'b'/'B'
    let before = cursor.remaining().len();

    let mut prev_us = false;
    let mut us_bad = false;

    // Consume valid binary digits (0, 1), underscores, and illegal digits (2-9).
    // Digits 2-9 are consumed as part of the literal and trigger E0083.
    let mut has_illegal = false;
    loop {
        match cursor.first() {
            '0' | '1' => {
                prev_us = false;
                cursor.advance();
            }
            '_' => {
                if prev_us {
                    us_bad = true;
                }
                prev_us = true;
                cursor.advance();
            }
            '2'..='9' => {
                has_illegal = true;
                prev_us = false;
                cursor.advance();
            }
            _ => break,
        }
    }
    if prev_us {
        us_bad = true;
    }

    let digits_consumed = before > cursor.remaining().len();
    let (kind, suffix_diag) = lex_kotlin_int_suffix(cursor);

    if has_illegal {
        return (kind, Some(DiagnosticKind::KIllegalBinaryDigit));
    }
    if !digits_consumed {
        return (kind, Some(DiagnosticKind::KInvalidNumericLiteral));
    }
    if us_bad {
        return (kind, Some(DiagnosticKind::KNumericUnderscoreSequence));
    }
    (kind, suffix_diag)
}

fn lex_kotlin_exponent(cursor: &mut Cursor) -> Option<DiagnosticKind> {
    if cursor.first() == 'e' || cursor.first() == 'E' {
        cursor.advance();
        if cursor.first() == '+' || cursor.first() == '-' {
            cursor.advance();
        }
        let before = cursor.remaining().len();
        cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
        if before == cursor.remaining().len() {
            return Some(DiagnosticKind::KExpectedDigit);
        }
    }
    None
}

fn lex_kotlin_float_suffix(cursor: &mut Cursor) -> SyntaxKind {
    match cursor.first() {
        'f' | 'F' => {
            cursor.advance();
            SyntaxKind::FLOAT_LITERAL
        }
        _ => SyntaxKind::DOUBLE_LITERAL,
    }
}

/// Consumes an int-literal suffix (`L`/`l`, `u`/`U`, `uL`/`UL`/`ul`/`Ul`/…).
/// Lowercase `l` is confusable with the digit `1`, so kotlinc rejects it
/// (`"Use 'L' instead of 'l'"`) even though it's otherwise a valid long
/// marker — [`DiagnosticKind::KWrongLongSuffix`] flags it without changing
/// the resulting [`SyntaxKind`] (still `LONG_LITERAL`).
fn lex_kotlin_int_suffix(cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
    match cursor.first() {
        'l' => {
            cursor.advance();
            (
                SyntaxKind::LONG_LITERAL,
                Some(DiagnosticKind::KWrongLongSuffix),
            )
        }
        'L' => {
            cursor.advance();
            (SyntaxKind::LONG_LITERAL, None)
        }
        'u' | 'U' => {
            cursor.advance();
            // `uL` / `UL` is an unsigned *long* literal (ULong); a bare `u` / `U` is an
            // unsigned int (UInt).  Classify by whether the long marker follows.
            match cursor.first() {
                'l' => {
                    cursor.advance();
                    (
                        SyntaxKind::LONG_LITERAL,
                        Some(DiagnosticKind::KWrongLongSuffix),
                    )
                }
                'L' => {
                    cursor.advance();
                    (SyntaxKind::LONG_LITERAL, None)
                }
                _ => (SyntaxKind::INT_LITERAL, None),
            }
        }
        _ => (SyntaxKind::INT_LITERAL, None),
    }
}
