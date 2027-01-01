// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-declaration and class/record/enum-body parsing steps for [`JavaDriver`].
//!
//! Moving class bodies, member declarations, and nested/local type declarations
//! onto the shared [`JavaDriver`] worklist eliminates native recursion across
//! anonymous classes (`new T() { ... }`), local classes (`class C { ... }`),
//! nested classes, and enum constant bodies (`REQ-9889`).

use smol_str::SmolStr;
use vlie_runtime::depth::DepthGuard;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use super::annotation::AnnTask;
use super::types::JavaTypeTask;
use super::{JavaDriver, JavaTask};
use vlie_syntax::parser::core::BodyContext;
use crate::declarations::{
    BodyOwner, MethodBodies, can_start_class_member, keyword_as_name,
    looks_like_dangling_modifiers_before_rbrace, open_body, parse_extra_dims_public, parse_name,
    parse_param_list,
};
use crate::{declarations, lookahead, recovery, types};
use vlie_syntax::parser::marker::{CompletedMarker, Marker};

pub(super) enum JavaDeclTask {
    /// Parse a regular or record `CLASS_BODY` (acquires `DepthGuard`).
    ClassBody {
        owner: BodyOwner,
        reset_guard: bool,
        bodies: MethodBodies,
    },
    RestoreMethodBodies {
        bodies: MethodBodies,
        required: bool,
    },
    /// Loop over members inside `CLASS_BODY`.
    ClassBodyLoop {
        m: Marker,
        owner: BodyOwner,
        saved_guard: Option<bool>,
        _depth: DepthGuard,
    },
    /// Resync after a member inside `CLASS_BODY`.
    ClassBodyResync,
    /// Parse one class/record member.
    ClassMember { owner: BodyOwner },
    /// Finish `@bad(...)` error recovery inside `ClassMember`.
    ClassMemberBadAtFinish { em: Marker },
    /// Continue `ClassMember` after `MODIFIER_LIST`.
    ClassMemberAfterMods { owner: BodyOwner },
    /// Continue `MethodOrFieldOrConstructor` after parsing leading `<T>` + return type.
    GenericMethodFinish { m: Marker },
    /// Continue `MethodOrFieldOrConstructor` after parsing leading `Type`.
    MemberAfterType { m: Marker },
    /// Continue `MethodAfterName` after optional `throws` type list.
    MethodAfterThrows {
        m: Marker,
        kind: SyntaxKind,
        name_start: (u32, u32),
    },
    /// Continue `MethodAfterName` after optional `default <ann_value>`.
    MethodAfterDefault {
        m: Marker,
        kind: SyntaxKind,
        name_start: (u32, u32),
    },
    /// Finish bad `@Ann` error after field name, then continue field initializer.
    FieldAfterBadAnn {
        em: Marker,
        field_m: Marker,
        decl_m: Marker,
    },
    /// Finish first field declarator and loop over `, name [= init]`.
    FieldNextDeclarator {
        field_m: Marker,
        decl_m: Marker,
        decl_start: Option<usize>,
    },
    /// Leave a member body: restore the context and the last token around it.
    FinishMemberBody {
        context: Box<BodyContext>,
        saved_limit: Option<vlie_syntax::parser::core::TokenLimit>,
        stray_modifier: Option<recovery::StrayModifier>,
    },
    /// Parse a type declaration (`class`, `interface`, `enum`, `record`, `@interface`).
    TypeDecl(lookahead::Scope),
    /// Continue `TypeDecl` after `MODIFIER_LIST`.
    TypeDeclAfterMods(lookahead::Scope),
    /// Continue `CLASS_DECL` header (`extends` / `implements` / `permits` / body).
    ClassDeclStage { m: Marker, stage: u8 },
    /// Complete `SUPER_CLASS` after parsing `extends` type.
    ClassDeclFinishExtends { ext: Marker },
    /// Continue `INTERFACE_DECL` / `ANNOTATION_DECL` header and body.
    InterfaceDeclStage {
        m: Marker,
        is_annotation: bool,
        stage: u8,
    },
    /// Continue `RECORD_DECL` header and body.
    RecordDeclStage { m: Marker, stage: u8 },
    /// Continue `ENUM_DECL` header and body.
    EnumDeclStage {
        m: Marker,
        name: Option<SmolStr>,
        stage: u8,
    },
    /// Loop over entries in `ENUM_BODY`.
    EnumBodyLoop {
        m: Marker,
        name: Option<SmolStr>,
        after_semicolon: bool,
        reported: bool,
        _depth: DepthGuard,
    },
    /// Finish an `ENUM_CONSTANT` after its args/body.
    EnumConstantAfterMods { m: Marker },
    /// Finish an `ENUM_CONSTANT` after its arg list (parse optional `{ body }`).
    EnumConstantAfterArgs { m: Marker },
    /// Check trailing `,` after an enum constant inside `ENUM_BODY`.
    EnumBodyAfterConstant {
        m: Marker,
        name: Option<SmolStr>,
        after_semicolon: bool,
        reported: bool,
        _depth: DepthGuard,
    },
    /// Complete `ERROR` around dangling record-body annotations.
    RecordDanglingAnnsLoop { em: Marker, start: u32 },
    /// Complete `ERROR` around annotations between `<T>` and constructor name.
    GenericCtorBadAnnsLoop { em: Marker, m: Marker },
}

impl JavaDriver<'_, '_> {
    pub(super) fn push_decl(&mut self, task: JavaDeclTask) {
        self.tasks.push(JavaTask::Decl(Box::new(task)));
    }

    pub(super) fn step_decl(&mut self, task: JavaDeclTask) {
        match task {
            JavaDeclTask::ClassBody {
                owner,
                reset_guard,
                bodies,
            } => {
                self.set_method_bodies(bodies);
                self.step_class_body(owner, reset_guard);
            }
            JavaDeclTask::RestoreMethodBodies { bodies, required } => {
                self.p.method_bodies = bodies;
                self.p.method_body_required = required;
            }
            JavaDeclTask::ClassBodyLoop {
                m,
                owner,
                saved_guard,
                _depth,
            } => self.step_class_body_loop(m, owner, saved_guard, _depth),
            JavaDeclTask::ClassBodyResync => {
                recovery::resync_after_fault(self.p, recovery::ResyncStops::MEMBERS);
            }
            JavaDeclTask::ClassMember { owner } => self.step_class_member(owner),
            JavaDeclTask::ClassMemberBadAtFinish { em } => {
                self.p
                    .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                em.complete(self.p, SyntaxKind::ERROR);
            }
            JavaDeclTask::ClassMemberAfterMods { owner } => {
                let mods = self
                    .last_modifiers
                    .take()
                    .expect("invariant: Modifiers produced MODIFIER_LIST");
                self.step_class_member_after_mods(mods, owner);
            }
            JavaDeclTask::GenericMethodFinish { m } => {
                parse_name(self.p, DiagnosticKind::JExpectedMemberName);
                let name_start = (
                    self.p.previous_token_start(),
                    self.p.previous_token_text_end(),
                );
                self.step_method_after_name(m, SyntaxKind::METHOD_DECL, name_start, true);
            }
            JavaDeclTask::MemberAfterType { m } => self.step_member_after_type(m),
            JavaDeclTask::MethodAfterThrows {
                m,
                kind,
                name_start,
            } => self.step_method_after_throws(m, kind, name_start),
            JavaDeclTask::MethodAfterDefault {
                m,
                kind,
                name_start,
            } => self.step_method_after_default(m, kind, name_start),
            JavaDeclTask::FieldAfterBadAnn {
                em,
                field_m,
                decl_m,
            } => {
                em.complete(self.p, SyntaxKind::ERROR);
                self.step_field_init_first(field_m, decl_m);
            }
            JavaDeclTask::FieldNextDeclarator {
                field_m,
                decl_m,
                decl_start,
            } => self.step_field_next_declarator(field_m, decl_m, decl_start),
            JavaDeclTask::FinishMemberBody {
                context,
                saved_limit,
                stray_modifier,
            } => {
                if let Some(saved) = saved_limit {
                    self.p.leave_token_limit(&saved);
                }
                self.p.leave_body_context(&context);
                self.report_stray_modifier_in_body(stray_modifier);
            }
            JavaDeclTask::TypeDecl(scope) => self.step_type_decl(scope),
            JavaDeclTask::TypeDeclAfterMods(scope) => {
                let mods = self
                    .last_modifiers
                    .take()
                    .expect("invariant: Modifiers produced MODIFIER_LIST");
                self.step_type_decl_after_mods(mods, scope);
            }
            JavaDeclTask::ClassDeclStage { m, stage } => self.step_class_decl_stage(m, stage),
            JavaDeclTask::ClassDeclFinishExtends { ext } => {
                if self.last_type.is_none() {
                    self.p
                        .error_diagnostic(DiagnosticKind::JExpectedExtendsImplements);
                }
                ext.complete(self.p, SyntaxKind::SUPER_CLASS);
            }
            JavaDeclTask::InterfaceDeclStage {
                m,
                is_annotation,
                stage,
            } => self.step_interface_decl_stage(m, is_annotation, stage),
            JavaDeclTask::RecordDeclStage { m, stage } => self.step_record_decl_stage(m, stage),
            JavaDeclTask::EnumDeclStage { m, name, stage } => {
                self.step_enum_decl_stage(m, name, stage);
            }
            JavaDeclTask::EnumBodyLoop {
                m,
                name,
                after_semicolon,
                reported,
                _depth,
            } => self.step_enum_body_loop(m, name, after_semicolon, reported, _depth),
            JavaDeclTask::EnumConstantAfterMods { m } => self.step_enum_constant_after_mods(m),
            JavaDeclTask::EnumConstantAfterArgs { m } => {
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::ENUM_CONSTANT,
                });
                if self.p.at(SyntaxKind::L_BRACE) {
                    self.push_decl(JavaDeclTask::ClassBody {
                        owner: BodyOwner::Other,
                        reset_guard: true,
                        bodies: MethodBodies::All,
                    });
                }
            }
            JavaDeclTask::EnumBodyAfterConstant {
                m,
                name,
                after_semicolon,
                reported,
                _depth,
            } => {
                if !self.p.eat(SyntaxKind::COMMA)
                    && !self.p.at(SyntaxKind::SEMICOLON)
                    && !self.p.at(SyntaxKind::R_BRACE)
                    && !after_semicolon
                {
                    if !self.p.eat(SyntaxKind::R_BRACE) {
                        self.p
                            .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
                    }
                    m.complete(self.p, SyntaxKind::ENUM_BODY);
                    return;
                }
                self.step_enum_body_loop(m, name, after_semicolon, reported, _depth);
            }
            JavaDeclTask::RecordDanglingAnnsLoop { em, start } => {
                self.step_record_dangling_anns(em, start);
            }
            JavaDeclTask::GenericCtorBadAnnsLoop { em, m } => {
                self.step_generic_ctor_bad_anns(em, m);
            }
        }
    }

    pub(super) fn set_method_bodies(&mut self, bodies: MethodBodies) {
        let saved = std::mem::replace(&mut self.p.method_bodies, bodies);
        self.push_decl(JavaDeclTask::RestoreMethodBodies {
            bodies: saved,
            required: self.p.method_body_required,
        });
    }

    fn step_class_body(&mut self, owner: BodyOwner, reset_guard: bool) {
        let Some(_depth) = vlie_runtime::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        let saved_guard = reset_guard.then(|| self.p.swap_no_inferred_lambda(false));
        let m = self.p.start();
        if !open_body(self.p) {
            m.complete(self.p, SyntaxKind::CLASS_BODY);
            if let Some(saved) = saved_guard {
                self.p.swap_no_inferred_lambda(saved);
            }
            return;
        }
        self.step_class_body_loop(m, owner, saved_guard, _depth);
    }

    fn step_class_body_loop(
        &mut self,
        m: Marker,
        owner: BodyOwner,
        saved_guard: Option<bool>,
        _depth: DepthGuard,
    ) {
        loop {
            if self.p.at(SyntaxKind::R_BRACE) || self.p.at_end() {
                if !self.p.eat(SyntaxKind::R_BRACE) {
                    self.p
                        .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
                }
                m.complete(self.p, SyntaxKind::CLASS_BODY);
                if let Some(saved) = saved_guard {
                    self.p.swap_no_inferred_lambda(saved);
                }
                return;
            }
            if self.p.at(SyntaxKind::SEMICOLON) {
                self.p.bump();
                continue;
            }
            if owner == BodyOwner::Record {
                if !self.p.at(SyntaxKind::L_BRACE)
                    && !can_start_class_member(self.p.current())
                    && !self.p.nth_is_lost(0)
                {
                    self.p
                        .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInRecordBody);
                    recovery::resync_after_fault(self.p, recovery::ResyncStops::MEMBERS);
                    continue;
                }
                if looks_like_dangling_modifiers_before_rbrace(self.p) {
                    let start = self.p.current_token_start();
                    let em = self.p.start();
                    self.push_decl(JavaDeclTask::ClassBodyLoop {
                        m,
                        owner,
                        saved_guard,
                        _depth,
                    });
                    self.step_record_dangling_anns(em, start);
                    return;
                }
            }
            self.push_decl(JavaDeclTask::ClassBodyLoop {
                m,
                owner,
                saved_guard,
                _depth,
            });
            self.push_decl(JavaDeclTask::ClassBodyResync);
            self.push_decl(JavaDeclTask::ClassMember { owner });
            return;
        }
    }

    fn step_record_dangling_anns(&mut self, em: Marker, start: u32) {
        while !self.p.at(SyntaxKind::R_BRACE) && !self.p.at_end() {
            if self.p.at(SyntaxKind::AT) {
                self.push_decl(JavaDeclTask::RecordDanglingAnnsLoop { em, start });
                self.push_ann(AnnTask::ParseAnnotation);
                return;
            }
            self.p.bump_any();
        }
        self.p
            .error_before_current(DiagnosticKind::JUnexpectedInRecordBody, start);
        em.complete(self.p, SyntaxKind::ERROR);
    }

    fn step_class_member(&mut self, owner: BodyOwner) {
        if self.p.at(SyntaxKind::L_BRACE) {
            let m = self.p.start();
            self.tasks.push(JavaTask::CompleteNode {
                m,
                kind: SyntaxKind::INITIALIZER_BLOCK,
            });
            self.push_member_body();
            return;
        }
        if self.p.at(SyntaxKind::STATIC_KW) && self.p.nth(1) == SyntaxKind::L_BRACE {
            let m = self.p.start();
            self.p.bump();
            self.tasks.push(JavaTask::CompleteNode {
                m,
                kind: SyntaxKind::INITIALIZER_BLOCK,
            });
            self.push_member_body();
            return;
        }
        if self.p.at(SyntaxKind::AT)
            && self.p.nth(1) != SyntaxKind::INTERFACE_KW
            && self.p.nth(1) != SyntaxKind::IDENT
        {
            let em = self.p.start();
            let next = self.p.nth(1);
            let diag = if matches!(next, SyntaxKind::R_BRACE | SyntaxKind::EOF) {
                DiagnosticKind::JExpectedAnnotationName
            } else {
                DiagnosticKind::JExpectedAt
            };
            let (at_start, at_end) = (self.p.current_token_start(), self.p.current_token_end());
            self.p.error_over_found_at(diag, at_start, at_end, at_end);
            self.p.bump(); // @
            if self.p.at(SyntaxKind::L_PAREN) {
                self.p.bump(); // (
                self.push_decl(JavaDeclTask::ClassMemberBadAtFinish { em });
                if !self.p.at(SyntaxKind::R_PAREN) {
                    self.push_ann(AnnTask::Elements);
                }
            } else {
                if self.p.at_end() {
                    self.p.error_diagnostic(DiagnosticKind::JPrematureEOF);
                } else if self.p.at(SyntaxKind::R_BRACE) {
                    self.p
                        .error_diagnostic(DiagnosticKind::JUnexpectedInClassBody);
                } else {
                    self.p.bump_any();
                }
                em.complete(self.p, SyntaxKind::ERROR);
            }
            return;
        }
        match self.p.current() {
            SyntaxKind::IF_KW
            | SyntaxKind::FOR_KW
            | SyntaxKind::WHILE_KW
            | SyntaxKind::DO_KW
            | SyntaxKind::SWITCH_KW
            | SyntaxKind::TRY_KW
            | SyntaxKind::RETURN_KW
            | SyntaxKind::THROW_KW
            | SyntaxKind::BREAK_KW
            | SyntaxKind::CONTINUE_KW
            | SyntaxKind::ASSERT_KW => {
                self.p
                    .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
                return;
            }
            kind if !can_start_class_member(kind) && !self.p.nth_is_lost(0) => {
                let em = self.p.start();
                let diag = if matches!(kind, SyntaxKind::GT_GT | SyntaxKind::GT_GT_GT) {
                    DiagnosticKind::JUnexpectedInType
                } else {
                    DiagnosticKind::JUnexpectedInClassBody
                };
                self.p.error_diagnostic(diag);
                self.p.bump_any();
                em.complete(self.p, SyntaxKind::ERROR);
                return;
            }
            _ => {}
        }
        self.push_decl(JavaDeclTask::ClassMemberAfterMods { owner });
        self.push_ann(AnnTask::Modifiers);
    }

    fn step_class_member_after_mods(&mut self, modifiers: CompletedMarker, owner: BodyOwner) {
        let scope = if owner == BodyOwner::Unit {
            lookahead::Scope::Unit
        } else {
            lookahead::Scope::Member
        };
        match self.p.current() {
            SyntaxKind::CLASS_KW
            | SyntaxKind::INTERFACE_KW
            | SyntaxKind::ENUM_KW
            | SyntaxKind::AT
                if self.p.current() != SyntaxKind::AT
                    || self.p.nth(1) == SyntaxKind::INTERFACE_KW =>
            {
                self.step_type_decl_after_mods(modifiers, scope);
                return;
            }
            SyntaxKind::IDENT if lookahead::record_decl_at(self.p, 0, scope) => {
                self.step_type_decl_after_mods(modifiers, scope);
                return;
            }
            SyntaxKind::EOF => {
                self.p.error_diagnostic(DiagnosticKind::JPrematureEOF);
                return;
            }
            SyntaxKind::R_BRACE | SyntaxKind::L_BRACE | SyntaxKind::SEMICOLON => return,
            SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW => {
                self.p
                    .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInClassBody);
                return;
            }
            SyntaxKind::IF_KW
            | SyntaxKind::FOR_KW
            | SyntaxKind::WHILE_KW
            | SyntaxKind::DO_KW
            | SyntaxKind::SWITCH_KW
            | SyntaxKind::TRY_KW
            | SyntaxKind::RETURN_KW
            | SyntaxKind::THROW_KW
            | SyntaxKind::BREAK_KW
            | SyntaxKind::CONTINUE_KW
            | SyntaxKind::ASSERT_KW => {
                self.p
                    .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
                return;
            }
            _ => {}
        }
        self.step_method_or_field_or_constructor(modifiers, owner);
    }

    fn step_method_or_field_or_constructor(
        &mut self,
        modifiers: CompletedMarker,
        owner: BodyOwner,
    ) {
        if self.p.at(SyntaxKind::LT) {
            let m = modifiers.precede(self.p);
            types::parse_type_param_list(self.p);
            if self.p.at(SyntaxKind::AT)
                && declarations::annotations_precede_constructor_name_pub(self.p)
            {
                let em = self.p.start();
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedInMethodDeclaration);
                self.step_generic_ctor_bad_anns(em, m);
            } else if self.p.at(SyntaxKind::VOID_KW) {
                self.p.bump();
                parse_name(self.p, DiagnosticKind::JExpectedMemberName);
                let name_start = (
                    self.p.previous_token_start(),
                    self.p.previous_token_text_end(),
                );
                self.step_method_after_name(m, SyntaxKind::METHOD_DECL, name_start, true);
            } else if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::L_PAREN {
                parse_name(self.p, DiagnosticKind::JExpectedIdent);
                let name_start = (
                    self.p.previous_token_start(),
                    self.p.previous_token_text_end(),
                );
                self.step_method_after_name(m, SyntaxKind::CONSTRUCTOR_DECL, name_start, false);
            } else {
                self.push_decl(JavaDeclTask::GenericMethodFinish { m });
                self.push_type(JavaTypeTask::ParseType { with_dims: true });
            }
            return;
        }
        if self.p.at(SyntaxKind::VOID_KW) {
            let m = modifiers.precede(self.p);
            self.p.bump();
            parse_name(self.p, DiagnosticKind::JExpectedMemberName);
            let name_start = (
                self.p.previous_token_start(),
                self.p.previous_token_text_end(),
            );
            self.step_method_after_name(m, SyntaxKind::METHOD_DECL, name_start, true);
            return;
        }
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::L_PAREN {
            let m = modifiers.precede(self.p);
            parse_name(self.p, DiagnosticKind::JExpectedIdent);
            let name_start = (
                self.p.previous_token_start(),
                self.p.previous_token_text_end(),
            );
            self.step_method_after_name(m, SyntaxKind::CONSTRUCTOR_DECL, name_start, false);
            return;
        }
        if owner == BodyOwner::Record
            && self.p.at(SyntaxKind::IDENT)
            && self.p.nth(1) == SyntaxKind::L_BRACE
        {
            let m = modifiers.precede(self.p);
            parse_name(self.p, DiagnosticKind::JExpectedIdent);
            self.tasks.push(JavaTask::CompleteNode {
                m,
                kind: SyntaxKind::CONSTRUCTOR_DECL,
            });
            self.push_member_body();
            return;
        }
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::EQ {
            let m = modifiers.precede(self.p);
            let at = self.p.current_token_end();
            self.p
                .error_found_at(DiagnosticKind::JMissingTypeInDeclaration, at);
            types::parse_type(self.p);
            let decl_m = self.p.start();
            self.step_field_after_first_name(m, decl_m);
            return;
        }
        let m = modifiers.precede(self.p);
        self.push_decl(JavaDeclTask::MemberAfterType { m });
        self.push_type(JavaTypeTask::ParseType { with_dims: true });
    }

    fn step_generic_ctor_bad_anns(&mut self, em: Marker, m: Marker) {
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) != SyntaxKind::INTERFACE_KW {
            self.push_decl(JavaDeclTask::GenericCtorBadAnnsLoop { em, m });
            self.push_ann(AnnTask::ParseAnnotation);
            return;
        }
        em.complete(self.p, SyntaxKind::ERROR);
        parse_name(self.p, DiagnosticKind::JExpectedIdent);
        let name_start = (
            self.p.previous_token_start(),
            self.p.previous_token_text_end(),
        );
        self.step_method_after_name(m, SyntaxKind::CONSTRUCTOR_DECL, name_start, false);
    }

    fn step_member_after_type(&mut self, m: Marker) {
        if self.last_type.is_none() {
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInClassBody);
            if !self.p.at_end() {
                self.p.bump_any();
            }
            m.complete(self.p, SyntaxKind::ERROR);
            return;
        }
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT {
            let annotations = self.p.start();
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInFieldDeclaration);
            while self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT {
                declarations::parse_annotation(self.p);
            }
            annotations.complete(self.p, SyntaxKind::ERROR);
        }
        if !self.p.at(SyntaxKind::IDENT) && keyword_as_name(self.p.current()).is_none() {
            self.p
                .expect_diagnostic(SyntaxKind::IDENT, DiagnosticKind::JExpectedMemberName);
            if self.p.at(SyntaxKind::COMMA) || self.p.at(SyntaxKind::EQ) {
                let decl_m = self.p.start();
                if self.p.at(SyntaxKind::COMMA) {
                    self.step_field_next_declarator(m, decl_m, Some(self.p.current_pos()));
                } else {
                    self.step_field_init_first(m, decl_m);
                }
                return;
            }
            m.complete(self.p, SyntaxKind::FIELD_DECL);
            return;
        }
        if self.p.nth(1) == SyntaxKind::L_PAREN {
            parse_name(self.p, DiagnosticKind::JExpectedMemberName);
            let name_start = (
                self.p.previous_token_start(),
                self.p.previous_token_text_end(),
            );
            self.step_method_after_name(m, SyntaxKind::METHOD_DECL, name_start, false);
        } else {
            let decl_m = self.p.start();
            parse_name(self.p, DiagnosticKind::JExpectedMemberName);
            self.step_field_after_first_name(m, decl_m);
        }
    }

    fn step_method_after_name(
        &mut self,
        m: Marker,
        kind: SyntaxKind,
        name_start: (u32, u32),
        check_lparen: bool,
    ) {
        if check_lparen && !self.p.at(SyntaxKind::L_PAREN) && !self.p.at_end() {
            self.p.error_at_token(DiagnosticKind::JExpectedLParen);
            m.complete(self.p, kind);
            return;
        }
        if !parse_param_list(self.p) {
            recovery::resync_after_fault(self.p, recovery::ResyncStops::BODY_OPEN);
            if self.p.at(SyntaxKind::L_BRACE) {
                self.tasks.push(JavaTask::CompleteNode { m, kind });
                self.push_member_body();
            } else {
                self.report_missing_body(name_start);
                m.complete(self.p, kind);
            }
            return;
        }
        parse_extra_dims_public(self.p);
        if self.p.eat(SyntaxKind::THROWS_KW) {
            self.push_decl(JavaDeclTask::MethodAfterThrows {
                m,
                kind,
                name_start,
            });
            self.push_type(JavaTypeTask::TypeList {
                kind: SyntaxKind::THROWS_LIST,
                diag: DiagnosticKind::JExpectedType,
            });
        } else {
            self.step_method_after_throws(m, kind, name_start);
        }
    }

    fn step_method_after_throws(&mut self, m: Marker, kind: SyntaxKind, name_start: (u32, u32)) {
        if self.p.at(SyntaxKind::DEFAULT_KW) {
            self.p.bump();
            self.push_decl(JavaDeclTask::MethodAfterDefault {
                m,
                kind,
                name_start,
            });
            self.push_ann(AnnTask::Value);
        } else {
            self.step_method_after_default(m, kind, name_start);
        }
    }

    fn step_method_after_default(&mut self, m: Marker, kind: SyntaxKind, name_start: (u32, u32)) {
        if !self.p.at(SyntaxKind::L_BRACE)
            && !self.p.at(SyntaxKind::SEMICOLON)
            && !self.p.at_end()
            && !self.p.at(SyntaxKind::R_BRACE)
        {
            self.p
                .error_after_previous(DiagnosticKind::JUnexpectedInMethodDeclaration);
            if declarations::opening_brace_missing(self.p) {
                self.tasks.push(JavaTask::CompleteNode { m, kind });
                self.push_member_body();
            } else {
                self.report_missing_body(name_start);
                m.complete(self.p, kind);
            }
            return;
        }
        self.step_method_body(m, kind, name_start);
    }

    fn step_method_body(&mut self, m: Marker, kind: SyntaxKind, name_start: (u32, u32)) {
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::CompleteNode { m, kind });
            self.push_member_body();
        } else if self.p.at_end() {
            self.p
                .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
            self.report_missing_body(name_start);
            m.complete(self.p, kind);
        } else if self.p.method_body_required {
            let em = self.p.start();
            self.p
                .error_reported_at(DiagnosticKind::JIllegalMethodBody, name_start.0);
            self.p.eat(SyntaxKind::SEMICOLON);
            em.complete(self.p, SyntaxKind::ERROR);
            m.complete(self.p, kind);
        } else {
            self.p
                .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
            m.complete(self.p, kind);
        }
    }

    fn report_missing_body(&mut self, name: (u32, u32)) {
        if self.p.method_body_required {
            self.p.error_over_reported_past(
                DiagnosticKind::JIllegalMethodBody,
                name.0,
                name.1,
                name.0,
            );
            self.p.start().complete(self.p, SyntaxKind::ERROR);
        }
    }

    /// Parse a member body in its own context, or stub it in diet mode.
    pub(super) fn push_member_body(&mut self) {
        if !self.p.at(SyntaxKind::L_BRACE) {
            let context = self.p.enter_body_context();
            if self.p.is_diet() {
                let checkpoint = self.p.checkpoint();
                self.p.with_full_bodies(super::run_block);
                let end = self.p.current_pos();
                self.p.rollback(checkpoint);
                let stub = self.p.start();
                while self.p.current_pos() < end {
                    self.p.bump();
                }
                stub.complete(self.p, SyntaxKind::BLOCK_STUB);
                self.p.leave_body_context(&context);
            } else {
                self.push_decl(JavaDeclTask::FinishMemberBody {
                    context: Box::new(context),
                    saved_limit: None,
                    stray_modifier: None,
                });
                self.tasks.push(JavaTask::Block { recovering: false });
            }
            return;
        }
        let end = recovery::member_body_end(self.p);
        if self.p.is_diet() {
            let m = self.p.start();
            while self.p.current_pos() < end.position {
                self.p.bump();
            }
            m.complete(self.p, SyntaxKind::BLOCK_STUB);
            self.report_stray_modifier_in_body(end.stray_modifier);
            return;
        }
        let context = Box::new(self.p.enter_body_context());
        let saved_limit = end
            .stray_modifier
            .map(|modifier| self.p.enter_token_limit(end.position, modifier.annotations));
        self.push_decl(JavaDeclTask::FinishMemberBody {
            context,
            saved_limit,
            stray_modifier: end.stray_modifier,
        });
        self.tasks.push(JavaTask::Block {
            recovering: end.stray_modifier.is_some(),
        });
    }

    fn report_stray_modifier_in_body(&mut self, modifier: Option<recovery::StrayModifier>) {
        if let Some(modifier) = modifier {
            self.p
                .error_over(modifier.error, modifier.start, modifier.end);
        }
    }

    fn step_field_after_first_name(&mut self, field_m: Marker, decl_m: Marker) {
        parse_extra_dims_public(self.p);
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT {
            let em = self.p.start();
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInFieldDeclaration);
            self.push_decl(JavaDeclTask::FieldAfterBadAnn {
                em,
                field_m,
                decl_m,
            });
            self.push_ann(AnnTask::ParseAnnotation);
            return;
        }
        if !self.p.at(SyntaxKind::EQ)
            && !self.p.at(SyntaxKind::SEMICOLON)
            && !self.p.at(SyntaxKind::COMMA)
            && !self.p.at(SyntaxKind::L_BRACKET)
            && !self.p.at(SyntaxKind::IDENT)
            && !self.p.at_end()
            && !self.p.at(SyntaxKind::R_BRACE)
        {
            self.p
                .error_and_bump_after_previous(DiagnosticKind::JUnexpectedInFieldDeclaration);
        }
        self.step_field_init_first(field_m, decl_m);
    }

    fn step_field_init_first(&mut self, field_m: Marker, decl_m: Marker) {
        if self.p.eat(SyntaxKind::EQ) {
            self.push_decl(JavaDeclTask::FieldNextDeclarator {
                field_m,
                decl_m,
                decl_start: None,
            });
            self.tasks.push(JavaTask::VarInit);
        } else {
            self.step_field_next_declarator(field_m, decl_m, None);
        }
    }

    fn step_field_next_declarator(
        &mut self,
        field_m: Marker,
        mut decl_m: Marker,
        mut decl_start: Option<usize>,
    ) {
        loop {
            match decl_start {
                Some(start) => {
                    decl_m.complete_unless_empty(self.p, start, SyntaxKind::DECLARATOR);
                }
                None => {
                    decl_m.complete(self.p, SyntaxKind::DECLARATOR);
                }
            }
            if self.p.eat(SyntaxKind::COMMA) {
                let d = self.p.start();
                let start = self.p.current_pos();
                parse_name(self.p, DiagnosticKind::JExpectedIdent);
                parse_extra_dims_public(self.p);
                if self.p.eat(SyntaxKind::EQ) {
                    self.push_decl(JavaDeclTask::FieldNextDeclarator {
                        field_m,
                        decl_m: d,
                        decl_start: Some(start),
                    });
                    self.tasks.push(JavaTask::VarInit);
                    return;
                }
                decl_m = d;
                decl_start = Some(start);
                continue;
            }
            self.p
                .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
            field_m.complete(self.p, SyntaxKind::FIELD_DECL);
            return;
        }
    }
}
