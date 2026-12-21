// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared lexer helper functions used by multiple language frontends.
//!
//! These operate on a `Cursor` and advance it in-place.

use vlie_common::SyntaxKind;

use super::cursor::Cursor;

/// Returns `true` if `c` is a valid identifier start (Unicode XID_Start or `_` or `$`).
pub(crate) fn is_ident_start(c: char) -> bool {
    c == '_' || c == '$' || unicode_ident::is_xid_start(c)
}

/// Returns `true` if `c` is a valid identifier continuation (Unicode XID_Continue or `$`).
pub(crate) fn is_ident_continue(c: char) -> bool {
    c == '$' || unicode_ident::is_xid_continue(c)
}

/// Consume horizontal whitespace (spaces and tabs). Cursor must be on whitespace.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "SPC-0410 lists this shared helper, but both lexers scan whitespace themselves"
    )
)]
pub(crate) fn lex_whitespace(cursor: &mut Cursor) {
    cursor.eat_while(|c| c == ' ' || c == '\t');
}

/// Consume an identifier (XID_Start + XID_Continue*). Cursor must be on ident start.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "SPC-0410 lists this shared helper, but both lexers scan identifiers themselves"
    )
)]
pub(crate) fn lex_ident(cursor: &mut Cursor) {
    // First char already verified by caller; advance it.
    cursor.advance();
    cursor.eat_while(is_ident_continue);
}

/// Consume a line comment body (after `//`). Stops before newline or at EOF.
pub(crate) fn lex_line_comment(cursor: &mut Cursor) {
    cursor.eat_while(|c| c != '\n' && c != '\r');
}

/// Consume a block comment body (after `/*`). Handles optional nesting.
///
/// Returns `true` if properly closed, `false` if hit EOF (unterminated).
pub(crate) fn lex_block_comment(cursor: &mut Cursor, nested: bool) -> bool {
    let mut depth: u32 = 1;
    loop {
        if cursor.is_eof() {
            return false;
        }
        match cursor.first() {
            '/' if nested && cursor.second() == '*' => {
                cursor.advance();
                cursor.advance();
                depth += 1;
            }
            '*' if cursor.second() == '/' => {
                cursor.advance();
                cursor.advance();
                depth -= 1;
                if depth == 0 {
                    return true;
                }
            }
            _ => {
                cursor.advance();
            }
        }
    }
}

/// Consume an escape sequence after `\`. Cursor is positioned after the backslash.
///
/// Returns `true` if the escape is valid, `false` otherwise.
/// Always advances at least one character (for error recovery).
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "SPC-0410 lists this shared helper, but both lexers scan escapes themselves"
    )
)]
pub(crate) fn lex_escape(cursor: &mut Cursor) -> bool {
    if cursor.is_eof() {
        return false;
    }
    match cursor.first() {
        'n' | 'r' | 't' | '\\' | '\'' | '"' | '0' | 'b' | 'f' | 'a' | 'v' | '$' => {
            cursor.advance();
            true
        }
        'u' => {
            cursor.advance(); // consume 'u'
            // Expect exactly 4 hex digits
            for _ in 0..4 {
                if cursor.is_eof() || !cursor.first().is_ascii_hexdigit() {
                    return false;
                }
                cursor.advance();
            }
            true
        }
        'x' => {
            cursor.advance(); // consume 'x'
            // Expect 1-2 hex digits
            if cursor.is_eof() || !cursor.first().is_ascii_hexdigit() {
                return false;
            }
            cursor.advance();
            if !cursor.is_eof() && cursor.first().is_ascii_hexdigit() {
                cursor.advance();
            }
            true
        }
        c if c.is_ascii_digit() && c < '8' => {
            // Octal: 1-3 digits
            cursor.advance();
            if !cursor.is_eof() && cursor.first().is_ascii_digit() && cursor.first() < '8' {
                cursor.advance();
                if !cursor.is_eof() && cursor.first().is_ascii_digit() && cursor.first() < '8' {
                    cursor.advance();
                }
            }
            true
        }
        _ => {
            // Invalid escape — advance the character for recovery
            cursor.advance();
            false
        }
    }
}

/// Lex a numeric literal starting at the current position.
///
/// Handles decimal, hex (0x), octal (0o/0), binary (0b), underscores,
/// and suffixes (L, F, D, N, M). Returns the appropriate SyntaxKind.
///
/// The cursor must be positioned at the first digit (or `.` for `.5` style floats,
/// which is handled by the caller).
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "SPC-0410 lists this shared helper, but `java/number.rs` and `kotlin/number.rs` lex numbers themselves"
    )
)]
pub(crate) fn lex_number(cursor: &mut Cursor) -> SyntaxKind {
    let first = cursor.first();

    if first == '0' {
        cursor.advance();
        match cursor.first() {
            'x' | 'X' => return lex_hex_number(cursor),
            'b' | 'B' => return lex_bin_number(cursor),
            'o' | 'O' => return lex_oct_number(cursor),
            // After leading zero followed by underscore, the reference lexer
            // emits just `0` as INTEGER_LITERAL (Kotlin has no octal literals)
            '_' => {
                return lex_int_suffix(cursor);
            }
            _ => {}
        }
    }

    // Decimal integer or float
    lex_decimal_digits(cursor);

    // Check for float
    if cursor.first() == '.' && cursor.second().is_ascii_digit() {
        cursor.advance(); // '.'
        lex_decimal_digits(cursor);
        lex_float_exponent(cursor);
        return lex_float_suffix(cursor);
    }

    // Exponent without '.'
    if cursor.first() == 'e' || cursor.first() == 'E' {
        lex_float_exponent(cursor);
        return lex_float_suffix(cursor);
    }

    // Integer suffixes
    lex_int_suffix(cursor)
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only `lex_number` calls it, and no lexer calls that"
    )
)]
fn lex_hex_number(cursor: &mut Cursor) -> SyntaxKind {
    cursor.advance(); // consume 'x'/'X'
    lex_hex_digits(cursor);

    // Hex float: 0x1.0p10 (only if '.' is followed by a hex digit)
    if cursor.first() == '.' && cursor.second().is_ascii_hexdigit() {
        cursor.advance();
        lex_hex_digits(cursor);
    }

    // Hex float exponent (required for hex floats)
    if cursor.first() == 'p' || cursor.first() == 'P' {
        cursor.advance();
        if cursor.first() == '+' || cursor.first() == '-' {
            cursor.advance();
        }
        lex_decimal_digits(cursor);
        return lex_float_suffix(cursor);
    }

    lex_int_suffix(cursor)
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only `lex_number` calls it, and no lexer calls that"
    )
)]
fn lex_bin_number(cursor: &mut Cursor) -> SyntaxKind {
    cursor.advance(); // consume 'b'/'B'
    cursor.eat_while(|c| c == '0' || c == '1' || c == '_');
    lex_int_suffix(cursor)
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only `lex_number` calls it, and no lexer calls that"
    )
)]
fn lex_oct_number(cursor: &mut Cursor) -> SyntaxKind {
    cursor.advance(); // consume 'o'/'O'
    cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
    lex_int_suffix(cursor)
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only `lex_number` calls it, and no lexer calls that"
    )
)]
fn lex_decimal_digits(cursor: &mut Cursor) {
    cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only `lex_number` calls it, and no lexer calls that"
    )
)]
fn lex_hex_digits(cursor: &mut Cursor) {
    cursor.eat_while(|c| c.is_ascii_hexdigit() || c == '_');
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only `lex_number` calls it, and no lexer calls that"
    )
)]
fn lex_float_exponent(cursor: &mut Cursor) {
    if cursor.first() == 'e' || cursor.first() == 'E' {
        cursor.advance();
        if cursor.first() == '+' || cursor.first() == '-' {
            cursor.advance();
        }
        lex_decimal_digits(cursor);
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only `lex_number` calls it, and no lexer calls that"
    )
)]
fn lex_float_suffix(cursor: &mut Cursor) -> SyntaxKind {
    match cursor.first() {
        'f' | 'F' => {
            cursor.advance();
            SyntaxKind::FLOAT_LITERAL
        }
        _ => SyntaxKind::DOUBLE_LITERAL,
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only `lex_number` calls it, and no lexer calls that"
    )
)]
fn lex_int_suffix(cursor: &mut Cursor) -> SyntaxKind {
    match cursor.first() {
        'l' | 'L' => {
            cursor.advance();
            SyntaxKind::LONG_LITERAL
        }
        'f' | 'F' => {
            cursor.advance();
            SyntaxKind::FLOAT_LITERAL
        }
        _ => SyntaxKind::INT_LITERAL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_ident_start_accepts_letters_and_underscore() {
        assert!(is_ident_start('a'));
        assert!(is_ident_start('Z'));
        assert!(is_ident_start('_'));
        assert!(is_ident_start('$'));
        assert!(is_ident_start('中'));
        assert!(!is_ident_start('0'));
        assert!(!is_ident_start(' '));
        assert!(!is_ident_start('+'));
    }

    #[test]
    fn is_ident_continue_accepts_digits_and_letters() {
        assert!(is_ident_continue('a'));
        assert!(is_ident_continue('0'));
        assert!(is_ident_continue('_'));
        assert!(is_ident_continue('$'));
        assert!(!is_ident_continue(' '));
        assert!(!is_ident_continue('+'));
    }

    #[test]
    fn lex_whitespace_produces_single_token() {
        let mut c = Cursor::new("   \tabc");
        lex_whitespace(&mut c);
        assert_eq!(c.pos_within_token(), 4);
        assert_eq!(c.first(), 'a');
    }

    #[test]
    fn lex_ident_produces_ident_token() {
        let mut c = Cursor::new("hello123 ");
        lex_ident(&mut c);
        assert_eq!(c.pos_within_token(), 8);
    }

    #[test]
    fn lex_ident_with_unicode_chars() {
        let mut c = Cursor::new("中文变量 ");
        lex_ident(&mut c);
        // 4 chars * 3 bytes each = 12
        assert_eq!(c.pos_within_token(), 12);
    }

    #[test]
    fn lex_line_comment_produces_comment_token() {
        let mut c = Cursor::new("hello world\n");
        lex_line_comment(&mut c);
        assert_eq!(c.pos_within_token(), 11);
        assert_eq!(c.first(), '\n');
    }

    #[test]
    fn lex_block_comment_produces_comment_token() {
        let mut c = Cursor::new("text */after");
        let closed = lex_block_comment(&mut c, false);
        assert!(closed);
        assert_eq!(c.first(), 'a');
    }

    #[test]
    fn lex_block_comment_nested_produces_comment_token() {
        let mut c = Cursor::new("outer /* inner */ end */after");
        let closed = lex_block_comment(&mut c, true);
        assert!(closed);
        assert_eq!(c.first(), 'a');
    }

    #[test]
    fn lex_block_comment_unterminated_emits_diagnostic() {
        let mut c = Cursor::new("never ends");
        let closed = lex_block_comment(&mut c, false);
        assert!(!closed);
        assert!(c.is_eof());
    }

    #[test]
    fn lex_escape_simple_char_escape() {
        for esc in ['n', 'r', 't', '\\', '\'', '"', '0', 'b', 'f'] {
            let input = format!("{esc}rest");
            let mut c = Cursor::new(&input);
            assert!(lex_escape(&mut c));
            assert_eq!(c.pos_within_token(), 1);
        }
    }

    #[test]
    fn lex_escape_unicode_sequence() {
        let mut c = Cursor::new("u0041rest");
        assert!(lex_escape(&mut c));
        assert_eq!(c.pos_within_token(), 5);
    }

    #[test]
    fn lex_escape_invalid_emits_diagnostic() {
        let mut c = Cursor::new("qrest");
        assert!(!lex_escape(&mut c));
        assert_eq!(c.pos_within_token(), 1); // still advances one char
    }

    #[test]
    fn lex_number_decimal_literal() {
        let mut c = Cursor::new("123 ");
        let kind = lex_number(&mut c);
        assert_eq!(kind, SyntaxKind::INT_LITERAL);
        assert_eq!(c.pos_within_token(), 3);
    }

    #[test]
    fn lex_number_hex_literal() {
        let mut c = Cursor::new("0xFF ");
        let kind = lex_number(&mut c);
        assert_eq!(kind, SyntaxKind::INT_LITERAL);
        assert_eq!(c.pos_within_token(), 4);
    }

    #[test]
    fn lex_number_long_suffix() {
        let mut c = Cursor::new("42L ");
        let kind = lex_number(&mut c);
        assert_eq!(kind, SyntaxKind::LONG_LITERAL);
        assert_eq!(c.pos_within_token(), 3);
    }

    #[test]
    fn lex_number_float_suffix() {
        let mut c = Cursor::new("1.5f ");
        let kind = lex_number(&mut c);
        assert_eq!(kind, SyntaxKind::FLOAT_LITERAL);
        assert_eq!(c.pos_within_token(), 4);
    }

    #[test]
    fn lex_number_double_suffix() {
        let mut c = Cursor::new("1.0 ");
        let kind = lex_number(&mut c);
        assert_eq!(kind, SyntaxKind::DOUBLE_LITERAL);
        assert_eq!(c.pos_within_token(), 3);
    }

    #[test]
    fn lex_number_scientific_notation() {
        let mut c = Cursor::new("1e10 ");
        let kind = lex_number(&mut c);
        assert_eq!(kind, SyntaxKind::DOUBLE_LITERAL);
        assert_eq!(c.pos_within_token(), 4);
    }

    #[test]
    fn lex_number_binary_literal() {
        let mut c = Cursor::new("0b1010 ");
        let kind = lex_number(&mut c);
        assert_eq!(kind, SyntaxKind::INT_LITERAL);
        assert_eq!(c.pos_within_token(), 6);
    }

    #[test]
    fn lex_number_with_underscores() {
        let mut c = Cursor::new("1_000_000 ");
        let kind = lex_number(&mut c);
        assert_eq!(kind, SyntaxKind::INT_LITERAL);
        assert_eq!(c.pos_within_token(), 9);
    }

    #[test]
    fn lex_number_hex_float_literal() {
        let mut c = Cursor::new("0x1.0p10 ");
        let kind = lex_number(&mut c);
        assert_eq!(kind, SyntaxKind::DOUBLE_LITERAL);
        assert_eq!(c.pos_within_token(), 8);
    }
}
