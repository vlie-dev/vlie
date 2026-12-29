// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pattern and switch case-label parsing steps for [`JavaDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::annotation::AnnTask;
use super::types::JavaTypeTask;
use super::{JavaDriver, JavaTask};
use crate::parser::core::Checkpoint;
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::{declarations, expressions, types};
use crate::parser::marker::Marker;

/// What a pattern past its modifiers turned out to be.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum PatternShape {
    Declaring,
    BareType,
    Missing,
}

pub(super) enum JavaPatternTask {
    /// Parse a primary pattern.
    Primary,
    /// Finish a parenthesized pattern `( Pattern )`.
    FinishParen { m: Marker, _depth: DepthGuard },
    /// Loop over pattern modifiers (`@Ann` / keywords), then continue pattern body.
    ModLoop {
        pat_m: Marker,
        mod_m: Marker,
        had_keyword: bool,
        spec_cp: Option<Box<Checkpoint>>,
    },
    /// Continue pattern after parsing its leading type.
    AfterType { m: Marker, modified: bool },
    /// Speculative `@A ...` pattern rollback check.
    AfterAnnotatedSpeculation {
        cp: Box<Checkpoint>,
        had_keyword: bool,
    },
    /// Complete rolled-back `@A Type` bare-type pattern.
    FinishSpecRollback { m: Marker },
    /// Continue comma-separated record pattern arguments.
    RecordArgLoop {
        m: Marker,
        _depth: DepthGuard,
        first: bool,
    },
    /// Parse comma-separated switch `case` labels.
    CaseLabels { first: bool },
    /// Parse one switch `case` label (pattern or constant expression).
    CaseLabel,
    /// Check outcome of speculative case-label pattern probe; rollback to expr if bare/invalid.
    CaseLabelAfterPatternProbe { cp: Box<Checkpoint> },
    /// Finish constant-expression case label (restore `no_inferred_lambda` and emit error if None).
    CaseLabelAfterExpr { saved_guard: bool },
}

fn at_pattern_modifier(p: &crate::parser::core::Parser) -> bool {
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

fn continues_type_name(p: &crate::parser::core::Parser) -> bool {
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

fn parenthesized_type_ahead(p: &crate::parser::core::Parser) -> bool {
    let mut n = 0;
    while p.nth(n) == SyntaxKind::L_PAREN {
        n += 1;
    }
    let first = p.nth(n);
    matches!(
        first,
        SyntaxKind::IDENT | SyntaxKind::FINAL_KW | SyntaxKind::AT
    ) || types::is_primitive_type(first)
}

impl JavaDriver<'_, '_> {
    pub(super) fn push_pat(&mut self, task: JavaPatternTask) {
        self.tasks.push(JavaTask::Pattern(Box::new(task)));
    }

    pub(super) fn step_pat(&mut self, task: JavaPatternTask) {
        match task {
            JavaPatternTask::Primary => self.step_pattern_primary(),
            JavaPatternTask::FinishParen { m, _depth } => {
                let bare = self.last_pattern.is_some_and(|(_, b, _)| b);
                self.p
                    .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                self.last_pattern = Some((
                    m.complete(self.p, SyntaxKind::TYPE_PATTERN),
                    bare,
                    PatternShape::Declaring,
                ));
            }
            JavaPatternTask::ModLoop {
                pat_m,
                mod_m,
                had_keyword,
                spec_cp,
            } => self.step_pattern_mod_loop(pat_m, mod_m, had_keyword, spec_cp),
            JavaPatternTask::AfterType { m, modified } => {
                self.step_pattern_after_type(m, modified);
            }
            JavaPatternTask::AfterAnnotatedSpeculation { cp, had_keyword } => {
                if let Some((cm, _, shape)) = self.last_pattern {
                    if shape != PatternShape::BareType || had_keyword {
                        self.last_pattern = Some((cm, false, shape));
                    } else {
                        self.p.rollback(*cp);
                        let m = self.p.start();
                        self.push_pat(JavaPatternTask::FinishSpecRollback { m });
                        self.push_type(JavaTypeTask::ParseType { with_dims: true });
                    }
                }
            }
            JavaPatternTask::FinishSpecRollback { m } => {
                self.last_pattern = Some((
                    m.complete(self.p, SyntaxKind::TYPE_PATTERN),
                    true,
                    PatternShape::BareType,
                ));
            }
            JavaPatternTask::RecordArgLoop { m, _depth, first } => {
                if !first && self.p.eat(SyntaxKind::COMMA) {
                    self.push_pat(JavaPatternTask::RecordArgLoop {
                        m,
                        _depth,
                        first: false,
                    });
                    self.push_pat(JavaPatternTask::Primary);
                } else {
                    self.p
                        .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                    self.last_pattern = Some((
                        m.complete(self.p, SyntaxKind::RECORD_PATTERN),
                        false,
                        PatternShape::Declaring,
                    ));
                }
            }
            JavaPatternTask::CaseLabels { first } => {
                if first || self.p.eat(SyntaxKind::COMMA) {
                    self.push_pat(JavaPatternTask::CaseLabels { first: false });
                    self.push_pat(JavaPatternTask::CaseLabel);
                }
            }
            JavaPatternTask::CaseLabel => self.step_case_label(),
            JavaPatternTask::CaseLabelAfterPatternProbe { cp } => {
                let bare_type = self.last_pattern.is_none_or(|(_, bare, _)| bare);
                let is_valid_boundary = !bare_type
                    && (matches!(
                        self.p.current(),
                        SyntaxKind::COMMA | SyntaxKind::ARROW | SyntaxKind::COLON
                    ) || self.p.at_ident("when"));
                if !is_valid_boundary {
                    self.p.rollback(*cp);
                    let saved_guard = self.p.swap_no_inferred_lambda(true);
                    self.push_pat(JavaPatternTask::CaseLabelAfterExpr { saved_guard });
                    self.tasks.push(JavaTask::Expr { min_bp: 0 });
                }
            }
            JavaPatternTask::CaseLabelAfterExpr { saved_guard } => {
                self.p.swap_no_inferred_lambda(saved_guard);
                if self.last_expr.is_none() && !self.p.at_end() {
                    if expressions::ends_expr(self.p.current()) {
                        expressions::missing_expr(
                            self.p,
                            DiagnosticKind::JUnexpectedAfterCaseLabel,
                        );
                    } else {
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedAfterCaseLabel);
                        self.p.bump_any();
                    }
                }
            }
        }
    }

    fn step_pattern_primary(&mut self) {
        if self.p.at(SyntaxKind::L_PAREN) {
            let Some(_depth) = vlie_common::depth::enter() else {
                let err = self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
                self.last_pattern = Some((err, false, PatternShape::Missing));
                return;
            };
            let m = self.p.start();
            self.p.bump();
            self.push_pat(JavaPatternTask::FinishParen { m, _depth });
            self.push_pat(JavaPatternTask::Primary);
            return;
        }
        if self.p.at_ident("_") {
            let m = self.p.start();
            self.p.bump();
            self.last_pattern = Some((
                m.complete(self.p, SyntaxKind::UNNAMED_PATTERN),
                false,
                PatternShape::Declaring,
            ));
            return;
        }
        let spec_cp = if self.p.at(SyntaxKind::AT) {
            Some(Box::new(self.p.checkpoint()))
        } else {
            None
        };
        let pat_m = self.p.start();
        if at_pattern_modifier(self.p) {
            let mod_m = self.p.start();
            self.step_pattern_mod_loop(pat_m, mod_m, false, spec_cp);
        } else {
            self.continue_pattern_after_mods(pat_m, false, false, spec_cp);
        }
    }

    fn step_pattern_mod_loop(
        &mut self,
        pat_m: Marker,
        mod_m: Marker,
        mut had_keyword: bool,
        spec_cp: Option<Box<Checkpoint>>,
    ) {
        while at_pattern_modifier(self.p) {
            if self.p.at(SyntaxKind::AT) {
                self.push_pat(JavaPatternTask::ModLoop {
                    pat_m,
                    mod_m,
                    had_keyword,
                    spec_cp,
                });
                self.push_ann(AnnTask::ParseAnnotation);
                return;
            }
            had_keyword = true;
            self.p.bump();
        }
        mod_m.complete(self.p, SyntaxKind::MODIFIER_LIST);
        self.continue_pattern_after_mods(pat_m, true, had_keyword, spec_cp);
    }

    fn continue_pattern_after_mods(
        &mut self,
        m: Marker,
        modified: bool,
        had_keyword: bool,
        spec_cp: Option<Box<Checkpoint>>,
    ) {
        if let Some(cp) = spec_cp {
            self.push_pat(JavaPatternTask::AfterAnnotatedSpeculation { cp, had_keyword });
        }
        if modified && self.p.at_ident("_") && !continues_type_name(self.p) {
            self.p.bump();
            self.last_pattern = Some((
                m.complete(self.p, SyntaxKind::UNNAMED_PATTERN),
                false,
                PatternShape::Declaring,
            ));
            return;
        }
        self.push_pat(JavaPatternTask::AfterType { m, modified });
        self.push_type(JavaTypeTask::ParseType { with_dims: true });
    }

    fn step_pattern_after_type(&mut self, m: Marker, modified: bool) {
        if self.last_type.is_some() {
            if self.p.at(SyntaxKind::L_PAREN) {
                let Some(_depth) = vlie_common::depth::enter() else {
                    self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
                    self.last_pattern = Some((
                        m.complete(self.p, SyntaxKind::RECORD_PATTERN),
                        false,
                        PatternShape::Declaring,
                    ));
                    return;
                };
                self.p
                    .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
                if self.p.at(SyntaxKind::R_PAREN) {
                    self.p
                        .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                    self.last_pattern = Some((
                        m.complete(self.p, SyntaxKind::RECORD_PATTERN),
                        false,
                        PatternShape::Declaring,
                    ));
                } else {
                    self.push_pat(JavaPatternTask::RecordArgLoop {
                        m,
                        _depth,
                        first: false,
                    });
                    self.push_pat(JavaPatternTask::Primary);
                }
            } else if self.p.at(SyntaxKind::IDENT) {
                declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
                while self.p.at(SyntaxKind::L_BRACKET) && self.p.nth(1) == SyntaxKind::R_BRACKET {
                    self.p.bump();
                    self.p.bump();
                }
                self.last_pattern = Some((
                    m.complete(self.p, SyntaxKind::TYPE_PATTERN),
                    false,
                    PatternShape::Declaring,
                ));
            } else {
                let bare = !modified;
                self.last_pattern = Some((
                    m.complete(self.p, SyntaxKind::TYPE_PATTERN),
                    bare,
                    PatternShape::BareType,
                ));
            }
        } else {
            if modified {
                self.p.error_diagnostic(DiagnosticKind::JExpectedType);
            } else {
                self.p
                    .error_and_bump_diagnostic(DiagnosticKind::JExpectedType);
            }
            self.last_pattern = Some((
                m.complete(self.p, SyntaxKind::TYPE_PATTERN),
                false,
                PatternShape::Missing,
            ));
        }
    }

    fn step_case_label(&mut self) {
        if self.p.at(SyntaxKind::NULL_LITERAL) {
            self.tasks.push(JavaTask::Operand { min_bp: 0 });
            return;
        }
        if self.p.at(SyntaxKind::DEFAULT_KW) {
            self.p.bump();
            return;
        }
        if self.p.at_ident("_")
            || self.p.at(SyntaxKind::FINAL_KW)
            || self.p.at(SyntaxKind::AT)
            || types::is_primitive_type(self.p.current())
        {
            self.push_pat(JavaPatternTask::Primary);
            return;
        }
        if self.p.at(SyntaxKind::L_PAREN) && parenthesized_type_ahead(self.p) {
            let cp = Box::new(self.p.checkpoint());
            self.push_pat(JavaPatternTask::CaseLabelAfterPatternProbe { cp });
            self.push_pat(JavaPatternTask::Primary);
            return;
        }
        if self.p.at(SyntaxKind::IDENT)
            && matches!(
                self.p.nth(1),
                SyntaxKind::ARROW | SyntaxKind::COLON | SyntaxKind::COMMA
            )
        {
            let m = self.p.start();
            self.p.bump();
            m.complete(self.p, SyntaxKind::NAME_EXPR);
            return;
        }
        if self.p.at(SyntaxKind::IDENT) {
            let cp = Box::new(self.p.checkpoint());
            self.push_pat(JavaPatternTask::CaseLabelAfterPatternProbe { cp });
            self.push_pat(JavaPatternTask::Primary);
            return;
        }
        let saved_guard = self.p.swap_no_inferred_lambda(true);
        self.push_pat(JavaPatternTask::CaseLabelAfterExpr { saved_guard });
        self.tasks.push(JavaTask::Expr { min_bp: 0 });
    }
}
