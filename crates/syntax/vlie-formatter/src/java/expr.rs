// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java expression and tight-construct CST-to-IR lowering helpers.

use rowan::NodeOrToken;
use vlie_syntax::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::cst::{
    CallChain, Frontend, Gap, SyntaxElement, argument_list, call_chain, delimited_list,
    first_sig_token, last_sig_token, operator_chain, spaced_edge,
};
use crate::ir::{FormatElement, group, indent, list};

use super::JavaCtx;

impl JavaCtx<'_> {
    /// Formats a left-nested operator chain, breaking before each operator.
    pub(super) fn format_binary_chain(&self, root: &SyntaxNode, depth: usize) -> FormatElement {
        operator_chain(self, root, depth, |prev, next| match (prev, next) {
            (_, NodeOrToken::Token(_)) => Gap::SoftLineOrSpace,
            (NodeOrToken::Token(_), _) => Gap::Space,
            _ => self.spacing(prev, next),
        })
    }

    pub(super) fn format_ternary_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let is_operator = |element: &SyntaxElement| {
            matches!(element.kind(), SyntaxKind::QUESTION | SyntaxKind::COLON)
        };
        let gap = |prev: &SyntaxElement, next: &SyntaxElement| {
            if is_operator(next) {
                Gap::SoftLineOrSpace
            } else if is_operator(prev) {
                Gap::Space
            } else {
                self.spacing(prev, next)
            }
        };
        let children = self.children(node);
        let condition = children
            .iter()
            .position(is_operator)
            .unwrap_or(children.len());
        let (condition, branches) = children.split_at(condition);
        let mut out = Vec::new();
        self.push_sequence(condition, depth, gap, &mut out);
        if let Some(first) = branches.first() {
            let mut tail = Vec::new();
            self.push_gap(Gap::SoftLineOrSpace, first, &mut tail);
            self.push_sequence(branches, depth, gap, &mut tail);
            out.push(indent(list(tail)));
        }
        group(list(out))
    }

    /// Formats chained calls and field accesses (`REQ-8211`).
    pub(super) fn format_call_chain(&self, root: &SyntaxNode, depth: usize) -> FormatElement {
        let rules = CallChain {
            links: &[SyntaxKind::CALL_EXPR, SyntaxKind::FIELD_ACCESS_EXPR],
            dots: &[SyntaxKind::DOT],
            spaced: |_| false,
        };
        call_chain(self, root, depth, &rules)
    }

    pub(super) fn format_arg_list(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        argument_list(self, node, depth, |arg| {
            matches!(arg.kind(), SyntaxKind::LAMBDA_EXPR | SyntaxKind::NEW_EXPR)
        })
    }

    pub(super) fn format_array_init(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let braces = (SyntaxKind::L_BRACE, SyntaxKind::R_BRACE);
        delimited_list(self, self.children(node), braces, depth, spaced_edge)
    }

    pub(super) fn format_annotation(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        self.format_sequence(node, depth, |prev, next| {
            Gap::space_if(
                matches!(prev.kind(), SyntaxKind::COMMA | SyntaxKind::EQ)
                    || next.kind() == SyntaxKind::EQ,
            )
        })
    }

    /// Spaces array dimension annotations in both type and allocation syntax.
    pub(super) fn format_array_dimensions(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        self.format_sequence(node, depth, |prev, next| {
            if prev.kind() == SyntaxKind::ANNOTATION || next.kind() == SyntaxKind::ANNOTATION {
                Gap::Space
            } else {
                self.spacing(prev, next)
            }
        })
    }

    pub(super) fn format_tight_type_or_ref(
        &self,
        node: &SyntaxNode,
        depth: usize,
    ) -> FormatElement {
        self.format_sequence(node, depth, |prev, next| {
            Gap::space_if(
                prev.kind() == SyntaxKind::ANNOTATION
                    || (next.kind() == SyntaxKind::DIMENSIONS
                        && first_sig_token(next)
                            .is_some_and(|token| token.kind() == SyntaxKind::AT))
                    || (next.kind() == SyntaxKind::ANNOTATION
                        && last_sig_token(prev).is_some_and(|token| {
                            matches!(token.kind(), SyntaxKind::IDENT | SyntaxKind::R_BRACKET)
                        })),
            )
        })
    }
}
