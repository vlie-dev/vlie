// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin resolution — label references (theme `EK06`).
//!
//! The break/continue label checks that bind only to an explicit loop `label@`
//! are structural and ship from the syntax analysis ([`K19004`]/[`K19005`],
//! theme 19). The resolution-layer view here owns the `return@` case, whose label
//! may resolve to an **implicit** lambda label — the simple name of the call the
//! lambda is passed to (`list.forEach { return@forEach }`). Resolving that needs a
//! label symbol table gathered from the enclosing lambdas, which this module
//! builds structurally.
//!
//! - **K06002 `KUnresolvedLabel`** — a `return@x` whose label `x` names no
//!   enclosing labeled construct and no enclosing lambda's implicit label.
//!
//! Soundness: the check flags only when it can enumerate *every* enclosing
//! label with certainty. A lambda whose enclosing call has a non-simple callee
//! has an implicit label we cannot name; when any such lambda is in scope the
//! reference is left unflagged (SKIP), so a real binding is never called
//! unresolved.
//!
//! [`K19004`]: https://docs — see `project/specs/SPC-1700-kotlin-control-flow-jump-diagnostics.md`

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// A function-like frame a `return@` cannot cross: no label defined beyond it is
/// a legal target of a return inside it.
fn is_function_boundary(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_GETTER
            | SyntaxKind::KT_SETTER
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            | SyntaxKind::KT_INIT_BLOCK
    )
}

/// The `IDENT` text of a `KT_NAME` / `KT_NAME_REF` node, unwrapping the wrapper.
fn wrapper_ident(node: &SyntaxNode) -> Option<SmolStr> {
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// The label name and its range from a `KT_LABEL` use site (`@foo`). The name
/// lives in a `KT_NAME_REF` wrapper or as a direct `IDENT` token.
fn label_use(label: &SyntaxNode) -> Option<(SmolStr, rowan::TextRange)> {
    let name = label
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        .and_then(|n| wrapper_ident(&n))
        .or_else(|| {
            label
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(t.text()))
        })?;
    Some((name, label.text_range()))
}

/// The label name defined by a `KT_LABELED_EXPR` (`foo@ …`). The name lives in a
/// `KT_NAME` wrapper or as a direct `IDENT` token.
fn label_definition(labeled: &SyntaxNode) -> Option<SmolStr> {
    labeled
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| wrapper_ident(&n))
        .or_else(|| {
            labeled
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(t.text()))
        })
}

/// The simple callee name of a call expression: the name of a bare
/// `KT_NAME_EXPR` callee (`foo { }`) or the selector of a `KT_DOT_EXPR` callee
/// (`x.foo { }`). `None` when the callee is any other (non-simple) expression —
/// its implicit label cannot be named.
fn call_callee_simple_name(call: &SyntaxNode) -> Option<SmolStr> {
    let callee = call.children().next()?;
    match callee.kind() {
        SyntaxKind::KT_NAME_EXPR => callee
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
            .and_then(|n| wrapper_ident(&n)),
        SyntaxKind::KT_DOT_EXPR => callee
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
            .last()
            .and_then(|n| wrapper_ident(&n)),
        _ => None,
    }
}

/// The implicit label of a lambda: the simple name of the call it is passed to,
/// either as a trailing lambda (a direct `KT_CALL_EXPR` child) or as a value
/// argument (`foo({ })`).
///
/// Returns `Ok(Some(name))` when the label is known, `Ok(None)` when the lambda
/// carries no implicit label (it is not a call argument — e.g. `val f = { }`),
/// and `Err(())` when the lambda *is* a call argument but the callee is not a
/// simple name, so its implicit label is indeterminate.
fn lambda_implicit_label(lambda: &SyntaxNode) -> Result<Option<SmolStr>, ()> {
    let Some(parent) = lambda.parent() else {
        return Ok(None);
    };
    let call = match parent.kind() {
        // Trailing lambda: `foo(a) { }` — the lambda is a direct call child.
        SyntaxKind::KT_CALL_EXPR => parent,
        // Value-argument lambda: `foo({ })` — wrapped in an arg/arg-list.
        SyntaxKind::KT_VALUE_ARG => {
            let Some(call) = parent
                .parent()
                .filter(|p| p.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
                .and_then(|list| list.parent())
                .filter(|c| c.kind() == SyntaxKind::KT_CALL_EXPR)
            else {
                return Ok(None);
            };
            call
        }
        _ => return Ok(None),
    };
    match call_callee_simple_name(&call) {
        Some(name) => Ok(Some(name)),
        None => Err(()),
    }
}

/// K06002 — a `return@x` whose label resolves to nothing in scope.
pub struct KotlinUnresolvedLabelCheck;

impl SemanticCheck for KotlinUnresolvedLabelCheck {
    fn name(&self) -> &'static str {
        "KotlinUnresolvedLabelCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KUnresolvedLabel]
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
        let Some((name, range)) = label_use(&label) else {
            return;
        };

        // Gather every label in scope up to the enclosing function boundary. A
        // single indeterminate implicit label forces a SKIP (sound under-report).
        for anc in node.ancestors() {
            if is_function_boundary(anc.kind()) {
                break;
            }
            match anc.kind() {
                SyntaxKind::KT_LABELED_EXPR => {
                    if label_definition(&anc).is_some_and(|n| n == name) {
                        return; // resolves to an explicit label@
                    }
                }
                SyntaxKind::KT_LAMBDA_EXPR => {
                    // An explicitly labeled lambda (`foo@{ }`) suppresses its
                    // implicit label; the explicit `KT_LABELED_EXPR` parent is
                    // handled by the arm above.
                    if anc
                        .parent()
                        .is_some_and(|p| p.kind() == SyntaxKind::KT_LABELED_EXPR)
                    {
                        continue;
                    }
                    match lambda_implicit_label(&anc) {
                        Ok(Some(implicit)) if implicit == name => return, // resolves
                        Ok(_) => {}
                        Err(()) => return, // indeterminate — cannot be certain
                    }
                }
                _ => {}
            }
        }

        out.push(Diagnostic::with_args(
            DiagnosticKind::KUnresolvedLabel,
            range,
            [name],
        ));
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
