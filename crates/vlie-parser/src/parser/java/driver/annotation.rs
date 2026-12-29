// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Annotation, annotation-value, and modifier-list steps for [`JavaDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::{JavaDriver, JavaTask};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::{declarations, expressions, types};
use crate::parser::marker::Marker;

pub(super) enum AnnTask {
    /// Parse a single annotation `@Name(.Name)*[(elements)]`.
    ParseAnnotation,
    /// Finish `@Name(...)` by expecting `)` and completing `ANNOTATION`.
    FinishAnnotation { m: Marker, _depth: DepthGuard },
    /// Parse annotation elements inside `(...)`.
    Elements,
    /// Loop over `, field` items and trailing error recovery.
    ElementsLoop { list: ElementList },
    /// Parse `key = value` as `ANNOTATION_ELEM`.
    Elem,
    /// Finish `ANNOTATION_ELEM`.
    FinishElem { m: Marker },
    /// Parse one annotation element value (`@Ann`, `{ ... }`, or `Expr`).
    Value,
    /// Loop over `, value` inside an annotation array initializer `{ ... }`.
    ArrayLoop { _depth: DepthGuard, first: bool },
    /// Parse a `MODIFIER_LIST` (annotations + modifier keywords).
    Modifiers,
    /// Loop over remaining modifiers in a `MODIFIER_LIST`.
    ModifiersLoop { m: Marker },
}

/// How an annotation's argument list starts.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum ElementList {
    /// With `name =`.
    Named,
    /// With a value.
    Value,
}

/// Whether a second value follows the current token, which in a named list
/// only a missing `=` explains. A token that may instead continue the value,
/// as `.`, `(` or an operator, doesn't count.
fn value_follows(p: &crate::parser::core::Parser) -> bool {
    let next = p.nth(1);
    matches!(next, SyntaxKind::L_BRACE | SyntaxKind::AT)
        || (expressions::is_expr_start(next)
            && !expressions::is_infix_op(next)
            && next != SyntaxKind::L_PAREN)
}

fn is_annotation_value_start(p: &crate::parser::core::Parser) -> bool {
    expressions::is_expr_start(p.current())
        || p.at(SyntaxKind::VOID_KW)
        || types::is_primitive_type(p.current())
}

impl JavaDriver<'_, '_> {
    pub(super) fn push_ann(&mut self, task: AnnTask) {
        self.tasks.push(JavaTask::Annotation(Box::new(task)));
    }

    pub(super) fn step_ann(&mut self, task: AnnTask) {
        match task {
            AnnTask::ParseAnnotation => self.step_parse_annotation(),
            AnnTask::FinishAnnotation { m, _depth } => {
                self.p
                    .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                m.complete(self.p, SyntaxKind::ANNOTATION);
            }
            AnnTask::Elements => self.step_annotation_elements(),
            AnnTask::ElementsLoop { list } => self.step_annotation_elements_loop(list),
            AnnTask::Elem => self.step_annotation_elem(),
            AnnTask::FinishElem { m } => {
                m.complete(self.p, SyntaxKind::ANNOTATION_ELEM);
            }
            AnnTask::Value => self.step_annotation_value(),
            AnnTask::ArrayLoop { _depth, first } => self.step_annotation_array_loop(_depth, first),
            AnnTask::Modifiers => {
                let m = self.p.start();
                self.p.method_body_required = self.p.implicit_no_body_depth == 0;
                self.step_modifiers_loop(m);
            }
            AnnTask::ModifiersLoop { m } => self.step_modifiers_loop(m),
        }
    }

    fn step_parse_annotation(&mut self) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        let m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::AT, DiagnosticKind::JExpectedAt);
        if self.p.at(SyntaxKind::IDENT) {
            declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedAnnotationName);
        } else {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedAnnotationName);
            m.complete(self.p, SyntaxKind::ANNOTATION);
            return;
        }
        while self.p.at(SyntaxKind::DOT) && self.p.nth(1) == SyntaxKind::IDENT {
            self.p.bump();
            declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
        }
        if self.p.at(SyntaxKind::L_PAREN) {
            self.p.bump(); // (
            self.push_ann(AnnTask::FinishAnnotation { m, _depth });
            if !self.p.at(SyntaxKind::R_PAREN) {
                self.push_ann(AnnTask::Elements);
            }
        } else {
            m.complete(self.p, SyntaxKind::ANNOTATION);
        }
    }

    fn step_annotation_elements(&mut self) {
        let list = if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::EQ {
            ElementList::Named
        } else {
            ElementList::Value
        };
        self.push_ann(AnnTask::ElementsLoop { list });
        self.push_annotation_field(list);
    }

    fn step_annotation_elements_loop(&mut self, list: ElementList) {
        if self.p.eat(SyntaxKind::COMMA) {
            self.push_ann(AnnTask::ElementsLoop { list });
            self.push_annotation_field(list);
            return;
        }
        if !self.p.at(SyntaxKind::R_PAREN) && !self.p.at_end() {
            let em = self.p.start();
            self.p
                .error_after_previous(DiagnosticKind::JUnexpectedInAnnotationArg);
            self.p.skip_into_error(em, |p| p.at(SyntaxKind::R_PAREN));
        }
    }

    fn push_annotation_field(&mut self, list: ElementList) {
        if self.p.at(SyntaxKind::IDENT)
            && (self.p.nth(1) == SyntaxKind::EQ
                || (list == ElementList::Named && value_follows(self.p)))
        {
            self.push_ann(AnnTask::Elem);
        } else if self.p.at(SyntaxKind::AT)
            || self.p.at(SyntaxKind::L_BRACE)
            || is_annotation_value_start(self.p)
        {
            let m = self.p.start();
            self.push_ann(AnnTask::FinishElem { m });
            self.push_ann(AnnTask::Value);
        } else if expressions::ends_expr(self.p.current()) {
            expressions::missing_expr(self.p, DiagnosticKind::JUnexpectedInAnnotationArg);
        } else if !self.p.at_end() {
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInAnnotationArg);
            self.p.bump_any();
        }
    }

    fn step_annotation_elem(&mut self) {
        let m = self.p.start();
        declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
        self.p
            .expect_diagnostic(SyntaxKind::EQ, DiagnosticKind::JExpectedEq);
        self.push_ann(AnnTask::FinishElem { m });
        self.push_ann(AnnTask::Value);
    }

    fn step_annotation_value(&mut self) {
        if self.p.at(SyntaxKind::AT) {
            self.push_ann(AnnTask::ParseAnnotation);
        } else if self.p.at(SyntaxKind::L_BRACE) {
            let Some(_depth) = vlie_common::depth::enter() else {
                self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
                return;
            };
            self.p.bump(); // {
            if self.p.eat(SyntaxKind::COMMA) && !self.p.at(SyntaxKind::R_BRACE) {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::MissingAnnotationArrayElement);
            }
            if self.p.at(SyntaxKind::R_BRACE) {
                self.p.bump();
            } else {
                self.push_ann(AnnTask::ArrayLoop {
                    _depth,
                    first: false,
                });
                self.push_ann(AnnTask::Value);
            }
        } else {
            self.tasks.push(JavaTask::Operand { min_bp: 0 });
        }
    }

    fn step_annotation_array_loop(&mut self, _depth: DepthGuard, first: bool) {
        if !first && self.p.eat(SyntaxKind::COMMA) && !self.p.at(SyntaxKind::R_BRACE) {
            self.push_ann(AnnTask::ArrayLoop {
                _depth,
                first: false,
            });
            self.push_ann(AnnTask::Value);
            return;
        }
        if !self.p.eat(SyntaxKind::R_BRACE) {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
        }
    }

    fn step_modifiers_loop(&mut self, m: Marker) {
        loop {
            match self.p.current() {
                SyntaxKind::AT if self.p.nth(1) != SyntaxKind::INTERFACE_KW => {
                    self.push_ann(AnnTask::ModifiersLoop { m });
                    self.push_ann(AnnTask::ParseAnnotation);
                    return;
                }
                SyntaxKind::ABSTRACT_KW | SyntaxKind::NATIVE_KW => {
                    self.p.method_body_required = false;
                    self.p.bump();
                }
                SyntaxKind::PUBLIC_KW
                | SyntaxKind::PRIVATE_KW
                | SyntaxKind::PROTECTED_KW
                | SyntaxKind::STATIC_KW
                | SyntaxKind::FINAL_KW
                | SyntaxKind::SYNCHRONIZED_KW
                | SyntaxKind::TRANSIENT_KW
                | SyntaxKind::VOLATILE_KW
                | SyntaxKind::STRICTFP_KW
                | SyntaxKind::DEFAULT_KW => {
                    self.p.bump();
                }
                SyntaxKind::IDENT => {
                    let text = self.p.current_text();
                    if text == "sealed" || text == "non" {
                        if text == "non" {
                            self.p.bump();
                            self.p.eat(SyntaxKind::MINUS);
                            if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "sealed" {
                                self.p.bump();
                            }
                        } else {
                            self.p.bump();
                        }
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        self.last_modifiers = Some(m.complete(self.p, SyntaxKind::MODIFIER_LIST));
    }
}
