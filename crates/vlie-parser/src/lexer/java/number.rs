// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::super::java_cursor::JavaCursor;
use vlie_common::{DiagnosticKind, SyntaxKind};

pub(super) fn lex_number(cursor: &mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>) {
    let first = cursor.first();
    let mut diag = None;

    // A literal that starts with `0` and goes on with digits is octal only
    // when it turns out to be an integer: JLS 3.10.1 and 3.10.2 make `090f`,
    // `08.5` and `09e1` decimal floating-point literals. So every digit is
    // consumed first, and the octal check waits for the integer path below.
    let leading_zero = first == '0';
    if leading_zero {
        cursor.advance();
        match cursor.first() {
            // JLS 3.10.1 defines no `0o` prefix: `0o17` is the literal `0`
            // followed by the identifier `o17`, as javac reads it.
            'x' | 'X' => return lex_hex_number(cursor),
            'b' | 'B' => return lex_bin_number(cursor),
            _ => {}
        }
    } else {
        // Non-zero decimal start
        cursor.advance();
    }

    // Decimal digits (ASCII and Unicode — non-ASCII digits trigger E0012)
    cursor.eat_while(|c| c.is_ascii_digit() || c == '_' || (c.is_numeric() && !c.is_ascii_digit()));

    // E0012 — IllegalNonAsciiDigit: check for non-ASCII Unicode digits
    let token_text = cursor.token_decoded_text();
    if has_non_ascii_digit(&token_text) {
        diag = Some(DiagnosticKind::JIllegalNonAsciiDigit);
    }

    // Check for float
    // Handles: 3.14 (digit after dot), 3.e5 (exponent), 3.f (float suffix),
    // and 3. followed by non-identifier char (e.g. 0.; or 3. ))
    if cursor.first() == '.'
        && (cursor.second().is_ascii_digit()
            || matches!(cursor.second(), 'e' | 'E' | 'f' | 'F' | 'd' | 'D')
            || !super::is_java_identifier_start(cursor.second()))
    {
        // E0085 — MalformedFpLit: multiple dots in float (e.g., 1.2.3)
        // Track if we've seen a dot already - if so, this is a second dot
        cursor.advance(); // '.'
        cursor.eat_while(|c| c.is_ascii_digit() || c == '_');

        // Check for second dot
        if cursor.first() == '.'
            && (cursor.second().is_ascii_digit()
                || matches!(cursor.second(), 'e' | 'E' | 'f' | 'F' | 'd' | 'D')
                || !super::is_java_identifier_start(cursor.second()))
        {
            diag = Some(DiagnosticKind::JMalformedFpLit);
        }

        let exp_diag = lex_float_exponent(cursor);
        let kind = lex_float_suffix(cursor);
        let us_diag = underscore_diag_if_present(cursor);
        return (kind, diag.or(exp_diag).or(us_diag));
    }

    // Exponent without '.'
    if cursor.first() == 'e' || cursor.first() == 'E' {
        let exp_diag = lex_float_exponent(cursor);
        let kind = lex_float_suffix(cursor);
        let us_diag = underscore_diag_if_present(cursor);
        return (kind, exp_diag.or(diag).or(us_diag));
    }

    let kind = lex_int_suffix(cursor);
    // An integer with a leading zero is octal, and an `8` or `9` in it is an
    // illegal octal digit (JLS 3.10.1); a float suffix made it decimal.
    if leading_zero
        && matches!(kind, SyntaxKind::INT_LITERAL | SyntaxKind::LONG_LITERAL)
        && cursor.token_decoded_text().contains(['8', '9'])
    {
        diag = diag.or(Some(DiagnosticKind::JIllegalOctalDigit));
    }
    let us_diag = underscore_diag_if_present(cursor);
    (kind, diag.or(us_diag))
}

pub(super) fn lex_float_exponent(cursor: &mut JavaCursor<'_>) -> Option<DiagnosticKind> {
    if cursor.first() == 'e' || cursor.first() == 'E' {
        cursor.advance();
        if cursor.first() == '+' || cursor.first() == '-' {
            cursor.advance();
        }
        let start = cursor.pos_within_token();
        cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
        if cursor.pos_within_token() == start {
            // No digits after exponent sign
            return Some(DiagnosticKind::JExpectedDigit);
        }
    }
    None
}

pub(super) fn lex_float_suffix(cursor: &mut JavaCursor<'_>) -> SyntaxKind {
    match cursor.first() {
        'f' | 'F' => {
            cursor.advance();
            SyntaxKind::FLOAT_LITERAL
        }
        'd' | 'D' => {
            cursor.advance();
            SyntaxKind::DOUBLE_LITERAL
        }
        _ => SyntaxKind::DOUBLE_LITERAL,
    }
}

fn lex_int_suffix(cursor: &mut JavaCursor<'_>) -> SyntaxKind {
    match cursor.first() {
        'l' | 'L' => {
            cursor.advance();
            SyntaxKind::LONG_LITERAL
        }
        'f' | 'F' => {
            cursor.advance();
            SyntaxKind::FLOAT_LITERAL
        }
        'd' | 'D' => {
            cursor.advance();
            SyntaxKind::DOUBLE_LITERAL
        }
        _ => SyntaxKind::INT_LITERAL,
    }
}

/// Check if a string contains any non-ASCII digits (Unicode digits that aren't 0-9).
/// E0012 — IllegalNonAsciiDigit: Unicode digit outside ASCII range in numeric literal.
fn has_non_ascii_digit(s: &str) -> bool {
    s.chars().any(|c| c.is_numeric() && !c.is_ascii_digit())
}

/// Helper: check if the current token has an illegal underscore and return the diagnostic.
fn underscore_diag_if_present(cursor: &JavaCursor<'_>) -> Option<DiagnosticKind> {
    if has_illegal_underscore(cursor) {
        Some(DiagnosticKind::JNumericUnderscoreSequence)
    } else {
        None
    }
}

/// Check if the current token has an illegal underscore placement.
/// In Java, `_` may only appear between two digits in a numeric literal
/// (JLS §3.10.1) — but a hex literal's "digits" include `a`-`f`/`A`-`F`
/// (`0xFFFFFFFF_FFFFFFFFL`), so a hex literal's adjacency check must accept
/// any hex digit, not just `0`-`9`; checking `is_ascii_digit` alone flagged
/// every underscore sitting next to a hex letter as illegal, in a perfectly
/// valid literal. Gated on the literal actually being hex (`0x`/`0X`
/// prefix) rather than relaxing this for every radix: a decimal/float
/// literal's suffix letters (`f`/`F`/`d`/`D`) are themselves valid hex-digit
/// characters, so accepting any hex digit unconditionally would silently
/// stop flagging a genuinely illegal `1_f` (underscore directly before the
/// float suffix).
fn has_illegal_underscore(cursor: &JavaCursor<'_>) -> bool {
    let text = cursor.token_decoded_text();
    if !text.contains('_') {
        return false;
    }
    let is_hex = text.len() >= 2 && matches!(&text.as_bytes()[..2], b"0x" | b"0X");
    let is_digit = |b: u8| {
        if is_hex {
            b.is_ascii_hexdigit()
        } else {
            b.is_ascii_digit()
        }
    };
    // JLS 3.10.1: `Underscores` is one or more `_`, so a run of them may
    // separate two digits (`1__000`); the run must have a digit on each side.
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'_' {
            i += 1;
            continue;
        }
        let run_start = i;
        while i < bytes.len() && bytes[i] == b'_' {
            i += 1;
        }
        let before = run_start.checked_sub(1).map(|j| bytes[j]);
        let after = bytes.get(i).copied();
        if !before.is_some_and(is_digit) || !after.is_some_and(is_digit) {
            return true;
        }
    }
    false
}

fn lex_hex_number(cursor: &mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>) {
    let (kind, diag, digits) = lex_hex_number_parts(cursor);
    // JLS 3.10.2: a hexadecimal significand has a digit before or after its
    // point, so `0x.p1` is no literal, as javac's `invalid.hex.number` says.
    if !digits {
        return (kind, Some(DiagnosticKind::JInvalidNumericLiteral));
    }
    (kind, diag)
}

/// The hex literal's kind and diagnostic, and whether its significand holds
/// any hex digit at all; a plain `0x` with none reports its own diagnostic.
fn lex_hex_number_parts(cursor: &mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>, bool) {
    cursor.advance(); // consume 'x'/'X'
    let start = cursor.pos_within_token();
    cursor.eat_while(|c| c.is_ascii_hexdigit() || c == '_');
    let hex_digits_consumed = cursor.pos_within_token() > start;
    let mut has_hex_dot = false;
    let mut fraction_digits = false;

    // Hex float: 0x1.0p10
    if cursor.first() == '.' {
        has_hex_dot = true;
        cursor.advance();
        fraction_digits = cursor.first().is_ascii_hexdigit();
        // Consume trailing hex digits, but STOP before consuming f/F/d/D
        // because these could be float suffixes (e.g., 0x1.5f)
        // We detect "about to consume last hex digit" by checking if second() is NOT a hex digit
        while cursor.first() != '\0'
            && (cursor.first().is_ascii_hexdigit() || cursor.first() == '_')
        {
            let curr = cursor.first();
            let next = cursor.second();
            // If current is f/F/d/D and next is NOT a hex digit (or EOF), treat as potential suffix
            if (curr == 'f' || curr == 'F' || curr == 'd' || curr == 'D')
                && !(next.is_ascii_hexdigit() || next == '_')
            {
                break;
            }
            cursor.advance();
        }
        // NOW check for float suffix at current position (after consuming trailing hex digits)
        let suffix_char = cursor.first();
        if suffix_char == 'f' || suffix_char == 'F' || suffix_char == 'd' || suffix_char == 'D' {
            cursor.advance();
            let us_diag = underscore_diag_if_present(cursor);
            // Check for exponent (p/P) after the suffix
            if cursor.first() == 'p' || cursor.first() == 'P' {
                cursor.advance();
                if cursor.first() == '+' || cursor.first() == '-' {
                    cursor.advance();
                }
                let exp_start = cursor.pos_within_token();
                cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
                let exp_diag = if cursor.pos_within_token() == exp_start {
                    Some(DiagnosticKind::JExpectedDigit)
                } else {
                    None
                };
                let kind = lex_float_suffix(cursor);
                return (kind, us_diag.or(exp_diag), true);
            }
            // Suffix but no exponent → hex float without exponent (illegal in Java)
            let kind = match suffix_char {
                'f' | 'F' => SyntaxKind::FLOAT_LITERAL,
                'd' | 'D' => SyntaxKind::DOUBLE_LITERAL,
                _ => SyntaxKind::DOUBLE_LITERAL,
            };
            return (
                kind,
                us_diag.or(Some(DiagnosticKind::JHexFloatWithoutExponent)),
                true,
            );
        }
    }
    let significand_digits = hex_digits_consumed || fraction_digits;

    // Hex float exponent (required for hex floats)
    if cursor.first() == 'p' || cursor.first() == 'P' {
        cursor.advance();
        if cursor.first() == '+' || cursor.first() == '-' {
            cursor.advance();
        }
        let start = cursor.pos_within_token();
        cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
        let exp_diag = if cursor.pos_within_token() == start {
            Some(DiagnosticKind::JExpectedDigit)
        } else {
            None
        };
        let kind = lex_float_suffix(cursor);
        let us_diag = underscore_diag_if_present(cursor);
        return (kind, us_diag.or(exp_diag), significand_digits);
    }

    // Hex float without exponent is illegal in Java (per JLS §3.10.2)
    if has_hex_dot {
        let kind = lex_float_suffix(cursor);
        let us_diag = underscore_diag_if_present(cursor);
        return (
            kind,
            us_diag.or(Some(DiagnosticKind::JHexFloatWithoutExponent)),
            significand_digits,
        );
    }

    if !hex_digits_consumed {
        // No hex digits after 0x — malformed
        let kind = lex_int_suffix(cursor);
        let us_diag = underscore_diag_if_present(cursor);
        // E0080: 0x followed by EOF or whitespace → InvalidNumericLiteral
        // E0081: 0x followed by non-hex, non-whitespace char → ExpectedHexDigit
        let next = cursor.first();
        let diag = if next.is_ascii_hexdigit() {
            None
        } else if next.is_ascii_whitespace() || next == '\0' {
            Some(DiagnosticKind::JInvalidNumericLiteral)
        } else {
            Some(DiagnosticKind::JExpectedHexDigit)
        };
        // This plain `0x` already reports its own missing digits.
        return (kind, us_diag.or(diag), true);
    }

    let kind = lex_int_suffix(cursor);
    let us_diag = underscore_diag_if_present(cursor);
    (kind, us_diag, true)
}

fn lex_bin_number(cursor: &mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>) {
    cursor.advance(); // consume 'b'/'B'
    let start = cursor.pos_within_token();
    let mut diag = None;
    cursor.eat_while(|c| c == '0' || c == '1' || c == '_');
    let digits_consumed = cursor.pos_within_token() > start;

    // `eat_while` above already consumed every valid `0`/`1` digit, so the
    // *only* way the next character can still be a digit is `2`..`9` — an
    // actual illegal binary digit (`0b2`, or continuing a literal like
    // `0b012`), reported regardless of whether a valid `0`/`1` digit came
    // first. Any *other* character (`;`, `)`, an operator, whitespace, EOF,
    // ...) is simply whatever comes after the literal ends, not part of it
    // — checking for "not 0/1/whitespace/EOF" here (as opposed to "is a
    // digit") used to misfire on every ordinary terminator, flagging a
    // perfectly valid binary literal as containing an illegal digit merely
    // because a semicolon followed it.
    if cursor.first().is_ascii_digit() {
        diag = Some(DiagnosticKind::JIllegalBinaryDigit);
        cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
    } else if !digits_consumed {
        // 0b followed by no digit at all (not even an invalid one) — e.g.
        // `0b;`, `0b `, `0b` at EOF.
        return (
            lex_int_suffix(cursor),
            Some(DiagnosticKind::JInvalidNumericLiteral),
        );
    }

    let kind = lex_int_suffix(cursor);
    let us_diag = underscore_diag_if_present(cursor);
    (kind, us_diag.or(diag))
}
