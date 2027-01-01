// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java numeric literal tokens (JLS 3.10.1 and 3.10.2).
//!
//! A literal keeps its whole text in one token even when it is malformed, and
//! the lexer reports one diagnostic for it: a fault in the literal's shape,
//! else a digit outside ASCII, else a misplaced underscore. The shapes and the
//! underscore rule are the ones javac's `JavaTokenizer` reads. Range checks
//! belong to the syntax analysis.

use unicode_general_category::{GeneralCategory, get_general_category};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use super::super::java_cursor::JavaCursor;

/// Whether `c` starts a numeric literal: a digit of any script, as
/// `Character.digit` answers. javac reads one outside ASCII as a digit and
/// reports it.
pub(super) fn is_digit(c: char) -> bool {
    c.is_ascii_digit() || is_non_ascii_digit(c, 10)
}

/// Whether `Character.digit(c, radix)` has a value for a `c` outside ASCII.
fn is_non_ascii_digit(c: char, radix: u32) -> bool {
    !c.is_ascii()
        && (get_general_category(c) == GeneralCategory::DecimalNumber
            || (radix == 16 && matches!(c, 'Ａ'..='Ｆ' | 'ａ'..='ｆ')))
}

/// Lex a literal that starts with a digit.
pub(super) fn lex_number(cursor: &mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>) {
    let mut literal = Literal::new(cursor);
    let kind = match (literal.cursor.first(), literal.cursor.second()) {
        // JLS 3.10.1 defines no `0o` prefix: `0o17` is the literal `0`
        // followed by the identifier `o17`, as javac reads it.
        ('0', 'x' | 'X') => literal.hexadecimal(),
        ('0', 'b' | 'B') => literal.binary(),
        _ => literal.decimal(),
    };
    (kind, literal.diagnostic())
}

/// Lex a decimal floating-point literal that starts with its `.`.
pub(super) fn lex_fraction(cursor: &mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>) {
    let mut literal = Literal::new(cursor);
    let kind = literal.fraction();
    (kind, literal.diagnostic())
}

/// One numeric literal while it is read, and what is wrong with it so far.
struct Literal<'c, 'a> {
    cursor: &'c mut JavaCursor<'a>,
    /// The first fault in the literal's shape, such as a missing exponent.
    shape: Option<DiagnosticKind>,
    non_ascii_digit: bool,
    misplaced_underscore: bool,
    /// The highest ASCII digit read, for the radixes below ten.
    highest: u32,
}

impl<'c, 'a> Literal<'c, 'a> {
    fn new(cursor: &'c mut JavaCursor<'a>) -> Self {
        Self {
            cursor,
            shape: None,
            non_ascii_digit: false,
            misplaced_underscore: false,
            highest: 0,
        }
    }

    fn diagnostic(&self) -> Option<DiagnosticKind> {
        self.shape
            .or(self
                .non_ascii_digit
                .then_some(DiagnosticKind::JIllegalNonAsciiDigit))
            .or(self
                .misplaced_underscore
                .then_some(DiagnosticKind::JNumericUnderscoreSequence))
    }

    fn wrong_shape(&mut self, kind: DiagnosticKind) {
        self.shape.get_or_insert(kind);
    }

    /// Consume the next character if it is one of `chars`.
    fn accept(&mut self, chars: [char; 2]) -> bool {
        let accepted = !self.cursor.is_eof() && chars.contains(&self.cursor.first());
        if accepted {
            self.cursor.advance();
        }
        accepted
    }

    /// Consume one group of digits and underscores, and return whether it
    /// holds a digit. A group may repeat `_` between digits (`1__0`), but it
    /// neither starts nor ends with one.
    fn digits(&mut self, radix: u32) -> bool {
        let mut seen = false;
        self.misplaced_underscore |= self.cursor.first() == '_';
        let mut after_underscore = false;
        loop {
            let c = self.cursor.first();
            if let Some(digit) = c.to_digit(radix) {
                self.highest = self.highest.max(digit);
            } else if is_non_ascii_digit(c, radix) {
                self.non_ascii_digit = true;
            } else if c != '_' {
                break;
            }
            after_underscore = c == '_';
            seen |= !after_underscore;
            self.cursor.advance();
        }
        self.misplaced_underscore |= after_underscore;
        seen
    }

    fn decimal(&mut self) -> SyntaxKind {
        let leading_zero = self.cursor.first() == '0';
        self.digits(10);
        if self.at_point() {
            self.cursor.advance();
            self.digits(10);
            if self.at_point() {
                self.wrong_shape(DiagnosticKind::JMalformedFpLit);
            }
            return self.float_tail();
        }
        if matches!(self.cursor.first(), 'e' | 'E' | 'f' | 'F' | 'd' | 'D') {
            return self.float_tail();
        }
        // An integer with a leading zero is octal, and an `8` or `9` in it is
        // an illegal digit (JLS 3.10.1). `090f`, `08.5` and `09e1` are decimal
        // floating-point literals, so the check waits until here.
        if leading_zero && self.highest > 7 {
            self.wrong_shape(DiagnosticKind::JIllegalOctalDigit);
        }
        self.integer_suffix()
    }

    /// Whether a `.` here belongs to the literal and isn't the start of a
    /// member access, as in the malformed `1.toString()`.
    fn at_point(&self) -> bool {
        let next = self.cursor.second();
        self.cursor.first() == '.'
            && (matches!(next, 'e' | 'E' | 'f' | 'F' | 'd' | 'D' | '_')
                || !super::is_java_identifier_start(next))
    }

    /// The `.`, the digits after it, and an exponent and suffix.
    fn fraction(&mut self) -> SyntaxKind {
        self.cursor.advance();
        self.digits(10);
        self.float_tail()
    }

    /// An optional decimal exponent and float suffix.
    fn float_tail(&mut self) -> SyntaxKind {
        self.exponent(['e', 'E']);
        self.float_suffix()
    }

    /// Consume an exponent that one of `markers` starts, and return whether
    /// there is one.
    fn exponent(&mut self, markers: [char; 2]) -> bool {
        if !self.accept(markers) {
            return false;
        }
        if self.cursor.first() == '_' {
            self.misplaced_underscore = true;
            self.cursor.eat_while(|c| c == '_');
        }
        self.accept(['+', '-']);
        if !self.digits(10) {
            self.wrong_shape(DiagnosticKind::JExpectedDigit);
        }
        true
    }

    fn hexadecimal(&mut self) -> SyntaxKind {
        self.cursor.advance(); // 0
        self.cursor.advance(); // x
        let whole = self.digits(16);
        if self.cursor.first() == '.' {
            self.cursor.advance();
            // `f` and `d` are hexadecimal digits here, never a suffix: only the
            // exponent, which a hexadecimal fraction must have, ends the
            // digits.
            let fraction = self.digits(16);
            // `0x.p1` has no digit on either side of its point.
            if !whole && !fraction {
                self.wrong_shape(DiagnosticKind::JInvalidNumericLiteral);
            }
            if !self.exponent(['p', 'P']) {
                self.wrong_shape(DiagnosticKind::JHexFloatWithoutExponent);
            }
            return self.float_suffix();
        }
        if whole && self.exponent(['p', 'P']) {
            return self.float_suffix();
        }
        let kind = self.integer_suffix();
        if !whole {
            let next = self.cursor.first();
            self.wrong_shape(if next.is_ascii_whitespace() || next == '\0' {
                DiagnosticKind::JInvalidNumericLiteral
            } else {
                DiagnosticKind::JExpectedHexDigit
            });
        }
        kind
    }

    fn binary(&mut self) -> SyntaxKind {
        self.cursor.advance(); // 0
        self.cursor.advance(); // b
        if !self.digits(10) {
            self.wrong_shape(DiagnosticKind::JInvalidNumericLiteral);
        } else if self.highest > 1 {
            self.wrong_shape(DiagnosticKind::JIllegalBinaryDigit);
        }
        self.integer_suffix()
    }

    fn integer_suffix(&mut self) -> SyntaxKind {
        if self.accept(['l', 'L']) {
            SyntaxKind::LONG_LITERAL
        } else {
            SyntaxKind::INT_LITERAL
        }
    }

    fn float_suffix(&mut self) -> SyntaxKind {
        if self.accept(['f', 'F']) {
            SyntaxKind::FLOAT_LITERAL
        } else {
            self.accept(['d', 'D']);
            SyntaxKind::DOUBLE_LITERAL
        }
    }
}
