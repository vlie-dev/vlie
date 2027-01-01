// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::super::java_cursor::JavaCursor;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

pub(super) fn lex_operator(
    cursor: &mut JavaCursor<'_>,
) -> Option<(SyntaxKind, Option<DiagnosticKind>)> {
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
        '{' => {
            cursor.advance();
            SyntaxKind::L_BRACE
        }
        '}' => {
            cursor.advance();
            SyntaxKind::R_BRACE
        }
        ';' => {
            cursor.advance();
            SyntaxKind::SEMICOLON
        }
        ',' => {
            cursor.advance();
            SyntaxKind::COMMA
        }
        '~' => {
            cursor.advance();
            SyntaxKind::TILDE
        }
        '?' => {
            cursor.advance();
            SyntaxKind::QUESTION
        }
        '@' => {
            cursor.advance();
            SyntaxKind::AT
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
        '%' => {
            cursor.advance();
            if cursor.first() == '=' {
                cursor.advance();
                SyntaxKind::PERCENT_EQ
            } else {
                SyntaxKind::PERCENT
            }
        }
        '&' => {
            cursor.advance();
            match cursor.first() {
                '&' => {
                    cursor.advance();
                    SyntaxKind::AMP_AMP
                }
                '=' => {
                    cursor.advance();
                    SyntaxKind::AMP_EQ
                }
                _ => SyntaxKind::AMP,
            }
        }
        '|' => {
            cursor.advance();
            match cursor.first() {
                '|' => {
                    cursor.advance();
                    SyntaxKind::PIPE_PIPE
                }
                '=' => {
                    cursor.advance();
                    SyntaxKind::PIPE_EQ
                }
                _ => SyntaxKind::PIPE,
            }
        }
        '^' => {
            cursor.advance();
            if cursor.first() == '=' {
                cursor.advance();
                SyntaxKind::CARET_EQ
            } else {
                SyntaxKind::CARET
            }
        }
        '!' => {
            cursor.advance();
            if cursor.first() == '=' {
                cursor.advance();
                SyntaxKind::BANG_EQ
            } else {
                SyntaxKind::BANG
            }
        }
        '=' => {
            cursor.advance();
            if cursor.first() == '=' {
                cursor.advance();
                SyntaxKind::EQ_EQ
            } else {
                SyntaxKind::EQ
            }
        }
        '<' => {
            cursor.advance();
            match cursor.first() {
                '=' => {
                    cursor.advance();
                    SyntaxKind::LT_EQ
                }
                '<' => {
                    cursor.advance();
                    if cursor.first() == '=' {
                        cursor.advance();
                        SyntaxKind::LT_LT_EQ
                    } else {
                        SyntaxKind::LT_LT
                    }
                }
                _ => SyntaxKind::LT,
            }
        }
        '>' => {
            cursor.advance();
            match cursor.first() {
                '=' => {
                    cursor.advance();
                    SyntaxKind::GT_EQ
                }
                '>' => {
                    cursor.advance();
                    match cursor.first() {
                        '=' => {
                            cursor.advance();
                            SyntaxKind::GT_GT_EQ
                        }
                        '>' => {
                            cursor.advance();
                            if cursor.first() == '=' {
                                cursor.advance();
                                SyntaxKind::GT_GT_GT_EQ
                            } else {
                                SyntaxKind::GT_GT_GT
                            }
                        }
                        _ => SyntaxKind::GT_GT,
                    }
                }
                _ => SyntaxKind::GT,
            }
        }
        _ => return None,
    };
    Some((kind, None))
}

/// Look up a Java keyword from identifier text. Returns `None` if not a keyword.
pub fn java_keyword(text: &str) -> Option<SyntaxKind> {
    match text {
        "abstract" => Some(SyntaxKind::ABSTRACT_KW),
        "assert" => Some(SyntaxKind::ASSERT_KW),
        "boolean" => Some(SyntaxKind::BOOLEAN_KW),
        "break" => Some(SyntaxKind::BREAK_KW),
        "byte" => Some(SyntaxKind::BYTE_KW),
        "case" => Some(SyntaxKind::CASE_KW),
        "catch" => Some(SyntaxKind::CATCH_KW),
        "char" => Some(SyntaxKind::CHAR_KW),
        "class" => Some(SyntaxKind::CLASS_KW),
        "const" => Some(SyntaxKind::CONST_KW),
        "continue" => Some(SyntaxKind::CONTINUE_KW),
        "default" => Some(SyntaxKind::DEFAULT_KW),
        "do" => Some(SyntaxKind::DO_KW),
        "double" => Some(SyntaxKind::DOUBLE_KW),
        "else" => Some(SyntaxKind::ELSE_KW),
        "enum" => Some(SyntaxKind::ENUM_KW),
        "extends" => Some(SyntaxKind::EXTENDS_KW),
        "final" => Some(SyntaxKind::FINAL_KW),
        "finally" => Some(SyntaxKind::FINALLY_KW),
        "float" => Some(SyntaxKind::FLOAT_KW),
        "for" => Some(SyntaxKind::FOR_KW),
        "goto" => Some(SyntaxKind::GOTO_KW),
        "if" => Some(SyntaxKind::IF_KW),
        "implements" => Some(SyntaxKind::IMPLEMENTS_KW),
        "import" => Some(SyntaxKind::IMPORT_KW),
        "instanceof" => Some(SyntaxKind::INSTANCEOF_KW),
        "int" => Some(SyntaxKind::INT_KW),
        "interface" => Some(SyntaxKind::INTERFACE_KW),
        "long" => Some(SyntaxKind::LONG_KW),
        "native" => Some(SyntaxKind::NATIVE_KW),
        "new" => Some(SyntaxKind::NEW_KW),
        "package" => Some(SyntaxKind::PACKAGE_KW),
        "private" => Some(SyntaxKind::PRIVATE_KW),
        "protected" => Some(SyntaxKind::PROTECTED_KW),
        "public" => Some(SyntaxKind::PUBLIC_KW),
        "return" => Some(SyntaxKind::RETURN_KW),
        "short" => Some(SyntaxKind::SHORT_KW),
        "static" => Some(SyntaxKind::STATIC_KW),
        "strictfp" => Some(SyntaxKind::STRICTFP_KW),
        "super" => Some(SyntaxKind::SUPER_KW),
        "switch" => Some(SyntaxKind::SWITCH_KW),
        "synchronized" => Some(SyntaxKind::SYNCHRONIZED_KW),
        "this" => Some(SyntaxKind::THIS_KW),
        "throw" => Some(SyntaxKind::THROW_KW),
        "throws" => Some(SyntaxKind::THROWS_KW),
        "transient" => Some(SyntaxKind::TRANSIENT_KW),
        "try" => Some(SyntaxKind::TRY_KW),
        "void" => Some(SyntaxKind::VOID_KW),
        "volatile" => Some(SyntaxKind::VOLATILE_KW),
        "while" => Some(SyntaxKind::WHILE_KW),
        // true, false, null are literals per JLS
        "true" | "false" => Some(SyntaxKind::BOOL_LITERAL),
        "null" => Some(SyntaxKind::NULL_LITERAL),
        _ => None,
    }
}
