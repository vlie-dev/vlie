// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether the braces of a member body alone show where it ends.
//!
//! In a well-formed body each `{` has its `}`, so a diet parse finds the end
//! by counting. Recovery can break that rule: it skips a brace as junk, or
//! gives a construct whose `{` is missing the `}` of the one around it. This
//! check passes only token sequences that no such recovery can meet, and a
//! diet parse reads any other body in full to find its end. The check may
//! reject a valid body, which costs time and not correctness.

mod follow;

use vlie_syntax::parser::core::Parser;
use vlie_syntax_kind::SyntaxKind::{self, *};

use follow::{
    can_follow, follows_operand, is_literal, nests_without_bracket, starts_only_statement,
    starts_operand,
};

use crate::lookahead::{self, TypeArgs};
use crate::recovery;

/// How many brackets may be open at once. Past the parser's nesting limit it
/// reads what is left without its structure.
const MAX_OPEN: usize = 64;

/// How many still-open nesting links without brackets, such as `else`, the
/// scan accepts before it needs the full parser's depth recovery.
const MAX_LINKS: usize = 512;

/// What stands between a bracket and its closer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Place {
    /// `(...)`, with what has to follow its `)`, and whether it can be empty or
    /// have a `,`.
    Parens { after: AfterParens, list: bool },
    /// `[...]`.
    Brackets,
    /// The elements of an array initializer.
    Array,
    /// Statements.
    Block,
    /// The labels and statements of a `switch`.
    Switch,
    /// The members of a class, an interface or a record.
    Members,
    /// The constants of an enum.
    Constants,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum AfterParens {
    Anything,
    /// The `{` of a `catch`.
    CatchBlock,
    /// The `{` of the `switch` or the `synchronized` whose operand this is.
    OperandBrace(BracePlace),
    /// Anything, inside such an operand.
    OperandPart,
    /// The body of a `for`, whose header holds `;`.
    ForBody,
    /// The `{` of a `try`, whose resources `;` separates.
    TryBlock,
    /// The arguments of `new T(...)`, which a class body may follow.
    Creation,
    /// What an annotation with arguments is on.
    Annotated,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum BracePlace {
    Block,
    Switch,
}

struct Group {
    place: Place,
    /// Links outside this group, still open after it closes.
    outer_links: usize,
    /// The `do` statements awaiting their trailing `while`.
    dos: usize,
}

/// The position after the member body at the cursor, when its braces alone
/// show that the full grammar ends it there.
pub(crate) fn closed_body_end(p: &Parser) -> Option<usize> {
    if p.nth(0) != L_BRACE {
        return None;
    }
    let end = recovery::member_body_end(p);
    let length = end.position - p.current_pos();
    let mut shape = Shape {
        p,
        open: Vec::new(),
        header: None,
        creates: false,
        called: false,
        angles_end: 0,
        initializer: false,
        links: 0,
        labels: Vec::new(),
    };
    let closed = end.stray_modifier.is_none()
        && (0..length).all(|at| shape.take(at) && shape.open.is_empty() == (at + 1 == length));
    closed.then_some(end.position)
}

struct Shape<'a, 't> {
    p: &'a Parser<'t>,
    open: Vec<Group>,
    /// The place the next `{` opens, between the keyword of a type declaration
    /// or `throws` and it.
    header: Option<Place>,
    /// Whether a `new` waits for its arguments or its dimensions.
    creates: bool,
    /// Whether the last parentheses were those of a call and not of a cast.
    called: bool,
    /// The offset after the type arguments passed so far.
    angles_end: usize,
    /// Whether an `=` in a class body waits for its `;`.
    initializer: bool,
    links: usize,
    /// For each open `switch`, whether its last label has no `->` yet.
    labels: Vec<bool>,
}

impl Shape<'_, '_> {
    /// Pass the token at `at`, or return `false` when recovery might meet it.
    fn take(&mut self, at: usize) -> bool {
        let p = self.p;
        let kind = p.nth(at);
        let previous = if at == 0 { SEMICOLON } else { p.nth(at - 1) };
        let follows = can_follow(previous, kind)
            || previous == IDENT && starts_operand(kind) && self.is_yield(at - 1)
            || previous == NEW_KW && follows_operand(kind) && p.nth(at - 2) == COLON_COLON;
        if p.nth_is_lost(at) || !follows {
            return false;
        }
        // Outside a list of type arguments a `>` compares.
        if lookahead::is_closing_angle(previous)
            && at > self.angles_end
            && self.header.is_none()
            && !starts_operand(kind)
        {
            return false;
        }
        let place = self.place();
        if self.header.is_some() && !continues_header(kind) {
            return false;
        }
        if matches!(place, Place::Block | Place::Switch | Place::Members)
            && let Some(group) = self.open.last_mut()
        {
            // A complete sibling statement cannot add to the nesting of the
            // previous one. Keep the links for a continuation, including
            // the trailing while of a do.
            if matches!(previous, SEMICOLON | R_BRACE) && kind == WHILE_KW && group.dos != 0 {
                group.dos -= 1;
            } else if !matches!(kind, ELSE_KW | CATCH_KW | FINALLY_KW)
                && (previous == SEMICOLON || previous == R_BRACE && !follows_operand(kind))
            {
                if group.dos != 0 {
                    return false;
                }
                self.links = group.outer_links;
            }
            if kind == DO_KW {
                group.dos += 1;
            }
        }
        if nests_without_bracket(previous, kind) {
            self.links += 1;
        }
        let fits = match kind {
            // An operand after a call in the operand of a header.
            _ if previous == R_PAREN
                && self.called
                && (in_operand(place)
                    || matches!(
                        place,
                        Place::Parens {
                            after: AfterParens::TryBlock,
                            ..
                        }
                    ))
                && starts_operand(kind)
                && !follows_operand(kind) =>
            {
                false
            }
            _ if matches!(
                place,
                Place::Parens {
                    after: AfterParens::CatchBlock,
                    ..
                }
            ) && !matches!(kind, IDENT | DOT | PIPE | FINAL_KW | AT | L_PAREN | R_PAREN) =>
            {
                false
            }
            // Only an annotation or `sealed` is a name before these.
            _ if previous == IDENT
                && (lookahead::is_modifier_keyword(kind)
                    || lookahead::is_primitive_or_void(kind))
                && !ends_annotation_name(p, at - 1)
                && !p.nth_is_ident(at - 1, "sealed") =>
            {
                false
            }
            L_PAREN => {
                self.open_parens(at, previous, place);
                true
            }
            R_PAREN
                if previous == L_PAREN && matches!(place, Place::Parens { list: false, .. }) =>
            {
                false
            }
            R_PAREN => self.close_parens(place, p.nth(at + 1)),
            L_BRACKET => {
                self.open(Place::Brackets);
                true
            }
            R_BRACKET => self.close(place == Place::Brackets),
            L_BRACE => self.open_brace(at, previous, place),
            // A label needs a statement, and the one of a `switch` doesn't.
            R_BRACE
                if previous == COLON
                    && at >= 2
                    && p.nth(at - 2) == IDENT
                    && self.ends_with_label(at, place) =>
            {
                false
            }
            R_BRACE if place == Place::Switch => {
                self.labels.pop();
                self.close(true)
            }
            R_BRACE => self.close(matches!(
                place,
                Place::Array | Place::Block | Place::Members | Place::Constants
            )),
            EQ => {
                self.creates = false;
                self.initializer |= place == Place::Members;
                true
            }
            COMMA => {
                self.creates = false;
                at < self.angles_end || !matches!(place, Place::Parens { list: false, .. })
            }
            SEMICOLON => {
                self.creates = false;
                self.initializer = false;
                self.header = None;
                if let Some(group) = self.open.last_mut()
                    && group.place == Place::Constants
                {
                    group.place = Place::Members;
                }
                !matches!(place, Place::Brackets | Place::Array)
                    && !matches!(place, Place::Parens { after, .. }
                    if !matches!(after, AfterParens::ForBody | AfterParens::TryBlock))
            }
            LT => {
                if let Some(end) = lookahead::type_args_end(p, at, TypeArgs::Strict) {
                    self.angles_end = self.angles_end.max(end);
                }
                !self.follows_declared_name(at) || p.nth_is_ident(at - 2, "record")
            }
            DOT => !self.follows_declared_name(at),
            // A guard has no lambda, so a second `->` is an error when the
            // first one ended a guard.
            ARROW if place == Place::Switch => self.labels.last_mut().is_some_and(std::mem::take),
            // A lambda is no statement.
            ARROW => previous != IDENT || !matches!(p.nth(at - 2), SEMICOLON | L_BRACE | R_BRACE),
            NEW_KW if previous == COLON_COLON => true,
            NEW_KW => {
                self.creates = true;
                p.nth(at + 1) != AT
            }
            CLASS_KW if previous == DOT => true,
            CLASS_KW | INTERFACE_KW => self.type_header(at, Place::Members),
            ENUM_KW => self.type_header(at, Place::Constants),
            IDENT if in_operand(place) && !matches!(previous, IDENT | GT | GT_GT | R_BRACKET) => {
                true
            }
            IDENT
                if matches!(
                    place,
                    Place::Parens {
                        after: AfterParens::TryBlock,
                        ..
                    }
                ) && matches!(previous, IDENT | GT | GT_GT | R_BRACKET) =>
            {
                p.nth(at + 1) == EQ
            }
            PLUS_PLUS | MINUS_MINUS => !matches!(
                place,
                Place::Parens {
                    after: AfterParens::TryBlock,
                    ..
                }
            ),
            IDENT
                if previous == IDENT
                    && matches!(
                        place,
                        Place::Parens {
                            after: AfterParens::CatchBlock,
                            ..
                        }
                    ) =>
            {
                p.nth(at + 1) == R_PAREN
            }
            IDENT if in_operand(place) => at >= 2 && p.nth(at - 2) == INSTANCEOF_KW,
            IDENT if self.starts_record(at, previous, place) => {
                self.type_header(at, Place::Members)
            }
            THROWS_KW => {
                self.header = Some(Place::Block);
                place == Place::Members && previous == R_PAREN
            }
            CASE_KW => place == Place::Switch && self.starts_label(),
            DEFAULT_KW => match p.nth(at + 1) {
                COLON | ARROW if previous == COMMA => true,
                COLON | ARROW => place == Place::Switch && self.starts_label(),
                _ => place == Place::Members,
            },
            CATCH_KW | FINALLY_KW => place == Place::Block || place == Place::Switch,
            SYNCHRONIZED_KW => place == Place::Members || p.nth(at + 1) == L_PAREN,
            // A local variable or type has none of the other modifiers, and
            // recovery can end a block at one.
            _ if lookahead::is_modifier_keyword(kind)
                && !matches!(kind, FINAL_KW | ABSTRACT_KW | STRICTFP_KW) =>
            {
                place == Place::Members
            }
            _ if starts_only_statement(kind) => matches!(place, Place::Block | Place::Switch),
            SWITCH_KW => place != Place::Members && place != Place::Constants,
            _ => true,
        };
        fits && self.open.len() <= MAX_OPEN && self.links <= MAX_LINKS
    }

    fn close(&mut self, matches: bool) -> bool {
        if matches && let Some(group) = self.open.pop() {
            self.links = group.outer_links;
            group.dos == 0
        } else {
            false
        }
    }

    fn place(&self) -> Place {
        self.open.last().map_or(Place::Block, |group| group.place)
    }

    fn open(&mut self, place: Place) {
        self.open.push(Group {
            place,
            outer_links: self.links,
            dos: 0,
        });
    }

    fn starts_label(&mut self) -> bool {
        self.labels.last_mut().map(|open| *open = true).is_some()
    }

    fn open_parens(&mut self, at: usize, previous: SyntaxKind, place: Place) {
        let p = self.p;
        let created = std::mem::take(&mut self.creates);
        let after = match previous {
            SWITCH_KW => AfterParens::OperandBrace(BracePlace::Switch),
            SYNCHRONIZED_KW => AfterParens::OperandBrace(BracePlace::Block),
            CATCH_KW => AfterParens::CatchBlock,
            FOR_KW => AfterParens::ForBody,
            TRY_KW => AfterParens::TryBlock,
            IDENT if ends_annotation_name(p, at - 1) => AfterParens::Annotated,
            _ if in_operand(place) => AfterParens::OperandPart,
            _ if created => AfterParens::Creation,
            _ => AfterParens::Anything,
        };
        let list = matches!(
            previous,
            IDENT | GT | GT_GT | GT_GT_GT | THIS_KW | SUPER_KW | FOR_KW
        ) || p
            .closing_paren(at)
            .is_some_and(|close| p.nth(close + 1) == ARROW);
        self.open(Place::Parens { after, list });
    }

    fn close_parens(&mut self, place: Place, next: SyntaxKind) -> bool {
        let Place::Parens { after, list } = place else {
            return false;
        };
        self.called = list;
        if !self.close(true) {
            return false;
        }
        match after {
            AfterParens::OperandBrace(brace) => {
                self.header = Some(match brace {
                    BracePlace::Block => Place::Block,
                    BracePlace::Switch => Place::Switch,
                });
                next == L_BRACE
            }
            AfterParens::CatchBlock | AfterParens::TryBlock => next == L_BRACE,
            AfterParens::Creation => {
                if next == L_BRACE {
                    self.header = Some(Place::Members);
                }
                true
            }
            AfterParens::Annotated => true,
            _ if self.initializer || self.header.is_some() => true,
            _ if self.place() == Place::Members => matches!(
                next,
                L_BRACE | SEMICOLON | THROWS_KW | L_BRACKET | DEFAULT_KW
            ),
            _ => true,
        }
    }

    fn open_brace(&mut self, at: usize, previous: SyntaxKind, place: Place) -> bool {
        let creates = std::mem::take(&mut self.creates);
        let opened = if let Some(header) = self.header.take() {
            if matches!(place, Place::Parens { .. }) {
                return false;
            }
            header
        } else {
            match previous {
                EQ if self.takes_array(at - 1, place) => Place::Array,
                R_BRACKET if creates => Place::Array,
                COMMA | L_BRACE if place == Place::Array => Place::Array,
                L_PAREN
                    if matches!(
                        place,
                        Place::Parens {
                            after: AfterParens::Annotated,
                            ..
                        }
                    ) =>
                {
                    Place::Array
                }
                EQ | R_BRACKET | COMMA | L_PAREN => return false,
                IDENT | R_PAREN if place == Place::Constants => Place::Members,
                // A compact constructor.
                IDENT
                    if place == Place::Members
                        && (matches!(self.p.nth(at - 2), SEMICOLON | L_BRACE | R_BRACE)
                            || lookahead::is_modifier_keyword(self.p.nth(at - 2))) =>
                {
                    Place::Block
                }
                IDENT | GT | GT_GT | GT_GT_GT => return false,
                _ if place == Place::Array => return false,
                _ => Place::Block,
            }
        };
        self.open(opened);
        if opened == Place::Switch {
            self.labels.push(false);
        }
        opened != Place::Switch || matches!(self.p.nth(at + 1), CASE_KW | DEFAULT_KW | R_BRACE)
    }

    /// Whether the name at `at` is the keyword of a `yield` statement.
    fn is_yield(&self, at: usize) -> bool {
        self.p.nth_is_ident(at, "yield")
            && at > 0
            && matches!(self.p.nth(at - 1), SEMICOLON | L_BRACE | R_BRACE | COLON)
    }

    /// Whether the token before `at` is a name after its type. Nothing of an
    /// expression or a type can go on with it.
    fn follows_declared_name(&self, at: usize) -> bool {
        self.p.nth(at - 1) == IDENT
            && self.is_declared(at - 1)
            && !self.p.nth_is_ident(at - 2, "when")
            && !self.is_yield(at - 2)
    }

    /// Whether the name at `at` follows its type.
    fn is_declared(&self, at: usize) -> bool {
        at > 0 && {
            let before = self.p.nth(at - 1);
            matches!(before, IDENT | R_BRACKET)
                || lookahead::is_primitive(before)
                || lookahead::is_closing_angle(before) && at <= self.angles_end
        }
    }

    /// Whether the `=` at `at` gives a variable or an annotation's element a
    /// value, which can be an array initializer, and assigns nothing.
    fn takes_array(&self, at: usize, place: Place) -> bool {
        let p = self.p;
        let Some(before) = at.checked_sub(2) else {
            return false;
        };
        match (p.nth(at - 1), p.nth(before)) {
            (R_BRACKET, before) => before == L_BRACKET,
            (IDENT, L_PAREN | COMMA) => {
                matches!(
                    place,
                    Place::Parens {
                        after: AfterParens::Annotated,
                        ..
                    }
                )
            }
            (IDENT, _) => {
                self.is_declared(at - 1)
                    && matches!(place, Place::Block | Place::Switch | Place::Members)
            }
            _ => false,
        }
    }

    /// Start the header of the type whose keyword is at `at`.
    fn type_header(&mut self, at: usize, body: Place) -> bool {
        let p = self.p;
        let place = self.place();
        self.header = Some(body);
        p.nth(at + 1) == IDENT
            && matches!(
                p.nth(at + 2),
                L_BRACE | LT | EXTENDS_KW | IMPLEMENTS_KW | L_PAREN | IDENT
            )
            && (p.nth(at + 2) != L_PAREN || p.nth(at) == IDENT)
            && (p.nth(at + 2) != IDENT || p.nth_is_ident(at + 2, "permits"))
            && matches!(place, Place::Block | Place::Switch | Place::Members)
    }

    /// Whether the `:` before the `}` at `at` ends the label of a statement.
    fn ends_with_label(&self, at: usize, place: Place) -> bool {
        let label_start = at.checked_sub(3).map_or(EOF, |before| self.p.nth(before));
        place != Place::Switch || matches!(label_start, SEMICOLON | L_BRACE | R_BRACE | COLON)
    }

    fn starts_record(&self, at: usize, previous: SyntaxKind, place: Place) -> bool {
        self.header.is_none()
            && matches!(place, Place::Block | Place::Switch | Place::Members)
            && self.p.nth_is_ident(at, "record")
            && self.p.nth(at + 1) == IDENT
            && (matches!(previous, SEMICOLON | L_BRACE | R_BRACE)
                || lookahead::is_modifier_keyword(previous))
            && matches!(self.p.nth(at + 2), L_PAREN | LT)
    }
}

/// Whether `place` is in the operand of a `switch` or a `synchronized`, where a
/// name after a type declares a variable only in a pattern.
fn in_operand(place: Place) -> bool {
    matches!(
        place,
        Place::Parens {
            after: AfterParens::OperandBrace(_) | AfterParens::OperandPart,
            ..
        }
    )
}

/// Whether the name at `at` ends that of an annotation: `@a.B`.
fn ends_annotation_name(p: &Parser, mut at: usize) -> bool {
    while at >= 3 && p.nth(at - 1) == DOT && p.nth(at - 2) == IDENT {
        at -= 2;
    }
    at >= 1 && p.nth(at - 1) == AT
}

/// Whether `kind` can stand in the header of a type or in a `throws` clause.
fn continues_header(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        IDENT
            | DOT
            | COMMA
            | LT
            | GT
            | GT_GT
            | GT_GT_GT
            | QUESTION
            | AMP
            | AT
            | EXTENDS_KW
            | IMPLEMENTS_KW
            | SUPER_KW
            | L_BRACKET
            | R_BRACKET
            | L_PAREN
            | R_PAREN
            | ELLIPSIS
            | FINAL_KW
            | L_BRACE
            | SEMICOLON
    ) || lookahead::is_primitive(kind)
        || is_literal(kind)
}
