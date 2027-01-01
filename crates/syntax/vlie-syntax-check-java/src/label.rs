// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J05004 — DuplicateLabel
//! J06002 — UndefinedLabel

use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{JumpTarget, ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

pub(crate) fn label_name(node: &SyntaxNode) -> Option<SmolStr> {
    vlie_syntax::analysis::java_label_name(node)
}

pub(super) struct UndefinedLabel;

impl SyntaxCheck for UndefinedLabel {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JUndefinedLabel]
    }

    fn name(&self) -> &'static str {
        "JUndefinedLabel"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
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
        if !matches!(
            node.kind(),
            SyntaxKind::BREAK_STMT | SyntaxKind::CONTINUE_STMT
        ) {
            return;
        }
        let Some(name) = label_name(node) else {
            return;
        };
        let found = context
            .java_jump_targets()
            .any(|target| matches!(target, JumpTarget::Labeled { label, .. } if *label == name));
        if !found {
            out.push(Diagnostic::new(
                DiagnosticKind::JUndefinedLabel,
                node.text_range(),
            ));
        }
    }
}

pub(super) struct DuplicateLabel;

impl SyntaxCheck for DuplicateLabel {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JDuplicateLabel]
    }

    fn name(&self) -> &'static str {
        "DuplicateLabel"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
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
        // JLS §14.7: it is a compile-time error if a labeled statement *contains*
        // a labeled statement with the same identifier. Sequential labels at the
        // same block level are always legal; only nesting creates a conflict.
        if node.kind() != SyntaxKind::LABELED_STMT {
            return;
        }
        let Some(name) = label_name(node) else {
            return;
        };
        let duplicate = context.java_duplicate_label(&name);
        if duplicate {
            out.push(Diagnostic::with_args(
                DiagnosticKind::JDuplicateLabel,
                node.text_range(),
                [name],
            ));
        }
    }
}
