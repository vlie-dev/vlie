// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Skipping Kotlin bodies in diet mode.
//!
//! A stub ends where the full parser ends the body. A cheap scan finds that
//! end in the code it is sure of. The full grammar finds any other end: the
//! diet parse reads the body in full, and keeps only the position.

use vlie_syntax::parser::core::Parser;
use vlie_syntax::parser::marker::Marker;
use vlie_syntax_kind::SyntaxKind::{self, *};

use crate::body_shape::closed_group_end;
use crate::{declarations, expressions, statements, types};

/// Skip the block of a declaration at the current `{`, emitting a `BLOCK_STUB`
/// node.
pub(crate) fn diet_skip_block(p: &mut Parser) {
    if !skip_closed_block(p) {
        let end = p.end_of_full_parse(statements::parse_body_block);
        stub_up_to(p, end, BLOCK_STUB);
    }
}

/// Skip the block at the current `{` like [`diet_skip_block`] when its brackets
/// alone show where it ends, and return whether they do.
pub(crate) fn skip_closed_block(p: &mut Parser) -> bool {
    if p.nth(0) != L_BRACE {
        return false;
    }
    let Some(end) = closed_group_end(p, p.current_pos()) else {
        return false;
    };
    stub_up_to(p, end, BLOCK_STUB);
    true
}

fn stub_up_to(p: &mut Parser, end: usize, kind: SyntaxKind) {
    let stub = p.start();
    p.bump_to(end);
    stub.complete(p, kind);
}

/// Skip a Kotlin expression body (`= expr`) in diet mode, emitting an
/// `EXPRESSION_BODY_STUB` node. `parse` is how a full parse reads what follows
/// the `=`, which is the current token.
pub(crate) fn diet_skip_expression_body(p: &mut Parser, parse: impl FnOnce(&mut Parser)) {
    debug_assert!(p.at(EQ));
    let m = p.start();
    p.bump(); // =
    diet_skip_expression(p, m, parse);
}

/// Skip the Kotlin expression after a `=` or a `by` into the open stub marker.
pub(crate) fn diet_skip_expression(p: &mut Parser, m: Marker, parse: impl FnOnce(&mut Parser)) {
    let end = match expression_end(p) {
        Some(end) => end,
        None => p.end_of_full_parse(parse),
    };
    p.bump_to(end);
    m.complete(p, EXPRESSION_BODY_STUB);
}

/// The position after the expression at the current token, when it has only
/// forms this scan knows, and `None` otherwise.
fn expression_end(p: &Parser) -> Option<usize> {
    if p.no_trailing_lambda || p.newlines_disabled() {
        return None;
    }
    let mut scan = ExpressionScan {
        p,
        at: p.current_pos(),
        open_ifs: 0,
        parens: 0,
        links: 0,
        last: Last::Value,
    };
    scan.expression()?;
    Some(scan.at)
}

/// How many parentheses around an operand the scan enters.
const MAX_OPEN: usize = 64;

/// An expression with more links needs the full parser's depth recovery.
const MAX_LINKS: usize = 512;

/// How the part of an expression before the current token goes on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Last {
    /// A literal or another operand that is seldom called.
    Value,
    /// A name, a group or a lambda.
    Callable,
    /// A call's `)`, which a lambda on the next line can follow.
    Arguments,
}

struct ExpressionScan<'a, 't> {
    p: &'a Parser<'t>,
    at: usize,
    /// How many `if` can still have an `else`.
    open_ifs: usize,
    /// How many parentheses are open, where a newline ends nothing.
    parens: usize,
    links: usize,
    last: Last,
}

impl ExpressionScan<'_, '_> {
    fn kind(&self) -> SyntaxKind {
        self.p.kind_at(self.at)
    }

    fn next(&self) -> SyntaxKind {
        self.p.kind_at(self.at + 1)
    }

    fn link(&mut self) -> Option<()> {
        self.links += 1;
        (self.links <= MAX_LINKS).then_some(())
    }

    fn expression(&mut self) -> Option<()> {
        loop {
            self.operand()?;
            if !self.goes_on()? {
                return Some(());
            }
        }
    }

    /// Pass the operand at the current token, its prefix operators and the
    /// header of an `if` before it included.
    fn operand(&mut self) -> Option<()> {
        loop {
            self.link()?;
            match self.kind() {
                PLUS | MINUS | BANG | PLUS_PLUS | MINUS_MINUS | KT_THROW_KW => self.at += 1,
                KT_IF_KW => {
                    self.at += 1;
                    self.parenthesized()?;
                    self.open_ifs += 1;
                }
                _ => break,
            }
        }
        self.last = Last::Value;
        match self.kind() {
            INT_LITERAL | LONG_LITERAL | UINT_LITERAL | ULONG_LITERAL | FLOAT_LITERAL
            | DOUBLE_LITERAL | CHAR_LITERAL | STRING_LITERAL | TEXT_BLOCK | KT_TRUE_KW
            | KT_FALSE_KW | KT_NULL_KW => self.at += 1,
            KT_THIS_KW if self.next() != AT => self.at += 1,
            IDENT => {
                self.name()?;
                self.last = Last::Callable;
            }
            L_PAREN => {
                self.parenthesized()?;
                self.last = Last::Callable;
            }
            L_BRACE => {
                self.group(L_BRACE)?;
                self.last = Last::Callable;
            }
            L_BRACKET | STRING_TEMPLATE_START => self.at = closed_group_end(self.p, self.at)?,
            KT_OBJECT_KW => {
                self.at += 1;
                if self.kind() == COLON {
                    self.super_types()?;
                }
                self.group(L_BRACE)?;
            }
            KT_WHEN_KW => {
                self.at += 1;
                if self.kind() == L_PAREN {
                    self.parenthesized()?;
                }
                self.group(L_BRACE)?;
            }
            _ => return None,
        }
        Some(())
    }

    /// Pass the bracketed group that has to open here with `opener`.
    fn group(&mut self, opener: SyntaxKind) -> Option<()> {
        if self.kind() != opener {
            return None;
        }
        self.at = closed_group_end(self.p, self.at)?;
        Some(())
    }

    /// Pass the `(...)` with one expression that has to stand here.
    fn parenthesized(&mut self) -> Option<()> {
        if self.kind() != L_PAREN || self.parens == MAX_OPEN {
            return None;
        }
        self.at += 1;
        let open_ifs = std::mem::take(&mut self.open_ifs);
        self.parens += 1;
        self.expression()?;
        self.parens -= 1;
        self.open_ifs = open_ifs;
        if self.kind() != R_PAREN {
            return None;
        }
        self.at += 1;
        Some(())
    }

    /// Pass a name that is neither a label nor a modifier.
    fn name(&mut self) -> Option<()> {
        let next = self.next();
        let modifies = declarations::is_modifier_keyword(self.p.text_at(self.at))
            || matches!(self.p.text_at(self.at), "context" | "init" | "constructor");
        let plain = next != AT
            && !(modifies
                && (next == IDENT || next.is_keyword() || next == L_BRACE || next == L_PAREN));
        plain.then(|| self.at += 1)
    }

    /// Pass the supertypes of an object.
    fn super_types(&mut self) -> Option<()> {
        loop {
            self.at += 1; // `:` or `,`
            self.type_name()?;
            if self.kind() == L_PAREN {
                self.group(L_PAREN)?;
            }
            if self.kind() != COMMA {
                return Some(());
            }
        }
    }

    /// Pass a type that is a name, with arguments that are such types or `*`.
    fn type_name(&mut self) -> Option<()> {
        self.type_path()?;
        if self.at_type_arguments() {
            self.type_arguments()?;
        }
        self.nullable_suffix()?;
        Some(())
    }

    fn type_path(&mut self) -> Option<()> {
        loop {
            self.link()?;
            if self.kind() != IDENT
                || declarations::is_modifier_keyword(self.p.text_at(self.at))
                || self.p.has_newline_before(self.at)
            {
                return None;
            }
            self.at += 1;
            if self.kind() != DOT {
                break;
            }
            self.at += 1;
        }
        Some(())
    }

    fn at_type_arguments(&self) -> bool {
        self.kind() == LT && !self.p.has_newline_before(self.at)
    }

    fn nullable_suffix(&mut self) -> Option<()> {
        while self.kind() == QUESTION {
            self.link()?;
            self.at += 1;
        }
        Some(())
    }

    fn type_arguments(&mut self) -> Option<()> {
        let mut depth = 1;
        self.at += 1; // `<`
        loop {
            self.link()?;
            if self.kind() == STAR {
                self.at += 1;
            } else {
                self.type_path()?;
                if self.at_type_arguments() {
                    depth += 1;
                    if depth == MAX_OPEN {
                        return None;
                    }
                    self.at += 1;
                    continue;
                }
                self.nullable_suffix()?;
            }
            while self.kind() == GT {
                self.at += 1;
                depth -= 1;
                if depth == 0 {
                    return Some(());
                }
                self.nullable_suffix()?;
            }
            if self.kind() != COMMA {
                return None;
            }
            self.at += 1;
        }
    }

    /// Pass what continues the expression after an operand. Return whether
    /// another operand has to follow, or `None` when this scan can't tell.
    fn goes_on(&mut self) -> Option<bool> {
        loop {
            self.link()?;
            let on_new_line = self.parens == 0 && self.p.has_newline_before(self.at);
            match self.kind() {
                KT_ELSE_KW => {
                    self.open_ifs = self.open_ifs.checked_sub(1)?;
                    self.at += 1;
                    return Some(true);
                }
                EOF | R_PAREN | R_BRACKET | R_BRACE | COMMA => return Some(false),
                SEMICOLON => return (self.next() != KT_ELSE_KW).then_some(false),
                DOT | SAFE_DOT => {
                    self.at += 1;
                    if self.kind() != IDENT || self.p.has_newline_before(self.at) {
                        return None;
                    }
                    // A selector's identifier is a name even if its text is
                    // also a declaration modifier, as in `producer.value`.
                    self.at += 1;
                    self.last = Last::Callable;
                }
                AMP_AMP | PIPE_PIPE | ELVIS => {
                    self.at += 1;
                    return Some(true);
                }
                KT_AS_KW | KT_AS_SAFE_KW => self.tested_type()?,
                COLON => return None,
                L_BRACE | IDENT | AT
                    if self.last == Last::Arguments
                        && expressions::trailing_lambda_at(
                            self.p,
                            self.at - self.p.current_pos(),
                        ) =>
                {
                    // The full grammar reads the first trailing lambda after
                    // call arguments even after a newline. Decorated lambdas
                    // and their annotations need the full grammar.
                    if self.kind() != L_BRACE {
                        return None;
                    }
                    self.group(L_BRACE)?;
                    self.last = Last::Callable;
                }
                L_BRACE if on_new_line => return Some(false),
                AT => return self.ends_before_annotation(on_new_line).then_some(false),
                _ if on_new_line => return Some(false),
                COLON_COLON if matches!(self.next(), IDENT | KT_CLASS_KW) => {
                    self.at += 2;
                    self.last = Last::Value;
                }
                BANG_BANG | PLUS_PLUS | MINUS_MINUS => {
                    self.at += 1;
                    self.last = Last::Callable;
                }
                L_PAREN if self.last != Last::Value => {
                    self.group(L_PAREN)?;
                    self.last = Last::Arguments;
                }
                L_BRACKET => {
                    self.group(L_BRACKET)?;
                    self.last = Last::Callable;
                }
                L_BRACE if self.last != Last::Value => {
                    self.group(L_BRACE)?;
                    self.last = Last::Callable;
                }
                LT => {
                    if types::type_arguments_at(self.p, self.at - self.p.current_pos()) {
                        self.type_arguments()?;
                        if self.p.has_newline_before(self.at)
                            || !matches!(self.kind(), L_PAREN | L_BRACE)
                        {
                            return None;
                        }
                        self.last = Last::Callable;
                    } else {
                        self.at += 1;
                        return Some(true);
                    }
                }
                BANG if self.next() == KT_IS_KW => {
                    self.at += 1;
                    self.tested_type()?;
                }
                BANG if self.next() == KT_IN_KW => {
                    self.at += 2;
                    return Some(true);
                }
                KT_IS_KW => self.tested_type()?,
                IDENT => {
                    if !expressions::is_expr_start(self.next()) {
                        return None;
                    }
                    self.name()?;
                    return Some(true);
                }
                kind if expressions::operator_binding_power(kind).is_some() => {
                    self.at += 1;
                    return Some(true);
                }
                _ => return None,
            }
        }
    }

    /// Pass `is T`, `as T` or `as? T`.
    fn tested_type(&mut self) -> Option<()> {
        self.at += 1;
        self.type_name()?;
        self.last = Last::Value;
        // `T.(A) -> B`, `T & Any` and `T<` go on with the type.
        (!matches!(self.kind(), L_PAREN | AMP | LT | ARROW | DOT)).then_some(())
    }

    /// Whether the annotation here is that of a declaration on its own line, and
    /// not that of a lambda the call before it takes.
    fn ends_before_annotation(&self, on_new_line: bool) -> bool {
        let after = declarations::skip_annotations(self.p, self.at - self.p.current_pos());
        on_new_line && !matches!(self.p.nth(after), L_BRACE | AT) && self.p.nth(after + 1) != AT
    }
}
