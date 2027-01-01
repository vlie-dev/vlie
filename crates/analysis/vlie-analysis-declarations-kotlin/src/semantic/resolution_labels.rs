// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin resolution — the label of a `return@label` (theme `EK06`).
//!
//! - **K06002 `KUnresolvedLabel`** — the label names nothing around the
//!   `return`: no `label@`, no enclosing function, and no call that an
//!   enclosing lambda is an argument of.
//! - **K19009 `KReturnNotAllowed`** — the label names a function that another
//!   function or a class body separates from the `return`.
//!
//! [`return_target`](vlie_parse_queries::ast::kotlin::labels::return_target) decides both. A label that names a loop or a call is
//! K19006, which the syntax analysis reports.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::kotlin::labels::{ReturnTarget, return_target, used_label};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// K06002 and K19009 — a `return@x` whose label names no function that the
/// `return` can leave.
pub struct KotlinUnresolvedLabelCheck;

impl SemanticCheck for KotlinUnresolvedLabelCheck {
    fn name(&self) -> &'static str {
        "KotlinUnresolvedLabelCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KUnresolvedLabel,
            DiagnosticKind::KReturnNotAllowed,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinUnresolvedLabelVisitor)
    }
}

struct KotlinUnresolvedLabelVisitor;

impl SemanticVisitor for KotlinUnresolvedLabelVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_JUMP_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Only labeled `return@` — break/continue labels bind to explicit loop
        // labels and are owned by K19004/K19005 in the syntax analysis.
        if !node
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_RETURN_KW)
        {
            return;
        }
        let Some(label) = node.children().find(|c| c.kind() == SyntaxKind::KT_LABEL) else {
            return;
        };
        let Some(name) = used_label(&label) else {
            return;
        };
        match return_target(node, &name) {
            ReturnTarget::Unresolved => out.push(Diagnostic::with_args(
                DiagnosticKind::KUnresolvedLabel,
                label.text_range(),
                [name],
            )),
            ReturnTarget::OuterFunction => out.push(Diagnostic::new(
                DiagnosticKind::KReturnNotAllowed,
                node.text_range(),
            )),
            ReturnTarget::Function(_) | ReturnTarget::NotAFunction => {}
        }
    }
}
