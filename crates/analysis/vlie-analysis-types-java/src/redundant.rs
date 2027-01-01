// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J29005 `AnonymousClassCouldBeLambda`: an anonymous class that only
//! implements the one method of a functional interface, which a lambda can
//! express (JLS 15.27), javac's `-XDfind=lambda` finding, off by default.
//!
//! A lambda can't stand in where the class body does more: declares a field,
//! an initializer, a nested type or another method, makes its method
//! generic, or names `this` or `super`, which a lambda reads as the
//! enclosing instance's.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

pub struct PotentialLambdaCheck;

impl SemanticCheck for PotentialLambdaCheck {
    fn name(&self) -> &'static str {
        "PotentialLambdaCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AnonymousClassCouldBeLambda]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(PotentialLambdaVisitor)
    }
}

struct PotentialLambdaVisitor;

impl SemanticVisitor for PotentialLambdaVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::NEW_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::AnonymousClassCouldBeLambda;
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::AnonymousClassCouldBeLambda);
        let Some(body) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY) else {
            return;
        };
        let mut members = body.children();
        let (Some(method), None) = (members.next(), members.next()) else {
            return;
        };
        if method.kind() != SyntaxKind::METHOD_DECL
            || method
                .children()
                .any(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
            || method
                .descendants()
                .any(|d| matches!(d.kind(), SyntaxKind::THIS_EXPR | SyntaxKind::SUPER_EXPR))
        {
            return;
        }
        // The creation's own type arguments are the constructor's, which an
        // interface has none of.
        if node
            .children()
            .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        {
            return;
        }
        let Some(type_node) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
            return;
        };
        let type_ref = vlie_item_tree::java_type_ref(&type_node);
        let Some(tid) = cx.resolve_type_ref_at(&type_node, &type_ref) else {
            return;
        };
        if !cx.type_decl(tid).kind(cx.db()).is_interface_like()
            || vlie_inference_bodies::is_functional_interface(cx.db(), cx.view(), tid) != Some(true)
        {
            return;
        }
        let name = tid
            .fqn(cx.db())
            .class_path
            .last()
            .map(|s| SmolStr::new(s.as_str()))
            .unwrap_or_default();
        out.push(Diagnostic::with_args(
            DiagnosticKind::AnonymousClassCouldBeLambda,
            body.text_range(),
            [name],
        ));
    }
}
