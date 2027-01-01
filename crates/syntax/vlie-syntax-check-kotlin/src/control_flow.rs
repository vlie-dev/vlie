// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K19003 — KReturnOutsideFunction

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

pub(super) struct ControlFlowCheck;

impl SyntaxCheck for ControlFlowCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KReturnOutsideFunction]
    }

    fn name(&self) -> &'static str {
        "KControlFlow"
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
        if node.kind() != SyntaxKind::KT_JUMP_EXPR {
            return;
        }
        let is_return = node
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_RETURN_KW);
        let has_label = node.children().any(|c| c.kind() == SyntaxKind::KT_LABEL);
        if is_return && !has_label && !context.kotlin_return_allowed() {
            out.push(Diagnostic::new(
                DiagnosticKind::KReturnOutsideFunction,
                node.text_range(),
            ));
        }
    }
}
