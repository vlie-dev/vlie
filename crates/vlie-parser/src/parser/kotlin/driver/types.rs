// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit heap-backed type parsing steps for [`KtDriver`] (`REQ-9889`).
//!
//! Runs on the same task stack as expressions, statements, annotations, and
//! declarations so alternating type/annotation/default-expression nesting uses
//! O(1) native stack.

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::decl::KtDeclTask;
use super::{KtDriver, KtTask};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::kotlin::declarations;
use crate::parser::kotlin::types::{
    annotations_followed_by_function_type, annotations_followed_by_plain_paren_type,
    at_context_type_list, looks_like_function_type, paren_is_followed_by_nullable,
    paren_is_function_type_receiver, parse_nullable_markers, skip_to_type_arg_recovery,
    split_safe_dot_nullable, variance_follows,
};
use crate::parser::marker::Marker;

pub(super) enum KtTypeTask {
    ParseType {
        expect: bool,
    },
    /// Consume leading `@Ann`s before a type, then continue `ParseType`.
    ParseTypeAnnsLoop {
        ann_m: Marker,
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        expect: bool,
        _depth: DepthGuard,
    },
    FinishType {
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    FinishReceiverFunType {
        m: Marker,
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    FinishAmp {
        m: Marker,
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    AfterUserTypeAtom,
    UserType,
    UserTypeNext {
        m: Marker,
    },
    SimpleUserType,
    TypeArgList,
    TypeArgLoop {
        m: Marker,
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        first: bool,
    },
    TypeProjection,
    TypeProjectionVarianceAnns {
        m: Marker,
        mm: Marker,
    },
    TypeProjectionFunAnns {
        m: Marker,
        mm: Marker,
    },
    TypeProjectionBareAnns {
        m: Marker,
    },
    FinishTypeProjection {
        m: Marker,
    },
    ParenType,
    ParenTypeInner,
    ParenTypeInnerAnns {
        mod_m: Marker,
    },
    FinishParenType {
        m: Marker,
        saved_ctx: Option<Option<DiagnosticKind>>,
    },
    FunctionType,
    FunctionTypeAfterContext {
        m: Marker,
    },
    FunctionTypeAfterReceiver {
        m: Marker,
    },
    FunctionTypeSignature,
    FunctionTypeAfterParamList,
    CompleteMarker {
        m: Marker,
        kind: SyntaxKind,
    },
    ContextTypeList,
    ContextTypeItem {
        m: Marker,
        saved_no_trailing: bool,
        first: bool,
    },
    FunctionTypeParamList,
    FunctionTypeParamLoop {
        list_m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        saved_no_trailing: bool,
        first: bool,
    },
    FunctionTypeParamModsLoop {
        m: Marker,
        before: usize,
        mod_m: Marker,
        has_modifiers: bool,
    },
    FinishFunctionTypeParam {
        m: Marker,
        before: usize,
    },
    FinishFunctionTypeParamDefault {
        err: Marker,
        m: Marker,
        before: usize,
    },
}

impl KtDriver<'_, '_> {
    pub(super) fn push_type(&mut self, task: KtTypeTask) {
        self.tasks.push(KtTask::Type(Box::new(task)));
    }

    pub(super) fn step_type(&mut self, task: KtTypeTask) {
        match task {
            KtTypeTask::ParseType { expect } => self.step_parse_type(expect),
            KtTypeTask::ParseTypeAnnsLoop {
                ann_m,
                start,
                saved_ctx,
                expect,
                _depth,
            } => self.step_parse_type_anns_loop(ann_m, start, saved_ctx, expect, _depth),
            KtTypeTask::FinishType {
                start,
                saved_ctx,
                _depth,
            } => {
                self.step_finish_type(start, saved_ctx, _depth);
            }
            KtTypeTask::FinishReceiverFunType {
                m,
                start,
                saved_ctx,
                _depth,
            } => {
                let ty = m.complete(self.p, SyntaxKind::KT_FUNCTION_TYPE);
                self.last_type = Some(ty);
                self.step_finish_type_after_receiver(start, saved_ctx, _depth);
            }
            KtTypeTask::FinishAmp {
                m,
                start,
                saved_ctx,
                _depth,
            } => {
                let ty = m.complete(self.p, SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE);
                self.last_type = Some(ty);
                self.step_finish_type_after_receiver(start, saved_ctx, _depth);
            }
            KtTypeTask::AfterUserTypeAtom => self.step_after_user_type_atom(),
            KtTypeTask::UserType => {
                let m = self.p.start();
                self.push_type(KtTypeTask::UserTypeNext { m });
                self.push_type(KtTypeTask::SimpleUserType);
            }
            KtTypeTask::UserTypeNext { m } => {
                if self.p.at(SyntaxKind::DOT) && self.p.nth(1) == SyntaxKind::IDENT {
                    self.p.bump();
                    self.push_type(KtTypeTask::UserTypeNext { m });
                    self.push_type(KtTypeTask::SimpleUserType);
                } else {
                    self.last_type = Some(m.complete(self.p, SyntaxKind::KT_USER_TYPE));
                }
            }
            KtTypeTask::SimpleUserType => self.step_simple_user_type(),
            KtTypeTask::TypeArgList => self.step_type_arg_list(),
            KtTypeTask::TypeArgLoop {
                m,
                start,
                saved_ctx,
                first,
            } => self.step_type_arg_loop(m, start, saved_ctx, first),
            KtTypeTask::TypeProjection => self.step_type_projection(),
            KtTypeTask::TypeProjectionVarianceAnns { m, mm } => {
                self.step_type_projection_variance_anns(m, mm);
            }
            KtTypeTask::TypeProjectionFunAnns { m, mm } => {
                self.step_type_projection_fun_anns(m, mm);
            }
            KtTypeTask::TypeProjectionBareAnns { m } => self.step_type_projection_bare_anns(m),
            KtTypeTask::FinishTypeProjection { m } => {
                m.complete(self.p, SyntaxKind::KT_TYPE_PROJECTION);
            }
            KtTypeTask::ParenType => self.step_paren_type(),
            KtTypeTask::ParenTypeInner => self.step_paren_type_inner(),
            KtTypeTask::ParenTypeInnerAnns { mod_m } => self.step_paren_type_inner_anns(mod_m),
            KtTypeTask::FinishParenType { m, saved_ctx } => {
                if let Some(orig) = saved_ctx {
                    self.p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
                    self.p
                        .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
                    self.p.context_error_code = orig;
                } else {
                    self.p
                        .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
                }
                self.last_type = Some(m.complete(self.p, SyntaxKind::KT_PAREN_TYPE));
            }
            KtTypeTask::FunctionType => self.step_function_type(),
            KtTypeTask::FunctionTypeAfterContext { m } => self.step_fn_after_context(m),
            KtTypeTask::FunctionTypeAfterReceiver { m } => self.step_fn_after_receiver(m),
            KtTypeTask::FunctionTypeSignature => {
                self.push_type(KtTypeTask::FunctionTypeAfterParamList);
                self.push_type(KtTypeTask::FunctionTypeParamList);
            }
            KtTypeTask::FunctionTypeAfterParamList => {
                self.p
                    .kt_expect_in(SyntaxKind::ARROW, DiagnosticKind::KExpectedArrow);
                self.push_type(KtTypeTask::ParseType { expect: true });
            }
            KtTypeTask::CompleteMarker { m, kind } => {
                self.last_type = Some(m.complete(self.p, kind));
            }
            KtTypeTask::ContextTypeList => self.step_context_type_list(),
            KtTypeTask::ContextTypeItem {
                m,
                saved_no_trailing,
                first,
            } => self.step_context_type_item(m, saved_no_trailing, first),
            KtTypeTask::FunctionTypeParamList => self.step_fn_type_param_list(),
            KtTypeTask::FunctionTypeParamLoop {
                list_m,
                saved_ctx,
                saved_no_trailing,
                first,
            } => self.step_fn_type_param_loop(list_m, saved_ctx, saved_no_trailing, first),
            KtTypeTask::FunctionTypeParamModsLoop {
                m,
                before,
                mod_m,
                has_modifiers,
            } => self.step_fn_type_param_mods_loop(m, before, mod_m, has_modifiers),
            KtTypeTask::FinishFunctionTypeParam { m, before } => {
                if self.p.at(SyntaxKind::EQ) {
                    let err = self.p.start();
                    self.p
                        .error_diagnostic(DiagnosticKind::KFunTypeParamNoDefault);
                    self.p.bump();
                    self.push_type(KtTypeTask::FinishFunctionTypeParamDefault { err, m, before });
                    self.tasks.push(KtTask::FullExpr);
                } else {
                    m.complete_unless_empty(self.p, before, SyntaxKind::KT_PARAM);
                }
            }
            KtTypeTask::FinishFunctionTypeParamDefault { err, m, before } => {
                err.complete(self.p, SyntaxKind::ERROR);
                m.complete_unless_empty(self.p, before, SyntaxKind::KT_PARAM);
            }
        }
    }

    fn step_parse_type(&mut self, expect: bool) {
        let Some(_depth) = vlie_common::depth::enter() else {
            let err = self
                .p
                .depth_exceeded_in_angles(DiagnosticKind::KInternalLimit);
            self.last_type = expect.then_some(err);
            return;
        };
        let start = self.p.current_pos();
        let saved_ctx = self.p.context_error_code;
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KExpectedType);
        }
        if self.p.at(SyntaxKind::AT) {
            let ann_m = self.p.start();
            self.step_parse_type_anns_loop(ann_m, start, saved_ctx, expect, _depth);
            return;
        }
        self.continue_parse_type_after_anns(start, saved_ctx, expect, _depth);
    }

    fn step_parse_type_anns_loop(
        &mut self,
        ann_m: Marker,
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        expect: bool,
        _depth: DepthGuard,
    ) {
        if self.p.at(SyntaxKind::AT) {
            self.push_type(KtTypeTask::ParseTypeAnnsLoop {
                ann_m,
                start,
                saved_ctx,
                expect,
                _depth,
            });
            self.push_decl(KtDeclTask::TypeAnnotation);
            return;
        }
        if self.p.at(SyntaxKind::L_PAREN)
            && !looks_like_function_type(self.p)
            && !paren_is_followed_by_nullable(self.p)
        {
            let mod_list = ann_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
            let paren_m = mod_list.precede(self.p);
            self.p.kt_expect(SyntaxKind::L_PAREN);
            self.push_type(KtTypeTask::FinishType {
                start,
                saved_ctx,
                _depth,
            });
            self.push_type(KtTypeTask::FinishParenType {
                m: paren_m,
                saved_ctx: None,
            });
            self.push_type(KtTypeTask::ParenTypeInner);
            return;
        } else if (self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "suspend")
            || (self.p.at(SyntaxKind::L_PAREN) && looks_like_function_type(self.p))
        {
            ann_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
        } else {
            ann_m.abandon(self.p);
        }
        self.continue_parse_type_after_anns(start, saved_ctx, expect, _depth);
    }

    fn continue_parse_type_after_anns(
        &mut self,
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        expect: bool,
        _depth: DepthGuard,
    ) {
        let has_suspend = self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "suspend";
        if has_suspend && self.p.nth(1) == SyntaxKind::L_PAREN {
            let cp = self.p.checkpoint();
            self.p.bump();
            let is_not_fn_type = !looks_like_function_type(self.p);
            let is_nullable = paren_is_followed_by_nullable(self.p);
            let is_receiver = is_not_fn_type && paren_is_function_type_receiver(self.p);
            self.p.rollback(cp);
            if is_receiver {
                // `suspend (T).(A) -> B`: handled by FunctionType below.
            } else if is_not_fn_type && is_nullable {
                self.p.bump();
            } else if is_not_fn_type && !is_nullable {
                let mod_m = self.p.start();
                self.p.bump();
                let mod_list = mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
                let paren_m = mod_list.precede(self.p);
                self.p.kt_expect(SyntaxKind::L_PAREN);
                self.push_type(KtTypeTask::FinishType {
                    start,
                    saved_ctx,
                    _depth,
                });
                self.push_type(KtTypeTask::FinishParenType {
                    m: paren_m,
                    saved_ctx: None,
                });
                self.push_type(KtTypeTask::ParenTypeInner);
                return;
            }
        }

        match self.p.current() {
            SyntaxKind::L_PAREN => {
                self.push_type(KtTypeTask::FinishType {
                    start,
                    saved_ctx,
                    _depth,
                });
                if looks_like_function_type(self.p) {
                    self.push_type(KtTypeTask::FunctionType);
                } else {
                    self.push_type(KtTypeTask::ParenType);
                }
            }
            SyntaxKind::IDENT
                if self.p.current_text() == "suspend" || at_context_type_list(self.p) =>
            {
                self.push_type(KtTypeTask::FinishType {
                    start,
                    saved_ctx,
                    _depth,
                });
                self.push_type(KtTypeTask::FunctionType);
            }
            SyntaxKind::IDENT => {
                self.push_type(KtTypeTask::FinishType {
                    start,
                    saved_ctx,
                    _depth,
                });
                self.push_type(KtTypeTask::AfterUserTypeAtom);
                self.push_type(KtTypeTask::UserType);
            }
            _ => {
                self.p.context_error_code = saved_ctx;
                if expect {
                    let m = self.p.start();
                    self.p.error_diagnostic(
                        self.p
                            .context_error_code
                            .unwrap_or(DiagnosticKind::KExpectedType),
                    );
                    self.last_type = Some(m.complete(self.p, SyntaxKind::ERROR));
                } else {
                    self.last_type = None;
                }
            }
        }
    }

    fn step_after_user_type_atom(&mut self) {
        let Some(user_type) = self.last_type else {
            return;
        };
        if self.p.at(SyntaxKind::L_PAREN) && looks_like_function_type(self.p) {
            let m = user_type.precede(self.p);
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedDotBeforeFunType);
            self.push_type(KtTypeTask::CompleteMarker {
                m,
                kind: SyntaxKind::KT_FUNCTION_TYPE,
            });
            self.push_type(KtTypeTask::FunctionTypeSignature);
        } else {
            self.last_type = Some(user_type);
        }
    }

    fn step_finish_type(
        &mut self,
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    ) {
        let Some(mut ty) = self.last_type else {
            self.p.context_error_code = saved_ctx;
            return;
        };
        ty = parse_nullable_markers(self.p, ty);
        if matches!(self.p.current(), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
            && self.p.nth(1) == SyntaxKind::L_PAREN
        {
            let receiver = split_safe_dot_nullable(self.p, ty);
            let m = receiver.precede(self.p);
            self.p.bump();
            self.push_type(KtTypeTask::FinishReceiverFunType {
                m,
                start,
                saved_ctx,
                _depth,
            });
            self.push_type(KtTypeTask::FunctionTypeSignature);
            return;
        }
        self.last_type = Some(ty);
        self.step_finish_type_after_receiver(start, saved_ctx, _depth);
    }

    fn step_finish_type_after_receiver(
        &mut self,
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    ) {
        let Some(ty) = self.last_type else {
            self.p.context_error_code = saved_ctx;
            return;
        };
        if self.p.at(SyntaxKind::AMP) {
            let m = ty.precede(self.p);
            self.p.bump();
            if matches!(
                self.p.context_error_code,
                Some(DiagnosticKind::KExpectedType)
            ) {
                self.p.context_error_code =
                    Some(DiagnosticKind::KUnexpectedInDefinitelyNonNullType);
            }
            self.push_type(KtTypeTask::FinishAmp {
                m,
                start,
                saved_ctx,
                _depth,
            });
            self.push_type(KtTypeTask::ParseType { expect: true });
        } else {
            if self.p.current_pos() > start {
                self.p.refuel();
            }
            self.p.context_error_code = saved_ctx;
            self.last_type = Some(ty);
        }
    }

    fn step_simple_user_type(&mut self) {
        let saved_ctx = self.p.context_error_code;
        self.p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
        declarations::kt_parse_name_ref(self.p);
        self.p.context_error_code = saved_ctx;
        if self.p.at(SyntaxKind::LT) {
            self.push_type(KtTypeTask::TypeArgList);
        }
    }

    fn step_type_arg_list(&mut self) {
        let saved_ctx = self.p.context_error_code;
        if matches!(
            self.p.context_error_code,
            None | Some(DiagnosticKind::KExpectedType)
        ) {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInTypeArgumentList);
        }
        let start = self.p.current_pos();
        let m = self.p.start();
        self.p.kt_expect(SyntaxKind::LT);
        if self.p.at(SyntaxKind::GT) {
            self.p
                .kt_expect_in(SyntaxKind::GT, DiagnosticKind::KExpectedGt);
            self.last_type = Some(m.complete(self.p, SyntaxKind::KT_TYPE_ARG_LIST));
            self.p.context_error_code = saved_ctx;
        } else {
            self.push_type(KtTypeTask::TypeArgLoop {
                m,
                start,
                saved_ctx,
                first: false,
            });
            self.push_type(KtTypeTask::TypeProjection);
        }
    }

    fn step_type_arg_loop(
        &mut self,
        m: Marker,
        start: usize,
        saved_ctx: Option<DiagnosticKind>,
        first: bool,
    ) {
        if !first {
            skip_to_type_arg_recovery(self.p);
            if self.p.eat(SyntaxKind::COMMA) && !self.p.at(SyntaxKind::GT) {
                self.push_type(KtTypeTask::TypeArgLoop {
                    m,
                    start,
                    saved_ctx,
                    first: false,
                });
                self.push_type(KtTypeTask::TypeProjection);
                return;
            }
        }
        self.p
            .kt_expect_in(SyntaxKind::GT, DiagnosticKind::KExpectedGt);
        if self.p.current_pos() > start {
            self.p.refuel();
        }
        self.last_type = Some(m.complete(self.p, SyntaxKind::KT_TYPE_ARG_LIST));
        self.p.context_error_code = saved_ctx;
    }

    fn step_type_projection(&mut self) {
        let m = self.p.start();
        if self.p.at(SyntaxKind::STAR) {
            self.p.bump();
            m.complete(self.p, SyntaxKind::KT_TYPE_PROJECTION);
            return;
        }
        let variance_after_annotations = variance_follows(self.p);
        if variance_after_annotations
            || self.p.at(SyntaxKind::KT_IN_KW)
            || (self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "out")
        {
            let mm = self.p.start();
            self.step_type_projection_variance_anns(m, mm);
            return;
        }
        if self.p.at(SyntaxKind::AT) {
            if annotations_followed_by_plain_paren_type(self.p) {
                // Handled inside ParseType.
            } else if annotations_followed_by_function_type(self.p) {
                let mm = self.p.start();
                self.step_type_projection_fun_anns(m, mm);
                return;
            } else {
                self.step_type_projection_bare_anns(m);
                return;
            }
        }
        self.push_type(KtTypeTask::FinishTypeProjection { m });
        self.push_type(KtTypeTask::ParseType { expect: true });
    }

    fn step_type_projection_variance_anns(&mut self, m: Marker, mm: Marker) {
        if self.p.at(SyntaxKind::AT) {
            self.push_type(KtTypeTask::TypeProjectionVarianceAnns { m, mm });
            self.push_decl(KtDeclTask::Annotation);
            return;
        }
        while self.p.at(SyntaxKind::KT_IN_KW)
            || (self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "out")
        {
            self.p.bump();
        }
        mm.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
        if self.p.at(SyntaxKind::STAR) {
            self.p.bump();
            m.complete(self.p, SyntaxKind::KT_TYPE_PROJECTION);
            return;
        }
        self.push_type(KtTypeTask::FinishTypeProjection { m });
        self.push_type(KtTypeTask::ParseType { expect: true });
    }

    fn step_type_projection_fun_anns(&mut self, m: Marker, mm: Marker) {
        if self.p.at(SyntaxKind::AT) {
            self.push_type(KtTypeTask::TypeProjectionFunAnns { m, mm });
            self.push_decl(KtDeclTask::Annotation);
            return;
        }
        mm.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
        self.push_type(KtTypeTask::FinishTypeProjection { m });
        self.push_type(KtTypeTask::ParseType { expect: true });
    }

    fn step_type_projection_bare_anns(&mut self, m: Marker) {
        if self.p.at(SyntaxKind::AT) {
            self.push_type(KtTypeTask::TypeProjectionBareAnns { m });
            self.push_decl(KtDeclTask::Annotation);
            return;
        }
        self.push_type(KtTypeTask::FinishTypeProjection { m });
        self.push_type(KtTypeTask::ParseType { expect: true });
    }
}
