// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin expression, lambda, and call-chain CST-to-IR lowering helpers.

use rowan::NodeOrToken;
use vlie_syntax::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::comments::newlines_between;
use crate::cst::{
    CallChain, Delimited, Frontend, Gap, ItemRules, SyntaxElement, argument_list, call_chain,
    format_token, operator_chain,
};
use crate::ir::{
    FormatElement, expand_group, group, hard_line, indent, list, soft_line_or_space, space,
};

use super::KotlinCtx;

impl KotlinCtx<'_> {
    pub(super) fn format_lambda(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let parts = Delimited::new(
            self.children(node),
            (SyntaxKind::L_BRACE, SyntaxKind::R_BRACE),
        );
        let mut out = Vec::new();
        self.push_sequence(&parts.before, depth, |_, _| Gap::Space, &mut out);
        if let Some(open) = &parts.open {
            out.push(format_token(open, self.comments));
        }

        let header = parts
            .inner
            .iter()
            .position(|element| element.kind() == SyntaxKind::ARROW)
            .map_or(0, |arrow| arrow + 1);
        let (header, body) = parts.inner.split_at(header);
        if !header.is_empty() {
            out.push(space());
            self.push_sequence(
                header,
                depth,
                |prev, next| self.spacing(prev, next),
                &mut out,
            );
        }

        // The parser wraps the statements of a lambda in a `KT_BLOCK` without
        // braces. They are laid out as the lambda's own, so a single
        // expression stays flat and nothing is indented twice. A block beside
        // a recovery region is one of the lambda's items instead.
        let block = match body {
            [NodeOrToken::Node(only)]
                if only.kind() == SyntaxKind::KT_BLOCK
                    && !only
                        .children_with_tokens()
                        .any(|element| element.kind() == SyntaxKind::L_BRACE) =>
            {
                self.unwrapped(only).map(|children| (only, children))
            }
            _ => None,
        };
        let (leading, body, trailing) = match block {
            Some((block, children)) => (
                self.comments.format_leading(block),
                children,
                self.comments.format_trailing(block),
            ),
            None => (Vec::new(), body.to_vec(), Vec::new()),
        };

        let expanded = body.len() > 1
            || !leading.is_empty()
            || body.iter().any(|element| {
                element.as_node().is_some_and(|node| {
                    matches!(
                        node.kind(),
                        SyntaxKind::KT_BLOCK
                            | SyntaxKind::KT_FOR_STMT
                            | SyntaxKind::KT_WHILE_STMT
                            | SyntaxKind::KT_DO_WHILE_STMT
                            | SyntaxKind::KT_WHEN_EXPR
                            | SyntaxKind::KT_PROPERTY_DECL
                    ) || self.comments.has_leading(node)
                        || self.comments.has_trailing_line_break(node)
                })
            });
        let edge = if expanded {
            hard_line()
        } else {
            soft_line_or_space()
        };
        if !body.is_empty() {
            let mut inner = vec![edge.clone()];
            inner.extend(leading);
            self.push_items(&body, depth, ItemRules::preserving(true), &mut inner);
            inner.extend(trailing);
            out.push(indent(list(inner)));
        }
        if !parts.tail.is_empty() {
            if !body.is_empty() || !header.is_empty() {
                out.push(edge);
            }
            parts.push_tail(self, depth, &mut out);
        }

        if expanded {
            expand_group(list(out))
        } else {
            group(list(out))
        }
    }

    /// Formats a left-nested operator chain by Kotlin's rules for line breaks:
    /// `&&`, `||` and the casts break before the operator, while arithmetic
    /// and comparison operators break after it, so a newline never splits an
    /// expression into two statements.
    pub(super) fn format_binary_chain(&self, root: &SyntaxNode, depth: usize) -> FormatElement {
        operator_chain(self, root, depth, |prev, next| match (prev, next) {
            (_, NodeOrToken::Token(operator)) => before_operator(operator.kind()),
            (NodeOrToken::Token(operator), _) => after_operator(operator.kind()),
            _ => self.spacing(prev, next),
        })
    }

    pub(super) fn format_spaced_infix(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = self.children(node);
        // Significant-child filtering admits this expression only when
        // it contains at least one meaningful token.
        let Some((left, rest)) = children.split_first() else {
            return list(Vec::new());
        };
        let mut out = vec![self.format_element(left, depth)];
        if let Some(operator) = rest.first() {
            let mut tail = Vec::new();
            self.push_gap(before_operator(operator.kind()), operator, &mut tail);
            let gap = |prev: &SyntaxElement, next: &SyntaxElement| {
                if prev == operator {
                    after_operator(operator.kind())
                } else {
                    self.spacing(prev, next)
                }
            };
            self.push_sequence(rest, depth, gap, &mut tail);
            out.push(indent(list(tail)));
        }
        group(list(out))
    }

    /// Formats chained Kotlin calls and dot or safe-dot accesses (`REQ-8211`).
    pub(super) fn format_call_chain(&self, root: &SyntaxNode, depth: usize) -> FormatElement {
        let rules = CallChain {
            links: &[
                SyntaxKind::KT_CALL_EXPR,
                SyntaxKind::KT_DOT_EXPR,
                SyntaxKind::KT_SAFE_ACCESS_EXPR,
            ],
            dots: &[SyntaxKind::DOT, SyntaxKind::SAFE_DOT],
            spaced: is_trailing_lambda_element,
        };
        call_chain(self, root, depth, &rules)
    }

    pub(super) fn format_value_arg_list(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        argument_list(self, node, depth, |arg| {
            arg.children().any(|child| {
                matches!(
                    child.kind(),
                    SyntaxKind::KT_LAMBDA_EXPR | SyntaxKind::KT_OBJECT_LITERAL
                )
            })
        })
    }

    pub(super) fn format_jump(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        self.format_sequence(node, depth, |prev, next| {
            Gap::space_if(
                prev.kind() != SyntaxKind::AT
                    && !matches!(next.kind(), SyntaxKind::KT_LABEL | SyntaxKind::AT),
            )
        })
    }

    pub(super) fn format_annotated_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        self.format_sequence(node, depth, |prev, next| {
            // A newline binds Kotlin expression annotations to the full
            // expression. An inline annotation binds to the postfix operand.
            if newlines_between(prev, next, self.comments) > 0 {
                Gap::Line
            } else {
                Gap::Space
            }
        })
    }

    pub(super) fn format_labeled_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        self.format_sequence(node, depth, |prev, next| {
            Gap::space_if(
                next.kind() != SyntaxKind::AT
                    && matches!(prev.kind(), SyntaxKind::AT | SyntaxKind::KT_LABEL),
            )
        })
    }

    pub(super) fn format_annotation(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        self.format_sequence(node, depth, |prev, next| {
            // `@[First Second]` holds annotations side by side.
            let entries = [prev, next]
                .iter()
                .all(|element| element.kind() == SyntaxKind::KT_ANNOTATION_ENTRY);
            Gap::space_if(entries || prev.kind() == SyntaxKind::COMMA)
        })
    }
}

fn before_operator(operator: SyntaxKind) -> Gap {
    if kt_allows_newline_before_op(operator) {
        Gap::SoftLineOrSpace
    } else {
        Gap::Space
    }
}

fn after_operator(operator: SyntaxKind) -> Gap {
    if kt_allows_newline_before_op(operator) {
        Gap::Space
    } else {
        Gap::SoftLineOrSpace
    }
}

fn kt_allows_newline_before_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::AMP_AMP
            | SyntaxKind::PIPE_PIPE
            | SyntaxKind::ELVIS
            | SyntaxKind::KT_AS_KW
            | SyntaxKind::KT_AS_SAFE_KW
    )
}

fn is_trailing_lambda_element(el: &SyntaxElement) -> bool {
    matches!(
        el,
        NodeOrToken::Node(n)
            if matches!(
                n.kind(),
                SyntaxKind::KT_LAMBDA_EXPR
                    | SyntaxKind::KT_LABELED_EXPR
                    | SyntaxKind::KT_ANNOTATED_EXPR
            )
    )
}
