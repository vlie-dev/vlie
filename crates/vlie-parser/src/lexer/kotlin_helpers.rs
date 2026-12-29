// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helper functions for the Kotlin lexer: identifier characters, comments,
//! operators and keywords.

use unicode_general_category::{GeneralCategory, get_general_category};
use vlie_common::SyntaxKind;

use super::cursor::Cursor;

/// Whether `c` can start a plain Kotlin identifier: `_` or a letter.
///
/// The compiler's lexer reads `Character.isLetter`, so a letter number such as
/// `Ⅷ` starts none. A `$` is an error in Kotlin source outside backticks.
pub fn is_kotlin_identifier_start(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic() || c == '_';
    }
    matches!(
        get_general_category(c),
        GeneralCategory::UppercaseLetter
            | GeneralCategory::LowercaseLetter
            | GeneralCategory::TitlecaseLetter
            | GeneralCategory::ModifierLetter
            | GeneralCategory::OtherLetter
    )
}

/// Whether `c` can follow the first character of a plain Kotlin identifier:
/// `_`, a letter or a decimal digit of any script. A combining mark isn't one.
pub fn is_kotlin_identifier_part(c: char) -> bool {
    is_kotlin_identifier_start(c)
        || c.is_ascii_digit()
        || (!c.is_ascii() && get_general_category(c) == GeneralCategory::DecimalNumber)
}

/// Consume a line comment body (after `//`). Stops before newline or at EOF.
pub(super) fn lex_line_comment(cursor: &mut Cursor) {
    cursor.eat_while(|c| c != '\n' && c != '\r');
}

/// Consume a block comment body (after `/*`), comments nested in it included.
///
/// Returns `true` if properly closed, `false` if hit EOF (unterminated).
pub(super) fn lex_block_comment(cursor: &mut Cursor) -> bool {
    let mut depth: u32 = 1;
    while !cursor.is_eof() {
        match (cursor.first(), cursor.second()) {
            ('/', '*') => {
                cursor.advance();
                depth += 1;
            }
            ('*', '/') => {
                cursor.advance();
                depth -= 1;
            }
            _ => {}
        }
        cursor.advance();
        if depth == 0 {
            return true;
        }
    }
    false
}

/// Try to lex a Kotlin operator. Returns None if the char isn't an operator start.
pub(super) fn lex_operator(cursor: &mut Cursor) -> Option<SyntaxKind> {
    let kind = match cursor.first() {
        '(' => {
            cursor.advance();
            SyntaxKind::L_PAREN
        }
        ')' => {
            cursor.advance();
            SyntaxKind::R_PAREN
        }
        '[' => {
            cursor.advance();
            SyntaxKind::L_BRACKET
        }
        ']' => {
            cursor.advance();
            SyntaxKind::R_BRACKET
        }
        ';' => {
            cursor.advance();
            if cursor.first() == ';' {
                cursor.advance();
                SyntaxKind::DOUBLE_SEMICOLON
            } else {
                SyntaxKind::SEMICOLON
            }
        }
        ',' => {
            cursor.advance();
            SyntaxKind::COMMA
        }
        '~' => {
            cursor.advance();
            SyntaxKind::TILDE
        }
        '@' => {
            cursor.advance();
            SyntaxKind::AT
        }
        '#' => {
            cursor.advance();
            SyntaxKind::HASH
        }
        ':' => {
            cursor.advance();
            if cursor.first() == ':' {
                cursor.advance();
                SyntaxKind::COLON_COLON
            } else {
                SyntaxKind::COLON
            }
        }
        '.' => {
            cursor.advance();
            if cursor.first() == '.' {
                cursor.advance();
                if cursor.first() == '<' {
                    cursor.advance();
                    SyntaxKind::RANGE_UNTIL // ..<
                } else if cursor.first() == '.' {
                    cursor.advance();
                    SyntaxKind::ELLIPSIS // ...
                } else {
                    SyntaxKind::RANGE // ..
                }
            } else {
                SyntaxKind::DOT
            }
        }
        '+' => {
            cursor.advance();
            match cursor.first() {
                '+' => {
                    cursor.advance();
                    SyntaxKind::PLUS_PLUS
                }
                '=' => {
                    cursor.advance();
                    SyntaxKind::PLUS_EQ
                }
                _ => SyntaxKind::PLUS,
            }
        }
        '-' => {
            cursor.advance();
            match cursor.first() {
                '-' => {
                    cursor.advance();
                    SyntaxKind::MINUS_MINUS
                }
                '=' => {
                    cursor.advance();
                    SyntaxKind::MINUS_EQ
                }
                '>' => {
                    cursor.advance();
                    SyntaxKind::ARROW
                }
                _ => SyntaxKind::MINUS,
            }
        }
        '*' => {
            cursor.advance();
            if cursor.first() == '=' {
                cursor.advance();
                SyntaxKind::STAR_EQ
            } else {
                SyntaxKind::STAR
            }
        }
        '/' => {
            // Note: comments are already handled before we get here
            cursor.advance();
            if cursor.first() == '=' {
                cursor.advance();
                SyntaxKind::SLASH_EQ
            } else {
                SyntaxKind::SLASH
            }
        }
        '%' => {
            cursor.advance();
            if cursor.first() == '=' {
                cursor.advance();
                SyntaxKind::PERCENT_EQ
            } else {
                SyntaxKind::PERCENT
            }
        }
        '=' => {
            cursor.advance();
            match cursor.first() {
                '=' => {
                    cursor.advance();
                    if cursor.first() == '=' {
                        cursor.advance();
                        SyntaxKind::EQ_EQ_EQ
                    } else {
                        SyntaxKind::EQ_EQ
                    }
                }
                '>' => {
                    cursor.advance();
                    SyntaxKind::FAT_ARROW
                }
                _ => SyntaxKind::EQ,
            }
        }
        '!' => {
            cursor.advance();
            match cursor.first() {
                '=' => {
                    cursor.advance();
                    if cursor.first() == '=' {
                        cursor.advance();
                        SyntaxKind::BANG_EQ_EQ
                    } else {
                        SyntaxKind::BANG_EQ
                    }
                }
                '!' => {
                    cursor.advance();
                    SyntaxKind::BANG_BANG
                }
                _ => SyntaxKind::BANG,
            }
        }
        '&' => {
            cursor.advance();
            if cursor.first() == '&' {
                cursor.advance();
                SyntaxKind::AMP_AMP
            } else {
                SyntaxKind::AMP
            }
        }
        '|' => {
            cursor.advance();
            if cursor.first() == '|' {
                cursor.advance();
                SyntaxKind::PIPE_PIPE
            } else {
                SyntaxKind::PIPE
            }
        }
        '^' => {
            cursor.advance();
            SyntaxKind::CARET
        }
        '<' => {
            cursor.advance();
            if cursor.first() == '=' {
                cursor.advance();
                SyntaxKind::LT_EQ
            } else {
                SyntaxKind::LT
            }
        }
        '>' => {
            cursor.advance();
            if cursor.first() == '=' {
                cursor.advance();
                SyntaxKind::GT_EQ
            } else {
                SyntaxKind::GT
            }
        }
        '?' => {
            cursor.advance();
            match cursor.first() {
                '.' => {
                    cursor.advance();
                    SyntaxKind::SAFE_DOT
                }
                ':' => {
                    // `?:` is ELVIS, but `?::` is QUESTION + COLONCOLON
                    if cursor.second() == ':' {
                        SyntaxKind::QUESTION
                    } else {
                        cursor.advance();
                        SyntaxKind::ELVIS
                    }
                }
                _ => SyntaxKind::QUESTION,
            }
        }
        _ => return None,
    };
    Some(kind)
}

/// Look up a Kotlin hard keyword from identifier text.
/// Returns `None` for soft keywords (they stay as IDENT).
pub(crate) fn kotlin_keyword(text: &str) -> Option<SyntaxKind> {
    match text {
        "as" => Some(SyntaxKind::KT_AS_KW),
        "break" => Some(SyntaxKind::KT_BREAK_KW),
        "class" => Some(SyntaxKind::KT_CLASS_KW),
        "continue" => Some(SyntaxKind::KT_CONTINUE_KW),
        "do" => Some(SyntaxKind::KT_DO_KW),
        "else" => Some(SyntaxKind::KT_ELSE_KW),
        "false" => Some(SyntaxKind::KT_FALSE_KW),
        "for" => Some(SyntaxKind::KT_FOR_KW),
        "fun" => Some(SyntaxKind::KT_FUN_KW),
        "if" => Some(SyntaxKind::KT_IF_KW),
        "in" => Some(SyntaxKind::KT_IN_KW),
        "interface" => Some(SyntaxKind::KT_INTERFACE_KW),
        "is" => Some(SyntaxKind::KT_IS_KW),
        "null" => Some(SyntaxKind::KT_NULL_KW),
        "object" => Some(SyntaxKind::KT_OBJECT_KW),
        "package" => Some(SyntaxKind::KT_PACKAGE_KW),
        "return" => Some(SyntaxKind::KT_RETURN_KW),
        "super" => Some(SyntaxKind::KT_SUPER_KW),
        "this" => Some(SyntaxKind::KT_THIS_KW),
        "throw" => Some(SyntaxKind::KT_THROW_KW),
        "true" => Some(SyntaxKind::KT_TRUE_KW),
        "try" => Some(SyntaxKind::KT_TRY_KW),
        "typealias" => Some(SyntaxKind::KT_TYPEALIAS_KW),
        "typeof" => Some(SyntaxKind::KT_TYPEOF_KW),
        "val" => Some(SyntaxKind::KT_VAL_KW),
        "var" => Some(SyntaxKind::KT_VAR_KW),
        "when" => Some(SyntaxKind::KT_WHEN_KW),
        "while" => Some(SyntaxKind::KT_WHILE_KW),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verdicts of kotlinc 2.4.20 on `val a<c>b` and `val <c>`: whether each
    /// character starts and continues a plain identifier.
    #[test]
    fn identifier_characters_match_kotlinc() {
        for (c, start, part) in [
            ('a', true, true),
            ('_', true, true),
            ('$', false, false),
            ('0', false, true),
            ('中', true, true),
            ('ʰ', true, true),
            ('\u{10400}', true, true),
            ('٤', false, true),
            ('½', false, false),
            ('Ⅷ', false, false),
            ('℘', false, false),
            ('\u{0301}', false, false),
            ('\u{093E}', false, false),
            ('\u{203F}', false, false),
            ('\u{00B7}', false, false),
            ('\u{200B}', false, false),
        ] {
            assert_eq!(is_kotlin_identifier_start(c), start, "start {c:?}");
            assert_eq!(is_kotlin_identifier_part(c), part, "part {c:?}");
        }
    }
}
