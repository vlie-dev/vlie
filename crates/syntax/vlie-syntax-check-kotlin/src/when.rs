// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K22002 — KMultipleElseBranches
//! K22003 — KElseBranchNotLast
//! K22005 — KIllegalDeclarationInWhenSubject
//! K22004 — KEmptyWhenExpression
//! K22006 — KNoElseInWhen (subjectless when in value position, no else)

use rowan::TextRange;
use vlie_core::{FileId, KotlincChange, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_ast_kotlin::KtWhenExpr;
use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::{AstNode, SyntaxNode};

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

/// K22005: the subject of a `when` declares something other than one `val` with
/// an initializer.
///
/// The syntax takes any property there, and kotlinc rejects a `var`, a
/// destructuring declaration, a delegate and a variable with no initializer.
/// The report points at the first of them.
pub(super) struct IllegalDeclarationInWhenSubject;

impl SyntaxCheck for IllegalDeclarationInWhenSubject {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KIllegalDeclarationInWhenSubject]
    }

    fn name(&self) -> &'static str {
        "KIllegalDeclarationInWhenSubject"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        _node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        _out: &mut Vec<Diagnostic>,
    ) {
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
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
        let destructured = property.as_ref().is_some_and(|property| {
            property
                .children()
                .any(|child| child.kind() == SyntaxKind::KT_DESTRUCTURING_DECL)
        });
        // A compiler that takes a destructured subject takes a `var` there too.
        // One with no initializer is an error of the declaration (K02025).
        if destructured
            && !context
                .target_versions()
                .kotlinc_has(KotlincChange::DestructuringInWhenSubject)
        {
            return;
        }
        if let Some(illegal) = property.and_then(|property| illegal_subject_part(&property)) {
            out.push(Diagnostic::new(
                DiagnosticKind::KIllegalDeclarationInWhenSubject,
                illegal,
            ));
        }
    }
}

/// The part of a subject's property that a `when` can't have: its `var`, its
/// destructured names, its delegate, or its `val` when nothing initializes it.
fn illegal_subject_part(property: &SyntaxNode) -> Option<TextRange> {
    let part = |kinds: &[SyntaxKind]| {
        property
            .children_with_tokens()
            .find(|part| kinds.contains(&part.kind()))
            .map(|part| part.text_range())
    };
    part(&[
        SyntaxKind::KT_VAR_KW,
        SyntaxKind::KT_DESTRUCTURING_DECL,
        SyntaxKind::KT_PROPERTY_DELEGATE,
    ])
    .or_else(|| match part(&[SyntaxKind::EQ]) {
        Some(_) => None,
        None => part(&[SyntaxKind::KT_VAL_KW]),
    })
}

/// K22006 — a **subjectless** `when` used as an expression with no `else` branch.
///
/// A subjectless `when { cond -> … }` in value position can never be proven
/// exhaustive (its arms are arbitrary boolean conditions), so it always requires
/// an `else`. A `when` with a subject needs the subject's type, so flow analysis
/// in `vlie-cfg-queries` reports it.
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
/// [`ElseBranchNotLast`] and [`IllegalDeclarationInWhenSubject`]; this check handles only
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
