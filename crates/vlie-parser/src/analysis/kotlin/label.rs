// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K19008 — KDuplicateLabel (warning: Kotlin only warns on nested same-named labels)
//! K19004 — KUndefinedLabel / K19005 — KNotALoopLabel (for `break@`/`continue@`,
//!          which bind only to explicit loop labels; `return@` and label ambiguity
//!          still need the symbol table, see issue #232)
//! K19006 — KNotAFunctionLabel (for `return@` to an explicit loop label — the sound
//!          structural subset; the implicit-lambda-label case stays reserved, #232)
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
//! Scope for these checks: the enclosing `KT_FUN_DECL`, `KT_ANONYMOUS_FUN_EXPR`,
//! `KT_INIT_BLOCK`, `KT_SECONDARY_CONSTRUCTOR`, `KT_GETTER` or `KT_SETTER`.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::parser::SyntaxNode;

/// Extract the label use from a `KT_LABEL` node (the IDENT child, skipping `@`).
fn label_use(label: &SyntaxNode) -> Option<(SmolStr, rowan::TextRange)> {
    // The name lives in a KT_NAME_REF wrapper; fall back to a direct IDENT token.
    let scope = label
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        .unwrap_or_else(|| label.clone());
    scope.children_with_tokens().find_map(|e| {
        let tok = e.into_token()?;
        if tok.kind() == SyntaxKind::IDENT {
            Some((SmolStr::new(tok.text()), label.text_range()))
        } else {
            None
        }
    })
}

/// Extract the label name from a `KT_LABELED_EXPR` definition site.
/// The label name is the first direct `IDENT` token child.
fn label_definition(node: &SyntaxNode) -> Option<(SmolStr, rowan::TextRange)> {
    // The name lives in a KT_NAME wrapper; fall back to a direct IDENT token.
    let scope = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .unwrap_or_else(|| node.clone());
    scope.children_with_tokens().find_map(|e| {
        let tok = e.into_token()?;
        if tok.kind() == SyntaxKind::IDENT {
            Some((SmolStr::new(tok.text()), tok.text_range()))
        } else {
            None
        }
    })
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
    DuplicateLabel::SCOPE_KINDS.contains(&kind)
}

/// Walk the children of `node`, treating each `KT_LABELED_EXPR` as a scoped
/// label that is live only within that node. Labels are pushed onto `active`
/// before recursing into the labeled statement and popped on exit. Scope
/// boundaries (`KT_FUN_DECL`, `KT_ANONYMOUS_FUN_EXPR`, `KT_LAMBDA_EXPR`) end
/// recursion so that sibling lambdas with the same label name don't conflict.
fn labeled_body_is_lambda(node: &SyntaxNode) -> bool {
    node.children()
        .any(|c| c.kind() == SyntaxKind::KT_LAMBDA_EXPR)
}

fn walk_label_scopes(node: &SyntaxNode, active: &mut Vec<SmolStr>, out: &mut Vec<Diagnostic>) {
    for child in node.children() {
        if is_scope_boundary(child.kind()) {
            continue;
        }
        if child.kind() == SyntaxKind::KT_LABELED_EXPR
            && let Some((name, range)) = label_definition(&child)
        {
            // A labeled lambda (`f@{ ... }`) starts a new lambda scope —
            // its label is invisible to the enclosing scope.
            if labeled_body_is_lambda(&child) {
                continue;
            }
            if active.contains(&name) {
                out.push(Diagnostic::new(DiagnosticKind::KDuplicateLabel, range));
                // Still descend so inner nested duplicates are reported.
            }
            active.push(name);
            walk_label_scopes(&child, active, out);
            active.pop();
            continue;
        }
        walk_label_scopes(&child, active, out);
    }
}

/// Kotlin only warns on duplicate labels (`DUPLICATE_LABEL`) — see `K19008`'s
/// `Severity::Warning` default in `vlie_common::DiagnosticKind::default_severity`.
pub(super) struct DuplicateLabel;

impl DuplicateLabel {
    /// The body kinds that each start one label scope.
    pub(super) const SCOPE_KINDS: &'static [SyntaxKind] = &[
        SyntaxKind::KT_FUN_DECL,
        SyntaxKind::KT_ANONYMOUS_FUN_EXPR,
        SyntaxKind::KT_INIT_BLOCK,
        SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
        SyntaxKind::KT_GETTER,
        SyntaxKind::KT_SETTER,
    ];
}

impl SyntaxCheck for DuplicateLabel {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDuplicateLabel]
    }

    fn name(&self) -> &'static str {
        "KDuplicateLabel"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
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
        walk_label_scopes(node, &mut Vec::new(), out);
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
        &[Language::Kotlin]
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
/// A `return@X` transfers control out of a function frame, so its label must name
/// a function literal or an anonymous function — never a loop. This check fires the
/// sound structural subset: when `X` is an **explicit** `label@` attached to a
/// `for` / `while` / `do-while` loop, `return@X` is unambiguously illegal, exactly
/// mirroring [`LoopLabelTarget`]'s `break`/`continue` handling.
///
/// It stays silent whenever the nearest enclosing `label@` of the referenced name
/// is *not* a loop (a labeled lambda `X@{ … }` is a legal non-local-return target)
/// and whenever no explicit `label@` binds the name at all — a bare `return@run`
/// may resolve to an *implicit* lambda label, which needs the symbol table and
/// stays reserved for the resolution layer (issue #232). No false positive results
/// from either case.
pub(super) struct ReturnLabelTarget;

impl SyntaxCheck for ReturnLabelTarget {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNotAFunctionLabel]
    }

    fn name(&self) -> &'static str {
        "KReturnLabelTarget"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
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

        // Nearest enclosing `label@` of this name, up to the function boundary a
        // non-local return may still cross out of (a plain `fun` or anonymous
        // function frame). Lambdas are *not* boundaries here: `return@outer` may
        // legally leave an enclosing lambda, so its label can bind above one.
        for anc in node.ancestors() {
            if is_function_scope(anc.kind()) {
                break;
            }
            if anc.kind() == SyntaxKind::KT_LABELED_EXPR
                && let Some((def_name, _)) = label_definition(&anc)
                && def_name == name
            {
                if labeled_construct_is_loop(&anc) {
                    out.push(Diagnostic::new(DiagnosticKind::KNotAFunctionLabel, range));
                }
                // The nearest explicit binding decides; a non-loop target (a
                // labeled lambda) is a legal return site and is left alone.
                break;
            }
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
