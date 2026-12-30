// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parenthesized-type, function-type, and context-type-list steps for
//! [`KtDriver`].

use vlie_common::{DiagnosticKind, SyntaxKind};

use super::KtDriver;
use super::decl::KtDeclTask;
use super::types::KtTypeTask;
use crate::parser::kotlin::declarations::{self, AnnotationKind};
use crate::parser::kotlin::lists::FUNCTION_TYPE_PARAM_END;
use crate::parser::kotlin::types::{
    at_context_type_list, bracketed_type_list_goes_on, eat_suspend_modifiers,
    looks_like_function_type, split_safe_dot_nullable, type_list_goes_on,
};
use crate::parser::marker::Marker;

impl KtDriver<'_, '_> {
    pub(super) fn step_paren_type(&mut self) {
        let m = self.p.start();
        let saved_ctx = self.p.context_error_code;
        self.p.context_error_code = Some(DiagnosticKind::KExpectedLParen);
        self.p.kt_expect(SyntaxKind::L_PAREN);
        self.push_type(KtTypeTask::FinishParenType {
            m,
            saved_ctx: Some(saved_ctx),
        });
        self.push_type(KtTypeTask::ParenTypeInner);
    }

    pub(super) fn step_paren_type_inner(&mut self) {
        let has_annotations = self.p.at(SyntaxKind::AT);
        let has_suspend = self.p.at_ident("suspend");
        if has_annotations || has_suspend {
            let mod_m = self.p.start();
            self.step_paren_type_inner_anns(mod_m);
        } else {
            self.push_type(KtTypeTask::ParseType {
                missing: Some(DiagnosticKind::KExpectedType),
            });
        }
    }

    pub(super) fn step_paren_type_inner_anns(&mut self, mod_m: Marker) {
        if self.p.at(SyntaxKind::AT) {
            self.push_type(KtTypeTask::ParenTypeInnerAnns { mod_m });
            self.push_decl(KtDeclTask::Annotation(AnnotationKind::Type));
            return;
        }
        if self.p.at_ident("suspend") {
            self.p.bump();
        }
        mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
        self.push_type(KtTypeTask::ParseType {
            missing: Some(DiagnosticKind::KExpectedType),
        });
    }

    pub(super) fn step_function_type(&mut self) {
        let m = self.p.start();
        eat_suspend_modifiers(self.p);
        if at_context_type_list(self.p) {
            self.push_type(KtTypeTask::FunctionTypeAfterContext { m });
            self.push_type(KtTypeTask::ContextTypeList);
        } else {
            self.step_fn_after_context(m);
        }
    }

    pub(super) fn step_fn_after_context(&mut self, m: Marker) {
        eat_suspend_modifiers(self.p);
        let has_receiver = !looks_like_function_type(self.p, 0);
        if has_receiver && matches!(self.p.current(), SyntaxKind::IDENT | SyntaxKind::L_PAREN) {
            self.push_type(KtTypeTask::FunctionTypeAfterReceiver { m });
            if self.p.at(SyntaxKind::L_PAREN) {
                self.push_type(KtTypeTask::ParenType);
            } else {
                self.push_type(KtTypeTask::UserType);
            }
        } else {
            self.push_type(KtTypeTask::CompleteMarker {
                m,
                kind: SyntaxKind::KT_FUNCTION_TYPE,
            });
            self.push_type(KtTypeTask::FunctionTypeSignature);
        }
    }

    pub(super) fn step_fn_after_receiver(&mut self, m: Marker) {
        if let Some(receiver) = self.last_type {
            split_safe_dot_nullable(self.p, receiver);
        }
        if self.p.at(SyntaxKind::DOT) {
            self.p.bump();
        } else if self.p.at(SyntaxKind::L_PAREN) {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedDotBeforeFunType);
        }
        self.push_type(KtTypeTask::CompleteMarker {
            m,
            kind: SyntaxKind::KT_FUNCTION_TYPE,
        });
        self.push_type(KtTypeTask::FunctionTypeSignature);
    }

    pub(super) fn step_context_type_list(&mut self) {
        let m = self.p.start();
        self.p.bump(); // context
        let saved_no_trailing = self.p.enter_disabled_newlines();
        self.p.bump(); // (
        let saved_ctx = self
            .p
            .context_error_code
            .replace(DiagnosticKind::KUnexpectedInFunctionType);
        self.push_context_type(m, saved_ctx, saved_no_trailing);
    }

    fn push_context_type(
        &mut self,
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        saved_no_trailing: bool,
    ) {
        self.push_type(KtTypeTask::ContextTypeNext {
            m,
            saved_ctx,
            saved_no_trailing,
        });
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::COLON {
            let param = self.p.start();
            declarations::kt_parse_name(self.p);
            self.p.bump(); // :
            self.push_type(KtTypeTask::CompleteMarker {
                m: param,
                kind: SyntaxKind::KT_PARAM,
            });
        }
        self.push_type(KtTypeTask::ParseType {
            missing: Some(DiagnosticKind::KUnexpectedInFunctionType),
        });
    }

    pub(super) fn step_context_type_next(
        &mut self,
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        saved_no_trailing: bool,
    ) {
        if type_list_goes_on(
            self.p,
            SyntaxKind::R_PAREN,
            DiagnosticKind::KUnexpectedInFunctionType,
        ) {
            self.push_context_type(m, saved_ctx, saved_no_trailing);
            return;
        }
        self.p.context_error_code = saved_ctx;
        self.p
            .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
        self.p.leave_disabled_newlines(saved_no_trailing);
        m.complete(self.p, SyntaxKind::KT_CONTEXT_RECEIVER_LIST);
    }

    pub(super) fn step_fn_type_param_list(&mut self) {
        let saved_no_trailing = self.p.enter_disabled_newlines();
        let list_m = self.p.start();
        let saved_ctx = self.p.context_error_code;
        self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInFunctionType);
        self.p.kt_expect(SyntaxKind::L_PAREN);
        if self.p.at(SyntaxKind::R_PAREN) {
            FUNCTION_TYPE_PARAM_END.close(self.p);
            self.p.context_error_code = saved_ctx;
            list_m.complete(self.p, SyntaxKind::KT_PARAM_LIST);
            self.p.leave_disabled_newlines(saved_no_trailing);
        } else {
            self.push_type(KtTypeTask::FunctionTypeParamLoop {
                list_m,
                entry_start: self.p.current_pos(),
                saved_ctx,
                saved_no_trailing,
            });
            self.start_fn_type_param();
        }
    }

    pub(super) fn step_fn_type_param_loop(
        &mut self,
        list_m: Marker,
        entry_start: usize,
        saved_ctx: Option<DiagnosticKind>,
        saved_no_trailing: bool,
    ) {
        if bracketed_type_list_goes_on(self.p, entry_start, &FUNCTION_TYPE_PARAM_END) {
            self.push_type(KtTypeTask::FunctionTypeParamLoop {
                list_m,
                entry_start: self.p.current_pos(),
                saved_ctx,
                saved_no_trailing,
            });
            self.start_fn_type_param();
            return;
        }
        FUNCTION_TYPE_PARAM_END.close(self.p);
        self.p.context_error_code = saved_ctx;
        list_m.complete(self.p, SyntaxKind::KT_PARAM_LIST);
        self.p.leave_disabled_newlines(saved_no_trailing);
    }

    fn start_fn_type_param(&mut self) {
        let m = self.p.start();
        let before = self.p.current_pos();
        let mod_m = self.p.start();
        self.step_fn_type_param_mods_loop(m, before, mod_m, false);
    }

    pub(super) fn step_fn_type_param_mods_loop(
        &mut self,
        m: Marker,
        before: usize,
        mod_m: Marker,
        mut has_modifiers: bool,
    ) {
        while self.p.at(SyntaxKind::AT)
            || declarations::is_typed_param_modifier_at(self.p, 0)
            || (self.p.at(SyntaxKind::KT_IN_KW) && self.p.nth(1) != SyntaxKind::COLON)
        {
            has_modifiers = true;
            if self.p.at(SyntaxKind::AT) {
                self.push_type(KtTypeTask::FunctionTypeParamModsLoop {
                    m,
                    before,
                    mod_m,
                    has_modifiers,
                });
                self.push_decl(KtDeclTask::Annotation(AnnotationKind::Type));
                return;
            }
            self.p
                .error_and_bump_diagnostic(DiagnosticKind::KModifierNotAllowedInFunType);
        }
        if has_modifiers {
            mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
        } else {
            mod_m.abandon(self.p);
        }
        if self.p.at(SyntaxKind::KT_VAL_KW) || self.p.at(SyntaxKind::KT_VAR_KW) {
            self.p
                .error_and_bump_diagnostic(DiagnosticKind::KValVarNotAllowedInFunType);
        }
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::COLON {
            declarations::kt_parse_name(self.p);
            self.p.bump();
        }
        self.push_type(KtTypeTask::FinishFunctionTypeParam { m, before });
        self.push_type(KtTypeTask::ParseType {
            missing: Some(DiagnosticKind::KUnexpectedInFunctionType),
        });
    }
}
