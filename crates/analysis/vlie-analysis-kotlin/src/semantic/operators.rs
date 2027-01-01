// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K18004, the `infix` modifier on a function that can't be called infix
//! (theme `18`). The `operator` modifier's rules need types and run in HIR
//! analysis.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::modifiers::{has_modifier, modifier_range};

/// K18004: an `infix` function that is not a member or extension taking
/// exactly one value parameter that isn't `vararg`, as kotlinc's
/// `FirInfixFunctionDeclarationChecker` reads it. A default value is allowed.
pub struct KotlinInfixModifierCheck;

impl SemanticCheck for KotlinInfixModifierCheck {
    fn name(&self) -> &'static str {
        "KotlinInfixModifierCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInapplicableInfixModifier]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinInfixModifierVisitor)
    }
}

struct KotlinInfixModifierVisitor;

impl SemanticVisitor for KotlinInfixModifierVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !has_modifier(node, "infix") {
            return;
        }
        let Some(name) = fun_name(node) else {
            return;
        };
        let Some(params) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
        else {
            return;
        };
        let mut values = params
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_PARAM);
        let single = values.next().filter(|_| values.next().is_none());
        // An extension has a `KT_RECEIVER_TYPE` child; a member's nearest
        // enclosing declaration body is a `KT_CLASS_BODY`.
        let has_receiver = node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
            || is_class_member(node);
        if has_receiver && single.is_some_and(|param| !has_modifier(&param, "vararg")) {
            return;
        }
        let Some(modifier) = modifier_range(node, "infix") else {
            return;
        };
        out.push(Diagnostic::with_args(
            DiagnosticKind::KInapplicableInfixModifier,
            modifier,
            [name],
        ));
    }
}

/// Whether the function's nearest enclosing block-like ancestor is a class body
/// (making it a member) rather than a function body / lambda (making it local) or
/// the file root (making it top-level).
fn is_class_member(fun: &SyntaxNode) -> bool {
    for anc in fun.ancestors().skip(1) {
        match anc.kind() {
            SyntaxKind::KT_CLASS_BODY => return true,
            // A function body is a bare `KT_BLOCK`; a lambda body is a
            // `KT_LAMBDA_EXPR`. Either means the function is local, not a member.
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR => return false,
            _ => {}
        }
    }
    false
}

/// The declared function name — the `IDENT` inside the `KT_NAME` child.
fn fun_name(fun: &SyntaxNode) -> Option<SmolStr> {
    fun.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())))
        })
}
