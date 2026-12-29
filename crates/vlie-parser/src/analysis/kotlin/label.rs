// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K19008 — KDuplicateLabel (warning: Kotlin only warns on nested same-named labels)
//! K19004 — KUndefinedLabel / K19005 — KNotALoopLabel (for `break@`/`continue@`,
//!          which bind only to explicit loop labels)
//! K19006 — KNotAFunctionLabel (for `return@` to a label that no function has)
//!
//! Label structure in the Kotlin CST:
//!
//! - **Definition site**: `loop@ while(true) {}` → `KT_LABELED_EXPR` node with:
//!   - direct `IDENT` token child (label name, e.g. "loop")
//!   - direct `AT` token child
//!   - inner statement/expression child
//!
//! - **Use site**: `break@loop` / `continue@loop` / `return@loop` → `KT_JUMP_EXPR` node with:
//!   - keyword token child (`KT_BREAK_KW` / `KT_CONTINUE_KW` / `KT_RETURN_KW`)
//!   - `KT_LABEL` node child:
//!     - `AT` token
//!     - `IDENT` token (label name)
//!
//! Scope for these checks: the enclosing `KT_FUN_DECL` or `KT_ANONYMOUS_FUN_EXPR`.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::ast::kotlin::labels::{ReturnTarget, defined_label, return_target, used_label};
use crate::parser::SyntaxNode;

/// The name a `KT_LABEL` uses, and the label's range with its `@`.
fn label_use(label: &SyntaxNode) -> Option<(SmolStr, rowan::TextRange)> {
    Some((used_label(label)?, label.text_range()))
}

/// The label a `KT_LABELED_EXPR` defines, and the range of its name.
fn label_definition(node: &SyntaxNode) -> Option<(SmolStr, rowan::TextRange)> {
    let range = node.first_child_or_token()?.text_range();
    Some((defined_label(node)?, range))
}

/// Is this node a scope boundary that labels cannot cross?
fn is_scope_boundary(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_ANONYMOUS_FUN_EXPR | SyntaxKind::KT_LAMBDA_EXPR
    )
}

/// Is this node a function-level entry point for DuplicateLabel scanning?
fn is_function_scope(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
    )
}

fn labeled_body_is_lambda(node: &SyntaxNode) -> bool {
    node.children()
        .any(|c| c.kind() == SyntaxKind::KT_LAMBDA_EXPR)
}

/// Walk the function's label scopes without recursion. Each live label
/// is counted until its enclosing labeled expression is left.
fn walk_label_scopes(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut active: FxHashMap<SmolStr, usize> = FxHashMap::default();
    let mut labels: Vec<(SyntaxNode, SmolStr)> = Vec::new();
    let mut walk = node.preorder();
    // The function itself is the starting scope, not a nested boundary.
    let _ = walk.next();
    while let Some(event) = walk.next() {
        match event {
            rowan::WalkEvent::Enter(child) => {
                if is_scope_boundary(child.kind()) {
                    walk.skip_subtree();
                    continue;
                }
                if child.kind() != SyntaxKind::KT_LABELED_EXPR {
                    continue;
                }
                let Some((name, range)) = label_definition(&child) else {
                    continue;
                };
                if labeled_body_is_lambda(&child) {
                    walk.skip_subtree();
                    continue;
                }
                let count = active.entry(name.clone()).or_default();
                if *count > 0 {
                    out.push(Diagnostic::new(DiagnosticKind::KDuplicateLabel, range));
                }
                *count += 1;
                labels.push((child, name));
            }
            rowan::WalkEvent::Leave(child) => {
                if labels.last().is_some_and(|(label, _)| *label == child)
                    && let Some((_, name)) = labels.pop()
                    && let Some(count) = active.get_mut(&name)
                {
                    *count -= 1;
                    if *count == 0 {
                        active.remove(&name);
                    }
                }
            }
        }
    }
}

/// Kotlin only warns on duplicate labels (`DUPLICATE_LABEL`) — see `K19008`'s
/// `Severity::Warning` default in `vlie_common::DiagnosticKind::default_severity`.
pub(super) struct DuplicateLabel;

impl SyntaxCheck for DuplicateLabel {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDuplicateLabel]
    }

    fn name(&self) -> &'static str {
        "KDuplicateLabel"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if !is_function_scope(node.kind()) {
            return;
        }
        vlie_common::counters::record_check(DiagnosticKind::KDuplicateLabel);
        walk_label_scopes(node, out);
    }
}

/// Is this labeled-expression's target a loop (`for` / `while` / `do-while`)?
fn labeled_construct_is_loop(labeled: &SyntaxNode) -> bool {
    labeled.children().any(|c| {
        matches!(
            c.kind(),
            SyntaxKind::KT_FOR_STMT | SyntaxKind::KT_WHILE_STMT | SyntaxKind::KT_DO_WHILE_STMT
        )
    })
}

/// K19004 `UndefinedLabel` / K19005 `NotALoopLabel` for `break@` / `continue@`.
///
/// Restricted to `break`/`continue`, whose labels can only bind to an enclosing
/// **loop** — an explicit `label@` on a loop. Unlike `return@`, they never use an
/// *implicit* lambda label (`return@forEach`), so a `break@x` whose name has no
/// enclosing `label@` definition is genuinely undefined (K19004), and one that
/// binds to a non-loop labeled construct is a not-a-loop target (K19005). Both are
/// decided by a structural walk of the jump's ancestors up to the enclosing
/// function boundary — no symbol table. `return@` and label ambiguity are left for
/// the resolution layer (issue #232).
pub(super) struct LoopLabelTarget;

impl SyntaxCheck for LoopLabelTarget {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KUndefinedLabel,
            DiagnosticKind::KNotALoopLabel,
        ]
    }

    fn name(&self) -> &'static str {
        "KLoopLabelTarget"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_JUMP_EXPR {
            return;
        }
        let is_break_or_continue = node.children_with_tokens().any(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_BREAK_KW | SyntaxKind::KT_CONTINUE_KW
            )
        });
        if !is_break_or_continue {
            return;
        }
        let Some(label) = node.children().find(|c| c.kind() == SyntaxKind::KT_LABEL) else {
            return; // unlabeled break/continue — handled by BreakOutsideLoop
        };
        let Some((name, range)) = label_use(&label) else {
            return;
        };

        // Nearest enclosing `label@` of this name, up to the function boundary.
        let mut target = None;
        for anc in node.ancestors() {
            if is_function_scope(anc.kind()) {
                break;
            }
            if anc.kind() == SyntaxKind::KT_LABELED_EXPR
                && let Some((def_name, _)) = label_definition(&anc)
                && def_name == name
            {
                target = Some(anc);
                break;
            }
        }

        match target {
            None => out.push(Diagnostic::new(DiagnosticKind::KUndefinedLabel, range)),
            Some(labeled) if !labeled_construct_is_loop(&labeled) => {
                out.push(Diagnostic::new(DiagnosticKind::KNotALoopLabel, range));
            }
            Some(_) => {}
        }
    }
}

/// K19006 `NotAFunctionLabel` for `return@`.
///
/// A `return@X` leaves a function, so its label must name one: a loop or a
/// call that carries `X@` is no target. A label that names nothing at all is
/// K06002, which the resolution checks report.
pub(super) struct ReturnLabelTarget;

impl SyntaxCheck for ReturnLabelTarget {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNotAFunctionLabel]
    }

    fn name(&self) -> &'static str {
        "KReturnLabelTarget"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_JUMP_EXPR {
            return;
        }
        let is_return = node
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_RETURN_KW);
        if !is_return {
            return;
        }
        let Some(label) = node.children().find(|c| c.kind() == SyntaxKind::KT_LABEL) else {
            return; // unlabeled return — handled by ReturnOutsideFunction / flow analysis
        };
        let Some((name, range)) = label_use(&label) else {
            return;
        };

        if return_target(node, &name) == ReturnTarget::NotAFunction {
            out.push(Diagnostic::new(DiagnosticKind::KNotAFunctionLabel, range));
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;

    fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        use crate::parser::AstNode;
        let parse = crate::parser::parse_kotlin(source, crate::parser::ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = crate::analysis::ParentMap::build(&root);
        crate::analysis::run_checks(
            &root,
            &parent_map,
            vlie_common::FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            vlie_common::TargetVersions::default(),
        )
    }

    #[test]
    fn duplicate_label_walk_keeps_generated_sibling_scopes_independent() {
        let source = format!(
            "fun f() {{ {} }}",
            "loop@ while (true) { loop@ while (true) {} };".repeat(256)
        );
        let diagnostics = check_kotlin(&source, DuplicateLabel);
        assert_eq!(diagnostics.len(), 256);
        assert!(
            diagnostics
                .iter()
                .all(|d| d.kind == DiagnosticKind::KDuplicateLabel)
        );
    }

    #[test]
    fn duplicate_label_detected() {
        // Nested same-named label is a genuine duplicate.
        let diags = check_kotlin(
            "fun f() { loop@ while(true) { loop@ for(x in xs) {} } }",
            DuplicateLabel,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KDuplicateLabel);
    }

    #[test]
    fn sequential_same_label_ok() {
        // Regression: K19008 false positive — sequential labeled statements with the
        // same name are valid Kotlin; a label is only live inside its labeled statement.
        let diags = check_kotlin(
            "fun f() { loop@ while(true) {}; loop@ for(x in xs) {} }",
            DuplicateLabel,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn sequential_lambda_same_label_ok() {
        // Regression: K19008 false positive — two lambdas passed to `run` with the
        // same explicit label are valid (e.g. `run f@{ return@f "OK" }` twice).
        let diags = check_kotlin(
            "fun f() { val x = f@{ 1 }; val y = f@{ 2 } }",
            DuplicateLabel,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn unique_labels_ok() {
        let diags = check_kotlin(
            "fun f() { outer@ while(true) { inner@ for(x in xs) {} } }",
            DuplicateLabel,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn duplicate_label_ignores_nested_function_scope() {
        let diags = check_kotlin(
            "fun f() { fun g() { loop@ while(true) {} }; loop@ while(true) {} }",
            DuplicateLabel,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn duplicate_label_ignores_nested_lambda_scope() {
        // Regression: K19008 false positive — lambda is a scope boundary; a label
        // defined inside a lambda does not conflict with one of the same name outside.
        let diags = check_kotlin(
            "fun f() { loop@ while(true) { val x = loop@{ 1 } } }",
            DuplicateLabel,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn undefined_label_detected() {
        let diags = check_kotlin("fun f() { while(true) { break@missing } }", LoopLabelTarget);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KUndefinedLabel);
    }

    #[test]
    fn defined_loop_label_ok() {
        let diags = check_kotlin(
            "fun f() { loop@ while(true) { break@loop } }",
            LoopLabelTarget,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn not_a_loop_label_detected() {
        // `block` labels a `run { }` call, not a loop.
        let diags = check_kotlin(
            "fun f() { block@ run { for (i in 1..3) break@block } }",
            LoopLabelTarget,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KNotALoopLabel);
    }

    #[test]
    fn undefined_label_ignores_nested_function_definition() {
        let diags = check_kotlin(
            "fun f() { fun g() { target@ while(true) {} }; while(true) { break@target } }",
            LoopLabelTarget,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KUndefinedLabel);
    }

    #[test]
    fn return_label_is_not_flagged() {
        // `return@` may use an implicit lambda label; excluded from this check.
        let diags = check_kotlin(
            "fun f() { listOf(1).forEach { return@forEach } }",
            LoopLabelTarget,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn return_at_loop_label_detected() {
        // `loop` labels a `while`, which can never be a `return` target.
        let diags = check_kotlin(
            "fun f() { loop@ while(true) { return@loop } }",
            ReturnLabelTarget,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KNotAFunctionLabel);
    }

    #[test]
    fn return_at_for_loop_label_detected() {
        let diags = check_kotlin(
            "fun f() { loop@ for (i in 1..3) { return@loop } }",
            ReturnLabelTarget,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KNotAFunctionLabel);
    }

    #[test]
    fn return_at_loop_label_across_lambda_detected() {
        // The `return@loop` binds to the enclosing loop label even across a lambda
        // boundary — a lambda is not a function-scope boundary for `return@`.
        let diags = check_kotlin(
            "fun f() { loop@ for (i in 1..3) { run { return@loop } } }",
            ReturnLabelTarget,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KNotAFunctionLabel);
    }

    #[test]
    fn return_at_lambda_label_ok() {
        // `outer` labels a lambda, a legal non-local-return target.
        let diags = check_kotlin("fun f() { run outer@{ return@outer } }", ReturnLabelTarget);
        assert!(diags.is_empty());
    }

    #[test]
    fn implicit_return_label_ok() {
        // `return@forEach` uses an implicit lambda label with no explicit `label@`
        // binding; excluded from the sound structural subset.
        let diags = check_kotlin(
            "fun f() { listOf(1).forEach { return@forEach } }",
            ReturnLabelTarget,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn break_at_loop_label_not_flagged_by_return_check() {
        // A labeled `break` is `LoopLabelTarget`'s concern, not this check's.
        let diags = check_kotlin(
            "fun f() { loop@ while(true) { break@loop } }",
            ReturnLabelTarget,
        );
        assert!(diags.is_empty());
    }
}
