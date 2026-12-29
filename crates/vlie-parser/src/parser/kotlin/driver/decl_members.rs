// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Function, property, destructuring, secondary-constructor, and `init`-block
//! parsing steps for [`KtDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::decl::KtDeclTask;
use super::types::KtTypeTask;
use super::{KtDriver, KtTask};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::kotlin::declarations::{
    ConsumedModifiers, is_expression_body_declaration, is_modifier_start, kt_parse_name_ref,
    looks_like_paren_receiver, parse_contract_clause, parse_fun_name_and_receiver,
    parse_fun_param_list, parse_property_name_and_receiver, semicolon_before_accessor,
    try_parse_property_accessor,
};
use crate::parser::kotlin::{statements, types};
use crate::parser::marker::Marker;

impl KtDriver<'_, '_> {
    pub(super) fn step_type_annotation(&mut self) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            return;
        };
        let m = self.p.start();
        let saved_ctx = self.p.context_error_code;
        self.p.bump(); // @
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::COLON {
            self.p.bump();
            self.p.bump();
        }
        if self.p.at(SyntaxKind::L_BRACKET) {
            self.p.bump(); // [
            self.step_type_annotation_bracket_loop(m, saved_ctx, _depth);
            return;
        }
        if self.p.at(SyntaxKind::IDENT) {
            self.p.bump();
            while self.p.at(SyntaxKind::DOT) && self.p.nth(1) == SyntaxKind::IDENT {
                self.p.bump();
                self.p.bump();
            }
        }
        self.push_decl(KtDeclTask::TypeAnnotationAfterTypeArgs {
            m,
            saved_ctx,
            _depth,
        });
        if self.p.at(SyntaxKind::LT) {
            self.push_type(KtTypeTask::TypeArgList);
        }
    }

    pub(super) fn step_type_annotation_bracket_loop(
        &mut self,
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    ) {
        if self.p.at(SyntaxKind::IDENT) {
            self.p.bump();
            while self.p.at(SyntaxKind::DOT) && self.p.nth(1) == SyntaxKind::IDENT {
                self.p.bump();
                self.p.bump();
            }
            self.push_decl(KtDeclTask::TypeAnnotationBracketLoop {
                m,
                saved_ctx,
                _depth,
            });
            if self.p.at(SyntaxKind::L_PAREN) {
                self.tasks.push(KtTask::ValueArgList);
            }
            return;
        }
        self.p.context_error_code = Some(DiagnosticKind::KExpectedRBracket);
        self.p.kt_expect(SyntaxKind::R_BRACKET);
        self.p.context_error_code = saved_ctx;
        m.complete(self.p, SyntaxKind::KT_ANNOTATION);
    }

    pub(super) fn step_annotation(&mut self) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            return;
        };
        let m = self.p.start();
        let saved_ctx = self.p.context_error_code;
        self.p.bump(); // @
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::COLON {
            self.p.bump();
            self.p.bump();
        }
        if self.p.at(SyntaxKind::L_BRACKET) {
            self.p.bump(); // [
            self.step_annotation_bracket_loop(m, saved_ctx, _depth);
            return;
        }
        if self.p.at(SyntaxKind::IDENT) {
            let em = self.p.start();
            kt_parse_name_ref(self.p);
            self.push_decl(KtDeclTask::AnnotationSegmentsLoop {
                m,
                em,
                saved_ctx,
                _depth,
            });
            if self.p.at(SyntaxKind::LT) && types::try_parse_type_arguments(self.p) {
                self.push_type(KtTypeTask::TypeArgList);
            }
        } else {
            self.p
                .error_diagnostic(DiagnosticKind::KAnnotationWithoutName);
            self.p.context_error_code = saved_ctx;
            m.complete(self.p, SyntaxKind::KT_ANNOTATION);
        }
    }

    pub(super) fn step_annotation_bracket_loop(
        &mut self,
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    ) {
        if self.p.at(SyntaxKind::IDENT) {
            let em = self.p.start();
            kt_parse_name_ref(self.p);
            while self.p.at(SyntaxKind::DOT) && self.p.nth(1) == SyntaxKind::IDENT {
                self.p.bump();
                kt_parse_name_ref(self.p);
            }
            self.push_decl(KtDeclTask::AnnotationBracketLoop {
                m,
                saved_ctx,
                _depth,
            });
            self.tasks.push(KtTask::CompleteWrapper {
                m: em,
                kind: SyntaxKind::KT_ANNOTATION_ENTRY,
            });
            if self.p.at(SyntaxKind::L_PAREN) {
                self.tasks.push(KtTask::ValueArgList);
            }
            return;
        }
        self.p.context_error_code = Some(DiagnosticKind::KExpectedRBracket);
        self.p.kt_expect(SyntaxKind::R_BRACKET);
        self.p.context_error_code = saved_ctx;
        m.complete(self.p, SyntaxKind::KT_ANNOTATION);
    }

    pub(super) fn step_annotation_segments_loop(
        &mut self,
        m: Marker,
        em: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    ) {
        if self.p.at(SyntaxKind::DOT) && self.p.nth(1) == SyntaxKind::IDENT {
            self.p.bump();
            kt_parse_name_ref(self.p);
            self.push_decl(KtDeclTask::AnnotationSegmentsLoop {
                m,
                em,
                saved_ctx,
                _depth,
            });
            if self.p.at(SyntaxKind::LT) && types::try_parse_type_arguments(self.p) {
                self.push_type(KtTypeTask::TypeArgList);
            }
            return;
        }
        if self.p.at(SyntaxKind::L_PAREN) {
            if self.p.context_error_code.is_none() {
                self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInAnnotationArgument);
            }
            self.push_decl(KtDeclTask::AnnotationFinish {
                m,
                em,
                saved_ctx,
                _depth,
            });
            self.tasks.push(KtTask::ValueArgList);
        } else {
            em.complete(self.p, SyntaxKind::KT_ANNOTATION_ENTRY);
            self.p.context_error_code = saved_ctx;
            m.complete(self.p, SyntaxKind::KT_ANNOTATION);
        }
    }

    pub(super) fn step_modifiers(&mut self) {
        self.p.method_body_required = self.p.implicit_no_body_depth == 0;
        if !is_modifier_start(self.p) {
            self.last_modifiers = ConsumedModifiers::default();
            return;
        }
        let m = self.p.start();
        self.step_modifiers_loop(m, ConsumedModifiers::default());
    }

    pub(super) fn step_modifiers_loop(&mut self, m: Marker, mut consumed: ConsumedModifiers) {
        while is_modifier_start(self.p) {
            if self.p.at(SyntaxKind::AT) {
                self.push_decl(KtDeclTask::ModifiersLoop { m, consumed });
                self.push_decl(KtDeclTask::Annotation);
                return;
            }
            if self.p.at(SyntaxKind::IDENT) {
                let text = self.p.current_text();
                let is_no_body = matches!(text, "abstract" | "external" | "expect");
                consumed.is_const |= text == "const";
                consumed.is_inline |= text == "inline";
                if is_no_body {
                    self.p.method_body_required = false;
                }
                self.p.bump();
            } else if self.p.at(SyntaxKind::KT_FUN_KW) {
                self.p.bump();
            } else {
                break;
            }
        }
        m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
        self.last_modifiers = consumed;
    }

    pub(super) fn start_fun_decl(&mut self, m: Marker, is_inline: bool) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            m.complete(self.p, SyntaxKind::KT_FUN_DECL);
            return;
        };
        self.tasks.push(KtTask::DropDepth(_depth));
        self.p.bump(); // fun
        if self.p.at(SyntaxKind::LT) {
            types::parse_type_param_list(self.p);
        }
        let has_name = parse_fun_name_and_receiver(self.p);
        if self.p.at(SyntaxKind::LT) {
            types::parse_type_param_list(self.p);
        }
        if self.p.at(SyntaxKind::L_PAREN) {
            parse_fun_param_list(self.p);
        } else {
            self.p
                .kt_expect_in(SyntaxKind::L_PAREN, DiagnosticKind::KExpectedLParen);
        }
        self.push_decl(KtDeclTask::FunAfterReturnType {
            m,
            has_name,
            is_inline,
        });
        if self.p.eat(SyntaxKind::COLON) {
            let saved = self
                .p
                .context_error_code
                .replace(DiagnosticKind::KExpectedType);
            self.tasks.push(KtTask::RestoreCtx(saved));
            self.push_type(KtTypeTask::ParseType { expect: true });
        }
    }

    pub(super) fn step_fun_after_return_type(
        &mut self,
        m: Marker,
        has_name: bool,
        is_inline: bool,
    ) {
        let has_contract = parse_contract_clause(self.p);
        if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "where" {
            types::parse_type_constraint_list(self.p);
        }
        if !has_contract {
            parse_contract_clause(self.p);
        }
        let kind = if has_name {
            SyntaxKind::KT_FUN_DECL
        } else {
            SyntaxKind::KT_ANONYMOUS_FUN_EXPR
        };
        if self.p.at(SyntaxKind::L_BRACE) || self.p.at(SyntaxKind::EQ) {
            self.tasks.push(KtTask::CompleteWrapper { m, kind });
            if is_inline {
                self.p.enter_full_bodies();
                self.push_decl(KtDeclTask::LeaveFullBodies);
            }
            if self.p.at(SyntaxKind::L_BRACE) {
                if self.p.is_diet() {
                    self.p.diet_skip_block();
                } else {
                    self.tasks.push(KtTask::Block);
                }
            } else if self.p.is_diet() {
                self.p.diet_skip_expression_body();
            } else {
                self.p.bump(); // =
                if is_expression_body_declaration(self.p) {
                    self.p
                        .error_diagnostic(DiagnosticKind::KExpressionBodyIsDeclaration);
                    self.push_decl(KtDeclTask::Declaration);
                } else {
                    self.tasks.push(KtTask::RequiredExpr);
                }
            }
        } else {
            if self.p.method_body_required && has_name {
                let em = self.p.start();
                self.p
                    .error_diagnostic(DiagnosticKind::KConcreteFunctionWithoutBody);
                em.complete(self.p, SyntaxKind::ERROR);
            }
            m.complete(self.p, kind);
        }
    }

    pub(super) fn start_property_decl(&mut self, m: Marker, is_const: bool) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            m.complete(self.p, SyntaxKind::KT_PROPERTY_DECL);
            return;
        };
        self.tasks.push(KtTask::DropDepth(_depth));
        self.p.bump(); // val or var
        if self.p.at(SyntaxKind::LT) {
            types::parse_type_param_list(self.p);
        }
        if self.p.at(SyntaxKind::L_BRACKET)
            || (self.p.at(SyntaxKind::L_PAREN) && !looks_like_paren_receiver(self.p))
        {
            statements::parse_destructuring_decl(self.p);
        } else {
            parse_property_name_and_receiver(self.p);
        }
        self.push_decl(KtDeclTask::PropertyAfterType { m, is_const });
        if self.p.eat(SyntaxKind::COLON) {
            let saved = self
                .p
                .context_error_code
                .replace(DiagnosticKind::KExpectedType);
            self.tasks.push(KtTask::RestoreCtx(saved));
            self.push_type(KtTypeTask::ParseType { expect: true });
        }
    }

    pub(super) fn step_property_after_type(&mut self, m: Marker, is_const: bool) {
        if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "where" {
            types::parse_type_constraint_list(self.p);
        }
        self.push_decl(KtDeclTask::PropertyFinish { m });
        if self.p.at(SyntaxKind::EQ) && self.p.is_diet() && !is_const {
            self.p.diet_skip_expression_body();
        } else if self.p.eat(SyntaxKind::EQ) {
            self.tasks.push(KtTask::RequiredExpr);
        } else if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "by" {
            let del = self.p.start();
            self.p.bump(); // by
            if self.p.is_diet() {
                let stub_m = self.p.start();
                self.p.diet_skip_expression(stub_m);
                del.complete(self.p, SyntaxKind::KT_PROPERTY_DELEGATE);
            } else {
                self.tasks.push(KtTask::CompleteWrapper {
                    m: del,
                    kind: SyntaxKind::KT_PROPERTY_DELEGATE,
                });
                self.tasks.push(KtTask::RequiredExpr);
            }
        }
    }

    pub(super) fn step_property_finish(&mut self, m: Marker) {
        if self.p.in_local_body {
            m.complete(self.p, SyntaxKind::KT_PROPERTY_DECL);
            return;
        }
        loop {
            while self.p.at(SyntaxKind::SEMICOLON) && semicolon_before_accessor(self.p) {
                self.p.bump();
            }
            if !try_parse_property_accessor(self.p) {
                break;
            }
        }
        if !self.p.is_diet()
            && !self.p.has_newline_before_nth(0)
            && self.p.nth_back(1) != SyntaxKind::SEMICOLON
            && statements::starts_declaration(self.p)
        {
            self.p
                .error_diagnostic(DiagnosticKind::KMissingStatementSeparator);
        }
        m.complete(self.p, SyntaxKind::KT_PROPERTY_DECL);
    }

    pub(super) fn step_full_form_destructuring(&mut self) {
        let m = self.p.start();
        statements::parse_destructuring_decl(self.p);
        if self
            .p
            .kt_expect_in(SyntaxKind::EQ, DiagnosticKind::KExpectedEq)
        {
            self.push_decl(KtDeclTask::FullFormDestructuringFinish { m, saved_ctx: None });
            self.tasks.push(KtTask::RequiredExpr);
        } else {
            let saved = self
                .p
                .context_error_code
                .replace(DiagnosticKind::KUnexpectedInExpression);
            self.push_decl(KtDeclTask::FullFormDestructuringFinish {
                m,
                saved_ctx: Some(saved),
            });
            self.tasks.push(KtTask::FullExpr);
        }
    }

    pub(super) fn start_secondary_constructor(&mut self, m: Marker) {
        self.p.bump(); // constructor
        if self.p.at(SyntaxKind::L_PAREN) {
            parse_fun_param_list(self.p);
        } else {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
        }
        if self.p.eat(SyntaxKind::COLON) {
            let del = self.p.start();
            if self.p.at(SyntaxKind::KT_THIS_KW) || self.p.at(SyntaxKind::KT_SUPER_KW) {
                self.p.bump();
            } else {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::KExpectedConstructorDelegation);
            }
            self.push_decl(KtDeclTask::SecondaryCtorAfterDelegation { m, del });
            if self.p.at(SyntaxKind::L_PAREN) {
                self.tasks.push(KtTask::ValueArgList);
            }
            return;
        }
        self.tasks.push(KtTask::CompleteWrapper {
            m,
            kind: SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
        });
        if self.p.at(SyntaxKind::L_BRACE) {
            if self.p.is_diet() {
                self.p.diet_skip_block();
            } else {
                self.tasks.push(KtTask::Block);
            }
        }
    }

    pub(super) fn start_init_block(&mut self, m: Marker) {
        self.p.bump(); // init
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(KtTask::CompleteWrapper {
                m,
                kind: SyntaxKind::KT_INIT_BLOCK,
            });
            if self.p.is_diet() {
                self.p.diet_skip_block();
            } else {
                self.tasks.push(KtTask::Block);
            }
        } else {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
            m.complete(self.p, SyntaxKind::KT_INIT_BLOCK);
        }
    }
}
