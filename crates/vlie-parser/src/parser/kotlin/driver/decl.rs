// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Annotation, modifier, local/nested declaration, object-literal, and
//! class-body parsing steps for [`KtDriver`] (`REQ-9889`).

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::types::KtTypeTask;
use super::{KtDriver, KtTask};
use crate::parser::core::{Checkpoint, SpeculationAt as At};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::kotlin::declarations::{
    ConsumedModifiers, has_modifier_before_class, is_enum_entry_start,
    is_enum_entry_with_modifiers, is_modifier_keyword, is_modifier_keyword_as_enum_entry_name,
    is_modifier_start, kt_parse_name, looks_like_primary_constructor, parse_enum_entry,
    parse_enum_entry_with_modifiers, parse_primary_constructor,
};
use crate::parser::kotlin::{declarations, types};
use crate::parser::marker::Marker;

pub(super) struct KtClassBodyState {
    pub(super) m: Marker,
    pub(super) is_enum: bool,
    pub(super) had_content: bool,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_newlines: u32,
    pub(super) saved_class_body: bool,
    pub(super) _depth: DepthGuard,
}

pub(super) enum KtDeclTask {
    /// Parse one Kotlin `@...` declaration annotation (acquires `DepthGuard`).
    Annotation,
    /// Parse one Kotlin `@...` type annotation (preserving `@Foo () -> Unit` disambiguation).
    TypeAnnotation,
    /// Loop over entries inside type-position `@[A B(args)]`.
    TypeAnnotationBracketLoop {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    /// Continue type annotation after optional `<TypeArgs>`.
    TypeAnnotationAfterTypeArgs {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    /// Finish type annotation after optional `(args)`.
    TypeAnnotationFinish {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    /// Loop over entries inside `@[A(...) B(...)]`.
    AnnotationBracketLoop {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    /// Continue single annotation `@Name<T>.Seg<U>(args)` segments.
    AnnotationSegmentsLoop {
        m: Marker,
        em: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    /// Finish single annotation entry and `KT_ANNOTATION`.
    AnnotationFinish {
        m: Marker,
        em: Marker,
        saved_ctx: Option<DiagnosticKind>,
        _depth: DepthGuard,
    },
    /// Parse a `KT_MODIFIER_LIST` (annotations + soft keywords) into `last_modifiers`.
    Modifiers,
    /// Loop over remaining modifiers in a `KT_MODIFIER_LIST`.
    ModifiersLoop {
        m: Marker,
        consumed: ConsumedModifiers,
    },
    /// Parse a declaration (sets `last_decl_matched`).
    Declaration,
    /// Speculatively try a declaration; if it does not match, roll back and push fallback.
    TryDeclarationInStmt,
    /// After `TryDeclarationInStmt` completes.
    AfterTryDeclarationInStmt { at: At, cp: Box<Checkpoint> },
    /// After `Modifiers` inside `Declaration`.
    DeclAfterModifiers {
        m: Marker,
        has_enum: bool,
        has_expect: bool,
        has_external: bool,
        consumed_so_far: ConsumedModifiers,
        after_context: bool,
    },
    /// Parse an object literal `object [: SuperTypeList] { ClassBody }`.
    ObjectLiteral,
    /// Finish `KT_OBJECT_LITERAL` after optional supertype list.
    ObjectLiteralAfterSuper { m: Marker },
    /// Parse a `: SuperTypeEntry, ...` list.
    SuperTypeList,
    /// Loop over comma-separated `KT_DELEGATION_SPECIFIER`s.
    SuperTypeLoop {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        first: bool,
    },
    /// Continue one `KT_DELEGATION_SPECIFIER` after its type.
    SuperTypeEntryAfterType { del: Marker },
    /// Continue one `KT_DELEGATION_SPECIFIER` after its constructor args `(args)`.
    SuperTypeEntryAfterArgs { del: Marker },
    /// Finish `KT_DELEGATION_SPECIFIER` after `by expr` (restoring `no_trailing_lambda`).
    SuperTypeEntryAfterBy {
        del: Marker,
        saved_no_trailing: bool,
    },
    /// Parse a `{ ... }` class/object/enum body (acquires `DepthGuard`).
    ClassBody { is_enum: bool },
    /// Loop over members in `KT_CLASS_BODY`.
    ClassBodyLoop(Box<KtClassBodyState>),
    /// Speculative member check inside `ClassBodyLoop`.
    ClassBodyAfterTryDecl {
        at: At,
        cp: Box<Checkpoint>,
        before: usize,
        state: Box<KtClassBodyState>,
    },
    /// Complete class/interface after optional body.
    FinishClassOrInterface { m: Marker, dec_implicit: bool },
    /// Complete object decl after optional body.
    FinishObjectDecl { m: Marker, dec_implicit: bool },
    /// Continue class/interface after optional supertype list.
    ClassAfterSuper {
        m: Marker,
        is_enum: bool,
        dec_implicit: bool,
    },
    /// Continue object decl after optional supertype list.
    ObjectAfterSuper { m: Marker, dec_implicit: bool },
    /// Continue `KT_FUN_DECL` after return type.
    FunAfterReturnType {
        m: Marker,
        has_name: bool,
        is_inline: bool,
    },
    /// Restore `full_body_depth` entered for an `inline` function body.
    LeaveFullBodies,
    /// Continue `KT_PROPERTY_DECL` after optional `: Type`.
    PropertyAfterType { m: Marker, is_const: bool },
    /// Finish `KT_PROPERTY_DECL` after initializer/delegate.
    PropertyFinish { m: Marker },
    /// Parse full-form destructuring property `(val a = b) = rhs`.
    FullFormDestructuringProperty,
    /// Finish full-form destructuring property.
    FullFormDestructuringFinish {
        m: Marker,
        saved_ctx: Option<Option<DiagnosticKind>>,
    },
    /// Complete `KT_SECONDARY_CONSTRUCTOR` after delegation call args.
    SecondaryCtorAfterDelegation { m: Marker, del: Marker },
}

impl KtDriver<'_, '_> {
    pub(super) fn push_decl(&mut self, task: KtDeclTask) {
        self.tasks.push(KtTask::Decl(Box::new(task)));
    }

    pub(super) fn step_decl(&mut self, task: KtDeclTask) {
        match task {
            KtDeclTask::Annotation => self.step_annotation(),
            KtDeclTask::TypeAnnotation => self.step_type_annotation(),
            KtDeclTask::TypeAnnotationBracketLoop {
                m,
                saved_ctx,
                _depth,
            } => self.step_type_annotation_bracket_loop(m, saved_ctx, _depth),
            KtDeclTask::TypeAnnotationAfterTypeArgs {
                m,
                saved_ctx,
                _depth,
            } => {
                if self.p.at(SyntaxKind::L_PAREN) && !types::looks_like_function_type(self.p) {
                    self.push_decl(KtDeclTask::TypeAnnotationFinish {
                        m,
                        saved_ctx,
                        _depth,
                    });
                    self.tasks.push(KtTask::ValueArgList);
                } else {
                    self.p.context_error_code = saved_ctx;
                    m.complete(self.p, SyntaxKind::KT_ANNOTATION);
                }
            }
            KtDeclTask::TypeAnnotationFinish {
                m,
                saved_ctx,
                _depth,
            } => {
                self.p.context_error_code = saved_ctx;
                m.complete(self.p, SyntaxKind::KT_ANNOTATION);
            }
            KtDeclTask::AnnotationBracketLoop {
                m,
                saved_ctx,
                _depth,
            } => self.step_annotation_bracket_loop(m, saved_ctx, _depth),
            KtDeclTask::AnnotationSegmentsLoop {
                m,
                em,
                saved_ctx,
                _depth,
            } => self.step_annotation_segments_loop(m, em, saved_ctx, _depth),
            KtDeclTask::AnnotationFinish {
                m,
                em,
                saved_ctx,
                _depth,
            } => {
                em.complete(self.p, SyntaxKind::KT_ANNOTATION_ENTRY);
                self.p.context_error_code = saved_ctx;
                m.complete(self.p, SyntaxKind::KT_ANNOTATION);
            }
            KtDeclTask::Modifiers => self.step_modifiers(),
            KtDeclTask::ModifiersLoop { m, consumed } => self.step_modifiers_loop(m, consumed),
            KtDeclTask::Declaration => self.step_declaration(),
            KtDeclTask::TryDeclarationInStmt => {
                if let Some((at, cp)) = self.p.begin_try_declaration() {
                    self.push_decl(KtDeclTask::AfterTryDeclarationInStmt {
                        at,
                        cp: Box::new(cp),
                    });
                    self.push_decl(KtDeclTask::Declaration);
                } else {
                    self.tasks.push(KtTask::FullExpr);
                }
            }
            KtDeclTask::AfterTryDeclarationInStmt { at, cp } => {
                if !self.last_decl_matched {
                    self.p.fail_try_declaration(at, *cp);
                    self.tasks.push(KtTask::FullExpr);
                }
            }
            KtDeclTask::DeclAfterModifiers {
                m,
                has_enum,
                has_expect,
                has_external,
                consumed_so_far,
                after_context,
            } => self.step_decl_after_modifiers(
                m,
                has_enum,
                has_expect,
                has_external,
                consumed_so_far,
                after_context,
            ),
            KtDeclTask::ObjectLiteral => self.step_object_literal(),
            KtDeclTask::ObjectLiteralAfterSuper { m } => {
                if self.p.at(SyntaxKind::L_BRACE) {
                    self.tasks.push(KtTask::CompleteExpr {
                        m,
                        kind: SyntaxKind::KT_OBJECT_LITERAL,
                    });
                    self.push_decl(KtDeclTask::ClassBody { is_enum: false });
                } else {
                    self.p
                        .error_diagnostic(DiagnosticKind::KUnexpectedInObjectLiteral);
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_OBJECT_LITERAL));
                }
            }
            KtDeclTask::SuperTypeList => self.step_super_type_list(),
            KtDeclTask::SuperTypeLoop {
                m,
                saved_ctx,
                first,
            } => self.step_super_type_loop(m, saved_ctx, first),
            KtDeclTask::SuperTypeEntryAfterType { del } => {
                self.push_decl(KtDeclTask::SuperTypeEntryAfterArgs { del });
                if self.p.at(SyntaxKind::L_PAREN) {
                    self.tasks.push(KtTask::ValueArgList);
                }
            }
            KtDeclTask::SuperTypeEntryAfterArgs { del } => {
                if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "by" {
                    self.p.bump();
                    let saved_no_trailing = self.p.no_trailing_lambda;
                    self.p.no_trailing_lambda = true;
                    self.push_decl(KtDeclTask::SuperTypeEntryAfterBy {
                        del,
                        saved_no_trailing,
                    });
                    self.tasks.push(KtTask::RequiredExpr);
                } else {
                    del.complete(self.p, SyntaxKind::KT_DELEGATION_SPECIFIER);
                }
            }
            KtDeclTask::SuperTypeEntryAfterBy {
                del,
                saved_no_trailing,
            } => {
                self.p.no_trailing_lambda = saved_no_trailing;
                del.complete(self.p, SyntaxKind::KT_DELEGATION_SPECIFIER);
            }
            KtDeclTask::ClassBody { is_enum } => self.step_class_body(is_enum),
            KtDeclTask::ClassBodyLoop(state) => self.step_class_body_loop(state),
            KtDeclTask::ClassBodyAfterTryDecl {
                at,
                cp,
                before,
                mut state,
            } => {
                state.had_content = true;
                if !self.last_decl_matched {
                    self.p.fail_try_declaration(at, *cp);
                    if is_modifier_start(self.p) {
                        self.push_decl(KtDeclTask::ClassBodyLoop(state));
                        self.p
                            .error_context_diagnostic(DiagnosticKind::KUnexpectedInClassBody);
                        self.push_decl(KtDeclTask::Modifiers);
                        return;
                    }
                    if self.p.current_pos() == before
                        && !self.p.at(SyntaxKind::R_BRACE)
                        && !self.p.at_end()
                    {
                        self.p.error_and_bump_context_diagnostic(
                            DiagnosticKind::KUnexpectedInClassBody,
                        );
                    }
                }
                self.step_class_body_loop(state);
            }
            KtDeclTask::FinishClassOrInterface { m, dec_implicit } => {
                if dec_implicit {
                    self.p.implicit_no_body_depth -= 1;
                }
                m.complete(self.p, SyntaxKind::KT_CLASS_DECL);
            }
            KtDeclTask::FinishObjectDecl { m, dec_implicit } => {
                if dec_implicit {
                    self.p.implicit_no_body_depth -= 1;
                }
                m.complete(self.p, SyntaxKind::KT_OBJECT_DECL);
            }
            KtDeclTask::ClassAfterSuper {
                m,
                is_enum,
                dec_implicit,
            } => {
                if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "where" {
                    types::parse_type_constraint_list(self.p);
                }
                self.push_decl(KtDeclTask::FinishClassOrInterface { m, dec_implicit });
                if self.p.at(SyntaxKind::L_BRACE) {
                    self.push_decl(KtDeclTask::ClassBody { is_enum });
                }
            }
            KtDeclTask::ObjectAfterSuper { m, dec_implicit } => {
                self.push_decl(KtDeclTask::FinishObjectDecl { m, dec_implicit });
                if self.p.at(SyntaxKind::L_BRACE) {
                    self.push_decl(KtDeclTask::ClassBody { is_enum: false });
                }
            }
            KtDeclTask::FunAfterReturnType {
                m,
                has_name,
                is_inline,
            } => self.step_fun_after_return_type(m, has_name, is_inline),
            KtDeclTask::LeaveFullBodies => self.p.leave_full_bodies(),
            KtDeclTask::PropertyAfterType { m, is_const } => {
                self.step_property_after_type(m, is_const);
            }
            KtDeclTask::PropertyFinish { m } => self.step_property_finish(m),
            KtDeclTask::FullFormDestructuringProperty => self.step_full_form_destructuring(),
            KtDeclTask::FullFormDestructuringFinish { m, saved_ctx } => {
                if let Some(orig) = saved_ctx {
                    self.p.context_error_code = orig;
                }
                m.complete(self.p, SyntaxKind::KT_PROPERTY_DECL);
            }
            KtDeclTask::SecondaryCtorAfterDelegation { m, del } => {
                del.complete(self.p, SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL);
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
        }
    }

    fn step_declaration(&mut self) {
        let m = self.p.start();
        let has_enum = has_modifier_before_class(self.p, "enum");
        let has_expect = has_modifier_before_class(self.p, "expect");
        let has_external = has_modifier_before_class(self.p, "external");
        self.push_decl(KtDeclTask::DeclAfterModifiers {
            m,
            has_enum,
            has_expect,
            has_external,
            consumed_so_far: ConsumedModifiers::default(),
            after_context: false,
        });
        self.push_decl(KtDeclTask::Modifiers);
    }

    fn step_decl_after_modifiers(
        &mut self,
        m: Marker,
        has_enum: bool,
        has_expect: bool,
        has_external: bool,
        consumed_so_far: ConsumedModifiers,
        after_context: bool,
    ) {
        let modifiers = consumed_so_far.union(self.last_modifiers);
        if !after_context
            && self.p.at(SyntaxKind::IDENT)
            && self.p.current_text() == "context"
            && self.p.nth(1) == SyntaxKind::L_PAREN
        {
            declarations::parse_context_receiver_list(self.p);
            self.push_decl(KtDeclTask::DeclAfterModifiers {
                m,
                has_enum,
                has_expect,
                has_external,
                consumed_so_far: modifiers,
                after_context: true,
            });
            self.push_decl(KtDeclTask::Modifiers);
            return;
        }
        match self.p.current() {
            SyntaxKind::KT_CLASS_KW | SyntaxKind::KT_INTERFACE_KW => {
                self.last_decl_matched = true;
                self.start_class_or_interface(m, has_enum, has_expect, has_external);
            }
            SyntaxKind::KT_FUN_KW => {
                self.last_decl_matched = true;
                self.start_fun_decl(m, modifiers.is_inline);
            }
            SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW => {
                self.last_decl_matched = true;
                self.start_property_decl(m, modifiers.is_const);
            }
            SyntaxKind::KT_OBJECT_KW => {
                self.last_decl_matched = true;
                self.start_object_decl(m, has_expect, has_external);
            }
            SyntaxKind::KT_TYPEALIAS_KW => {
                self.last_decl_matched = true;
                declarations::parse_typealias_decl(self.p, m);
            }
            SyntaxKind::IDENT => match self.p.current_text() {
                "enum" if self.p.nth(1) == SyntaxKind::KT_CLASS_KW => {
                    self.p.bump();
                    self.last_decl_matched = true;
                    self.start_class_or_interface(m, true, has_expect, has_external);
                }
                "data" | "annotation" | "value" if self.p.nth(1) == SyntaxKind::KT_CLASS_KW => {
                    self.p.bump();
                    self.last_decl_matched = true;
                    self.start_class_or_interface(m, false, has_expect, has_external);
                }
                "sealed"
                    if self.p.nth(1) == SyntaxKind::KT_CLASS_KW
                        || self.p.nth(1) == SyntaxKind::KT_INTERFACE_KW =>
                {
                    self.p.bump();
                    self.last_decl_matched = true;
                    self.start_class_or_interface(m, false, has_expect, has_external);
                }
                "companion" if self.p.nth(1) == SyntaxKind::KT_OBJECT_KW => {
                    self.p.bump();
                    self.last_decl_matched = true;
                    self.start_object_decl(m, has_expect, has_external);
                }
                "constructor" if self.p.in_class_body() => {
                    self.last_decl_matched = true;
                    self.start_secondary_constructor(m);
                }
                "init" => {
                    self.last_decl_matched = true;
                    self.start_init_block(m);
                }
                _ => {
                    m.abandon(self.p);
                    self.last_decl_matched = false;
                }
            },
            _ => {
                m.abandon(self.p);
                self.last_decl_matched = false;
            }
        }
    }

    fn step_object_literal(&mut self) {
        let m = self.p.start();
        self.p.bump(); // object
        self.push_decl(KtDeclTask::ObjectLiteralAfterSuper { m });
        if self.p.at(SyntaxKind::COLON) {
            self.push_decl(KtDeclTask::SuperTypeList);
        }
    }

    fn step_super_type_list(&mut self) {
        let saved_ctx = self.p.context_error_code;
        let m = self.p.start();
        self.p.bump(); // :
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInSuperTypeList);
        }
        self.step_super_type_loop(m, saved_ctx, true);
    }

    fn step_super_type_loop(&mut self, m: Marker, saved_ctx: Option<DiagnosticKind>, first: bool) {
        if first || self.p.eat(SyntaxKind::COMMA) {
            self.push_decl(KtDeclTask::SuperTypeLoop {
                m,
                saved_ctx,
                first: false,
            });
            let del = self.p.start();
            self.push_decl(KtDeclTask::SuperTypeEntryAfterType { del });
            self.push_type(KtTypeTask::ParseType { expect: true });
            return;
        }
        m.complete(self.p, SyntaxKind::KT_SUPER_TYPE_LIST);
        self.p.context_error_code = saved_ctx;
    }

    fn step_class_body(&mut self, is_enum: bool) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            return;
        };
        let saved_ctx = self
            .p
            .context_error_code
            .replace(DiagnosticKind::KUnexpectedInClassBody);
        let m = self.p.start();
        self.p.kt_expect(SyntaxKind::L_BRACE);
        let saved_newlines = self.p.enter_newlines_reset();
        let saved_class_body = self.p.enter_class_body();
        let state = Box::new(KtClassBodyState {
            m,
            is_enum,
            had_content: false,
            saved_ctx,
            saved_newlines,
            saved_class_body,
            _depth,
        });
        self.step_class_body_loop(state);
    }

    fn step_class_body_loop(&mut self, mut state: Box<KtClassBodyState>) {
        loop {
            if self.p.at(SyntaxKind::R_BRACE) || self.p.at_end() {
                self.p.leave_class_body(state.saved_class_body);
                self.p.leave_newlines_reset(state.saved_newlines);
                self.p.kt_expect_block_close(state.had_content);
                state.m.complete(self.p, SyntaxKind::KT_CLASS_BODY);
                self.p.context_error_code = state.saved_ctx;
                return;
            }
            state.had_content = true;
            if self.p.eat(SyntaxKind::SEMICOLON) {
                continue;
            }
            if state.is_enum && is_enum_entry_start(self.p) {
                parse_enum_entry(self.p);
                continue;
            }
            if state.is_enum
                && self.p.at(SyntaxKind::IDENT)
                && is_modifier_keyword(self.p.current_text())
                && is_modifier_keyword_as_enum_entry_name(self.p)
            {
                parse_enum_entry(self.p);
                continue;
            }
            if state.is_enum
                && ((self.p.at(SyntaxKind::IDENT) && is_modifier_keyword(self.p.current_text()))
                    || self.p.at(SyntaxKind::KT_IN_KW)
                    || self.p.at(SyntaxKind::AT))
                && is_enum_entry_with_modifiers(self.p)
            {
                parse_enum_entry_with_modifiers(self.p);
                continue;
            }
            let before = self.p.current_pos();
            if let Some((at, cp)) = self.p.begin_try_declaration() {
                self.push_decl(KtDeclTask::ClassBodyAfterTryDecl {
                    at,
                    cp: Box::new(cp),
                    before,
                    state,
                });
                self.push_decl(KtDeclTask::Declaration);
                return;
            }
            if is_modifier_start(self.p) {
                self.push_decl(KtDeclTask::ClassBodyLoop(state));
                self.p
                    .error_context_diagnostic(DiagnosticKind::KUnexpectedInClassBody);
                self.push_decl(KtDeclTask::Modifiers);
                return;
            }
            if self.p.current_pos() == before && !self.p.at(SyntaxKind::R_BRACE) && !self.p.at_end()
            {
                self.p
                    .error_and_bump_context_diagnostic(DiagnosticKind::KUnexpectedInClassBody);
            }
            continue;
        }
    }

    fn start_class_or_interface(
        &mut self,
        m: Marker,
        is_enum: bool,
        is_expect: bool,
        is_external: bool,
    ) {
        let is_interface = self.p.at(SyntaxKind::KT_INTERFACE_KW);
        let dec_implicit = is_interface || is_expect || is_external;
        if dec_implicit {
            self.p.implicit_no_body_depth += 1;
        }
        self.p.bump();
        if self.p.at(SyntaxKind::IDENT) {
            kt_parse_name(self.p);
        } else {
            let saved = self
                .p
                .context_error_code
                .replace(DiagnosticKind::KExpectedClassName);
            self.p.kt_expect(SyntaxKind::IDENT);
            self.p.context_error_code = saved;
        }
        if self.p.at(SyntaxKind::LT) {
            types::parse_type_param_list(self.p);
        }
        if self.p.at(SyntaxKind::L_PAREN)
            || (self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "constructor")
            || (self.p.at(SyntaxKind::AT) && looks_like_primary_constructor(self.p))
            || (self.p.at(SyntaxKind::IDENT)
                && is_modifier_keyword(self.p.current_text())
                && looks_like_primary_constructor(self.p))
        {
            parse_primary_constructor(self.p);
        }
        self.push_decl(KtDeclTask::ClassAfterSuper {
            m,
            is_enum,
            dec_implicit,
        });
        if self.p.at(SyntaxKind::COLON) {
            self.push_decl(KtDeclTask::SuperTypeList);
        }
    }

    fn start_object_decl(&mut self, m: Marker, is_expect: bool, is_external: bool) {
        let dec_implicit = is_expect || is_external;
        if dec_implicit {
            self.p.implicit_no_body_depth += 1;
        }
        self.p.bump();
        if self.p.at(SyntaxKind::IDENT) && self.p.current_text() != ":" {
            kt_parse_name(self.p);
        }
        if self.p.at(SyntaxKind::LT) {
            types::parse_type_param_list(self.p);
        }
        if self.p.at(SyntaxKind::L_PAREN)
            || (self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "constructor")
        {
            parse_primary_constructor(self.p);
        }
        self.push_decl(KtDeclTask::ObjectAfterSuper { m, dec_implicit });
        if self.p.at(SyntaxKind::COLON) {
            self.push_decl(KtDeclTask::SuperTypeList);
        }
    }
}
