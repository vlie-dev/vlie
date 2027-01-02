// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether the brackets of a Kotlin body alone show where it ends.
//!
//! In well-formed code each bracket has its closer, so a diet parse finds the
//! end of a block by counting. Recovery can break that rule: it skips a brace
//! as junk, or ends a list whose closer is missing. This check passes only
//! token sequences that no such recovery can meet, and a diet parse reads any
//! other body in full to find its end. The check may reject valid code, which
//! costs time and not correctness.

use vlie_syntax::parser::core::Parser;
use vlie_syntax_kind::SyntaxKind::{self, *};

use crate::declarations::is_modifier_keyword;
use crate::expressions::{is_expr_start, operator_binding_power};

/// How many brackets may be open at once. Past the parser's nesting limit it
/// reads what is left without its structure.
const MAX_OPEN: usize = 64;

/// How many tokens that nest without a bracket, such as `else`, a body may have.
const MAX_LINKS: usize = 512;

/// What stands between a bracket and its closer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Place {
    /// The header of a statement, parameters, types or names, in `(...)`, with
    /// what has to follow its `)`.
    Parens(AfterParens),
    /// The arguments of a call.
    Arguments,
    /// One expression in parentheses.
    Operand,
    /// The parameters of a class's constructor, which can declare properties.
    ClassParams,
    /// `[...]`.
    Brackets,
    /// Statements, members or the entries of a `when`.
    Block,
    /// The text and the entries of a string template.
    Template,
    /// `${...}`.
    Entry,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum AfterParens {
    Anything,
    /// The body of an `if` or a loop.
    Body,
    /// `{`.
    Brace,
}

/// The position after the bracketed group or string template that starts at
/// `start`, when its brackets alone show that the full grammar ends it there.
pub(crate) fn closed_group_end(p: &Parser, start: usize) -> Option<usize> {
    let mut shape = Shape {
        p,
        open: Vec::new(),
        links: 0,
    };
    let mut at = start;
    loop {
        if !shape.take(at) {
            return None;
        }
        at += 1;
        if shape.open.is_empty() {
            return Some(at);
        }
    }
}

/// An open bracket.
struct Group {
    place: Place,
    /// How many `if` in it can have an `else`.
    ifs: usize,
    /// Whether an operand follows its last token, the name of an infix
    /// function or the `)` of the header of an `if`.
    awaits: bool,
    /// Whether it has a `<`, so that a `>` may close type arguments.
    angles: bool,
}

impl Group {
    fn new(place: Place) -> Group {
        Group {
            place,
            ifs: 0,
            awaits: false,
            angles: false,
        }
    }
}

struct Shape<'a, 't> {
    p: &'a Parser<'t>,
    open: Vec<Group>,
    links: usize,
}

impl Shape<'_, '_> {
    /// Pass the token at `at`, or return `false` when recovery might meet it.
    fn take(&mut self, at: usize) -> bool {
        let p = self.p;
        let kind = p.kind_at(at);
        let next = p.kind_at(at + 1);
        let place = self.open.last().map(|group| group.place);
        let previous = at.checked_sub(1).map_or(SEMICOLON, |at| p.kind_at(at));
        if place.is_some() && !can_follow(p, previous, at) {
            return false;
        }
        if matches!(kind, KT_ELSE_KW | ARROW | BANG | EQ)
            || (matches!(kind, PLUS | MINUS) && !ends_operand(previous))
        {
            self.links += 1;
        }
        let in_list = matches!(
            place,
            Some(
                Place::Parens(_)
                    | Place::Arguments
                    | Place::Operand
                    | Place::ClassParams
                    | Place::Brackets
                    | Place::Entry
            )
        );
        // A place for types and names with types.
        let declares = matches!(place, Some(Place::Parens(_) | Place::ClassParams));
        let awaited = self
            .open
            .last_mut()
            .is_some_and(|group| std::mem::take(&mut group.awaits));
        let fits = match kind {
            L_PAREN => {
                let place = self.parens_at(at, if awaited { EQ } else { previous });
                self.open.push(Group::new(place));
                true
            }
            R_PAREN if previous == L_PAREN && place == Some(Place::Operand) => false,
            R_PAREN => {
                self.open.pop();
                match place {
                    Some(Place::Parens(AfterParens::Brace)) => next == L_BRACE,
                    Some(Place::Parens(AfterParens::Body)) => {
                        if let Some(group) = self.open.last_mut() {
                            group.awaits = true;
                        }
                        starts_body(next)
                    }
                    Some(
                        Place::Parens(AfterParens::Anything)
                        | Place::Arguments
                        | Place::Operand
                        | Place::ClassParams,
                    ) => true,
                    _ => false,
                }
            }
            L_BRACKET => {
                self.open.push(Group::new(Place::Brackets));
                true
            }
            R_BRACKET => self.close(Place::Brackets),
            L_BRACE => {
                self.open.push(Group::new(Place::Block));
                true
            }
            R_BRACE => self.close(Place::Block),
            STRING_TEMPLATE_START => {
                self.open.push(Group::new(Place::Template));
                true
            }
            STRING_TEMPLATE_END => {
                // A line that ends before the closing quote ends the string too.
                p.text_at(at).ends_with('"') && self.close(Place::Template)
            }
            TEMPLATE_ENTRY_START => {
                self.open.push(Group::new(Place::Entry));
                place == Some(Place::Template)
            }
            TEMPLATE_ENTRY_END => self.close(Place::Entry),
            STRING_TEMPLATE_PART | STRING_REF => place == Some(Place::Template),
            SEMICOLON | DOUBLE_SEMICOLON => !in_list,
            COMMA | AMP if place == Some(Place::Operand) => false,
            QUESTION if in_list && !declares => next == COLON_COLON,
            COLON if in_list && !declares => previous == KT_OBJECT_KW,
            EQ if in_list && !declares => {
                previous == IDENT && at >= 2 && matches!(p.kind_at(at - 2), L_PAREN | COMMA)
            }
            KT_VAL_KW | KT_VAR_KW if in_list => {
                place == Some(Place::ClassParams)
                    || (previous == L_PAREN && at >= 2 && p.kind_at(at - 2) == KT_WHEN_KW)
            }
            KT_IF_KW => {
                if let Some(group) = self.open.last_mut() {
                    group.ifs += 1;
                }
                true
            }
            KT_ELSE_KW if next != ARROW => self.open.last_mut().is_some_and(|group| {
                let after_if = group.ifs > 0;
                group.ifs = group.ifs.saturating_sub(1);
                after_if
            }),
            // `suspend` before a type that is no function's.
            IDENT if previous == IDENT && p.text_at(at - 1) == "suspend" => false,
            // An operand in the condition of an `if` or a loop.
            IDENT
                if matches!(previous, GT | STAR)
                    && place == Some(Place::Parens(AfterParens::Body))
                    && self.open.last().is_some_and(|group| !group.angles) =>
            {
                true
            }
            LT => {
                if let Some(group) = self.open.last_mut() {
                    group.angles = true;
                }
                true
            }
            // A parameter follows its modifiers.
            IDENT if declares && ends_operand(previous) => {
                previous == IDENT && is_modifier_keyword(p.text_at(at - 1))
            }
            // The name of an infix function stands between two operands.
            IDENT if in_list && is_operand_end(previous) && !awaited => {
                if let Some(group) = self.open.last_mut() {
                    group.awaits = true;
                }
                is_expr_start(next)
            }
            _ if in_list
                && is_operand_end(previous)
                && !awaited
                && is_expr_start(kind)
                && !follows_operand(kind) =>
            {
                false
            }
            KT_FUN_KW if in_list => next == L_PAREN,
            KT_OBJECT_KW if in_list => next != IDENT,
            KT_CLASS_KW if in_list => previous == COLON_COLON,
            KT_INTERFACE_KW | KT_TYPEALIAS_KW | KT_FOR_KW | KT_WHILE_KW | KT_DO_KW => !in_list,
            _ => true,
        };
        fits && self.open.len() <= MAX_OPEN && self.links <= MAX_LINKS
    }

    fn close(&mut self, place: Place) -> bool {
        self.open.pop().is_some_and(|group| group.place == place)
    }

    /// Whether an `->` follows the `)` of the `(` at `at`.
    fn before_arrow(&self, at: usize) -> bool {
        self.p
            .group_end(at - self.p.current_pos())
            .is_some_and(|end| self.p.nth(end) == ARROW)
    }

    /// What the `(` at `at` opens.
    fn parens_at(&self, at: usize, previous: SyntaxKind) -> Place {
        let p = self.p;
        let declares_class = at >= 2 && p.kind_at(at - 2) == KT_CLASS_KW;
        Place::Parens(match previous {
            // The condition of a `do`.
            KT_WHILE_KW
                if at >= 2 && p.kind_at(at - 2) == R_BRACE && !p.has_newline_before(at - 1) =>
            {
                AfterParens::Anything
            }
            KT_IF_KW | KT_FOR_KW | KT_WHILE_KW => AfterParens::Body,
            KT_WHEN_KW => AfterParens::Brace,
            IDENT if p.text_at(at - 1) == "constructor" || declares_class => {
                return Place::ClassParams;
            }
            IDENT if p.text_at(at - 1) == "catch" && at >= 2 && p.kind_at(at - 2) == R_BRACE => {
                AfterParens::Brace
            }
            // `fun name(`, `fun(` and `fun <T> name(`.
            IDENT if at >= 2 && matches!(p.kind_at(at - 2), KT_FUN_KW | GT) => {
                AfterParens::Anything
            }
            _ if ends_operand(previous) => return Place::Arguments,
            // A type, a destructured variable and the parameters of a lambda.
            KT_FUN_KW | KT_VAL_KW | KT_VAR_KW | COLON | LT | KT_IS_KW | KT_AS_KW
            | KT_AS_SAFE_KW => AfterParens::Anything,
            L_PAREN if at >= 2 && p.kind_at(at - 2) == KT_FOR_KW => AfterParens::Anything,
            _ if self.before_arrow(at) => AfterParens::Anything,
            _ => return Place::Operand,
        })
    }
}

fn is_literal(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        INT_LITERAL
            | LONG_LITERAL
            | UINT_LITERAL
            | ULONG_LITERAL
            | FLOAT_LITERAL
            | DOUBLE_LITERAL
            | CHAR_LITERAL
            | STRING_LITERAL
            | TEXT_BLOCK
            | KT_TRUE_KW
            | KT_FALSE_KW
            | KT_NULL_KW
    )
}

/// Whether `kind` can end an operand, a type or a declaration.
pub(crate) fn ends_operand(kind: SyntaxKind) -> bool {
    is_literal(kind)
        || matches!(
            kind,
            IDENT
                | R_PAREN
                | R_BRACKET
                | R_BRACE
                | STRING_TEMPLATE_END
                | KT_THIS_KW
                | KT_SUPER_KW
                | KT_CLASS_KW
                | BANG_BANG
                | PLUS_PLUS
                | MINUS_MINUS
                | QUESTION
                | GT
                | STAR
                | KT_BREAK_KW
                | KT_CONTINUE_KW
                | KT_RETURN_KW
        )
}

/// Whether `kind` ends an operand wherever it stands: none of a prefix or a
/// binary operator, or a keyword that takes an operand.
fn is_operand_end(kind: SyntaxKind) -> bool {
    ends_operand(kind)
        && !matches!(
            kind,
            GT | STAR | QUESTION | PLUS_PLUS | MINUS_MINUS | KT_RETURN_KW
        )
}

/// Whether `kind` can be the body of an `if` or a loop.
fn starts_body(kind: SyntaxKind) -> bool {
    is_expr_start(kind) || matches!(kind, KT_FOR_KW | KT_WHILE_KW | KT_DO_KW)
}

/// Whether `kind` can start a statement, a member or the entry of a `when`.
fn starts_statement(kind: SyntaxKind) -> bool {
    starts_body(kind)
        || matches!(
            kind,
            KT_VAL_KW
                | KT_VAR_KW
                | KT_CLASS_KW
                | KT_INTERFACE_KW
                | KT_TYPEALIAS_KW
                | KT_ELSE_KW
                | KT_IN_KW
                | KT_IS_KW
        )
}

fn is_assignment(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        EQ | PLUS_EQ | MINUS_EQ | STAR_EQ | SLASH_EQ | PERCENT_EQ
    )
}

/// Whether `kind` can come after a complete operand, type or declaration.
fn follows_operand(kind: SyntaxKind) -> bool {
    operator_binding_power(kind).is_some()
        || is_assignment(kind)
        || matches!(
            kind,
            DOT | SAFE_DOT
                | COLON
                | COLON_COLON
                | COMMA
                | SEMICOLON
                | DOUBLE_SEMICOLON
                | R_PAREN
                | R_BRACKET
                | R_BRACE
                | TEMPLATE_ENTRY_END
                | L_PAREN
                | L_BRACKET
                | L_BRACE
                | AT
                | ARROW
                | AMP
                | QUESTION
                | BANG_BANG
                | PLUS_PLUS
                | MINUS_MINUS
                | KT_ELSE_KW
        )
}

/// Whether well-formed code can have the token at `at` right after `previous`.
fn can_follow(p: &Parser, previous: SyntaxKind, at: usize) -> bool {
    let kind = p.kind_at(at);
    if kind == ERROR || kind == EOF {
        return false;
    }
    let starts_type = matches!(kind, IDENT | L_PAREN | AT);
    if ends_operand(previous) {
        let negated = kind == BANG && matches!(p.kind_at(at + 1), KT_IN_KW | KT_IS_KW);
        if follows_operand(kind) || negated {
            return true;
        }
        if p.has_newline_before(at) {
            return starts_statement(kind);
        }
        return match previous {
            // A body after its header, an infix call's operand, or what a
            // modifier is on.
            R_PAREN | IDENT => starts_statement(kind),
            R_BRACE => kind == KT_WHILE_KW,
            KT_RETURN_KW => is_expr_start(kind),
            QUESTION => kind == IDENT,
            GT | STAR => is_expr_start(kind),
            PLUS_PLUS | MINUS_MINUS => is_expr_start(kind),
            _ => false,
        };
    }
    match previous {
        STRING_TEMPLATE_START | STRING_TEMPLATE_PART | STRING_REF | TEMPLATE_ENTRY_END => matches!(
            kind,
            STRING_TEMPLATE_PART | STRING_REF | TEMPLATE_ENTRY_START | STRING_TEMPLATE_END
        ),
        TEMPLATE_ENTRY_START => is_expr_start(kind),
        INTERPOLATION_PREFIX => kind == STRING_TEMPLATE_START,
        L_BRACE => {
            starts_statement(kind)
                || matches!(kind, R_BRACE | SEMICOLON | DOUBLE_SEMICOLON | ARROW)
                || (kind == BANG)
        }
        SEMICOLON | DOUBLE_SEMICOLON => {
            starts_statement(kind) || matches!(kind, R_BRACE | SEMICOLON | DOUBLE_SEMICOLON)
        }
        ARROW => {
            starts_statement(kind) && !matches!(kind, KT_ELSE_KW | KT_IN_KW | KT_IS_KW)
                || kind == R_BRACE
        }
        KT_ELSE_KW => starts_body(kind) || kind == ARROW,
        L_PAREN => is_expr_start(kind) || matches!(kind, R_PAREN | STAR | KT_VAL_KW | KT_VAR_KW),
        L_BRACKET => is_expr_start(kind) || kind == R_BRACKET,
        COMMA => {
            is_expr_start(kind)
                || matches!(
                    kind,
                    R_PAREN
                        | R_BRACKET
                        | R_BRACE
                        | GT
                        | ARROW
                        | STAR
                        | KT_VAL_KW
                        | KT_VAR_KW
                        | KT_IN_KW
                        | KT_IS_KW
                        | SEMICOLON
                )
        }
        DOT | SAFE_DOT => kind == IDENT,
        COLON_COLON => matches!(kind, IDENT | KT_CLASS_KW),
        // `label@ { }` and `return@label`.
        AT => {
            matches!(kind, IDENT | L_BRACKET)
                || at >= 2 && p.kind_at(at - 2) == IDENT && starts_body(kind)
        }
        COLON => starts_type || matches!(kind, KT_THIS_KW | KT_SUPER_KW | L_BRACKET),
        LT => is_expr_start(kind) || matches!(kind, STAR | KT_IN_KW),
        KT_IS_KW | KT_AS_KW | KT_AS_SAFE_KW => starts_type,
        KT_IN_KW | KT_THROW_KW => is_expr_start(kind),
        KT_IF_KW | KT_FOR_KW | KT_WHILE_KW => kind == L_PAREN,
        KT_WHEN_KW => matches!(kind, L_PAREN | L_BRACE),
        KT_TRY_KW => kind == L_BRACE,
        KT_DO_KW => starts_body(kind),
        KT_FUN_KW => matches!(kind, IDENT | L_PAREN | LT | KT_INTERFACE_KW),
        KT_VAL_KW | KT_VAR_KW => matches!(kind, IDENT | L_PAREN | LT | AT | L_BRACKET),
        KT_INTERFACE_KW | KT_TYPEALIAS_KW => kind == IDENT,
        KT_OBJECT_KW => matches!(kind, IDENT | COLON | L_BRACE),
        BANG => is_expr_start(kind) || matches!(kind, KT_IN_KW | KT_IS_KW),
        AMP => starts_type,
        _ if operator_binding_power(previous).is_some() || is_assignment(previous) => {
            is_expr_start(kind)
        }
        _ => false,
    }
}
