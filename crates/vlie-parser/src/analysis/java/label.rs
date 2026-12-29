// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J05004 — DuplicateLabel
//! J06002 — UndefinedLabel

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{JumpTarget, ParentMap, SyntaxCheck, SyntaxContext};
use crate::parser::SyntaxNode;

pub(crate) fn label_name(node: &SyntaxNode) -> Option<SmolStr> {
    // The label name lives in a NAME (definition) or NAME_REF (reference) wrapper;
    // descend into it, falling back to a direct IDENT token for un-wrapped sites.
    let scope = node
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF))
        .unwrap_or_else(|| node.clone());
    scope.children_with_tokens().find_map(|e| {
        let token = e.into_token()?;
        if token.kind() == SyntaxKind::IDENT {
            Some(SmolStr::new(token.text()))
        } else {
            None
        }
    })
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
