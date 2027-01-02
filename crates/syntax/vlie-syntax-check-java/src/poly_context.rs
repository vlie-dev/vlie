// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J10005 UnexpectedLambda and J10006 UnexpectedMethodReference

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::SyntaxNode;

/// A lambda or method reference written where no target type can reach it
/// (JLS 15.27, 15.13): an operand of a unary, binary or `instanceof`
/// operator, or the qualifier of a member access or an array access, with
/// any parentheses around it. Only an assignment, invocation or cast context
/// gives one its type, so javac rejects these from their form alone.
pub(super) struct UnexpectedFunctionalExpression;

impl SyntaxCheck for UnexpectedFunctionalExpression {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::UnexpectedLambda,
            DiagnosticKind::UnexpectedMethodReference,
        ]
    }

    fn name(&self) -> &'static str {
        "UnexpectedFunctionalExpression"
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
        let kind = match node.kind() {
            SyntaxKind::LAMBDA_EXPR => DiagnosticKind::UnexpectedLambda,
            SyntaxKind::METHOD_REF_EXPR => DiagnosticKind::UnexpectedMethodReference,
            _ => return,
        };
        let mut operand = node.clone();
        while let Some(parent) = operand.parent()
            && parent.kind() == SyntaxKind::PAREN_EXPR
        {
            operand = parent;
        }
        let Some(context) = operand.parent() else {
            return;
        };
        let unexpected = match context.kind() {
            SyntaxKind::UNARY_EXPR
            | SyntaxKind::POSTFIX_EXPR
            | SyntaxKind::BINARY_EXPR
            | SyntaxKind::INSTANCEOF_EXPR => true,
            SyntaxKind::FIELD_ACCESS_EXPR
            | SyntaxKind::ARRAY_ACCESS_EXPR
            | SyntaxKind::CALL_EXPR
            | SyntaxKind::METHOD_REF_EXPR
            | SyntaxKind::NEW_EXPR
            | SyntaxKind::SWITCH_STMT
            | SyntaxKind::SWITCH_EXPR => context.first_child().as_ref() == Some(&operand),
            SyntaxKind::FOR_EACH_STMT => context
                .children_with_tokens()
                .take_while(|e| e.kind() != SyntaxKind::R_PAREN)
                .any(|e| e.as_node() == Some(&operand)),
            _ => false,
        };
        if unexpected {
            out.push(Diagnostic::new(kind, operand.text_range()));
        }
    }
}
