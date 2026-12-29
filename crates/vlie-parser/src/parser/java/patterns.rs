// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Java 21 pattern matching: type patterns, record patterns, unnamed patterns.
//
// There is no guarded-pattern node: a `when` guard is emitted as flat `'when'
// Expr` siblings inside the enclosing switch label (see `grammar/java.ungram`).
// Nested record and parenthesized patterns execute on an explicit heap stack
// so `R(R(R(...)))` never overflows a default-size thread stack (REQ-9889).

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use crate::parser::core::Parser;
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::lookahead;
use crate::parser::java::{declarations, expressions, types};
use crate::parser::marker::Marker;

enum PatternTask {
    /// One pattern, which may be a type alone where `bare_type` says so.
    Primary {
        bare_type: bool,
    },
    FinishParen {
        m: Marker,
        _depth: DepthGuard,
    },
    RecordArgLoop {
        m: Marker,
        _depth: DepthGuard,
    },
}

const _: () = assert!(size_of::<PatternTask>() <= 48);

/// Parse a pattern. Dispatches based on what follows.
///
/// ```text
/// Pattern = TypePattern | RecordPattern | UnnamedPattern
/// ```
///
/// - `_` -> UnnamedPattern
/// - `Type(...)` -> RecordPattern
/// - `Type name` -> TypePattern
///
/// A `when` guard is not part of the pattern: it is parsed by the switch-label
/// parser as flat `'when' Expr` siblings after the pattern completes.
pub(crate) fn parse_pattern(p: &mut Parser) {
    run(p, false);
}

/// Parse what follows `instanceof`: a pattern or a type (JLS 15.20.2).
pub(crate) fn parse_pattern_or_type(p: &mut Parser) {
    run(p, true);
}

fn run(p: &mut Parser, bare_type: bool) {
    let mut tasks = Vec::with_capacity(8);
    tasks.push(PatternTask::Primary { bare_type });
    while let Some(task) = tasks.pop() {
        match task {
            PatternTask::Primary { bare_type } => step_primary(p, &mut tasks, bare_type),
            PatternTask::FinishParen { m, _depth } => {
                p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                m.complete(p, SyntaxKind::TYPE_PATTERN);
            }
            PatternTask::RecordArgLoop { m, _depth } => {
                if p.eat(SyntaxKind::COMMA) {
                    tasks.push(PatternTask::RecordArgLoop { m, _depth });
                    tasks.push(PatternTask::Primary { bare_type: false });
                } else {
                    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                    m.complete(p, SyntaxKind::RECORD_PATTERN);
                }
            }
        }
    }
}

fn step_primary(p: &mut Parser, tasks: &mut Vec<PatternTask>, bare_type: bool) {
    // No release has parenthesized patterns, so `(` starts no type here. The
    // pattern inside still reads as one.
    if p.at(SyntaxKind::L_PAREN) {
        let Some(_depth) = vlie_common::depth::enter() else {
            p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        let m = p.start();
        p.error_diagnostic(DiagnosticKind::JExpectedType);
        p.bump();
        tasks.push(PatternTask::FinishParen { m, _depth });
        tasks.push(PatternTask::Primary { bare_type: false });
        return;
    }

    let m = p.start();
    if bare_type && lookahead::annotated_bare_type_ahead(p) {
        types::parse_type(p);
        m.complete(p, SyntaxKind::TYPE_PATTERN);
        return;
    }
    let modified = parse_pattern_modifiers(p);
    if p.at_ident("_") && !(modified && lookahead::continues_type_name(p)) {
        p.bump();
        m.complete(p, SyntaxKind::UNNAMED_PATTERN);
        return;
    }
    if types::parse_type(p).is_none() {
        // After modifiers the token is left to what follows the pattern.
        if modified || expressions::ends_expr(p.current()) {
            p.error_diagnostic(DiagnosticKind::JExpectedType);
        } else {
            p.error_and_bump_diagnostic(DiagnosticKind::JExpectedType);
        }
        m.complete(p, SyntaxKind::TYPE_PATTERN);
        return;
    }
    if p.at(SyntaxKind::L_PAREN) {
        let Some(_depth) = vlie_common::depth::enter() else {
            p.depth_exceeded(DiagnosticKind::JInternalLimit);
            m.complete(p, SyntaxKind::RECORD_PATTERN);
            return;
        };
        p.bump();
        if p.eat(SyntaxKind::R_PAREN) {
            m.complete(p, SyntaxKind::RECORD_PATTERN);
        } else {
            tasks.push(PatternTask::RecordArgLoop { m, _depth });
            tasks.push(PatternTask::Primary { bare_type: false });
        }
        return;
    }
    if p.at(SyntaxKind::IDENT) {
        declarations::parse_name(p, DiagnosticKind::JExpectedIdent);
        if lookahead::dimensions_end(p, 0) > 0 {
            // A pattern variable's name takes no dimensions (JLS 14.30.1).
            let em = p.start();
            p.error_after_previous(DiagnosticKind::JUnexpectedInExpression);
            types::parse_dimensions(p);
            em.complete(p, SyntaxKind::ERROR);
        }
    } else if !bare_type && !p.at_end() {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
    }
    m.complete(p, SyntaxKind::TYPE_PATTERN);
}

/// Parse the annotations and modifier keywords ahead of a pattern into a
/// `MODIFIER_LIST`. Builds no node when there are none, and says whether there
/// were any.
fn parse_pattern_modifiers(p: &mut Parser) -> bool {
    if !at_pattern_modifier(p) {
        return false;
    }
    let m = p.start();
    while at_pattern_modifier(p) {
        if p.at(SyntaxKind::AT) {
            declarations::parse_annotation(p);
        } else {
            p.bump();
        }
    }
    m.complete(p, SyntaxKind::MODIFIER_LIST);
    true
}

fn at_pattern_modifier(p: &Parser) -> bool {
    (p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT)
        || (lookahead::is_modifier_keyword(p.current()) && !p.at(SyntaxKind::DEFAULT_KW))
}
