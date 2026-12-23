// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared lexer helper functions used by multiple language frontends.
//!
//! These operate on a `Cursor` and advance it in-place.

use super::cursor::Cursor;

/// Returns `true` if `c` is a valid identifier start (Unicode XID_Start or `_` or `$`).
pub(crate) fn is_ident_start(c: char) -> bool {
    c == '_' || c == '$' || unicode_ident::is_xid_start(c)
}

/// Returns `true` if `c` is a valid identifier continuation (Unicode XID_Continue or `$`).
pub(crate) fn is_ident_continue(c: char) -> bool {
    c == '$' || unicode_ident::is_xid_continue(c)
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
}
