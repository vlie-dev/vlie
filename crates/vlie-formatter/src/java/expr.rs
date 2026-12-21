// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java expression and tight-construct CST-to-IR lowering helpers.

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::{SyntaxNode, SyntaxToken};

use crate::cst::{
    SyntaxElement, allows_preceding_line_suffix, format_argument_list, format_children_spaced,
    format_token, last_sig_token, needs_space_between_elements, significant_children,
    wrap_comments,
};
use crate::ir::{
    FormatElement, group, indent, line_suffix_boundary, list, soft_line, soft_line_or_space, space,
};

use super::JavaCtx;

impl<'a> JavaCtx<'a> {
    /// Formats left-nested `BINARY_EXPR` trees iteratively (`REQ-9889`) as a
    /// collapsible group that breaks before operators when exceeding line width.
    pub(super) fn format_binary_chain(&self, root: &SyntaxNode, depth: usize) -> FormatElement {
        let mut chain_nodes: Vec<SyntaxNode> = Vec::new();
        let mut steps: Vec<(SyntaxNode, Vec<SyntaxElement>)> = Vec::new();
        let mut cur = root.clone();

        loop {
            chain_nodes.push(cur.clone());
            let children = significant_children(&cur);
            if let Some(NodeOrToken::Node(left)) = children.first()
                && left.kind() == SyntaxKind::BINARY_EXPR
                && children.len() >= 2
            {
                let rest = children[1..].to_vec();
                steps.push((cur, rest));
                cur = left.clone();
            } else {
                steps.push((cur, children));
                break;
            }
        }

        let mut out = Vec::new();
        for node in &chain_nodes {
            out.extend(self.comments.format_leading(node));
        }

        let mut group_parts = Vec::new();
        if let Some((base_node, base_children)) = steps.pop() {
            self.push_binary_children(&base_children, depth + 1, &mut group_parts);
            if &base_node != root {
                group_parts.extend(self.comments.format_trailing(&base_node));
            }
        }

        let mut suffix_parts = Vec::new();
        while let Some((step_node, rest)) = steps.pop() {
            for item in &rest {
                let is_op = matches!(item, NodeOrToken::Token(_));
                if is_op {
                    suffix_parts.push(soft_line_or_space());
                    self.push_element(item, depth + 1, &mut suffix_parts);
                    suffix_parts.push(space());
                } else {
                    self.push_element(item, depth + 1, &mut suffix_parts);
                }
            }
            if &step_node != root {
                suffix_parts.extend(self.comments.format_trailing(&step_node));
            }
        }

        if !suffix_parts.is_empty() {
            group_parts.push(indent(list(suffix_parts)));
        }
        out.push(group(list(group_parts)));
        out.extend(self.comments.format_trailing(root));

        list(out)
    }

    fn push_binary_children(
        &self,
        children: &[SyntaxElement],
        depth: usize,
        out: &mut Vec<FormatElement>,
    ) {
        let mut suffix = Vec::new();
        for (idx, item) in children.iter().enumerate() {
            if idx == 0 {
                self.push_element(item, depth, out);
            } else if matches!(item, NodeOrToken::Token(_)) {
                suffix.push(soft_line_or_space());
                self.push_element(item, depth, &mut suffix);
                if idx + 1 < children.len() {
                    suffix.push(space());
                }
            } else {
                self.push_element(item, depth, &mut suffix);
            }
        }
        if !suffix.is_empty() {
            out.push(indent(list(suffix)));
        }
    }

    pub(super) fn format_assign_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        format_children_spaced(node, self.comments, |child| self.format_node(child, depth))
    }

    pub(super) fn format_ternary_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        let mut tail = Vec::new();
        let mut in_tail = false;

        for item in &children {
            if matches!(
                item,
                NodeOrToken::Token(t) if matches!(t.kind(), SyntaxKind::QUESTION | SyntaxKind::COLON)
            ) {
                in_tail = true;
                tail.push(soft_line_or_space());
                self.push_element(item, depth, &mut tail);
                tail.push(space());
            } else if in_tail {
                self.push_element(item, depth, &mut tail);
            } else {
                self.push_element(item, depth, &mut out);
            }
        }

        if !tail.is_empty() {
            out.push(indent(list(tail)));
        }
        group(list(out))
    }

    pub(super) fn format_cast_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                if !allows_preceding_line_suffix(item) {
                    out.push(line_suffix_boundary());
                }
                if needs_space_between_elements(prev, item, self.comments) {
                    out.push(space());
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    /// Formats chained calls and field accesses iteratively (`REQ-8211`,
    /// `REQ-9889`), breaking before each `.` when a multi-step chain exceeds
    /// remaining line width.
    pub(super) fn format_call_chain(&self, root: &SyntaxNode, depth: usize) -> FormatElement {
        struct ChainStep {
            node: SyntaxNode,
            starts_with_dot: bool,
            rest: Vec<SyntaxElement>,
        }

        let mut outer_leading: Vec<SyntaxNode> = Vec::new();
        let mut steps: Vec<ChainStep> = Vec::new();
        let mut cur = root.clone();

        loop {
            let kind = cur.kind();
            if !matches!(kind, SyntaxKind::CALL_EXPR | SyntaxKind::FIELD_ACCESS_EXPR) {
                break;
            }
            let children = significant_children(&cur);
            let Some(NodeOrToken::Node(receiver)) = children.first() else {
                break;
            };
            if children.len() < 2 {
                break;
            }
            let starts_with_dot = matches!(
                children.get(1),
                Some(NodeOrToken::Token(t)) if t.kind() == SyntaxKind::DOT
            );
            outer_leading.push(cur.clone());
            steps.push(ChainStep {
                node: cur,
                starts_with_dot,
                rest: children[1..].to_vec(),
            });
            cur = receiver.clone();
        }

        if steps.is_empty() {
            return wrap_comments(
                root,
                self.comments,
                format_children_spaced(root, self.comments, |child| {
                    self.format_node(child, depth + 1)
                }),
            );
        }

        let dot_count = steps.iter().filter(|s| s.starts_with_dot).count();
        let break_before_dots = dot_count >= 2;

        let mut out = Vec::new();
        for node in &outer_leading {
            out.extend(self.comments.format_leading(node));
        }

        let mut chain_parts = Vec::new();
        chain_parts.push(self.format_node(&cur, depth + 1));

        let mut suffix_parts = Vec::new();
        for step in steps.into_iter().rev() {
            if step.starts_with_dot && break_before_dots {
                suffix_parts.push(soft_line());
            } else {
                suffix_parts.push(line_suffix_boundary());
            }
            for (idx, item) in step.rest.iter().enumerate() {
                if idx > 0 && needs_space_between_elements(&step.rest[idx - 1], item, self.comments)
                {
                    suffix_parts.push(space());
                }
                self.push_element(item, depth + 1, &mut suffix_parts);
            }
            if &step.node != root {
                suffix_parts.extend(self.comments.format_trailing(&step.node));
            }
        }

        if break_before_dots {
            chain_parts.push(indent(list(suffix_parts)));
            out.push(group(list(chain_parts)));
        } else {
            chain_parts.extend(suffix_parts);
            out.push(list(chain_parts));
        }
        out.extend(self.comments.format_trailing(root));

        list(out)
    }

    pub(super) fn format_arg_list(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        format_argument_list(
            node,
            self.comments,
            |arg| matches!(arg.kind(), SyntaxKind::LAMBDA_EXPR | SyntaxKind::NEW_EXPR),
            |child| self.format_node(child, depth),
        )
    }

    pub(super) fn format_array_init(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut open_tok: Option<SyntaxToken> = None;
        let mut close_tok: Option<SyntaxToken> = None;
        let mut inner: Vec<SyntaxElement> = Vec::new();
        for child in children {
            match &child {
                NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_BRACE && open_tok.is_none() => {
                    open_tok = Some(t.clone());
                }
                NodeOrToken::Token(t) if t.kind() == SyntaxKind::R_BRACE => {
                    if let Some(prev) = close_tok.replace(t.clone()) {
                        inner.push(NodeOrToken::Token(prev));
                    }
                }
                _ => inner.push(child),
            }
        }

        let mut out = Vec::new();
        if let Some(ref open) = open_tok {
            out.push(format_token(open, self.comments));
        }
        if !inner.is_empty() {
            let mut body = vec![soft_line_or_space()];
            for (idx, item) in inner.iter().enumerate() {
                if idx > 0 {
                    let prev = &inner[idx - 1];
                    if matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA) {
                        body.push(soft_line_or_space());
                    } else if !allows_preceding_line_suffix(item) {
                        body.push(line_suffix_boundary());
                        if needs_space_between_elements(prev, item, self.comments) {
                            body.push(space());
                        }
                    }
                }
                self.push_element(item, depth, &mut body);
            }
            out.push(indent(list(body)));
            out.push(soft_line_or_space());
        }
        if let Some(ref close) = close_tok {
            out.push(format_token(close, self.comments));
        }
        group(list(out))
    }

    pub(super) fn format_annotation(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                if !allows_preceding_line_suffix(item) {
                    out.push(line_suffix_boundary());
                }
                if matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA)
                    || matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::EQ)
                    || matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::EQ)
                {
                    out.push(space());
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    pub(super) fn format_tight_children(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len());
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 && !allows_preceding_line_suffix(item) {
                out.push(line_suffix_boundary());
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    pub(super) fn format_tight_type_or_ref(
        &self,
        node: &SyntaxNode,
        depth: usize,
    ) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                if !allows_preceding_line_suffix(item) {
                    out.push(line_suffix_boundary());
                }
                let prev_is_ann =
                    matches!(prev, NodeOrToken::Node(n) if n.kind() == SyntaxKind::ANNOTATION);
                let curr_is_ann =
                    matches!(item, NodeOrToken::Node(n) if n.kind() == SyntaxKind::ANNOTATION);
                if prev_is_ann
                    || (curr_is_ann
                        && matches!(
                            last_sig_token(prev).map(|t| t.kind()),
                            Some(SyntaxKind::IDENT | SyntaxKind::R_BRACKET)
                        ))
                {
                    out.push(space());
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }
}
