// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Postfix, infix, ternary, variable-initializer, and switch-expression steps
//! for [`JavaDriver`].

use vlie_runtime::depth::DepthGuard;
use vlie_syntax_kind::SyntaxKind;

use super::annotation::AnnTask;
use super::pattern::JavaPatternTask;
use super::{JavaDriver, JavaTask, Missing, TernaryState};
use crate::{declarations, expressions, lookahead, recovery, types};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::marker::Marker;

use vlie_syntax::parser::core::Parser;

/// Whether an operand of this kind may stand before a selector: a `.`, a `[`,
/// a call's arguments or a `::`. An operator and a `switch` may not, outside
/// parentheses. A lambda may, as far as the grammar goes; the semantic check
/// of lambdas rejects it.
fn takes_selector(operand: SyntaxKind) -> bool {
    !matches!(
        operand,
        SyntaxKind::ASSIGN_EXPR
            | SyntaxKind::BINARY_EXPR
            | SyntaxKind::CAST_EXPR
            | SyntaxKind::INSTANCEOF_EXPR
            | SyntaxKind::POSTFIX_EXPR
            | SyntaxKind::SWITCH_EXPR
            | SyntaxKind::TERNARY_EXPR
            | SyntaxKind::UNARY_EXPR
    )
}

/// Whether the `.` just read follows an operand that names a type.
fn names_a_type(p: &Parser, operand: SyntaxKind) -> bool {
    matches!(
        operand,
        SyntaxKind::NAME_EXPR | SyntaxKind::ARRAY_TYPE | SyntaxKind::PRIMITIVE_TYPE
    ) || expressions::after_name(p)
}

impl JavaDriver<'_, '_> {
    pub(super) fn step_postfix_infix_loop(&mut self, start: usize, min_bp: u8, _depth: DepthGuard) {
        let mut lhs = self
            .last_expr
            .expect("invariant: PostfixInfixLoop entered with an expression lhs");
        loop {
            let selects = 31 >= min_bp && takes_selector(lhs.kind());
            // Postfix: ++, --
            if matches!(
                self.p.current(),
                SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS
            ) {
                if 29 < min_bp || !(selects || lhs.kind() == SyntaxKind::POSTFIX_EXPR) {
                    break;
                }
                let m = lhs.precede(self.p);
                self.p.bump();
                lhs = m.complete(self.p, SyntaxKind::POSTFIX_EXPR);
                continue;
            }

            match self.p.current() {
                SyntaxKind::DOT if selects => {
                    let m = lhs.precede(self.p);
                    self.p.bump(); // .
                    let selects_from_super = lhs.kind() == SyntaxKind::SUPER_EXPR;
                    if self.p.at(SyntaxKind::CLASS_KW) {
                        if !names_a_type(self.p, lhs.kind()) {
                            self.p
                                .missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
                        }
                        self.p.bump();
                        lhs = m.complete(self.p, SyntaxKind::CLASS_LITERAL_EXPR);
                        continue;
                    }
                    if self.p.at(SyntaxKind::THIS_KW) && expressions::after_name(self.p) {
                        self.p.bump();
                        lhs = m.complete(self.p, SyntaxKind::THIS_EXPR);
                        continue;
                    }
                    if self.p.at(SyntaxKind::SUPER_KW) {
                        self.p.bump();
                        let kind = expressions::finish_super(self.p);
                        lhs = m.complete(self.p, kind);
                        continue;
                    }
                    if self.p.at(SyntaxKind::NEW_KW) {
                        if selects_from_super {
                            self.p
                                .missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
                        }
                        self.p.bump(); // new
                        if self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p) {
                            types::parse_type_arg_list(self.p);
                        }
                        // Only a class has inner classes to create.
                        if lookahead::is_primitive_or_void(self.p.current()) {
                            self.p
                                .missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
                        }
                        if super::run_parse_type(self.p, false).is_none() && !self.p.at_end() {
                            self.p
                                .missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
                        }
                        if self.p.at(SyntaxKind::L_PAREN) {
                            self.tasks.push(JavaTask::AfterNewAfterDot {
                                m,
                                start,
                                min_bp,
                                _depth,
                            });
                            self.tasks.push(JavaTask::ArgList);
                            return;
                        }
                        if self.p.at(SyntaxKind::L_BRACE) {
                            self.tasks.push(JavaTask::AfterNewAfterDotBody {
                                m,
                                start,
                                min_bp,
                                _depth,
                            });
                            self.push_decl(super::decl::JavaDeclTask::ClassBody {
                                owner: crate::declarations::BodyOwner::Other,
                                reset_guard: true,
                                bodies: crate::declarations::MethodBodies::All,
                            });
                            return;
                        }
                        lhs = m.complete(self.p, SyntaxKind::NEW_EXPR);
                        continue;
                    }
                    let mut had_type_args = false;
                    if self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p) {
                        types::parse_type_arg_list(self.p);
                        had_type_args = true;
                    }
                    if self.p.at(SyntaxKind::SUPER_KW) {
                        self.p.bump();
                        if self.p.at(SyntaxKind::L_PAREN) {
                            self.tasks.push(JavaTask::CompleteAndResumeLoop {
                                m,
                                kind: SyntaxKind::CALL_EXPR,
                                start,
                                min_bp,
                                _depth,
                            });
                            self.tasks.push(JavaTask::ArgList);
                            return;
                        }
                        lhs = m.complete(self.p, SyntaxKind::SUPER_EXPR);
                        continue;
                    }
                    if had_type_args && self.p.at(SyntaxKind::THIS_KW) {
                        self.p.bump();
                        if self.p.at(SyntaxKind::L_PAREN) {
                            self.tasks.push(JavaTask::CompleteAndResumeLoop {
                                m,
                                kind: SyntaxKind::CALL_EXPR,
                                start,
                                min_bp,
                                _depth,
                            });
                            self.tasks.push(JavaTask::ArgList);
                            return;
                        }
                        lhs = m.complete(self.p, SyntaxKind::THIS_EXPR);
                        continue;
                    }
                    while self.p.at(SyntaxKind::AT) {
                        declarations::parse_annotation(self.p);
                    }
                    if self.p.at(SyntaxKind::THIS_KW) {
                        self.p
                            .error_beside_frontier(DiagnosticKind::JThisAsIdentifier);
                        let name = self.p.start();
                        self.p.bump();
                        name.complete(self.p, SyntaxKind::NAME_REF);
                    } else {
                        declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
                    }
                    if self.p.at(SyntaxKind::L_PAREN) {
                        if had_type_args {
                            self.tasks.push(JavaTask::CompleteAndResumeLoop {
                                m,
                                kind: SyntaxKind::CALL_EXPR,
                                start,
                                min_bp,
                                _depth,
                            });
                            self.tasks.push(JavaTask::ArgList);
                            return;
                        }
                        let fa = m.complete(self.p, SyntaxKind::FIELD_ACCESS_EXPR);
                        let call = fa.precede(self.p);
                        self.tasks.push(JavaTask::AfterDotFieldCall {
                            m: call,
                            start,
                            min_bp,
                            _depth,
                        });
                        self.tasks.push(JavaTask::ArgList);
                        return;
                    }
                    if had_type_args && !self.p.at_end() {
                        // Only a call takes type arguments (JLS 15.12).
                        self.p.error_diagnostic(DiagnosticKind::JExpectedLParen);
                    }
                    lhs = m.complete(self.p, SyntaxKind::FIELD_ACCESS_EXPR);
                    continue;
                }
                SyntaxKind::L_BRACKET if selects => {
                    if self.p.nth(1) == SyntaxKind::R_BRACKET
                        && (matches!(
                            self.p.nth(2),
                            SyntaxKind::COLON_COLON | SyntaxKind::L_BRACKET
                        ) || matches!(
                            lhs.kind(),
                            SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR
                        ))
                    {
                        let lhs_ty = lhs.change_kind(self.p, SyntaxKind::CLASS_TYPE);
                        let array_m = lhs_ty.precede(self.p);
                        self.p.bump();
                        self.p.bump();
                        let mut cur = array_m.complete(self.p, SyntaxKind::ARRAY_TYPE);
                        while self.p.at(SyntaxKind::L_BRACKET)
                            && self.p.nth(1) == SyntaxKind::R_BRACKET
                        {
                            let outer = cur.precede(self.p);
                            self.p.bump();
                            self.p.bump();
                            cur = outer.complete(self.p, SyntaxKind::ARRAY_TYPE);
                        }
                        if !self.p.at(SyntaxKind::COLON_COLON) {
                            let m = cur.precede(self.p);
                            cur = m.complete(self.p, SyntaxKind::NAME_EXPR);
                        }
                        lhs = cur;
                        continue;
                    }
                    let m = lhs.precede(self.p);
                    self.p.bump(); // [
                    self.tasks.push(JavaTask::AfterArrayIndex {
                        m,
                        start,
                        min_bp,
                        _depth,
                    });
                    self.push_operand(0);
                    return;
                }
                SyntaxKind::L_PAREN if selects && expressions::is_callee(self.p, lhs.kind()) => {
                    let m = lhs.precede(self.p);
                    self.tasks.push(JavaTask::CompleteAndResumeLoop {
                        m,
                        kind: SyntaxKind::CALL_EXPR,
                        start,
                        min_bp,
                        _depth,
                    });
                    self.tasks.push(JavaTask::ArgList);
                    return;
                }
                SyntaxKind::COLON_COLON if selects => {
                    let m = lhs.precede(self.p);
                    self.p.bump(); // ::
                    if self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p) {
                        types::parse_type_arg_list(self.p);
                    }
                    if self.p.at(SyntaxKind::NEW_KW) {
                        self.p.bump();
                    } else if self.p.at(SyntaxKind::IDENT) {
                        declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
                    } else {
                        let missing_name = self.p.start();
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedAfterMethodRef);
                        missing_name.complete(self.p, SyntaxKind::ERROR);
                    }
                    lhs = m.complete(self.p, SyntaxKind::METHOD_REF_EXPR);
                    continue;
                }
                _ => {}
            }

            let Some((l_bp, r_bp)) = expressions::infix_binding_power(self.p.current()) else {
                break;
            };
            if l_bp < min_bp {
                break;
            }

            if self.p.at(SyntaxKind::QUESTION) {
                let m = lhs.precede(self.p);
                self.p.bump(); // ?
                let state = Box::new(TernaryState {
                    m,
                    start,
                    min_bp,
                    r_bp,
                    _depth,
                });
                if self.p.at(SyntaxKind::AT) && !lookahead::annotated_method_ref_ahead(self.p) {
                    let err_start = self.p.current_token_start();
                    let em = self.p.start();
                    self.tasks.push(JavaTask::TernaryBadThenAnn {
                        em,
                        err_start,
                        lhs,
                        state,
                    });
                    self.push_ann(AnnTask::ParseAnnotation);
                } else {
                    self.tasks.push(JavaTask::TernaryAfterThen(state));
                    self.tasks.push(JavaTask::Operand {
                        min_bp: 0,
                        missing: Missing::reporting(DiagnosticKind::JUnexpectedInTernaryExpression)
                            .or_skip(),
                    });
                }
                return;
            }

            if self.p.at(SyntaxKind::INSTANCEOF_KW) {
                let m = lhs.precede(self.p);
                self.p.bump();
                self.tasks.push(JavaTask::AfterInstanceof {
                    m,
                    start,
                    min_bp,
                    _depth,
                });
                self.push_pat(JavaPatternTask::Primary { bare_type: true });
                return;
            }

            let kind = if expressions::is_assignment_op(self.p.current()) {
                SyntaxKind::ASSIGN_EXPR
            } else {
                SyntaxKind::BINARY_EXPR
            };
            let m = lhs.precede(self.p);
            self.p.bump();
            self.tasks.push(JavaTask::CompleteAndResumeLoop {
                m,
                kind,
                start,
                min_bp,
                _depth,
            });
            self.push_operand(r_bp);
            return;
        }

        if self.p.current_pos() > start {
            self.p.refuel();
        }
        self.last_expr = Some(lhs);
    }

    pub(super) fn step_ternary_after_then(&mut self, state: Box<TernaryState>) {
        self.p
            .expect_diagnostic(SyntaxKind::COLON, DiagnosticKind::JExpectedColon);
        if self.p.at(SyntaxKind::AT) && !lookahead::annotated_method_ref_ahead(self.p) {
            let err_start = self.p.current_token_start();
            let em = self.p.start();
            self.tasks.push(JavaTask::TernaryBadElseAnn {
                em,
                err_start,
                state,
            });
            self.push_ann(AnnTask::ParseAnnotation);
        } else {
            let r_bp = state.r_bp;
            self.tasks.push(JavaTask::TernaryAfterElse(state));
            self.tasks.push(JavaTask::Operand {
                min_bp: r_bp,
                missing: Missing::reporting(DiagnosticKind::JUnexpectedInTernaryExpression),
            });
        }
    }

    pub(super) fn step_operand(&mut self, min_bp: u8, missing: Missing) {
        // Where no operand stands before it, a stray operator is one fault
        // with its right operand, the way javac's parser reads `= 5`. Inside
        // a chain, as in `a + * b`, the loop reads the operator next.
        if min_bp == 0 && expressions::at_stray_operator(self.p) {
            self.push_stray_operator(missing.unexpected);
            return;
        }
        self.tasks.push(JavaTask::AfterOperand(missing));
        self.tasks.push(JavaTask::Expr { min_bp });
    }

    /// Complete a required operand's recovery. A missing operand at the real
    /// end of the file reports J01053 there, past trailing line breaks. A
    /// temporary member-recovery boundary leaves an empty node for the
    /// enclosing construct to finish recovering.
    pub(super) fn step_after_operand(&mut self, missing: Missing) {
        if self.last_expr.is_some() {
            return;
        }
        if self.p.source.is_at_recovery_end(self.p.current_pos()) {
            self.p.start().complete(self.p, SyntaxKind::ERROR);
            return;
        }
        if missing.skip && !self.p.at_end() && !expressions::ends_expr(self.p.current()) {
            let missing_expr = self.p.start();
            self.p.error_and_bump_diagnostic(missing.unexpected);
            missing_expr.complete(self.p, SyntaxKind::ERROR);
        } else {
            expressions::missing_expr(self.p, missing.unexpected);
        }
    }

    /// Report a stray operator and parse its right operand with a missing lhs.
    pub(super) fn push_stray_operator(&mut self, kind: DiagnosticKind) {
        let Some(_depth) = vlie_runtime::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        let start = self.p.current_pos();
        let missing = self.p.start();
        self.p.error_diagnostic(kind);
        self.last_expr = Some(missing.complete(self.p, SyntaxKind::ERROR));
        self.tasks.push(JavaTask::PostfixInfixLoop {
            start,
            min_bp: 0,
            _depth,
        });
    }

    pub(super) fn step_var_init(&mut self) {
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::ArrayInit);
        } else if expressions::ends_expr(self.p.current()) || self.p.at_end() {
            let missing = self.p.start();
            self.p
                .missing_operand_diagnostic(DiagnosticKind::JExpectedExpr);
            missing.complete(self.p, SyntaxKind::ERROR);
        } else {
            self.tasks.push(JavaTask::Operand {
                min_bp: 0,
                missing: Missing::EXPRESSION.or_skip(),
            });
        }
    }

    pub(super) fn step_switch_expr(&mut self) {
        let m = self.p.start();
        self.p.bump(); // switch
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        self.tasks.push(JavaTask::SwitchExprAfterSelector { m });
        self.push_operand(0);
    }

    pub(super) fn step_switch_expr_after_selector(&mut self, m: Marker) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        let body_m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        let saved_guard = self.p.swap_no_inferred_lambda(false);
        self.step_switch_expr_body_loop(m, body_m, saved_guard);
    }

    pub(super) fn step_switch_expr_body_loop(
        &mut self,
        switch_m: Marker,
        body_m: Marker,
        saved_guard: bool,
    ) {
        crate::recovery::resync_in_switch_body(self.p);
        if self.p.at(SyntaxKind::R_BRACE) || self.p.at_end() {
            self.p.swap_no_inferred_lambda(saved_guard);
            if !self.p.eat(SyntaxKind::R_BRACE) {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
            }
            body_m.complete(self.p, SyntaxKind::SWITCH_BODY);
            self.last_expr = Some(switch_m.complete(self.p, SyntaxKind::SWITCH_EXPR));
            return;
        }
        self.tasks.push(JavaTask::SwitchExprBodyLoop {
            switch_m,
            body_m,
            saved_guard,
        });
        let m = self.p.start();
        if self.p.eat(SyntaxKind::CASE_KW) {
            self.tasks.push(JavaTask::SwitchExprAfterCaseLabels { m });
            self.push_pat(JavaPatternTask::CaseLabels { first: true });
            return;
        } else if self.p.eat(SyntaxKind::DEFAULT_KW) {
            // default
        } else {
            self.p
                .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInSwitchExpression);
            m.abandon(self.p);
            return;
        }
        self.step_switch_expr_after_case_labels(m);
    }

    pub(super) fn step_switch_expr_after_case_labels(&mut self, m: Marker) {
        if self.p.at_ident("when") {
            self.p.bump();
            let guard_saved = self.p.swap_no_inferred_lambda(true);
            self.tasks.push(JavaTask::SwitchExprCaseAfterGuard {
                m,
                saved_guard: guard_saved,
            });
            self.push_operand(0);
        } else {
            self.step_switch_expr_case_body(m);
        }
    }

    pub(super) fn step_switch_expr_case_after_guard(&mut self, m: Marker, saved_guard: bool) {
        self.p.swap_no_inferred_lambda(saved_guard);
        self.step_switch_expr_case_body(m);
    }

    fn step_switch_expr_case_body(&mut self, m: Marker) {
        if self.p.eat(SyntaxKind::ARROW) {
            if self.p.at(SyntaxKind::L_BRACE) {
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::SWITCH_RULE,
                });
                self.tasks.push(JavaTask::Block { recovering: false });
            } else if self.p.at(SyntaxKind::THROW_KW) {
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::SWITCH_RULE,
                });
                self.tasks.push(JavaTask::Stmt);
            } else if self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT {
                let start = self.p.current_token_start();
                let em = self.p.start();
                declarations::parse_annotation(self.p);
                self.p
                    .error_before_current(DiagnosticKind::JUnexpectedInSwitchExpression, start);
                em.complete(self.p, SyntaxKind::ERROR);
                self.p.eat(SyntaxKind::SEMICOLON);
                m.complete(self.p, SyntaxKind::SWITCH_RULE);
            } else {
                self.tasks.push(JavaTask::SwitchExprRuleAfterExpr { m });
                self.push_operand(0);
            }
        } else if self.p.eat(SyntaxKind::COLON) {
            self.step_switch_expr_colon_stmts(m);
        } else {
            self.p.error_diagnostic(DiagnosticKind::JExpectedArrow);
            m.complete(self.p, SyntaxKind::SWITCH_CASE);
        }
    }

    pub(super) fn step_switch_expr_colon_stmts(&mut self, m: Marker) {
        recovery::resync_after_fault(self.p, recovery::ResyncStops::STATEMENTS);
        if !self.p.at(SyntaxKind::CASE_KW)
            && !self.p.at(SyntaxKind::DEFAULT_KW)
            && !self.p.at(SyntaxKind::R_BRACE)
            && !self.p.at_end()
        {
            self.tasks.push(JavaTask::SwitchExprColonStmts { m });
            self.tasks.push(JavaTask::Stmt);
        } else {
            m.complete(self.p, SyntaxKind::SWITCH_CASE);
        }
    }
}
