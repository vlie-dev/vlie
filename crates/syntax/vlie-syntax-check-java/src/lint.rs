// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J29001 — EmptyIfBody
//!
//! javac's lint warnings that the tree alone decides.

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::SyntaxNode;

/// An `if` whose statement is the empty statement `;` and which has no
/// `else`, which javac reports in its `empty` category, off by default
/// (JLS 14.9). With an `else`, the empty branch reads as intended.
pub(super) struct EmptyIfBody;

impl SyntaxCheck for EmptyIfBody {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::EmptyIfBody]
    }

    fn name(&self) -> &'static str {
        "JEmptyIfBody"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::IF_STMT {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::EmptyIfBody);
        let mut branches = node.children().skip(1);
        let then_branch = branches.next();
        let has_else = node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::ELSE_KW);
        if let Some(then_branch) = then_branch
            && then_branch.kind() == SyntaxKind::EMPTY_STMT
            && !has_else
            && let Some(semicolon) = then_branch
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::SEMICOLON)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::EmptyIfBody,
                semicolon.text_range(),
            ));
        }
    }
}
