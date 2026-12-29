// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J05004 — DuplicateLabel
//! J06002 — UndefinedLabel

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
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

/// Is this a boundary `break`/`continue` cannot cross to find their label?
/// Mirrors the boundary used for the unlabeled break/continue checks in
/// `control_flow.rs`: a lambda body is JLS-scoped independently of its
/// enclosing method, even though it is lexically nested inside it.
fn is_method_boundary(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL | SyntaxKind::LAMBDA_EXPR
    )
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
        node: &SyntaxNode,
        parent_map: &ParentMap,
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
        let mut found = false;
        for ancestor in parent_map.ancestors(node) {
            if ancestor.kind() == SyntaxKind::LABELED_STMT
                && label_name(&ancestor).as_deref() == Some(&*name)
            {
                found = true;
                break;
            }
            if is_method_boundary(ancestor.kind()) {
                break;
            }
        }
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
        node: &SyntaxNode,
        parent_map: &ParentMap,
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
        // ancestors() includes self; skip it to start from the actual parent.
        let duplicate = parent_map
            .ancestors(node)
            .skip(1)
            .filter(|a| a.kind() == SyntaxKind::LABELED_STMT)
            .any(|a| label_name(&a).as_deref() == Some(&*name));
        if duplicate {
            out.push(Diagnostic::with_args(
                DiagnosticKind::JDuplicateLabel,
                node.text_range(),
                [name],
            ));
        }
    }
}
