// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Function, property, destructuring, constructor, and `init`-block parsing
//! steps for [`KtDriver`].

use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use super::decl::KtDeclTask;
use super::{KtDriver, KtTask};
use crate::declarations::{self, ConsumedModifiers, FunHeader, PropertyPart};
use crate::statements::{self, EntryKeyword};
use crate::types;
use vlie_syntax::parser::core::{Checkpoint, MemberBodies, Parser, SpeculationAt as At};
use vlie_syntax::parser::marker::Marker;

impl KtDriver<'_, '_> {
    // === Functions ===

    /// Parse a function: `fun <T> Type.name(params): RetType { body }`. One
    /// without a name becomes a `KT_ANONYMOUS_FUN_EXPR`, as in kotlinc's tree.
    pub(super) fn start_fun_decl(&mut self, m: Marker, modifiers: ConsumedModifiers) {
        // The enclosing body or expression sets the depth of nested
        // declarations. A top-level function starts a fresh body budget.
        if self.p.in_local_body || vlie_runtime::depth::current() > 0 {
            let Some(depth) = vlie_runtime::depth::enter() else {
                self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
                m.complete(self.p, SyntaxKind::KT_FUN_DECL);
                return;
            };
            self.tasks.push(KtTask::DropDepth(depth));
        }
        let body_required = !modifiers.is_abstract
            && !modifiers.is_bodiless
            && (self.p.in_local_body || self.p.member_bodies == MemberBodies::Required);
        self.p.bump(); // fun
        let header = declarations::parse_fun_header(self.p);
        self.push_decl(KtDeclTask::FunAfterReturnType {
            m,
            header,
            is_inline: modifiers.is_inline,
            body_required,
        });
        self.push_type_clause();
    }

    pub(super) fn step_fun_after_return_type(
        &mut self,
        m: Marker,
        header: FunHeader,
        is_inline: bool,
        body_required: bool,
    ) {
        declarations::parse_fun_clauses(self.p, header.has_type_params);
        let kind = if header.has_name {
            SyntaxKind::KT_FUN_DECL
        } else {
            SyntaxKind::KT_ANONYMOUS_FUN_EXPR
        };
        self.push_wrapper(m, kind);
        if !matches!(self.p.current(), SyntaxKind::L_BRACE | SyntaxKind::EQ) {
            // Anonymous functions like `fun T.()` used as type values are valid
            // without a body. HIR lowering reads the `ERROR` node as a body that
            // is missing.
            if body_required && header.has_name {
                let em = self.p.start();
                self.p
                    .error_diagnostic(DiagnosticKind::KConcreteFunctionWithoutBody);
                em.complete(self.p, SyntaxKind::ERROR);
            }
            return;
        }
        // The body of an `inline` function is needed at its call sites, so it
        // stays in full, with every declaration in it, even in a diet parse.
        if is_inline {
            self.p.enter_full_bodies();
            self.push_decl(KtDeclTask::LeaveFullBodies);
        }
        if self.p.at(SyntaxKind::L_BRACE) {
            self.push_body_block_or_stub();
        } else if self.p.is_diet() {
            crate::diet::diet_skip_expression_body(self.p, super::run_parse_function_expression);
        } else {
            if header.has_name && self.p.in_local_body {
                self.push_decl(KtDeclTask::FinishLocalExpressionBody);
            }
            self.push_expression_body();
        }
    }

    /// Parse the `= expr` body of a function.
    fn push_expression_body(&mut self) {
        self.p.bump(); // =
        let task = function_expression(self.p);
        self.tasks.push(task);
    }

    /// Parse a `fun` in the place of an expression, after the keyword.
    pub(super) fn push_anon_fun(&mut self, m: Marker, allow_named: bool) {
        let header = declarations::parse_fun_header(self.p);
        self.push_decl(KtDeclTask::AnonFunAfterReturnType {
            m,
            header,
            allow_named,
        });
        self.push_type_clause();
    }

    pub(super) fn step_anon_fun_after_return_type(
        &mut self,
        m: Marker,
        header: FunHeader,
        allow_named: bool,
    ) {
        declarations::parse_fun_clauses(self.p, header.has_type_params);
        let kind = if allow_named && header.has_name {
            SyntaxKind::KT_FUN_DECL
        } else {
            SyntaxKind::KT_ANONYMOUS_FUN_EXPR
        };
        self.tasks.push(KtTask::CompleteExpr { m, kind });
        if self.p.at(SyntaxKind::L_BRACE) {
            self.push_body_block();
        } else if self.p.eat(SyntaxKind::EQ) {
            self.tasks.push(KtTask::RequiredExpr);
        }
    }

    // === Properties ===

    /// Report the pattern at the current token: only a local variable can be
    /// destructured.
    pub(super) fn report_destructuring_outside_a_body(&mut self) {
        self.p
            .error_context_diagnostic(DiagnosticKind::KUnexpectedInDeclaration);
    }

    /// Parse a property of a file or a class.
    pub(super) fn start_file_or_member_property(
        &mut self,
        m: Marker,
        modifiers: ConsumedModifiers,
    ) {
        self.start_property_decl(m, modifiers, false);
    }

    /// Parse a property in a body: a local variable.
    pub(super) fn start_local_property(&mut self, m: Marker, modifiers: ConsumedModifiers) {
        self.start_property_decl(m, modifiers, true);
    }

    /// Parse a property: `val name: Type = expr` or `var name by delegate`.
    ///
    /// In diet mode the initializer is skipped into an `EXPRESSION_BODY_STUB`
    /// unless the property is `const`: a declaration extracted from the diet tree
    /// reads only explicit types, so an initializer carries nothing it needs.
    fn start_property_decl(&mut self, m: Marker, modifiers: ConsumedModifiers, is_local: bool) {
        let Some(depth) = vlie_runtime::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            m.complete(self.p, SyntaxKind::KT_PROPERTY_DECL);
            return;
        };
        self.tasks.push(KtTask::DropDepth(depth));
        self.p.bump(); // val or var
        let has_type_params = types::parse_optional_type_params(self.p);
        // `val (x, y) = expr` destructures, and `val (Type & Any).prop` has a
        // parenthesized receiver.
        if self.p.at(SyntaxKind::L_BRACKET)
            || (self.p.at(SyntaxKind::L_PAREN) && !declarations::looks_like_paren_receiver(self.p))
        {
            if !is_local {
                self.report_destructuring_outside_a_body();
            }
            statements::parse_destructuring_decl(self.p, EntryKeyword::None);
        } else {
            declarations::parse_property_name_and_receiver(self.p);
        }
        self.push_decl(KtDeclTask::PropertyAfterType {
            m,
            has_type_params,
            is_const: modifiers.is_const,
        });
        self.push_type_clause();
    }

    pub(super) fn step_property_after_type(
        &mut self,
        m: Marker,
        has_type_params: bool,
        is_const: bool,
    ) {
        types::parse_optional_type_constraints(self.p, has_type_params);
        self.push_decl(KtDeclTask::PropertyParts { m });
        if self.p.at(SyntaxKind::EQ) && self.p.is_diet() && !is_const {
            crate::diet::diet_skip_expression_body(self.p, |p| {
                super::run_parse_required_expr(p);
            });
        } else if self.p.eat(SyntaxKind::EQ) {
            self.tasks.push(KtTask::RequiredExpr);
        } else if self.p.at_ident("by") {
            if self.p.is_diet() {
                declarations::parse_property_delegate(self.p);
            } else {
                let delegate = self.p.start();
                self.p.bump(); // by
                self.push_wrapper(delegate, SyntaxKind::KT_PROPERTY_DELEGATE);
                self.tasks.push(KtTask::RequiredExpr);
            }
        }
    }

    pub(super) fn step_property_parts(&mut self, m: Marker) {
        // Only top-level and member properties can have accessors.
        if self.p.in_local_body {
            m.complete(self.p, SyntaxKind::KT_PROPERTY_DECL);
            return;
        }
        // `val x: Int = 1; private set`
        let separated = usize::from(self.p.at(SyntaxKind::SEMICOLON));
        if let Some(part) = declarations::property_part_head_at(self.p, separated) {
            self.p.eat(SyntaxKind::SEMICOLON);
            let part_marker = self.p.start();
            self.start_property_part(m, part_marker, part);
            return;
        }
        if declarations::property_part_at(self.p, separated).is_some()
            && let Some((at, cp)) = self.p.begin_try_property_part()
        {
            if separated == 1 {
                self.p.bump(); // ;
            }
            let part = self.p.start();
            self.push_decl(KtDeclTask::PropertyPartAfterModifiers {
                property: m,
                part,
                at,
                cp: Box::new(cp),
            });
            self.push_decl(KtDeclTask::Modifiers);
            return;
        }
        self.finish_property_parts(m);
    }

    fn finish_property_parts(&mut self, m: Marker) {
        // `val a = 1 val b = 2`: a declaration after a member or top-level
        // property needs a line of its own or a `;`. A diet parse skips what
        // the initializer holds, so only the full parse reports it.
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

    pub(super) fn step_property_part_after_modifiers(
        &mut self,
        property: Marker,
        m: Marker,
        at: At,
        cp: Checkpoint,
    ) {
        // The lookahead and recovering annotation parser may read different
        // amounts of malformed input. The actual head commits the property
        // part; otherwise leave the modifiers to the following declaration
        // or its recovery.
        let Some(part) = declarations::property_part_head_at(self.p, 0) else {
            m.abandon(self.p);
            self.p.fail_try_property_part(at, cp);
            self.finish_property_parts(property);
            return;
        };
        self.start_property_part(property, m, part);
    }

    fn start_property_part(&mut self, property: Marker, m: Marker, part: PropertyPart) {
        self.push_decl(KtDeclTask::PropertyParts { m: property });
        self.p.bump(); // get, set or field
        let kind = match part {
            PropertyPart::Getter => SyntaxKind::KT_GETTER,
            PropertyPart::Setter => SyntaxKind::KT_SETTER,
            PropertyPart::BackingField => {
                self.push_wrapper(m, SyntaxKind::KT_BACKING_FIELD);
                self.push_decl(KtDeclTask::BackingFieldAfterType);
                self.push_type_clause();
                return;
            }
        };
        self.tasks
            .push(KtTask::RestoreCtx(self.p.context_error_code));
        self.push_wrapper(m, kind);
        self.p
            .context_error_code
            .get_or_insert(DiagnosticKind::KExpectedRParen);
        if self.p.at(SyntaxKind::L_PAREN) {
            declarations::parse_accessor_params(self.p, part);
        }
        self.push_decl(KtDeclTask::AccessorAfterType);
        // A setter's return type is always wrong, which a later stage reports.
        self.push_type_clause();
    }

    pub(super) fn step_accessor_after_type(&mut self) {
        declarations::parse_contract_clause(self.p);
        if self.p.at(SyntaxKind::L_BRACE) {
            self.push_body_block_or_stub();
        } else if self.p.at(SyntaxKind::EQ) && self.p.is_diet() {
            crate::diet::diet_skip_expression_body(self.p, |p| {
                super::run_parse_required_expr(p);
            });
        } else if self.p.eat(SyntaxKind::EQ) {
            self.tasks.push(KtTask::RequiredExpr);
        }
    }

    /// Parse a full-form name-based destructuring declaration:
    /// `(val local = selected, var other: Type) = source`.
    pub(super) fn start_full_form_destructuring(&mut self, m: Marker) {
        statements::parse_destructuring_decl(self.p, EntryKeyword::ValOrVar);
        self.push_wrapper(m, SyntaxKind::KT_PROPERTY_DECL);
        if self
            .p
            .kt_expect_in(SyntaxKind::EQ, DiagnosticKind::KExpectedEq)
        {
            self.tasks.push(KtTask::RequiredExpr);
        } else {
            let saved = self
                .p
                .context_error_code
                .replace(DiagnosticKind::KUnexpectedInExpression);
            self.tasks.push(KtTask::RestoreCtx(saved));
            self.tasks.push(KtTask::FullExpr);
        }
    }

    // === Constructors and `init` ===

    /// Parse a secondary constructor:
    /// `constructor(params) : this(args) { }` or `... : super(args) { }`.
    pub(super) fn start_secondary_constructor(&mut self, m: Marker) {
        self.p.bump(); // constructor
        if self.p.at(SyntaxKind::L_PAREN) {
            declarations::parse_fun_param_list(self.p);
        } else {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
        }
        if !self.p.eat(SyntaxKind::COLON) {
            self.push_constructor_body(m);
            return;
        }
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
    }

    pub(super) fn push_constructor_body(&mut self, m: Marker) {
        self.push_wrapper(m, SyntaxKind::KT_SECONDARY_CONSTRUCTOR);
        if self.p.at(SyntaxKind::L_BRACE) {
            self.push_body_block_or_stub();
        }
    }

    pub(super) fn start_init_block(&mut self, m: Marker) {
        self.p.bump(); // init
        self.push_wrapper(m, SyntaxKind::KT_INIT_BLOCK);
        if self.p.at(SyntaxKind::L_BRACE) {
            self.push_body_block_or_stub();
        } else {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
        }
    }
}

/// The task that parses what follows the `=` of a function.
///
/// `= @Anno class Foo {}`: kotlinc keeps the declaration in the body and
/// reports that an expression has to stand there.
pub(super) fn function_expression(p: &mut Parser) -> KtTask {
    if declarations::is_expression_body_declaration(p) {
        p.error_diagnostic(DiagnosticKind::KExpressionBodyIsDeclaration);
        KtTask::Decl(Box::new(KtDeclTask::Declaration))
    } else {
        KtTask::RequiredExpr
    }
}
