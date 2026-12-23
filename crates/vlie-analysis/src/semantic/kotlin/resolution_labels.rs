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
//! [`return_target`] decides both. A label that names a loop or a call is
//! K19006, which the syntax analysis reports.

use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;
use vlie_parser::ast::kotlin::labels::{ReturnTarget, return_target, used_label};

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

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

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;
    use crate::semantic::semantic_diagnostics;

    /// The `KUnresolvedLabel` diagnostics emitted for a Kotlin snippet, run
    /// through the full semantic stage (this check is structural, so no classpath
    /// is required).
    fn unresolved_labels(source: &str) -> Vec<Diagnostic> {
        let (mut db, sf) = TestDb::single_kotlin(source);
        db.seal_workspace();
        semantic_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KUnresolvedLabel)
            .cloned()
            .collect()
    }

    #[test]
    fn unresolved_return_label_flagged() {
        assert_eq!(
            unresolved_labels("fun f() { run { return@missing } }").len(),
            1
        );
    }

    #[test]
    fn implicit_lambda_label_resolves() {
        assert!(unresolved_labels("fun f() { run { return@run } }").is_empty());
    }

    #[test]
    fn dotted_receiver_implicit_label_resolves() {
        assert!(
            unresolved_labels("fun f(xs: List<Int>) { xs.forEach { return@forEach } }").is_empty()
        );
    }

    #[test]
    fn explicit_label_resolves() {
        assert!(unresolved_labels("fun f() { outer@ run { return@outer } }").is_empty());
    }

    #[test]
    fn labeled_lambda_suppresses_implicit_label() {
        // `foo@{ }` suppresses the implicit `run` label, so `return@run` no longer
        // resolves and is flagged.
        assert_eq!(
            unresolved_labels("fun f() { run foo@{ return@run } }").len(),
            1
        );
    }

    #[test]
    fn break_label_is_not_our_concern() {
        assert!(unresolved_labels("fun f() { while (true) { break@missing } }").is_empty());
    }
}
