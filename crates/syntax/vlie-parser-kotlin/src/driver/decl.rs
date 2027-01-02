// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Annotation, modifier, declaration dispatch, object-literal, and class-body
//! parsing steps for [`KtDriver`] (`REQ-9889`).

use vlie_diagnostics::DiagnosticKind;
use vlie_runtime::depth::DepthGuard;
use vlie_syntax_kind::SyntaxKind;

use super::types::KtTypeTask;
use super::{KtDriver, KtTask};
use crate::declarations::{self, AnnotationKind, ClassBody, ConsumedModifiers, FunHeader};
use crate::{statements, types};
use vlie_syntax::parser::core::{
    BodyContext, Checkpoint, MemberBodies, NewlineState, SpeculationAt as At,
};
use vlie_syntax::parser::marker::Marker;

/// Continuation state for a `@Name(...)` or a `@[A B(...)]`.
pub(super) struct AnnotationState {
    pub(super) m: Marker,
    /// The `KT_ANNOTATION_ENTRY` of the name that is being read. A type's
    /// annotation has none.
    pub(super) entry: Option<Marker>,
    pub(super) kind: AnnotationKind,
    pub(super) is_list: bool,
    pub(super) _depth: DepthGuard,
}

/// Continuation state for `{ members }` or `{ entries; members }`.
pub(super) struct ClassBodyState {
    m: Marker,
    /// Whether the entries of an enum can still go on.
    in_entries: bool,
    had_content: bool,
    saved_ctx: Option<DiagnosticKind>,
    saved_newlines: NewlineState,
    saved_class_body: bool,
    saved_members: MemberBodies,
    _depth: DepthGuard,
}

pub(super) enum KtDeclTask {
    /// Parse one `@...` annotation.
    Annotation(AnnotationKind),
    /// Go on after one segment of an annotation's name and its type arguments.
    AnnotationAfterSegment(Box<AnnotationState>),
    /// Finish one annotation of an `@...`, after its arguments.
    AnnotationEntryFinish(Box<AnnotationState>),
    AnnotationArgumentsFinish {
        state: Box<AnnotationState>,
        at: At,
        cp: Box<Checkpoint>,
        errors: u32,
    },
    /// Parse a `KT_MODIFIER_LIST` into `last_modifiers`.
    Modifiers,
    /// Loop over the rest of a `KT_MODIFIER_LIST`.
    ModifiersLoop {
        m: Marker,
        consumed: ConsumedModifiers,
    },
    /// Parse a declaration (sets `last_decl_matched`).
    Declaration,
    /// Parse a file or member declaration, where a bare block is a fault.
    DeclarationOnly,
    /// Try a declaration, and parse an expression where none matches.
    TryDeclarationInStmt,
    /// After the declaration of `TryDeclarationInStmt`.
    AfterTryDeclarationInStmt { at: At, cp: Box<Checkpoint> },
    /// Say that a declaration matched, once it's complete: one nested in it
    /// may have failed since it started.
    DeclarationMatched,
    /// After the `Modifiers` of a `Declaration`.
    DeclAfterModifiers {
        m: Marker,
        consumed: ConsumedModifiers,
        after_context: bool,
        declaration_only: bool,
    },
    /// Parse an object literal `object [: SuperTypeList] { ClassBody }`.
    ObjectLiteral,
    /// Finish a `KT_OBJECT_LITERAL` after its supertype list.
    ObjectLiteralAfterSuper { m: Marker },
    /// Parse a `: SuperTypeEntry, ...` list.
    SuperTypeList,
    /// Loop over the comma-separated `KT_DELEGATION_SPECIFIER`s.
    SuperTypeLoop {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// Go on with a `KT_DELEGATION_SPECIFIER` after its type.
    SuperTypeEntryAfterType { del: Marker },
    /// Go on with a `KT_DELEGATION_SPECIFIER` after its constructor arguments.
    SuperTypeEntryAfterArgs { del: Marker },
    /// Finish a `KT_DELEGATION_SPECIFIER` after its `by expr`.
    SuperTypeEntryAfterBy {
        del: Marker,
        saved_no_trailing: bool,
    },
    /// Parse a `{ ... }` body of a class, an object or an enum entry.
    ClassBody(ClassBody),
    /// After the declaration tried as a member.
    ClassBodyAfterTryDecl {
        at: At,
        cp: Box<Checkpoint>,
        state: Box<ClassBodyState>,
    },
    /// Go on with an enum entry after its arguments.
    EnumEntryAfterArgs {
        m: Marker,
        state: Box<ClassBodyState>,
    },
    /// Finish an enum entry, and go on with the body it stands in.
    EnumEntryFinish {
        m: Marker,
        state: Box<ClassBodyState>,
    },
    /// Go on with a class or an interface after its supertype list.
    ClassAfterSuper {
        m: Marker,
        has_type_params: bool,
        body: ClassBody,
    },
    /// Go on with an object declaration after its supertype list.
    ObjectAfterSuper { m: Marker, body: ClassBody },
    /// Go on with a function declaration after its return type.
    FunAfterReturnType {
        m: Marker,
        header: FunHeader,
        is_inline: bool,
        body_required: bool,
    },
    /// Go on with a `fun` in the place of an expression after its return type.
    AnonFunAfterReturnType {
        m: Marker,
        header: FunHeader,
        allow_named: bool,
    },
    /// Finish the expression body of a local function, including its optional `;`.
    FinishLocalExpressionBody,
    /// Restore the context around a declaration's body block.
    LeaveBodyContext(Box<BodyContext>),
    /// Go back to skipping bodies after that of an `inline` function.
    LeaveFullBodies,
    /// Go on with a property after its type.
    PropertyAfterType {
        m: Marker,
        has_type_params: bool,
        is_const: bool,
    },
    /// Loop over the accessors and the backing field of a property.
    PropertyParts { m: Marker },
    /// Go on with a property's part after its modifiers.
    PropertyPartAfterModifiers {
        property: Marker,
        part: Marker,
        at: At,
        cp: Box<Checkpoint>,
    },
    /// Go on with a backing field after its type.
    BackingFieldAfterType,
    /// Go on with an accessor after its return type.
    AccessorAfterType,
    /// Complete a `KT_SECONDARY_CONSTRUCTOR` after its delegation's arguments.
    SecondaryCtorAfterDelegation { m: Marker, del: Marker },
}

impl KtDriver<'_, '_> {
    pub(super) fn push_decl(&mut self, task: KtDeclTask) {
        self.tasks.push(KtTask::Decl(Box::new(task)));
    }

    /// Complete `m` as `kind` once the tasks pushed after this one are done.
    pub(super) fn push_wrapper(&mut self, m: Marker, kind: SyntaxKind) {
        self.tasks.push(KtTask::CompleteWrapper { m, kind });
    }

    /// Parse a declaration's body block, from a context of its own.
    pub(super) fn push_body_block(&mut self) {
        let context = Box::new(self.p.enter_body_context());
        self.push_decl(KtDeclTask::LeaveBodyContext(context));
        self.tasks.push(KtTask::Block);
    }

    /// Parse a declaration's body block, or skip it in diet mode.
    pub(super) fn push_body_block_or_stub(&mut self) {
        if self.p.is_diet() {
            crate::diet::diet_skip_block(self.p);
        } else {
            self.push_body_block();
        }
    }

    /// Parse the `: Type` of a declaration, if a colon follows, as
    /// [`types::parse_type_clause`] does.
    pub(super) fn push_type_clause(&mut self) {
        if self.p.eat(SyntaxKind::COLON) && types::takes_declared_type(self.p) {
            let saved = self
                .p
                .context_error_code
                .replace(DiagnosticKind::KExpectedType);
            self.tasks.push(KtTask::RestoreCtx(saved));
            self.push_type(KtTypeTask::ParseType {
                missing: Some(DiagnosticKind::KExpectedType),
            });
        }
    }

    pub(super) fn step_decl(&mut self, task: KtDeclTask) {
        match task {
            KtDeclTask::Annotation(kind) => self.step_annotation(kind),
            KtDeclTask::AnnotationAfterSegment(state) => self.step_annotation_after_segment(state),
            KtDeclTask::AnnotationEntryFinish(state) => self.step_annotation_entry_finish(state),
            KtDeclTask::AnnotationArgumentsFinish {
                state,
                at,
                cp,
                errors,
            } => {
                self.p.leave_full_bodies();
                self.p.finish_type_annotation_arguments(
                    at,
                    *cp,
                    errors,
                    self.last_value_args_complete,
                );
                self.step_annotation_entry_finish(state);
            }
            KtDeclTask::Modifiers => {
                self.last_modifiers = ConsumedModifiers::default();
                if declarations::is_modifier_start(self.p) {
                    let m = self.p.start();
                    self.step_modifiers_loop(m, ConsumedModifiers::default());
                }
            }
            KtDeclTask::ModifiersLoop { m, consumed } => self.step_modifiers_loop(m, consumed),
            task @ (KtDeclTask::Declaration | KtDeclTask::DeclarationOnly) => {
                let m = self.p.start();
                self.push_decl(KtDeclTask::DeclAfterModifiers {
                    m,
                    consumed: ConsumedModifiers::default(),
                    after_context: false,
                    declaration_only: matches!(task, KtDeclTask::DeclarationOnly),
                });
                self.push_decl(KtDeclTask::Modifiers);
            }
            KtDeclTask::TryDeclarationInStmt => {
                if let Some((at, cp)) = self.p.begin_try_declaration() {
                    let cp = Box::new(cp);
                    self.push_decl(KtDeclTask::AfterTryDeclarationInStmt { at, cp });
                    self.push_decl(KtDeclTask::Declaration);
                } else {
                    self.tasks.push(KtTask::FullExpr);
                }
            }
            KtDeclTask::AfterTryDeclarationInStmt { at, cp } => {
                if !self.last_decl_matched {
                    self.p
                        .fail_try_declaration(at, *cp, declarations::modifier_keyword_run);
                    self.tasks.push(KtTask::FullExpr);
                }
            }
            KtDeclTask::DeclarationMatched => self.last_decl_matched = true,
            KtDeclTask::DeclAfterModifiers {
                m,
                consumed,
                after_context,
                declaration_only,
            } => self.step_decl_after_modifiers(m, consumed, after_context, declaration_only),
            KtDeclTask::ObjectLiteral => {
                let m = self.p.start();
                self.p.bump(); // object
                self.push_decl(KtDeclTask::ObjectLiteralAfterSuper { m });
                self.push_super_type_list();
            }
            KtDeclTask::ObjectLiteralAfterSuper { m } => {
                self.tasks.push(KtTask::CompleteExpr {
                    m,
                    kind: SyntaxKind::KT_OBJECT_LITERAL,
                });
                if self.p.at(SyntaxKind::L_BRACE) {
                    self.push_decl(KtDeclTask::ClassBody(ClassBody::default()));
                } else {
                    self.p
                        .error_diagnostic(DiagnosticKind::KUnexpectedInObjectLiteral);
                }
            }
            KtDeclTask::SuperTypeList => {
                let saved_ctx = self.p.context_error_code;
                let m = self.p.start();
                self.p.bump(); // :
                self.p
                    .context_error_code
                    .get_or_insert(DiagnosticKind::KUnexpectedInSuperTypeList);
                self.push_super_type_entry(m, saved_ctx);
            }
            KtDeclTask::SuperTypeLoop { m, saved_ctx } => {
                if self.p.eat(SyntaxKind::COMMA) {
                    self.push_super_type_entry(m, saved_ctx);
                } else {
                    m.complete(self.p, SyntaxKind::KT_SUPER_TYPE_LIST);
                    self.p.context_error_code = saved_ctx;
                }
            }
            KtDeclTask::SuperTypeEntryAfterType { del } => {
                self.push_decl(KtDeclTask::SuperTypeEntryAfterArgs { del });
                if self.p.at(SyntaxKind::L_PAREN) {
                    self.tasks.push(KtTask::ValueArgList);
                }
            }
            KtDeclTask::SuperTypeEntryAfterArgs { del } => {
                if self.p.at_ident("by") {
                    self.p.bump(); // by
                    // The `{ }` after the delegation expression is the class body,
                    // and no trailing lambda.
                    let saved_no_trailing = std::mem::replace(&mut self.p.no_trailing_lambda, true);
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
            KtDeclTask::ClassBody(body) => self.step_class_body(body),
            KtDeclTask::ClassBodyAfterTryDecl { at, cp, state } => {
                if !self.last_decl_matched {
                    self.p
                        .fail_try_declaration(at, *cp, declarations::modifier_keyword_run);
                    declarations::skip_non_declaration(
                        self.p,
                        DiagnosticKind::KUnexpectedInClassBody,
                    );
                }
                self.class_body_loop(state);
            }
            KtDeclTask::EnumEntryAfterArgs { m, state } => {
                self.push_decl(KtDeclTask::EnumEntryFinish { m, state });
                if self.p.at(SyntaxKind::L_BRACE) {
                    self.push_decl(KtDeclTask::ClassBody(ClassBody::default()));
                }
            }
            KtDeclTask::EnumEntryFinish { m, state } => self.step_enum_entry_finish(m, state),
            KtDeclTask::ClassAfterSuper {
                m,
                has_type_params,
                body,
            } => {
                types::parse_optional_type_constraints(self.p, has_type_params);
                self.push_wrapper(m, SyntaxKind::KT_CLASS_DECL);
                if self.p.at(SyntaxKind::L_BRACE) {
                    self.push_decl(KtDeclTask::ClassBody(body));
                }
            }
            KtDeclTask::ObjectAfterSuper { m, body } => {
                self.push_wrapper(m, SyntaxKind::KT_OBJECT_DECL);
                if self.p.at(SyntaxKind::L_BRACE) {
                    self.push_decl(KtDeclTask::ClassBody(body));
                }
            }
            KtDeclTask::FunAfterReturnType {
                m,
                header,
                is_inline,
                body_required,
            } => self.step_fun_after_return_type(m, header, is_inline, body_required),
            KtDeclTask::AnonFunAfterReturnType {
                m,
                header,
                allow_named,
            } => self.step_anon_fun_after_return_type(m, header, allow_named),
            KtDeclTask::FinishLocalExpressionBody => {
                self.p.eat(SyntaxKind::SEMICOLON);
            }
            KtDeclTask::LeaveBodyContext(context) => self.p.leave_body_context(&context),
            KtDeclTask::LeaveFullBodies => self.p.leave_full_bodies(),
            KtDeclTask::PropertyAfterType {
                m,
                has_type_params,
                is_const,
            } => self.step_property_after_type(m, has_type_params, is_const),
            KtDeclTask::PropertyParts { m } => self.step_property_parts(m),
            KtDeclTask::PropertyPartAfterModifiers {
                property,
                part,
                at,
                cp,
            } => {
                self.step_property_part_after_modifiers(property, part, at, *cp);
            }
            KtDeclTask::BackingFieldAfterType => {
                if self.p.eat(SyntaxKind::EQ) {
                    self.tasks.push(KtTask::RequiredExpr);
                }
            }
            KtDeclTask::AccessorAfterType => self.step_accessor_after_type(),
            KtDeclTask::SecondaryCtorAfterDelegation { m, del } => {
                del.complete(self.p, SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL);
                self.push_constructor_body(m);
            }
        }
    }

    // === Annotations and modifiers ===

    /// Parse `@`, an optional use-site target, and either one annotation or a
    /// bracketed list of them, which has no commas and holds at least one.
    fn step_annotation(&mut self, kind: AnnotationKind) {
        let Some(_depth) = vlie_runtime::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            return;
        };
        let m = self.p.start();
        self.p.bump(); // @
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::COLON {
            self.p.bump(); // target
            self.p.bump(); // :
        }
        let is_list = self.p.eat(SyntaxKind::L_BRACKET);
        let has_name = self.p.at(SyntaxKind::IDENT);
        if !has_name {
            self.p
                .error_diagnostic(DiagnosticKind::KAnnotationWithoutName);
        }
        let state = Box::new(AnnotationState {
            m,
            entry: None,
            kind,
            is_list,
            _depth,
        });
        if has_name {
            self.push_annotation_entry(state);
        } else {
            self.finish_annotation(*state);
        }
    }

    fn push_annotation_entry(&mut self, mut state: Box<AnnotationState>) {
        if state.kind != AnnotationKind::Type {
            state.entry = Some(self.p.start());
        }
        self.push_annotation_segment(state);
    }

    /// Parse a segment of an annotation's qualified name, with its type
    /// arguments.
    fn push_annotation_segment(&mut self, state: Box<AnnotationState>) {
        if state.kind == AnnotationKind::Type {
            self.p.bump(); // name
        } else {
            declarations::kt_parse_name_ref(self.p);
        }
        self.push_decl(KtDeclTask::AnnotationAfterSegment(state));
        if self.p.at(SyntaxKind::LT) {
            self.push_type(KtTypeTask::TypeArgList);
        }
    }

    fn step_annotation_after_segment(&mut self, state: Box<AnnotationState>) {
        if self.p.at(SyntaxKind::DOT) && self.p.nth(1) == SyntaxKind::IDENT {
            self.p.bump(); // .
            self.push_annotation_segment(state);
            return;
        }
        if !declarations::annotation_arguments_at(self.p, 0) {
            self.step_annotation_entry_finish(state);
            return;
        }
        // Parentheses after a bracketed list are the type's, never those after
        // a name in it.
        let type_annotation = state.kind != AnnotationKind::Declaration && !state.is_list;
        let finish =
            if type_annotation && self.p.previous_token_text_end() < self.p.current_token_start() {
                let Some((at, cp, errors)) = self.p.begin_type_annotation_arguments() else {
                    self.step_annotation_entry_finish(state);
                    return;
                };
                // An error in a body decides too, so a diet parse reads the
                // bodies in the arguments in full.
                self.p.enter_full_bodies();
                KtDeclTask::AnnotationArgumentsFinish {
                    state,
                    at,
                    cp: Box::new(cp),
                    errors,
                }
            } else {
                KtDeclTask::AnnotationEntryFinish(state)
            };
        let saved = self.p.context_error_code;
        self.p
            .context_error_code
            .get_or_insert(DiagnosticKind::KUnexpectedInAnnotationArgument);
        self.push_decl(finish);
        self.tasks.push(KtTask::RestoreCtx(saved));
        self.tasks.push(KtTask::ValueArgList);
    }

    fn step_annotation_entry_finish(&mut self, mut state: Box<AnnotationState>) {
        if let Some(entry) = state.entry.take() {
            entry.complete(self.p, SyntaxKind::KT_ANNOTATION_ENTRY);
        }
        if state.is_list {
            if self.p.at(SyntaxKind::COMMA) {
                self.p
                    .error_and_bump_diagnostic(DiagnosticKind::KExpectedRBracket);
            }
            if self.p.at(SyntaxKind::IDENT) {
                self.push_annotation_entry(state);
                return;
            }
        }
        self.finish_annotation(*state);
    }

    fn finish_annotation(&mut self, state: AnnotationState) {
        if state.is_list {
            self.p
                .kt_expect_in(SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket);
        }
        state.m.complete(self.p, SyntaxKind::KT_ANNOTATION);
    }

    /// Parse annotations and modifier keywords, and record which keywords there
    /// are. Reading them from the tokens the parser takes, rather than from a
    /// second lookahead scan, keeps them in step with every annotation form.
    fn step_modifiers_loop(&mut self, m: Marker, mut consumed: ConsumedModifiers) {
        while declarations::is_modifier_start(self.p) {
            if self.p.at(SyntaxKind::AT) {
                self.push_decl(KtDeclTask::ModifiersLoop { m, consumed });
                self.push_decl(KtDeclTask::Annotation(AnnotationKind::Declaration));
                return;
            }
            consumed.insert(self.p.current_text());
            self.p.bump();
        }
        m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
        self.last_modifiers = consumed;
    }

    // === Dispatch ===

    fn step_decl_after_modifiers(
        &mut self,
        m: Marker,
        consumed: ConsumedModifiers,
        after_context: bool,
        declaration_only: bool,
    ) {
        let modifiers = consumed.union(self.last_modifiers);
        // Context parameters can stand before the modifiers or after some of them.
        if !after_context && declarations::at_context_clause(self.p) {
            declarations::parse_context_receiver_list(self.p);
            self.push_decl(KtDeclTask::DeclAfterModifiers {
                m,
                consumed: modifiers,
                after_context: true,
                declaration_only,
            });
            self.push_decl(KtDeclTask::Modifiers);
            return;
        }
        let start: fn(&mut Self, Marker, ConsumedModifiers) = match self.p.current() {
            SyntaxKind::KT_CLASS_KW | SyntaxKind::KT_INTERFACE_KW => Self::start_class_or_interface,
            SyntaxKind::KT_FUN_KW => Self::start_fun_decl,
            SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW if declaration_only => {
                Self::start_file_or_member_property
            }
            SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW => Self::start_local_property,
            SyntaxKind::KT_OBJECT_KW => Self::start_object_decl,
            SyntaxKind::KT_TYPEALIAS_KW => |d, m, _| declarations::parse_typealias_decl(d.p, m),
            SyntaxKind::IDENT if self.p.at_ident("constructor") && self.p.in_class_body() => {
                |d, m, _| d.start_secondary_constructor(m)
            }
            SyntaxKind::IDENT if self.p.at_ident("init") => |d, m, _| d.start_init_block(m),
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET
                if statements::is_full_form_destructuring_start(self.p) =>
            {
                if declaration_only {
                    self.report_destructuring_outside_a_body();
                }
                |d, m, _| d.start_full_form_destructuring(m)
            }
            SyntaxKind::L_BRACE if declaration_only => |d, m, _| {
                d.p.error_context_diagnostic(DiagnosticKind::KUnexpectedInDeclaration);
                d.push_wrapper(m, SyntaxKind::KT_ANONYMOUS_FUN_EXPR);
                d.push_body_block_or_stub();
            },
            _ => {
                m.abandon(self.p);
                self.last_decl_matched = false;
                return;
            }
        };
        self.push_decl(KtDeclTask::DeclarationMatched);
        start(self, m, modifiers);
    }

    // === Classes and objects ===

    fn push_super_type_list(&mut self) {
        if self.p.at(SyntaxKind::COLON) {
            self.push_decl(KtDeclTask::SuperTypeList);
        }
    }

    /// Parse a supertype entry: `Base(args)`, `Interface` or `Interface by
    /// delegate`. Every entry is wrapped in a `KT_DELEGATION_SPECIFIER`.
    fn push_super_type_entry(&mut self, m: Marker, saved_ctx: Option<DiagnosticKind>) {
        self.push_decl(KtDeclTask::SuperTypeLoop { m, saved_ctx });
        let del = self.p.start();
        self.push_decl(KtDeclTask::SuperTypeEntryAfterType { del });
        self.push_type(KtTypeTask::ParseType {
            missing: Some(DiagnosticKind::KUnexpectedInSuperTypeList),
        });
    }

    fn step_class_body(&mut self, body: ClassBody) {
        let Some(_depth) = vlie_runtime::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            return;
        };
        let saved_members = self.p.member_bodies;
        self.p.member_bodies = if body.is_bodiless || saved_members == MemberBodies::Never {
            MemberBodies::Never
        } else if body.is_interface {
            MemberBodies::Optional
        } else {
            MemberBodies::Required
        };
        // A class body is its own scope: what's wrong inside it is wrong in a
        // class body, wherever the class is declared, so it never inherits the
        // code of the block or expression around it.
        let saved_ctx = self
            .p
            .context_error_code
            .replace(DiagnosticKind::KUnexpectedInClassBody);
        let m = self.p.start();
        self.p.kt_expect(SyntaxKind::L_BRACE);
        // Newlines delimit the members, also of an object literal in parentheses.
        let saved_newlines = self.p.enter_newlines_reset();
        let saved_class_body = self.p.enter_class_body();
        self.class_body_loop(Box::new(ClassBodyState {
            m,
            in_entries: body.is_enum,
            had_content: false,
            saved_ctx,
            saved_newlines,
            saved_class_body,
            saved_members,
            _depth,
        }));
    }

    /// Parse the next entry or member of a class body, or its end. An enum's
    /// entries come first and end at a `;`.
    fn class_body_loop(&mut self, mut state: Box<ClassBodyState>) {
        while !self.p.at(SyntaxKind::R_BRACE) && !self.p.at_end() {
            state.had_content = true;
            // Standalone `;` between class members is valid Kotlin.
            if self.p.eat(SyntaxKind::SEMICOLON) {
                state.in_entries = false;
                continue;
            }
            if state.in_entries {
                if declarations::at_enum_entry(self.p) {
                    self.push_enum_entry(state);
                    return;
                }
                // A malformed entry can contain tokens that begin no
                // declaration. Keep the entries after the fault in the enum
                // list until a member or the list's semicolon begins.
                if !declarations::is_modifier_start(self.p)
                    && statements::declaration_ahead(self.p).is_none()
                    && !self.p.at_ident("constructor")
                    && !self.p.at_ident("init")
                    && !self.p.at(SyntaxKind::L_BRACE)
                {
                    declarations::skip_non_declaration(
                        self.p,
                        DiagnosticKind::KUnexpectedInClassBody,
                    );
                    continue;
                }
                self.p
                    .missing_token_diagnostic(DiagnosticKind::KUnexpectedInClassBody);
                state.in_entries = false;
            }
            if let Some((at, cp)) = self.p.begin_try_declaration() {
                let cp = Box::new(cp);
                self.push_decl(KtDeclTask::ClassBodyAfterTryDecl { at, cp, state });
                self.push_decl(KtDeclTask::DeclarationOnly);
                return;
            }
            declarations::skip_non_declaration(self.p, DiagnosticKind::KUnexpectedInClassBody);
        }
        self.p.leave_class_body(state.saved_class_body);
        self.p.leave_newlines_reset(state.saved_newlines);
        self.p.kt_expect_block_close(state.had_content);
        state.m.complete(self.p, SyntaxKind::KT_CLASS_BODY);
        self.p.context_error_code = state.saved_ctx;
        self.p.member_bodies = state.saved_members;
    }

    /// Parse an enum entry with the `,` or the `;` after it:
    /// `@Ann ENTRY(args) { body },`.
    fn push_enum_entry(&mut self, state: Box<ClassBodyState>) {
        let m = self.p.start();
        declarations::parse_modifiers_while(self.p, |p| {
            p.at(SyntaxKind::KT_IN_KW)
                || (declarations::is_modifier_start(p) && !declarations::is_entry_name_at(p, 0))
        });
        declarations::kt_parse_name(self.p); // entry name
        self.push_decl(KtDeclTask::EnumEntryAfterArgs { m, state });
        if self.p.at(SyntaxKind::L_PAREN) {
            self.tasks.push(KtTask::ValueArgList);
        }
    }

    fn step_enum_entry_finish(&mut self, m: Marker, mut state: Box<ClassBodyState>) {
        let comma = self.p.eat(SyntaxKind::COMMA);
        let semicolon = !comma && self.p.eat(SyntaxKind::SEMICOLON);
        if !comma && !semicolon && !self.p.at(SyntaxKind::R_BRACE) && !self.p.at_end() {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KUnexpectedInClassBody);
        }
        m.complete(self.p, SyntaxKind::KT_ENUM_ENTRY);
        state.in_entries = !semicolon;
        self.class_body_loop(state);
    }

    /// Parse a class or an interface:
    /// `class Name<T>(params) : Super where T : A { members }`.
    fn start_class_or_interface(&mut self, m: Marker, modifiers: ConsumedModifiers) {
        let is_interface = self.p.at(SyntaxKind::KT_INTERFACE_KW);
        self.p.bump(); // class or interface
        // The enclosing context comes back, because a class nested in a class
        // body would otherwise leave that body with none.
        let saved = self
            .p
            .context_error_code
            .replace(DiagnosticKind::KExpectedClassName);
        if self.p.at(SyntaxKind::IDENT) {
            declarations::kt_parse_name(self.p);
        } else {
            self.p.kt_expect(SyntaxKind::IDENT);
        }
        self.p.context_error_code = saved;
        let has_type_params = types::parse_optional_type_params(self.p);
        if declarations::at_primary_constructor(self.p) {
            declarations::parse_primary_constructor(self.p);
        }
        self.push_decl(KtDeclTask::ClassAfterSuper {
            m,
            has_type_params,
            body: ClassBody {
                is_enum: modifiers.is_enum,
                is_interface,
                is_bodiless: modifiers.is_bodiless,
            },
        });
        self.push_super_type_list();
    }

    /// Parse an object: `object Name : Super { }` or `companion object { }`. It
    /// can have no type parameters and no constructor, which a later stage
    /// rejects.
    fn start_object_decl(&mut self, m: Marker, modifiers: ConsumedModifiers) {
        self.p.bump(); // object
        if self.p.at(SyntaxKind::IDENT) {
            declarations::kt_parse_name(self.p);
        }
        types::parse_optional_type_params(self.p);
        if declarations::at_primary_constructor(self.p) {
            declarations::parse_primary_constructor(self.p);
        }
        self.push_decl(KtDeclTask::ObjectAfterSuper {
            m,
            body: ClassBody {
                is_bodiless: modifiers.is_bodiless,
                ..ClassBody::default()
            },
        });
        self.push_super_type_list();
    }
}
