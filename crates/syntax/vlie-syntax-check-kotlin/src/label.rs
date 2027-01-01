// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K19008 — KDuplicateLabel (warning: Kotlin only warns on nested same-named labels)
//! K19001 / K19002 / K19004 / K19005 / K19010 / K19011 — the loop that a
//!          `break` or `continue` binds to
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
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_ast_kotlin::labels::{ReturnTarget, defined_label, return_target, used_label};
use vlie_syntax::parser::SyntaxNode;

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
/// `Severity::Warning` default in `vlie_diagnostics::DiagnosticKind::default_severity`.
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
        vlie_runtime::counters::record_check(DiagnosticKind::KDuplicateLabel);
        walk_label_scopes(node, out);
    }
}

/// The loop statement `kind` names.
fn is_loop(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_FOR_STMT | SyntaxKind::KT_WHILE_STMT | SyntaxKind::KT_DO_WHILE_STMT
    )
}

/// Whether a `break` or `continue` in `child` can target the loop `parent`:
/// its body, or the condition of a `do`-`while`. The condition of a `while`
/// and the range of a `for` are outside their loop.
fn in_loop(parent: &SyntaxNode, child: &SyntaxNode) -> bool {
    if parent.kind() == SyntaxKind::KT_DO_WHILE_STMT {
        return true;
    }
    parent
        .children_with_tokens()
        .find(|c| c.kind() == SyntaxKind::R_PAREN)
        .is_none_or(|paren| child.text_range().start() >= paren.text_range().end())
}

/// Whether no jump in a node of this kind reaches a loop around it.
fn is_jump_boundary(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_GETTER
            | SyntaxKind::KT_SETTER
            | SyntaxKind::KT_CLASS_BODY
    )
}

/// Whether `name@` is written on the statement `node`, annotations aside.
fn has_label(node: &SyntaxNode, name: &str) -> bool {
    node.ancestors()
        .skip(1)
        .take_while(|n| {
            matches!(
                n.kind(),
                SyntaxKind::KT_LABELED_EXPR | SyntaxKind::KT_ANNOTATED_EXPR
            )
        })
        .any(|n| label_definition(&n).is_some_and(|(label, _)| label == name))
}

/// The loop a `break` or `continue` binds to, over every loop around it: a
/// function or a class between them doesn't hide the loop, it forbids the
/// jump. A lambda forbids it only when its callee doesn't inline it, which
/// the flow analysis decides.
enum LoopTarget {
    /// The loop, and whether a function or a class is between.
    Loop { crosses_boundary: bool },
    /// Loops are around the jump, and none has its label.
    NoneLabeled,
    /// No loop is around the jump.
    OutsideLoop,
}

fn loop_target(jump: &SyntaxNode, name: Option<&str>) -> LoopTarget {
    let mut crosses_boundary = false;
    let mut in_some_loop = false;
    let mut child = jump.clone();
    while let Some(parent) = child.parent() {
        if is_loop(parent.kind()) && in_loop(&parent, &child) {
            in_some_loop = true;
            if name.is_none_or(|name| has_label(&parent, name)) {
                return LoopTarget::Loop { crosses_boundary };
            }
        }
        crosses_boundary |= is_jump_boundary(parent.kind());
        child = parent;
    }
    if in_some_loop {
        LoopTarget::NoneLabeled
    } else {
        LoopTarget::OutsideLoop
    }
}

/// The checks of `break` and `continue` that the syntax alone decides:
/// K19001 / K19002 outside every loop, K19004 `UndefinedLabel` and K19005
/// `NotALoopLabel` for a label no enclosing loop has, and K19010 / K19011
/// across a function or a class.
pub(super) struct LoopJumpTarget;

impl SyntaxCheck for LoopJumpTarget {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KBreakOutsideLoop,
            DiagnosticKind::KContinueOutsideLoop,
            DiagnosticKind::KUndefinedLabel,
            DiagnosticKind::KNotALoopLabel,
            DiagnosticKind::KNonLocalBreakInNonInlineLambda,
            DiagnosticKind::KNonLocalContinueInNonInlineLambda,
        ]
    }

    fn name(&self) -> &'static str {
        "KLoopJumpTarget"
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
        let Some(is_break) = node.children_with_tokens().find_map(|c| match c.kind() {
            SyntaxKind::KT_BREAK_KW => Some(true),
            SyntaxKind::KT_CONTINUE_KW => Some(false),
            _ => None,
        }) else {
            return;
        };
        let name = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_LABEL)
            .and_then(|label| used_label(&label));

        let kind = match loop_target(node, name.as_deref()) {
            LoopTarget::Loop {
                crosses_boundary: false,
            } => return,
            LoopTarget::Loop {
                crosses_boundary: true,
            } if is_break => DiagnosticKind::KNonLocalBreakInNonInlineLambda,
            LoopTarget::Loop {
                crosses_boundary: true,
            } => DiagnosticKind::KNonLocalContinueInNonInlineLambda,
            LoopTarget::OutsideLoop if is_break => DiagnosticKind::KBreakOutsideLoop,
            LoopTarget::OutsideLoop => DiagnosticKind::KContinueOutsideLoop,
            LoopTarget::NoneLabeled => {
                let defined = node.ancestors().any(|n| {
                    n.kind() == SyntaxKind::KT_LABELED_EXPR
                        && label_definition(&n)
                            .is_some_and(|(label, _)| Some(&label) == name.as_ref())
                });
                if defined {
                    DiagnosticKind::KNotALoopLabel
                } else {
                    DiagnosticKind::KUndefinedLabel
                }
            }
        };
        out.push(Diagnostic::new(kind, node.text_range()));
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
    use vlie_diagnostics::DiagnosticKind;

    use super::*;

    fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        use vlie_syntax::parser::AstNode;
        let parse = vlie_ast_kotlin::parse_kotlin(source, vlie_syntax::parser::ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = vlie_syntax::analysis::ParentMap::build(&root);
        vlie_syntax::analysis::run_checks(
            &root,
            &parent_map,
            vlie_core::FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            vlie_core::TargetVersions::default(),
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
        let diags = check_kotlin("fun f() { while(true) { break@missing } }", LoopJumpTarget);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KUndefinedLabel);
    }

    #[test]
    fn defined_loop_label_ok() {
        let diags = check_kotlin(
            "fun f() { loop@ while(true) { break@loop } }",
            LoopJumpTarget,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn not_a_loop_label_detected() {
        // `block` labels a `run { }` call, not a loop.
        let diags = check_kotlin(
            "fun f() { block@ run { for (i in 1..3) break@block } }",
            LoopJumpTarget,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KNotALoopLabel);
    }

    #[test]
    fn undefined_label_ignores_nested_function_definition() {
        let diags = check_kotlin(
            "fun f() { fun g() { target@ while(true) {} }; while(true) { break@target } }",
            LoopJumpTarget,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KUndefinedLabel);
    }

    #[test]
    fn return_label_is_not_flagged() {
        // `return@` may use an implicit lambda label; excluded from this check.
        let diags = check_kotlin(
            "fun f() { listOf(1).forEach { return@forEach } }",
            LoopJumpTarget,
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
        // A labeled `break` is `LoopJumpTarget`'s concern, not this check's.
        let diags = check_kotlin(
            "fun f() { loop@ while(true) { break@loop } }",
            ReturnLabelTarget,
        );
        assert!(diags.is_empty());
    }
}
