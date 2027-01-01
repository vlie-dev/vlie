// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pattern and switch case-label parsing steps for [`JavaDriver`].

use vlie_syntax_kind::SyntaxKind;
use vlie_runtime::depth::DepthGuard;

use super::annotation::AnnTask;
use super::types::JavaTypeTask;
use super::{JavaDriver, JavaTask};
use crate::{declarations, expressions, lookahead, types};
use vlie_syntax::parser::marker::Marker;
use vlie_diagnostics::DiagnosticKind;

/// What a pattern past its modifiers turned out to be.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum PatternShape {
    Declaring,
    BareType,
    Missing,
}

pub(super) enum JavaPatternTask {
    /// Parse a primary pattern.
    Primary { bare_type: bool },
    /// Finish a parenthesized pattern `( Pattern )`.
    FinishParen { m: Marker, _depth: DepthGuard },
    /// Loop over pattern modifiers (`@Ann` / keywords), then continue pattern body.
    ModLoop {
        pat_m: Marker,
        mod_m: Marker,
        bare_type: bool,
    },
    /// Continue pattern after parsing its leading type.
    AfterType {
        m: Marker,
        modified: bool,
        bare_type: bool,
    },
    /// Complete the separately recognized annotated bare type.
    FinishBareType { m: Marker },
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
    /// Finish constant-expression case label (restore `no_inferred_lambda` and emit error if None).
    CaseLabelAfterExpr { saved_guard: bool },
}

fn at_pattern_modifier(p: &vlie_syntax::parser::core::Parser) -> bool {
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

impl JavaDriver<'_, '_> {
    pub(super) fn push_pat(&mut self, task: JavaPatternTask) {
        self.tasks.push(JavaTask::Pattern(Box::new(task)));
    }

    pub(super) fn step_pat(&mut self, task: JavaPatternTask) {
        match task {
            JavaPatternTask::Primary { bare_type } => self.step_pattern_primary(bare_type),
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
                bare_type,
            } => self.step_pattern_mod_loop(pat_m, mod_m, bare_type),
            JavaPatternTask::AfterType {
                m,
                modified,
                bare_type,
            } => {
                self.step_pattern_after_type(m, modified, bare_type);
            }
            JavaPatternTask::FinishBareType { m } => {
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
                    self.push_pat(JavaPatternTask::Primary { bare_type: false });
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
            JavaPatternTask::CaseLabelAfterExpr { saved_guard } => {
                self.p.swap_no_inferred_lambda(saved_guard);
                if self.last_expr.is_none()
                    && !self.p.source.is_at_recovery_end(self.p.current_pos())
                {
                    if expressions::ends_expr(self.p.current()) || self.p.at_end() {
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

    fn step_pattern_primary(&mut self, bare_type: bool) {
        if self.p.at(SyntaxKind::L_PAREN) {
            let Some(_depth) = vlie_runtime::depth::enter() else {
                let err = self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
                self.last_pattern = Some((err, false, PatternShape::Missing));
                return;
            };
            let m = self.p.start();
            self.p.error_diagnostic(DiagnosticKind::JExpectedType);
            self.p.bump();
            self.push_pat(JavaPatternTask::FinishParen { m, _depth });
            self.push_pat(JavaPatternTask::Primary { bare_type: false });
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
        if bare_type && lookahead::annotated_bare_type_ahead(self.p) {
            let m = self.p.start();
            self.push_pat(JavaPatternTask::FinishBareType { m });
            self.push_type(JavaTypeTask::ParseType { with_dims: true });
            return;
        }
        let pat_m = self.p.start();
        if at_pattern_modifier(self.p) {
            let mod_m = self.p.start();
            self.step_pattern_mod_loop(pat_m, mod_m, bare_type);
        } else {
            self.continue_pattern_after_mods(pat_m, false, bare_type);
        }
    }

    fn step_pattern_mod_loop(&mut self, pat_m: Marker, mod_m: Marker, bare_type: bool) {
        while at_pattern_modifier(self.p) {
            if self.p.at(SyntaxKind::AT) {
                self.push_pat(JavaPatternTask::ModLoop {
                    pat_m,
                    mod_m,
                    bare_type,
                });
                self.push_ann(AnnTask::ParseAnnotation);
                return;
            }
            self.p.bump();
        }
        mod_m.complete(self.p, SyntaxKind::MODIFIER_LIST);
        self.continue_pattern_after_mods(pat_m, true, bare_type);
    }

    fn continue_pattern_after_mods(&mut self, m: Marker, modified: bool, bare_type: bool) {
        if modified && self.p.at_ident("_") && !lookahead::continues_type_name(self.p) {
            self.p.bump();
            self.last_pattern = Some((
                m.complete(self.p, SyntaxKind::UNNAMED_PATTERN),
                false,
                PatternShape::Declaring,
            ));
            return;
        }
        self.push_pat(JavaPatternTask::AfterType {
            m,
            modified,
            bare_type,
        });
        self.push_type(JavaTypeTask::ParseType { with_dims: true });
    }

    fn step_pattern_after_type(&mut self, m: Marker, modified: bool, bare_type: bool) {
        if self.last_type.is_some() {
            if self.p.at(SyntaxKind::L_PAREN) {
                let Some(_depth) = vlie_runtime::depth::enter() else {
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
                    self.push_pat(JavaPatternTask::Primary { bare_type: false });
                }
            } else if self.p.at(SyntaxKind::IDENT) {
                declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
                if lookahead::dimensions_end(self.p, 0) > 0 {
                    let error = self.p.start();
                    self.p
                        .error_after_previous(DiagnosticKind::JUnexpectedInExpression);
                    types::parse_dimensions(self.p);
                    error.complete(self.p, SyntaxKind::ERROR);
                }
                self.last_pattern = Some((
                    m.complete(self.p, SyntaxKind::TYPE_PATTERN),
                    false,
                    PatternShape::Declaring,
                ));
            } else {
                if !bare_type && !self.p.at_end() {
                    self.p
                        .missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
                }
                let bare = bare_type && !modified;
                self.last_pattern = Some((
                    m.complete(self.p, SyntaxKind::TYPE_PATTERN),
                    bare,
                    PatternShape::BareType,
                ));
            }
        } else {
            if modified || expressions::ends_expr(self.p.current()) || self.p.at_end() {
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
            self.push_operand(0);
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
            self.push_pat(JavaPatternTask::Primary { bare_type: false });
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
        if lookahead::pattern_label_ahead(self.p) {
            self.push_pat(JavaPatternTask::Primary { bare_type: false });
            return;
        }
        let saved_guard = self.p.swap_no_inferred_lambda(true);
        self.push_pat(JavaPatternTask::CaseLabelAfterExpr { saved_guard });
        self.tasks.push(JavaTask::Expr { min_bp: 0 });
    }
}
