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
use crate::parser::java::declarations;
use crate::parser::java::types;
use crate::parser::marker::{CompletedMarker, Marker};

/// Parse a pattern. Dispatches based on what follows.
///
/// ```text
/// Pattern = TypePattern | RecordPattern | UnnamedPattern
/// ```
///
/// A `when` guard is not part of the pattern: it is parsed by the switch-label
/// parser as flat `'when' Expr` siblings after the pattern completes.
pub(crate) fn parse_pattern(p: &mut Parser) {
    parse_primary_pattern(p);
}

/// Parse a pattern and say whether it was a bare type with no variable,
/// which `instanceof Type` writes and a case label never does: a type
/// pattern declares a variable (JLS 14.30.1), so `case Ids.A:` is a constant.
pub(crate) fn parse_pattern_is_bare_type(p: &mut Parser) -> bool {
    parse_primary_pattern(p).1
}

/// What a pattern past its modifiers turned out to be.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Shape {
    /// A type with a binding, a record pattern or an unnamed pattern.
    Declaring,
    /// A type with nothing after it.
    BareType,
    /// No type at all.
    Missing,
}

enum PatternTask {
    Primary,
    FinishParen {
        m: Marker,
        _depth: DepthGuard,
    },
    /// Speculative `@A ...` pattern rollback check.
    AfterAnnotatedSpeculation {
        cp: Box<crate::parser::core::Checkpoint>,
        had_keyword: bool,
    },
    RecordArgLoop {
        m: Marker,
        _depth: DepthGuard,
        first: bool,
    },
}

const _: () = assert!(size_of::<PatternTask>() <= 48);

/// Parse a primary pattern (not guarded), with whether it was a bare type.
///
/// Disambiguation:
/// - `_` -> UnnamedPattern
/// - `Type(...)` -> RecordPattern
/// - `Type name` -> TypePattern
fn parse_primary_pattern(p: &mut Parser) -> (CompletedMarker, bool) {
    let mut tasks = Vec::with_capacity(8);
    tasks.push(PatternTask::Primary);
    let mut last: Option<(CompletedMarker, bool, Shape)> = None;

    while let Some(task) = tasks.pop() {
        match task {
            PatternTask::Primary => {
                // Parenthesized pattern: `(String s)`.
                if p.at(SyntaxKind::L_PAREN) {
                    let Some(_depth) = vlie_common::depth::enter() else {
                        let err = p.depth_exceeded(DiagnosticKind::JInternalLimit);
                        last = Some((err, false, Shape::Missing));
                        continue;
                    };
                    let m = p.start();
                    p.bump();
                    tasks.push(PatternTask::FinishParen { m, _depth });
                    tasks.push(PatternTask::Primary);
                    continue;
                }

                // Unnamed pattern: `_`
                if p.at_ident("_") {
                    let m = p.start();
                    p.bump();
                    last = Some((
                        m.complete(p, SyntaxKind::UNNAMED_PATTERN),
                        false,
                        Shape::Declaring,
                    ));
                    continue;
                }

                // Annotations ahead of a type that declares nothing, as in
                // `o instanceof @A String`, annotate the type rather than a
                // variable, so they stay inside the type node.
                let spec_cp = if p.at(SyntaxKind::AT) {
                    Some(p.checkpoint())
                } else {
                    None
                };

                let m = p.start();
                let keyword_opt = parse_pattern_modifiers(p);
                let modified = keyword_opt.is_some();
                let keyword = keyword_opt.unwrap_or(false);

                if let Some(cp) = spec_cp {
                    tasks.push(PatternTask::AfterAnnotatedSpeculation {
                        cp: Box::new(cp),
                        had_keyword: keyword,
                    });
                }

                if modified && p.at_ident("_") && !continues_type_name(p) {
                    p.bump();
                    last = Some((
                        m.complete(p, SyntaxKind::UNNAMED_PATTERN),
                        false,
                        Shape::Declaring,
                    ));
                } else if types::parse_type(p).is_some() {
                    if p.at(SyntaxKind::L_PAREN) {
                        let Some(_depth) = vlie_common::depth::enter() else {
                            p.depth_exceeded(DiagnosticKind::JInternalLimit);
                            last = Some((
                                m.complete(p, SyntaxKind::RECORD_PATTERN),
                                false,
                                Shape::Declaring,
                            ));
                            continue;
                        };
                        p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
                        if p.at(SyntaxKind::R_PAREN) {
                            p.expect_diagnostic(
                                SyntaxKind::R_PAREN,
                                DiagnosticKind::JExpectedRParen,
                            );
                            last = Some((
                                m.complete(p, SyntaxKind::RECORD_PATTERN),
                                false,
                                Shape::Declaring,
                            ));
                        } else {
                            tasks.push(PatternTask::RecordArgLoop {
                                m,
                                _depth,
                                first: false,
                            });
                            tasks.push(PatternTask::Primary);
                        }
                    } else if p.at(SyntaxKind::IDENT) {
                        declarations::parse_name(p, DiagnosticKind::JExpectedIdent);
                        while p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
                            p.bump();
                            p.bump();
                        }
                        last = Some((
                            m.complete(p, SyntaxKind::TYPE_PATTERN),
                            false,
                            Shape::Declaring,
                        ));
                    } else {
                        let bare = !modified;
                        last = Some((
                            m.complete(p, SyntaxKind::TYPE_PATTERN),
                            bare,
                            Shape::BareType,
                        ));
                    }
                } else {
                    if modified {
                        p.error_diagnostic(DiagnosticKind::JExpectedType);
                    } else {
                        p.error_and_bump_diagnostic(DiagnosticKind::JExpectedType);
                    }
                    last = Some((
                        m.complete(p, SyntaxKind::TYPE_PATTERN),
                        false,
                        Shape::Missing,
                    ));
                }
            }
            PatternTask::FinishParen { m, _depth } => {
                let bare = last.is_some_and(|(_, b, _)| b);
                p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                last = Some((
                    m.complete(p, SyntaxKind::TYPE_PATTERN),
                    bare,
                    Shape::Declaring,
                ));
            }
            PatternTask::AfterAnnotatedSpeculation { cp, had_keyword } => {
                if let Some((cm, _, shape)) = last {
                    if shape != Shape::BareType || had_keyword {
                        last = Some((cm, false, shape));
                    } else {
                        p.rollback(*cp);
                        let m = p.start();
                        types::parse_type(p);
                        last = Some((
                            m.complete(p, SyntaxKind::TYPE_PATTERN),
                            true,
                            Shape::BareType,
                        ));
                    }
                }
            }
            PatternTask::RecordArgLoop { m, _depth, first } => {
                if !first && p.eat(SyntaxKind::COMMA) {
                    tasks.push(PatternTask::RecordArgLoop {
                        m,
                        _depth,
                        first: false,
                    });
                    tasks.push(PatternTask::Primary);
                } else {
                    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                    last = Some((
                        m.complete(p, SyntaxKind::RECORD_PATTERN),
                        false,
                        Shape::Declaring,
                    ));
                }
            }
        }
    }

    let (cm, bare, _) = last.expect("invariant: Primary always produces a CompletedMarker");
    (cm, bare)
}

/// Parse the annotations and modifier keywords ahead of a pattern into a
/// `MODIFIER_LIST`. `None` when there are none, otherwise whether a keyword
/// was among them.
fn parse_pattern_modifiers(p: &mut Parser) -> Option<bool> {
    if !at_pattern_modifier(p) {
        return None;
    }
    let m = p.start();
    let mut keyword = false;
    while at_pattern_modifier(p) {
        if p.at(SyntaxKind::AT) {
            declarations::parse_annotation(p);
        } else {
            keyword = true;
            p.bump();
        }
    }
    m.complete(p, SyntaxKind::MODIFIER_LIST);
    Some(keyword)
}

fn at_pattern_modifier(p: &Parser) -> bool {
    (p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT)
        || matches!(
            p.current(),
            SyntaxKind::FINAL_KW
                | SyntaxKind::PUBLIC_KW
                | SyntaxKind::PRIVATE_KW
                | SyntaxKind::PROTECTED_KW
                | SyntaxKind::STATIC_KW
                | SyntaxKind::ABSTRACT_KW
                | SyntaxKind::NATIVE_KW
                | SyntaxKind::SYNCHRONIZED_KW
                | SyntaxKind::TRANSIENT_KW
                | SyntaxKind::VOLATILE_KW
                | SyntaxKind::STRICTFP_KW
        )
}

/// Whether the `_` at the cursor goes on as a type's name, as in `_ x` or
/// `_.T y`, rather than standing alone as an unnamed pattern.
fn continues_type_name(p: &Parser) -> bool {
    match p.nth(1) {
        SyntaxKind::IDENT => !p.nth_is_ident(1, "when"),
        SyntaxKind::L_PAREN
        | SyntaxKind::DOT
        | SyntaxKind::LT
        | SyntaxKind::L_BRACKET
        | SyntaxKind::AT => true,
        _ => false,
    }
}
