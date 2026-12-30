// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-declaration and enum-body steps for [`JavaDriver`].

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::annotation::AnnTask;
use super::decl::JavaDeclTask;
use super::types::JavaTypeTask;
use super::{JavaDriver, JavaTask};
use crate::parser::java::declarations::{
    BodyOwner, parse_name, parse_record_components, parse_type_decl_name_public,
};
use crate::parser::java::{declarations, lookahead, module_info, types};
use crate::parser::marker::{CompletedMarker, Marker};
use vlie_common::DiagnosticKind;

impl JavaDriver<'_, '_> {
    pub(super) fn step_type_decl(&mut self, scope: lookahead::Scope) {
        if lookahead::at_misplaced_module_decl(self.p) {
            module_info::parse_module_decl(self.p);
            return;
        }
        self.push_decl(JavaDeclTask::TypeDeclAfterMods(scope));
        self.push_ann(AnnTask::Modifiers);
    }

    pub(super) fn step_type_decl_after_mods(
        &mut self,
        modifiers: CompletedMarker,
        scope: lookahead::Scope,
    ) {
        match self.p.current() {
            SyntaxKind::CLASS_KW => {
                let m = modifiers.precede(self.p);
                self.p.bump();
                parse_type_decl_name_public(self.p, DiagnosticKind::JExpectedIdent);
                if self.p.at(SyntaxKind::LT) {
                    types::parse_type_param_list(self.p);
                }
                self.step_class_decl_stage(m, 0);
            }
            SyntaxKind::INTERFACE_KW => {
                let m = modifiers.precede(self.p);
                self.p.bump();
                parse_type_decl_name_public(self.p, DiagnosticKind::JExpectedIdent);
                if self.p.at(SyntaxKind::LT) {
                    types::parse_type_param_list(self.p);
                }
                self.step_interface_decl_stage(m, false, 0);
            }
            SyntaxKind::ENUM_KW => {
                let m = modifiers.precede(self.p);
                self.p.bump();
                let name = self
                    .p
                    .at(SyntaxKind::IDENT)
                    .then(|| SmolStr::new(self.p.current_text()));
                parse_type_decl_name_public(self.p, DiagnosticKind::JExpectedIdent);
                if self.p.at(SyntaxKind::LT) {
                    types::parse_type_param_list(self.p);
                }
                self.step_enum_decl_stage(m, name, 0);
            }
            SyntaxKind::AT if self.p.nth(1) == SyntaxKind::INTERFACE_KW => {
                let m = modifiers.precede(self.p);
                self.p.bump();
                self.p.bump();
                parse_type_decl_name_public(self.p, DiagnosticKind::JExpectedIdent);
                if self.p.at(SyntaxKind::LT) {
                    types::parse_type_param_list(self.p);
                }
                self.step_interface_decl_stage(m, true, 0);
            }
            SyntaxKind::IDENT if lookahead::record_decl_at(self.p, 0, scope) => {
                let m = modifiers.precede(self.p);
                self.p.bump();
                parse_type_decl_name_public(self.p, DiagnosticKind::JExpectedIdent);
                if self.p.at(SyntaxKind::LT) {
                    types::parse_type_param_list(self.p);
                }
                parse_record_components(self.p);
                self.step_record_decl_stage(m, 0);
            }
            _ => {
                let fault = modifiers.precede(self.p);
                if self.p.at_end() {
                    self.p.error_diagnostic(DiagnosticKind::JPrematureEOF);
                } else if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "open" {
                    let at = self.p.nth_token_start(1);
                    self.p
                        .error_and_bump_found_at(DiagnosticKind::JUnexpectedInDeclaration, at);
                } else {
                    self.p
                        .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
                }
                fault.complete(self.p, SyntaxKind::ERROR);
            }
        }
    }

    pub(super) fn step_class_decl_stage(&mut self, m: Marker, stage: u8) {
        if stage == 0 && self.p.eat(SyntaxKind::EXTENDS_KW) {
            let ext = self.p.start();
            self.push_decl(JavaDeclTask::ClassDeclStage { m, stage: 1 });
            self.push_decl(JavaDeclTask::ClassDeclFinishExtends { ext });
            self.push_type(JavaTypeTask::ParseType { with_dims: true });
            return;
        }
        if stage <= 1 && self.p.eat(SyntaxKind::IMPLEMENTS_KW) {
            self.push_decl(JavaDeclTask::ClassDeclStage { m, stage: 2 });
            self.push_type(JavaTypeTask::TypeList {
                kind: SyntaxKind::IMPLEMENTS_LIST,
                diag: DiagnosticKind::JExpectedExtendsImplements,
            });
            return;
        }
        if stage <= 2 && self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "permits" {
            self.p.bump();
            self.push_decl(JavaDeclTask::ClassDeclStage { m, stage: 3 });
            self.push_type(JavaTypeTask::TypeList {
                kind: SyntaxKind::PERMITS_LIST,
                diag: DiagnosticKind::JExpectedExtendsImplements,
            });
            return;
        }
        self.tasks.push(JavaTask::CompleteNode {
            m,
            kind: SyntaxKind::CLASS_DECL,
        });
        self.push_decl(JavaDeclTask::ClassBody {
            owner: BodyOwner::Other,
            reset_guard: true,
            bodies: crate::parser::java::declarations::MethodBodies::All,
        });
    }

    pub(super) fn step_interface_decl_stage(&mut self, m: Marker, is_annotation: bool, stage: u8) {
        if stage == 0 && self.p.eat(SyntaxKind::EXTENDS_KW) {
            self.push_decl(JavaDeclTask::InterfaceDeclStage {
                m,
                is_annotation,
                stage: 1,
            });
            self.push_type(JavaTypeTask::TypeList {
                kind: SyntaxKind::EXTENDS_LIST,
                diag: DiagnosticKind::JExpectedExtendsImplements,
            });
            return;
        }
        if !is_annotation
            && stage <= 1
            && self.p.at(SyntaxKind::IDENT)
            && self.p.current_text() == "permits"
        {
            self.p.bump();
            self.push_decl(JavaDeclTask::InterfaceDeclStage {
                m,
                is_annotation,
                stage: 2,
            });
            self.push_type(JavaTypeTask::TypeList {
                kind: SyntaxKind::PERMITS_LIST,
                diag: DiagnosticKind::JExpectedExtendsImplements,
            });
            return;
        }
        let (kind, bodies) = if is_annotation {
            (
                SyntaxKind::ANNOTATION_DECL,
                declarations::MethodBodies::None,
            )
        } else {
            (
                SyntaxKind::INTERFACE_DECL,
                declarations::MethodBodies::Concrete,
            )
        };
        self.tasks.push(JavaTask::CompleteNode { m, kind });
        self.push_decl(JavaDeclTask::ClassBody {
            owner: BodyOwner::Other,
            reset_guard: true,
            bodies,
        });
    }

    pub(super) fn step_record_decl_stage(&mut self, m: Marker, stage: u8) {
        if stage == 0 && self.p.eat(SyntaxKind::EXTENDS_KW) {
            self.push_decl(JavaDeclTask::RecordDeclStage { m, stage: 1 });
            self.push_type(JavaTypeTask::TypeList {
                kind: SyntaxKind::EXTENDS_LIST,
                diag: DiagnosticKind::JExpectedExtendsImplements,
            });
            return;
        }
        if stage <= 1 && self.p.eat(SyntaxKind::IMPLEMENTS_KW) {
            self.push_decl(JavaDeclTask::RecordDeclStage { m, stage: 2 });
            self.push_type(JavaTypeTask::TypeList {
                kind: SyntaxKind::IMPLEMENTS_LIST,
                diag: DiagnosticKind::JExpectedExtendsImplements,
            });
            return;
        }
        self.tasks.push(JavaTask::CompleteNode {
            m,
            kind: SyntaxKind::RECORD_DECL,
        });
        self.push_decl(JavaDeclTask::ClassBody {
            owner: BodyOwner::Record,
            reset_guard: false,
            bodies: crate::parser::java::declarations::MethodBodies::All,
        });
    }

    pub(super) fn step_enum_decl_stage(&mut self, m: Marker, name: Option<SmolStr>, stage: u8) {
        let extends = stage == 0 && self.p.at(SyntaxKind::EXTENDS_KW);
        if extends {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedLBrace);
            let keyword = self.p.start();
            self.p
                .error_at_extends_clause(DiagnosticKind::JEnumWithExtendsClause);
            self.p.bump();
            keyword.complete(self.p, SyntaxKind::ERROR);
        } else if stage <= 1 && self.p.eat(SyntaxKind::IMPLEMENTS_KW) {
            self.push_decl(JavaDeclTask::EnumDeclStage { m, name, stage: 2 });
            self.push_type(JavaTypeTask::TypeList {
                kind: SyntaxKind::IMPLEMENTS_LIST,
                diag: DiagnosticKind::JExpectedExtendsImplements,
            });
            return;
        }
        self.tasks.push(JavaTask::CompleteNode {
            m,
            kind: SyntaxKind::ENUM_DECL,
        });
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        self.set_method_bodies(declarations::MethodBodies::All);
        let body_m = self.p.start();
        if !extends {
            self.p
                .expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        }
        self.p.eat(SyntaxKind::COMMA);
        self.step_enum_body_loop(body_m, name, false, false, _depth);
    }

    pub(super) fn step_enum_body_loop(
        &mut self,
        m: Marker,
        name: Option<SmolStr>,
        mut after_semicolon: bool,
        mut reported: bool,
        _depth: DepthGuard,
    ) {
        loop {
            if self.p.at(SyntaxKind::R_BRACE) || self.p.at_end() {
                if !self.p.eat(SyntaxKind::R_BRACE) {
                    self.p
                        .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
                }
                m.complete(self.p, SyntaxKind::ENUM_BODY);
                return;
            }
            if self.p.at(SyntaxKind::SEMICOLON) {
                self.p.bump();
                after_semicolon = true;
                continue;
            }
            let constant =
                declarations::estimate_enum_entry_pub(self.p, name.as_deref(), after_semicolon);
            if constant {
                if after_semicolon && !reported {
                    self.p
                        .error_diagnostic(DiagnosticKind::JEnumConstantNotExpected);
                    reported = true;
                }
                self.push_decl(JavaDeclTask::EnumBodyAfterConstant {
                    m,
                    name,
                    after_semicolon,
                    reported,
                    _depth,
                });
                let cm = self.p.start();
                if self.p.at(SyntaxKind::AT) {
                    self.push_decl(JavaDeclTask::EnumConstantAfterMods { m: cm });
                    self.push_ann(AnnTask::Modifiers);
                } else {
                    self.step_enum_constant_after_mods(cm);
                }
                return;
            }
            if !after_semicolon && !reported {
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedInEnumBody);
                reported = true;
            }
            self.push_decl(JavaDeclTask::EnumBodyLoop {
                m,
                name,
                after_semicolon,
                reported,
                _depth,
            });
            self.push_decl(JavaDeclTask::ClassBodyResync);
            self.push_decl(JavaDeclTask::ClassMember {
                owner: BodyOwner::Other,
            });
            return;
        }
    }

    pub(super) fn step_enum_constant_after_mods(&mut self, m: Marker) {
        if self.p.at(SyntaxKind::IDENT) {
            parse_name(self.p, DiagnosticKind::JUnexpectedInEnumBody);
        } else {
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInEnumBody);
            if !self.p.at_end() {
                self.p.bump_any();
            }
            m.complete(self.p, SyntaxKind::ERROR);
            return;
        }
        self.push_decl(JavaDeclTask::EnumConstantAfterArgs { m });
        if self.p.at(SyntaxKind::L_PAREN) {
            self.tasks.push(JavaTask::ArgList);
        }
    }
}
