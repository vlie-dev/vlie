// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit heap-backed stack driver for Kotlin type parsing (`REQ-9889`).
//!
//! Nested generic type arguments (`L<L<...>>`), parenthesized types (`(((T)))`),
//! function types (`() -> () -> ...`), and definitely-non-null chains (`T & U`)
//! execute in one loop over a heap `Vec<TypeTask>` instead of native call
//! recursion, storing each level's [`vlie_common::depth::DepthGuard`] on the
//! heap frame so `MAX_DEPTH` still bounds CST depth deterministically.

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::*;
use crate::parser::marker::Marker;

/// One step of Kotlin type parsing on the explicit worklist.
enum TypeTask {
    ParseType {
        expect: bool,
    },
    FinishType {
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    FinishReceiverFunType {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    FinishAmp {
        m: Marker,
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
        saved_ctx: Option<DiagnosticKind>,
        first: bool,
    },
    FinishTypeProjection {
        m: Marker,
    },
    ParenType,
    ParenTypeInner,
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
    FinishFunctionTypeParam {
        m: Marker,
        before: usize,
    },
}

const _: () = assert!(size_of::<TypeTask>() <= 48);

struct KtTypeDriver<'a, 't> {
    p: &'a mut Parser<'t>,
    tasks: Vec<TypeTask>,
    last_type: Option<CompletedMarker>,
}

/// Parse a Kotlin type reference using an explicit heap stack.
pub(crate) fn run_parse_type(p: &mut Parser, expect: bool) -> Option<CompletedMarker> {
    let mut driver = KtTypeDriver {
        p,
        tasks: Vec::with_capacity(8),
        last_type: None,
    };
    driver.tasks.push(TypeTask::ParseType { expect });
    driver.run();
    driver.last_type
}

/// Parse a Kotlin type argument list using the explicit type stack.
pub(crate) fn run_parse_type_arg_list(p: &mut Parser) -> CompletedMarker {
    let mut driver = KtTypeDriver {
        p,
        tasks: Vec::with_capacity(8),
        last_type: None,
    };
    driver.tasks.push(TypeTask::TypeArgList);
    driver.run();
    driver
        .last_type
        .expect("invariant: TypeArgList always completes a KT_TYPE_ARG_LIST marker")
}

/// Parse a Kotlin parenthesized type using the explicit type stack.
pub(crate) fn run_parse_paren_type(p: &mut Parser) -> CompletedMarker {
    let mut driver = KtTypeDriver {
        p,
        tasks: Vec::with_capacity(8),
        last_type: None,
    };
    driver.tasks.push(TypeTask::ParenType);
    driver.run();
    driver
        .last_type
        .expect("invariant: ParenType always completes a KT_PAREN_TYPE marker")
}

impl KtTypeDriver<'_, '_> {
    fn run(&mut self) {
        while let Some(task) = self.tasks.pop() {
            match task {
                TypeTask::ParseType { expect } => self.step_parse_type(expect),
                TypeTask::FinishType { saved_ctx, _depth } => {
                    self.step_finish_type(saved_ctx, _depth);
                }
                TypeTask::FinishReceiverFunType {
                    m,
                    saved_ctx,
                    _depth,
                } => {
                    let ty = m.complete(self.p, SyntaxKind::KT_FUNCTION_TYPE);
                    self.last_type = Some(ty);
                    self.step_finish_type_after_receiver(saved_ctx, _depth);
                }
                TypeTask::FinishAmp {
                    m,
                    saved_ctx,
                    _depth,
                } => {
                    let ty = m.complete(self.p, SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE);
                    self.last_type = Some(ty);
                    self.step_finish_type_after_receiver(saved_ctx, _depth);
                }
                TypeTask::AfterUserTypeAtom => self.step_after_user_type_atom(),
                TypeTask::UserType => {
                    let m = self.p.start();
                    self.tasks.push(TypeTask::UserTypeNext { m });
                    self.tasks.push(TypeTask::SimpleUserType);
                }
                TypeTask::UserTypeNext { m } => {
                    if self.p.at(SyntaxKind::DOT) && self.p.nth(1) == SyntaxKind::IDENT {
                        self.p.bump();
                        self.tasks.push(TypeTask::UserTypeNext { m });
                        self.tasks.push(TypeTask::SimpleUserType);
                    } else {
                        self.last_type = Some(m.complete(self.p, SyntaxKind::KT_USER_TYPE));
                    }
                }
                TypeTask::SimpleUserType => self.step_simple_user_type(),
                TypeTask::TypeArgList => self.step_type_arg_list(),
                TypeTask::TypeArgLoop {
                    m,
                    saved_ctx,
                    first,
                } => self.step_type_arg_loop(m, saved_ctx, first),
                TypeTask::FinishTypeProjection { m } => {
                    m.complete(self.p, SyntaxKind::KT_TYPE_PROJECTION);
                }
                TypeTask::ParenType => self.step_paren_type(),
                TypeTask::ParenTypeInner => self.step_paren_type_inner(),
                TypeTask::FinishParenType { m, saved_ctx } => {
                    if let Some(orig) = saved_ctx {
                        self.p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
                        self.p.kt_expect(SyntaxKind::R_PAREN);
                        self.p.context_error_code = orig;
                    } else {
                        self.p.kt_expect(SyntaxKind::R_PAREN);
                    }
                    self.last_type = Some(m.complete(self.p, SyntaxKind::KT_PAREN_TYPE));
                }
                TypeTask::FunctionType => self.step_function_type(),
                TypeTask::FunctionTypeAfterContext { m } => self.step_fn_after_context(m),
                TypeTask::FunctionTypeAfterReceiver { m } => self.step_fn_after_receiver(m),
                TypeTask::FunctionTypeSignature => {
                    self.tasks.push(TypeTask::FunctionTypeAfterParamList);
                    self.tasks.push(TypeTask::FunctionTypeParamList);
                }
                TypeTask::FunctionTypeAfterParamList => {
                    self.p
                        .kt_expect_in(SyntaxKind::ARROW, DiagnosticKind::KExpectedArrow);
                    self.tasks.push(TypeTask::ParseType { expect: true });
                }
                TypeTask::CompleteMarker { m, kind } => {
                    self.last_type = Some(m.complete(self.p, kind));
                }
                TypeTask::ContextTypeList => self.step_context_type_list(),
                TypeTask::ContextTypeItem {
                    m,
                    saved_no_trailing,
                    first,
                } => self.step_context_type_item(m, saved_no_trailing, first),
                TypeTask::FunctionTypeParamList => self.step_fn_type_param_list(),
                TypeTask::FunctionTypeParamLoop {
                    list_m,
                    saved_ctx,
                    saved_no_trailing,
                    first,
                } => self.step_fn_type_param_loop(list_m, saved_ctx, saved_no_trailing, first),
                TypeTask::FinishFunctionTypeParam { m, before } => {
                    if self.p.at(SyntaxKind::EQ) {
                        let err = self.p.start();
                        self.p
                            .error_diagnostic(DiagnosticKind::KFunTypeParamNoDefault);
                        self.p.bump();
                        crate::parser::kotlin::expressions::parse_expr(self.p);
                        err.complete(self.p, SyntaxKind::ERROR);
                    }
                    m.complete_unless_empty(self.p, before, SyntaxKind::KT_PARAM);
                }
            }
        }
    }

    fn step_parse_type(&mut self, expect: bool) {
        let Some(_depth) = vlie_common::depth::enter() else {
            let err = self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            self.last_type = expect.then_some(err);
            return;
        };
        let saved_ctx = self.p.context_error_code;
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KExpectedType);
        }

        if self.p.at(SyntaxKind::AT) {
            let ann_m = self.p.start();
            while self.p.at(SyntaxKind::AT) {
                parse_type_annotation(self.p);
            }
            if self.p.at(SyntaxKind::L_PAREN)
                && !looks_like_function_type(self.p)
                && !paren_is_followed_by_nullable(self.p)
            {
                let mod_list = ann_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
                let paren_m = mod_list.precede(self.p);
                self.p.kt_expect(SyntaxKind::L_PAREN);
                self.tasks.push(TypeTask::FinishType { saved_ctx, _depth });
                self.tasks.push(TypeTask::FinishParenType {
                    m: paren_m,
                    saved_ctx: None,
                });
                self.tasks.push(TypeTask::ParenTypeInner);
                return;
            } else if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "suspend" {
                ann_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
            } else if self.p.at(SyntaxKind::L_PAREN) && looks_like_function_type(self.p) {
                ann_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
            } else {
                ann_m.abandon(self.p);
            }
        }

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
                self.p.bump(); // suspend -> bare IDENT
            } else if is_not_fn_type && !is_nullable {
                let mod_m = self.p.start();
                self.p.bump(); // suspend
                let mod_list = mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
                let paren_m = mod_list.precede(self.p);
                self.p.kt_expect(SyntaxKind::L_PAREN);
                self.tasks.push(TypeTask::FinishType { saved_ctx, _depth });
                self.tasks.push(TypeTask::FinishParenType {
                    m: paren_m,
                    saved_ctx: None,
                });
                self.tasks.push(TypeTask::ParenTypeInner);
                return;
            }
        }

        match self.p.current() {
            SyntaxKind::L_PAREN => {
                self.tasks.push(TypeTask::FinishType { saved_ctx, _depth });
                if looks_like_function_type(self.p) {
                    self.tasks.push(TypeTask::FunctionType);
                } else {
                    self.tasks.push(TypeTask::ParenType);
                }
            }
            SyntaxKind::IDENT
                if self.p.current_text() == "suspend" || at_context_type_list(self.p) =>
            {
                self.tasks.push(TypeTask::FinishType { saved_ctx, _depth });
                self.tasks.push(TypeTask::FunctionType);
            }
            SyntaxKind::IDENT => {
                self.tasks.push(TypeTask::FinishType { saved_ctx, _depth });
                self.tasks.push(TypeTask::AfterUserTypeAtom);
                self.tasks.push(TypeTask::UserType);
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
            self.tasks.push(TypeTask::CompleteMarker {
                m,
                kind: SyntaxKind::KT_FUNCTION_TYPE,
            });
            self.tasks.push(TypeTask::FunctionTypeSignature);
        } else {
            self.last_type = Some(user_type);
        }
    }

    fn step_finish_type(&mut self, saved_ctx: Option<DiagnosticKind>, _depth: DepthGuard) {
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
            self.p.bump(); // .
            self.tasks.push(TypeTask::FinishReceiverFunType {
                m,
                saved_ctx,
                _depth,
            });
            self.tasks.push(TypeTask::FunctionTypeSignature);
            return;
        }
        self.last_type = Some(ty);
        self.step_finish_type_after_receiver(saved_ctx, _depth);
    }

    fn step_finish_type_after_receiver(
        &mut self,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    ) {
        let Some(ty) = self.last_type else {
            self.p.context_error_code = saved_ctx;
            return;
        };
        if self.p.at(SyntaxKind::AMP) {
            let m = ty.precede(self.p);
            self.p.bump(); // &
            if matches!(self.p.context_error_code, Some(DiagnosticKind::KExpectedType)) {
                self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInDefinitelyNonNullType);
            }
            self.tasks.push(TypeTask::FinishAmp {
                m,
                saved_ctx,
                _depth,
            });
            self.tasks.push(TypeTask::ParseType { expect: true });
        } else {
            self.p.context_error_code = saved_ctx;
            self.last_type = Some(ty);
        }
    }

    fn step_simple_user_type(&mut self) {
        let saved_ctx = self.p.context_error_code;
        self.p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
        crate::parser::kotlin::declarations::kt_parse_name_ref(self.p);
        self.p.context_error_code = saved_ctx;
        if self.p.at(SyntaxKind::LT) {
            self.tasks.push(TypeTask::TypeArgList);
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
        let m = self.p.start();
        self.p.kt_expect(SyntaxKind::LT);
        if self.p.at(SyntaxKind::GT) {
            self.p.kt_expect(SyntaxKind::GT);
            self.last_type = Some(m.complete(self.p, SyntaxKind::KT_TYPE_ARG_LIST));
            self.p.context_error_code = saved_ctx;
        } else {
            self.tasks.push(TypeTask::TypeArgLoop {
                m,
                saved_ctx,
                first: false,
            });
            self.push_type_projection();
        }
    }

    fn step_type_arg_loop(
        &mut self,
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        first: bool,
    ) {
        if !first {
            skip_to_type_arg_recovery(self.p);
            if self.p.eat(SyntaxKind::COMMA) && !self.p.at(SyntaxKind::GT) {
                self.tasks.push(TypeTask::TypeArgLoop {
                    m,
                    saved_ctx,
                    first: false,
                });
                self.push_type_projection();
                return;
            }
        }
        self.p.kt_expect(SyntaxKind::GT);
        self.last_type = Some(m.complete(self.p, SyntaxKind::KT_TYPE_ARG_LIST));
        self.p.context_error_code = saved_ctx;
    }

    fn push_type_projection(&mut self) {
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
            while self.p.at(SyntaxKind::AT) {
                crate::parser::kotlin::declarations::parse_annotation(self.p);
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
        } else if self.p.at(SyntaxKind::AT) {
            if annotations_followed_by_plain_paren_type(self.p) {
                // Handled inside ParseType.
            } else if annotations_followed_by_function_type(self.p) {
                let mm = self.p.start();
                while self.p.at(SyntaxKind::AT) {
                    crate::parser::kotlin::declarations::parse_annotation(self.p);
                }
                mm.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
            } else {
                while self.p.at(SyntaxKind::AT) {
                    crate::parser::kotlin::declarations::parse_annotation(self.p);
                }
            }
        }
        self.tasks.push(TypeTask::FinishTypeProjection { m });
        self.tasks.push(TypeTask::ParseType { expect: true });
    }

    fn step_paren_type(&mut self) {
        let m = self.p.start();
        let saved_ctx = self.p.context_error_code;
        self.p.context_error_code = Some(DiagnosticKind::KExpectedLParen);
        self.p.kt_expect(SyntaxKind::L_PAREN);
        self.tasks.push(TypeTask::FinishParenType {
            m,
            saved_ctx: Some(saved_ctx),
        });
        self.tasks.push(TypeTask::ParenTypeInner);
    }

    fn step_paren_type_inner(&mut self) {
        let has_annotations = self.p.at(SyntaxKind::AT);
        let has_suspend = self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "suspend";
        if has_annotations || has_suspend {
            let mod_m = self.p.start();
            while self.p.at(SyntaxKind::AT) {
                parse_type_annotation(self.p);
            }
            if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "suspend" {
                self.p.bump();
            }
            mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
        }
        self.tasks.push(TypeTask::ParseType { expect: true });
    }

    fn step_function_type(&mut self) {
        let m = self.p.start();
        eat_suspend_modifiers(self.p);
        if at_context_type_list(self.p) {
            self.tasks.push(TypeTask::FunctionTypeAfterContext { m });
            self.tasks.push(TypeTask::ContextTypeList);
        } else {
            self.step_fn_after_context(m);
        }
    }

    fn step_fn_after_context(&mut self, m: Marker) {
        eat_suspend_modifiers(self.p);
        let has_receiver = !(self.p.at(SyntaxKind::L_PAREN) && looks_like_function_type(self.p));
        if has_receiver && matches!(self.p.current(), SyntaxKind::IDENT | SyntaxKind::L_PAREN) {
            self.tasks.push(TypeTask::FunctionTypeAfterReceiver { m });
            if self.p.at(SyntaxKind::L_PAREN) {
                self.tasks.push(TypeTask::ParenType);
            } else {
                self.tasks.push(TypeTask::UserType);
            }
        } else {
            self.tasks.push(TypeTask::CompleteMarker {
                m,
                kind: SyntaxKind::KT_FUNCTION_TYPE,
            });
            self.tasks.push(TypeTask::FunctionTypeSignature);
        }
    }

    fn step_fn_after_receiver(&mut self, m: Marker) {
        if let Some(receiver) = self.last_type {
            split_safe_dot_nullable(self.p, receiver);
        }
        if self.p.at(SyntaxKind::DOT) {
            self.p.bump();
        } else if self.p.at(SyntaxKind::L_PAREN) {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedDotBeforeFunType);
        }
        self.tasks.push(TypeTask::CompleteMarker {
            m,
            kind: SyntaxKind::KT_FUNCTION_TYPE,
        });
        self.tasks.push(TypeTask::FunctionTypeSignature);
    }

    fn step_context_type_list(&mut self) {
        let m = self.p.start();
        self.p.bump(); // context
        let saved_no_trailing = self.p.enter_disabled_newlines();
        self.p.bump(); // (
        self.tasks.push(TypeTask::ContextTypeItem {
            m,
            saved_no_trailing,
            first: true,
        });
    }

    fn step_context_type_item(&mut self, m: Marker, saved_no_trailing: bool, first: bool) {
        if !first && !self.p.eat(SyntaxKind::COMMA) {
            self.p
                .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
            self.p.leave_disabled_newlines(saved_no_trailing);
            m.complete(self.p, SyntaxKind::KT_CONTEXT_RECEIVER_LIST);
            return;
        }
        if self.p.at(SyntaxKind::R_PAREN) || self.p.at_end() {
            self.p
                .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
            self.p.leave_disabled_newlines(saved_no_trailing);
            m.complete(self.p, SyntaxKind::KT_CONTEXT_RECEIVER_LIST);
            return;
        }
        self.tasks.push(TypeTask::ContextTypeItem {
            m,
            saved_no_trailing,
            first: false,
        });
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::COLON {
            let param = self.p.start();
            crate::parser::kotlin::declarations::kt_parse_name(self.p);
            self.p.bump(); // :
            self.tasks.push(TypeTask::CompleteMarker {
                m: param,
                kind: SyntaxKind::KT_PARAM,
            });
            self.tasks.push(TypeTask::ParseType { expect: true });
        } else {
            self.tasks.push(TypeTask::ParseType { expect: true });
        }
    }

    fn step_fn_type_param_list(&mut self) {
        let saved_no_trailing = self.p.enter_disabled_newlines();
        let list_m = self.p.start();
        let saved_ctx = self.p.context_error_code;
        self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInFunctionType);
        self.p.kt_expect(SyntaxKind::L_PAREN);
        if self.p.at(SyntaxKind::R_PAREN) {
            self.p.kt_expect(SyntaxKind::R_PAREN);
            self.p.context_error_code = saved_ctx;
            list_m.complete(self.p, SyntaxKind::KT_PARAM_LIST);
            self.p.leave_disabled_newlines(saved_no_trailing);
        } else {
            self.tasks.push(TypeTask::FunctionTypeParamLoop {
                list_m,
                saved_ctx,
                saved_no_trailing,
                first: false,
            });
            self.push_fn_type_param();
        }
    }

    fn step_fn_type_param_loop(
        &mut self,
        list_m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        saved_no_trailing: bool,
        first: bool,
    ) {
        if !first {
            skip_to_fn_type_param_recovery(self.p);
            if self.p.eat(SyntaxKind::COMMA) && !self.p.at(SyntaxKind::R_PAREN) {
                self.tasks.push(TypeTask::FunctionTypeParamLoop {
                    list_m,
                    saved_ctx,
                    saved_no_trailing,
                    first: false,
                });
                self.push_fn_type_param();
                return;
            }
        }
        self.p.kt_expect(SyntaxKind::R_PAREN);
        self.p.context_error_code = saved_ctx;
        list_m.complete(self.p, SyntaxKind::KT_PARAM_LIST);
        self.p.leave_disabled_newlines(saved_no_trailing);
    }

    fn push_fn_type_param(&mut self) {
        let m = self.p.start();
        let before = self.p.current_pos();
        let mut has_modifiers = false;
        let mod_m = self.p.start();
        while self.p.at(SyntaxKind::AT)
            || (crate::parser::kotlin::declarations::at_type_param_modifier_keyword(self.p)
                && self.p.current_text() != "suspend")
            || (self.p.at(SyntaxKind::KT_IN_KW) && self.p.nth(1) != SyntaxKind::COLON)
        {
            has_modifiers = true;
            if self.p.at(SyntaxKind::AT) {
                parse_type_annotation(self.p);
            } else {
                self.p
                    .error_and_bump_diagnostic(DiagnosticKind::KModifierNotAllowedInFunType);
            }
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
            crate::parser::kotlin::declarations::kt_parse_name(self.p);
            self.p.bump(); // :
        }
        self.tasks
            .push(TypeTask::FinishFunctionTypeParam { m, before });
        self.tasks.push(TypeTask::ParseType { expect: true });
    }
}
