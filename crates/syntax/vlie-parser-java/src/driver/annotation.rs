// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Annotation, annotation-value, and modifier-list steps for [`JavaDriver`].

use vlie_runtime::depth::DepthGuard;
use vlie_syntax_kind::SyntaxKind;

use super::{JavaDriver, JavaTask};
use crate::{declarations, expressions, lookahead, types};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::marker::Marker;

pub(super) enum AnnTask {
    /// Parse a single annotation `@Name(.Name)*[(elements)]`.
    ParseAnnotation,
    /// Finish `@Name(...)` by expecting `)` and completing `ANNOTATION`.
    FinishAnnotation { m: Marker, _depth: DepthGuard },
    /// Parse annotation elements inside `(...)`.
    Elements,
    /// Loop over `, field` items and trailing error recovery.
    ElementsLoop,
    /// Parse `key = value` as `ANNOTATION_ELEM`.
    Elem,
    /// Finish `ANNOTATION_ELEM`. `bare_name_start` records the token position
    /// of an initial bare identifier to distinguish a missing `=` from
    /// trailing tokens after an expression.
    FinishElem {
        m: Marker,
        bare_name_start: Option<usize>,
    },
    /// Parse one annotation element value (`@Ann`, `{ ... }`, or `Expr`).
    Value,
    /// Loop over `, value` inside an annotation array initializer `{ ... }`.
    ArrayLoop { _depth: DepthGuard, first: bool },
    /// Parse a `MODIFIER_LIST` (annotations + modifier keywords).
    Modifiers,
    /// Loop over remaining modifiers in a `MODIFIER_LIST`.
    ModifiersLoop {
        m: Marker,
        body_declared: bool,
        concrete: bool,
    },
}

fn is_annotation_value_start(p: &vlie_syntax::parser::core::Parser) -> bool {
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
            AnnTask::ElementsLoop => self.step_annotation_elements_loop(),
            AnnTask::Elem => self.step_annotation_elem(),
            AnnTask::FinishElem { m, bare_name_start } => {
                m.complete(self.p, SyntaxKind::ANNOTATION_ELEM);
                if bare_name_start.is_some_and(|start| self.p.current_pos() == start + 1)
                    && (self.p.at(SyntaxKind::AT)
                        || self.p.at(SyntaxKind::L_BRACE)
                        || is_annotation_value_start(self.p))
                {
                    let rest = self.p.start();
                    self.p.missing_token_diagnostic(DiagnosticKind::JExpectedEq);
                    self.p.skip_into_error(rest, |p| p.at(SyntaxKind::R_PAREN));
                }
            }
            AnnTask::Value => self.step_annotation_value(),
            AnnTask::ArrayLoop { _depth, first } => self.step_annotation_array_loop(_depth, first),
            AnnTask::Modifiers => {
                let m = self.p.start();
                self.step_modifiers_loop(m, true, false);
            }
            AnnTask::ModifiersLoop {
                m,
                body_declared,
                concrete,
            } => self.step_modifiers_loop(m, body_declared, concrete),
        }
    }

    fn step_parse_annotation(&mut self) {
        let Some(_depth) = vlie_runtime::depth::enter() else {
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
        self.push_ann(AnnTask::ElementsLoop);
        self.push_annotation_field();
    }

    fn step_annotation_elements_loop(&mut self) {
        if self.p.eat(SyntaxKind::COMMA) {
            self.push_ann(AnnTask::ElementsLoop);
            self.push_annotation_field();
            return;
        }
        if !self.p.at(SyntaxKind::R_PAREN) && !self.p.at_end() {
            let em = self.p.start();
            self.p
                .error_after_previous(DiagnosticKind::JUnexpectedInAnnotationArg);
            self.p.skip_into_error(em, |p| p.at(SyntaxKind::R_PAREN));
        }
    }

    fn push_annotation_field(&mut self) {
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::EQ {
            self.push_ann(AnnTask::Elem);
        } else if self.p.at(SyntaxKind::AT)
            || self.p.at(SyntaxKind::L_BRACE)
            || is_annotation_value_start(self.p)
        {
            let m = self.p.start();
            let bare_name_start = self.p.at(SyntaxKind::IDENT).then(|| self.p.current_pos());
            self.push_ann(AnnTask::FinishElem { m, bare_name_start });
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
        self.push_ann(AnnTask::FinishElem {
            m,
            bare_name_start: None,
        });
        self.push_ann(AnnTask::Value);
    }

    fn step_annotation_value(&mut self) {
        if self.p.at(SyntaxKind::AT) {
            self.push_ann(AnnTask::ParseAnnotation);
        } else if self.p.at(SyntaxKind::L_BRACE) {
            let Some(_depth) = vlie_runtime::depth::enter() else {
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
            self.push_operand(expressions::ELEMENT_VALUE_BP);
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

    fn step_modifiers_loop(&mut self, m: Marker, mut body_declared: bool, mut concrete: bool) {
        loop {
            let kind = self.p.current();
            if kind == SyntaxKind::AT && self.p.nth(1) != SyntaxKind::INTERFACE_KW {
                self.push_ann(AnnTask::ModifiersLoop {
                    m,
                    body_declared,
                    concrete,
                });
                self.push_ann(AnnTask::ParseAnnotation);
                return;
            }
            if self.p.nth_is_lost(0) {
                let lost = self.p.start();
                self.p.bump_any();
                if !self.p.at_end() {
                    self.p.bump_any();
                }
                lost.complete(self.p, SyntaxKind::ERROR);
                continue;
            }
            let tokens = if lookahead::is_modifier_keyword(kind) {
                1
            } else if let Some(tokens) =
                lookahead::contextual_modifier_at(self.p, 0, lookahead::Scope::Member)
            {
                tokens
            } else {
                break;
            };
            match kind {
                SyntaxKind::ABSTRACT_KW | SyntaxKind::NATIVE_KW => body_declared = false,
                SyntaxKind::DEFAULT_KW | SyntaxKind::STATIC_KW | SyntaxKind::PRIVATE_KW => {
                    concrete = true;
                }
                _ => {}
            }
            for _ in 0..tokens {
                self.p.bump();
            }
        }
        self.p.method_body_required = body_declared
            && match self.p.method_bodies {
                declarations::MethodBodies::All => true,
                declarations::MethodBodies::Concrete => concrete,
                declarations::MethodBodies::None => false,
            };
        self.last_modifiers = Some(m.complete(self.p, SyntaxKind::MODIFIER_LIST));
    }
}
