// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Postfix, infix, ternary, required-operand, and variable-initializer steps
//! for [`JavaDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::{JavaDriver, JavaTask, Missing, TernaryState};
use crate::parser::core::Parser;
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::{declarations, expressions, lookahead, patterns, types};

/// What a missing arm of `cond ? then : else` reports.
const TERNARY_ARM: Missing = Missing::reporting(DiagnosticKind::JUnexpectedInTernaryExpression);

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
                        self.parse_created_type();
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
                            declarations::parse_class_body(self.p);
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
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedAfterMethodRef);
                        if !self.p.at_end()
                            && !self.p.at(SyntaxKind::SEMICOLON)
                            && !self.p.at(SyntaxKind::R_BRACE)
                            && !self.p.at(SyntaxKind::R_PAREN)
                        {
                            self.p.bump_any();
                        }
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
                if self.recover_annotation(DiagnosticKind::JUnexpectedInTernaryExpression) {
                    self.step_ternary_after_then(state);
                } else {
                    self.tasks.push(JavaTask::TernaryAfterThen(state));
                    self.tasks.push(JavaTask::Operand {
                        min_bp: 0,
                        missing: TERNARY_ARM.or_skip(),
                    });
                }
                return;
            }

            if self.p.at(SyntaxKind::INSTANCEOF_KW) {
                let m = lhs.precede(self.p);
                self.p.bump();
                patterns::parse_pattern_or_type(self.p);
                lhs = m.complete(self.p, SyntaxKind::INSTANCEOF_EXPR);
                continue;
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
        if self.recover_annotation(DiagnosticKind::JUnexpectedInTernaryExpression) {
            let cm = state.m.complete(self.p, SyntaxKind::TERNARY_EXPR);
            self.last_expr = Some(cm);
            self.step_postfix_infix_loop(state.start, state.min_bp, state._depth);
        } else {
            let min_bp = state.r_bp;
            self.tasks.push(JavaTask::TernaryAfterElse(state));
            self.tasks.push(JavaTask::Operand {
                min_bp,
                missing: TERNARY_ARM,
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

    pub(super) fn step_after_operand(&mut self, missing: Missing) {
        // At the end of the file the construct around the operand reports
        // what it lacks.
        if self.last_expr.is_some() || self.p.at_end() {
            return;
        }
        if missing.skip && !expressions::ends_expr(self.p.current()) {
            self.p.error_and_bump_diagnostic(missing.unexpected);
        } else {
            expressions::missing_expr(self.p, missing.unexpected);
        }
    }

    /// Report the operator at the cursor as `kind` and read it with its right
    /// operand as one erroneous expression. The operand is no fault of its
    /// own, so a missing one adds no report.
    pub(super) fn push_stray_operator(&mut self, kind: DiagnosticKind) {
        let m = self.p.start();
        self.p.error_diagnostic(kind);
        self.p.bump();
        self.tasks.push(JavaTask::CompleteStrayOp { m });
        self.tasks.push(JavaTask::Expr { min_bp: 0 });
    }

    pub(super) fn step_var_init(&mut self) {
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::ArrayInit);
        } else if self.p.at_end() {
            expressions::missing_expr(self.p, DiagnosticKind::JExpectedExpr);
        } else {
            self.tasks.push(JavaTask::Operand {
                min_bp: 0,
                missing: Missing::EXPRESSION.or_skip(),
            });
        }
    }
}
