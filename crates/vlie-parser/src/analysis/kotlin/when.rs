// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K22002 — KMultipleElseBranches
//! K22003 — KElseBranchNotLast
//! K22005 — KDestructuringInWhenSubject
//! K22004 — KEmptyWhenExpression
//! K22006 — KNoElseInWhen (subjectless when in value position, no else)

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::ast::kotlin::KtWhenExpr;
use crate::parser::{AstNode, SyntaxNode};

/// Returns true if `KT_WHEN_ENTRY` is an `else` branch.
/// Whether `entry` is taken whenever no earlier one is. A guarded
/// `else if c ->` is not: it may be skipped, and entries may follow it.
fn is_else_entry(entry: &SyntaxNode) -> bool {
    let mut has_else = false;
    for child in entry.children_with_tokens() {
        match child.kind() {
            SyntaxKind::KT_ELSE_KW => has_else = true,
            SyntaxKind::KT_WHEN_GUARD => return false,
            _ => {}
        }
    }
    has_else
}

use super::is_used_as_expression;

pub(super) struct EmptyWhenExpression;

impl SyntaxCheck for EmptyWhenExpression {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KEmptyWhenExpression]
    }

    fn name(&self) -> &'static str {
        "KEmptyWhenExpression"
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
        if node.kind() != SyntaxKind::KT_WHEN_EXPR {
            return;
        }
        let has_entries = KtWhenExpr::cast(node.clone())
            .map(|when_expr| when_expr.when_entries().next().is_some())
            .unwrap_or(false);
        if has_entries {
            return;
        }
        if !is_used_as_expression(node) {
            return;
        }
        out.push(Diagnostic::new(
            DiagnosticKind::KEmptyWhenExpression,
            node.text_range(),
        ));
    }
}

pub(super) struct MultipleElseBranches;

impl SyntaxCheck for MultipleElseBranches {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KMultipleElseBranches]
    }

    fn name(&self) -> &'static str {
        "KMultipleElseBranches"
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
        if node.kind() != SyntaxKind::KT_WHEN_EXPR {
            return;
        }
        let Some(when_expr) = KtWhenExpr::cast(node.clone()) else {
            return;
        };
        let mut seen_else = false;
        for entry in when_expr.when_entries() {
            if is_else_entry(entry.syntax()) {
                if seen_else {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KMultipleElseBranches,
                        entry.syntax().text_range(),
                    ));
                } else {
                    seen_else = true;
                }
            }
        }
    }
}

pub(super) struct ElseBranchNotLast;

impl SyntaxCheck for ElseBranchNotLast {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KElseBranchNotLast]
    }

    fn name(&self) -> &'static str {
        "KElseBranchNotLast"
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
        if node.kind() != SyntaxKind::KT_WHEN_EXPR {
            return;
        }
        let Some(when_expr) = KtWhenExpr::cast(node.clone()) else {
            return;
        };
        let mut pending_else = None;
        for entry in when_expr.when_entries() {
            if let Some(range) = pending_else.take() {
                out.push(Diagnostic::new(DiagnosticKind::KElseBranchNotLast, range));
            }
            if is_else_entry(entry.syntax()) {
                pending_else = Some(entry.syntax().text_range());
            }
        }
    }
}

pub(super) struct DestructuringInWhenSubject;

impl SyntaxCheck for DestructuringInWhenSubject {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDestructuringInWhenSubject]
    }

    fn name(&self) -> &'static str {
        "KDestructuringInWhenSubject"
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
        if node.kind() != SyntaxKind::KT_WHEN_EXPR {
            return;
        }
        let property = KtWhenExpr::cast(node.clone())
            .and_then(|when_expr| when_expr.when_subject())
            .and_then(|subject| {
                subject
                    .syntax()
                    .children()
                    .find(|child| child.kind() == SyntaxKind::KT_PROPERTY_DECL)
            });
        if let Some(range) = property.as_ref().and_then(illegal_subject_range) {
            out.push(Diagnostic::new(
                DiagnosticKind::KDestructuringInWhenSubject,
                range,
            ));
        }
    }
}

/// What a `when` subject declaration is reported at when it is not a simple
/// `val` with an initializer (`ILLEGAL_DECLARATION_IN_WHEN_SUBJECT`): the
/// destructuring pattern, else the whole declaration for a `var`, a delegated
/// property or a variable without an initializer.
fn illegal_subject_range(property: &SyntaxNode) -> Option<rowan::TextRange> {
    if let Some(destructuring) = property
        .children()
        .find(|child| child.kind() == SyntaxKind::KT_DESTRUCTURING_DECL)
    {
        return Some(destructuring.text_range());
    }
    let has_token = |kind| {
        property
            .children_with_tokens()
            .any(|child| child.kind() == kind)
    };
    // A delegated property has no `=`, so the last test covers it too.
    (has_token(SyntaxKind::KT_VAR_KW) || !has_token(SyntaxKind::EQ))
        .then(|| property.text_range())
}

/// K22006 — a **subjectless** `when` used as an expression with no `else` branch.
///
/// A subjectless `when { cond -> … }` in value position can never be proven
/// exhaustive (its arms are arbitrary boolean conditions), so it always requires
/// an `else`. This is the structural subset of `NO_ELSE_IN_WHEN`: subject-ful
/// `when`s over an enum/sealed/Boolean subject may be exhaustive without `else`,
/// which needs the typed subject universe and stays reserved.
pub(super) struct NoElseInWhen;

impl SyntaxCheck for NoElseInWhen {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNoElseInWhen]
    }

    fn name(&self) -> &'static str {
        "KNoElseInWhen"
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
        if node.kind() != SyntaxKind::KT_WHEN_EXPR {
            return;
        }
        // Only subjectless `when` — a subject-ful one may be exhaustive by type.
        if node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_WHEN_SUBJECT)
        {
            return;
        }
        let Some(when_expr) = KtWhenExpr::cast(node.clone()) else {
            return;
        };
        let mut has_entry = false;
        let mut has_else = false;
        for entry in when_expr.when_entries() {
            has_entry = true;
            if is_else_entry(entry.syntax()) {
                has_else = true;
            }
        }
        // No entries → EmptyWhenExpression owns it; with an `else` it is exhaustive.
        if !has_entry || has_else {
            return;
        }
        if !is_used_as_expression(node) {
            return;
        }
        let when_kw = node
            .children_with_tokens()
            .find(|c| c.kind() == SyntaxKind::KT_WHEN_KW)
            .map(|c| c.text_range())
            .unwrap_or_else(|| node.text_range());
        out.push(Diagnostic::new(DiagnosticKind::KNoElseInWhen, when_kw));
    }
}

/// K22007 — a `when` whose guard/comma-condition shape is structurally invalid.
///
/// Three FIR rules, all decidable from CST shape (no type of the subject or the
/// branches): a `when` with **no subject** cannot use a guard
/// (`WHEN_GUARD_WITHOUT_SUBJECT`) or a comma-separated condition
/// (`COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT`); and *any* `when` entry cannot
/// combine a comma-separated condition with a guard
/// (`COMMA_IN_WHEN_CONDITION_WITH_WHEN_GUARD`). One diagnostic per offending entry.
///
/// The misplaced-`else` and destructuring-subject shapes are owned by
/// [`ElseBranchNotLast`] and [`DestructuringInWhenSubject`]; this check handles only
/// the guard/comma rules so it does not double-report.
pub(super) struct WhenStructureError;

impl SyntaxCheck for WhenStructureError {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KWhenStructureError]
    }

    fn name(&self) -> &'static str {
        "KWhenStructureError"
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
        if node.kind() != SyntaxKind::KT_WHEN_EXPR {
            return;
        }
        let subjectless = !node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_WHEN_SUBJECT);
        let Some(when_expr) = KtWhenExpr::cast(node.clone()) else {
            return;
        };
        for entry in when_expr.when_entries() {
            let entry = entry.syntax();
            let has_guard = entry
                .children()
                .any(|c| c.kind() == SyntaxKind::KT_WHEN_GUARD);
            // A trailing comma counts, as for kotlinc, so the token is tested
            // and not the number of conditions.
            let has_comma = entry
                .children_with_tokens()
                .any(|c| c.kind() == SyntaxKind::COMMA);
            // Guard/comma without a subject, or a comma combined with a guard —
            // all structurally illegal regardless of the branch types.
            let invalid = (subjectless && (has_guard || has_comma)) || (has_comma && has_guard);
            if invalid {
                out.push(Diagnostic::new(
                    DiagnosticKind::KWhenStructureError,
                    entry.text_range(),
                ));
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
    fn multiple_else_detected() {
        let diags = check_kotlin(
            "val x = when(y) { else -> 1; else -> 2 }",
            MultipleElseBranches,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KMultipleElseBranches);
    }

    #[test]
    fn single_else_ok() {
        let diags = check_kotlin(
            "val x = when(y) { 1 -> 2; else -> 3 }",
            MultipleElseBranches,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn else_not_last_detected() {
        let diags = check_kotlin("val x = when(y) { else -> 1; 2 -> 3 }", ElseBranchNotLast);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KElseBranchNotLast);
    }

    #[test]
    fn a_guarded_else_is_no_else_branch() {
        let source = "val x = when(y) { else if a -> 1; else if b -> 2; 3 -> 3; else -> 4 }";
        assert!(check_kotlin(source, MultipleElseBranches).is_empty());
        assert!(check_kotlin(source, ElseBranchNotLast).is_empty());
    }

    #[test]
    fn comma_condition_without_subject_detected() {
        let diags = check_kotlin(
            "val r = when { 1, 2 -> \"low\"; else -> \"x\" }",
            WhenStructureError,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KWhenStructureError);
    }

    #[test]
    fn guard_without_subject_detected() {
        let diags = check_kotlin(
            "val s = when { is String if x > 0 -> 1; else -> 0 }",
            WhenStructureError,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KWhenStructureError);
    }

    #[test]
    fn comma_condition_with_guard_detected() {
        let diags = check_kotlin(
            "val t = when (v) { 1, 2 if flag -> \"a\"; else -> \"b\" }",
            WhenStructureError,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KWhenStructureError);
    }

    #[test]
    fn comma_condition_with_subject_ok() {
        let diags = check_kotlin(
            "val u = when (v) { 1, 2 -> \"low\"; else -> \"other\" }",
            WhenStructureError,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn guard_with_subject_ok() {
        let diags = check_kotlin(
            "val w = when (v) { 1 if flag -> \"a\"; else -> \"b\" }",
            WhenStructureError,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn else_is_last_ok() {
        let diags = check_kotlin("val x = when(y) { 1 -> 2; else -> 3 }", ElseBranchNotLast);
        assert!(diags.is_empty());
    }

    #[test]
    fn destructuring_subject_detected() {
        let diags = check_kotlin(
            "fun f() { when (val (first, second) = pair) { else -> first } }",
            DestructuringInWhenSubject,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KDestructuringInWhenSubject);
    }

    #[test]
    fn named_subject_is_allowed() {
        let diags = check_kotlin(
            "fun f() { when (val value = expression) { else -> value } }",
            DestructuringInWhenSubject,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn empty_when_initializer_detected() {
        let diags = check_kotlin("val x = when {}", EmptyWhenExpression);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
    }

    #[test]
    fn empty_when_statement_ok() {
        let diags = check_kotlin("fun f() { when {}; println(1) }", EmptyWhenExpression);
        assert!(diags.is_empty());
    }

    #[test]
    fn empty_when_block_tail_ok() {
        // Matches the existing HIR call-graph behavior: every direct block child
        // is reached through the statement dispatcher, tail position included.
        let diags = check_kotlin("fun f() { when {} }", EmptyWhenExpression);
        assert!(diags.is_empty());
    }

    #[test]
    fn empty_when_expression_body_detected() {
        let diags = check_kotlin("fun f() = when {}", EmptyWhenExpression);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
    }

    #[test]
    fn empty_when_if_condition_detected() {
        let diags = check_kotlin("fun f() { if (when {}) 1 else 2 }", EmptyWhenExpression);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
    }

    #[test]
    fn empty_when_if_branch_ok() {
        let diags = check_kotlin("fun f() { if (true) when {} }", EmptyWhenExpression);
        assert!(diags.is_empty());
    }

    #[test]
    fn empty_when_for_iterable_detected() {
        let diags = check_kotlin("fun f() { for (x in when {}) {} }", EmptyWhenExpression);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
    }

    #[test]
    fn empty_when_for_body_ok() {
        let diags = check_kotlin("fun f() { for (x in list) when {} }", EmptyWhenExpression);
        assert!(diags.is_empty());
    }

    #[test]
    fn empty_when_with_else_ok() {
        let diags = check_kotlin("val x = when { else -> 1 }", EmptyWhenExpression);
        assert!(diags.is_empty());
    }
}
