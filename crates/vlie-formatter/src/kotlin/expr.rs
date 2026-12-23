// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin expression, lambda, and call-chain CST-to-IR lowering helpers.

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::{SyntaxNode, SyntaxToken};

use crate::comments::newlines_between_nodes;
use crate::cst::{
    SyntaxElement, allows_preceding_line_suffix, error_continues_line, first_sig_token,
    format_argument_list, format_children_spaced, format_token, last_sig_token,
    needs_space_between_elements, significant_children, tokens_would_join, wrap_comments,
};
use crate::ir::{
    FormatElement, empty_line, expand_group, group, hard_line, indent, line_suffix_boundary, list,
    soft_line, soft_line_or_space, space,
};

use super::KotlinCtx;

impl<'a> KotlinCtx<'a> {
    pub(super) fn format_lambda(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut open_brace: Option<SyntaxToken> = None;
        let mut close_brace: Option<SyntaxToken> = None;
        let mut inner: Vec<SyntaxElement> = Vec::new();

        for child in children {
            match &child {
                NodeOrToken::Token(tok)
                    if tok.kind() == SyntaxKind::L_BRACE && open_brace.is_none() =>
                {
                    open_brace = Some(tok.clone());
                }
                NodeOrToken::Token(tok) if tok.kind() == SyntaxKind::R_BRACE => {
                    if let Some(prev) = close_brace.replace(tok.clone()) {
                        inner.push(NodeOrToken::Token(prev));
                    }
                }
                _ => inner.push(child),
            }
        }

        let mut out = Vec::new();
        if let Some(ref open) = open_brace {
            out.push(format_token(open, self.comments));
        }

        if inner.is_empty() {
            if let Some(ref close) = close_brace {
                out.push(format_token(close, self.comments));
            }
            return list(out);
        }

        let arrow_pos = inner
            .iter()
            .position(|el| matches!(el, NodeOrToken::Token(t) if t.kind() == SyntaxKind::ARROW));
        let (header, raw_body_items) = match arrow_pos {
            Some(pos) => (Some(&inner[..=pos]), &inner[pos + 1..]),
            None => (None, &inner[..]),
        };

        // Vlie's Kotlin parser wraps lambda body statements inside a braceless
        // `KT_BLOCK` child; unwrap it so single-expression lambdas stay flat
        // without double indentation.
        let mut unwrapped_block: Option<SyntaxNode> = None;
        let owned_body: Vec<SyntaxElement>;
        let body_items: &[SyntaxElement] = if raw_body_items.len() == 1
            && let NodeOrToken::Node(block) = &raw_body_items[0]
            && block.kind() == SyntaxKind::KT_BLOCK
            && !block
                .children_with_tokens()
                .any(|el| matches!(el, NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_BRACE))
        {
            unwrapped_block = Some(block.clone());
            owned_body = significant_children(block);
            &owned_body
        } else {
            raw_body_items
        };

        let multi_stmt = body_items.len() > 1
            || unwrapped_block
                .as_ref()
                .is_some_and(|b| self.comments.has_leading(b) || self.comments.has_dangling(b))
            || body_items.iter().any(|el| {
                matches!(
                    el,
                    NodeOrToken::Node(n)
                        if matches!(
                            n.kind(),
                            SyntaxKind::KT_BLOCK
                                | SyntaxKind::KT_FOR_STMT
                                | SyntaxKind::KT_WHILE_STMT
                                | SyntaxKind::KT_DO_WHILE_STMT
                                | SyntaxKind::KT_WHEN_EXPR
                                | SyntaxKind::KT_PROPERTY_DECL
                        ) || self.comments.has_leading(n)
                            || self.comments.has_trailing_line_break(n)
                )
            });

        if let Some(hdr) = header {
            out.push(space());
            for (idx, item) in hdr.iter().enumerate() {
                if idx > 0 {
                    if !allows_preceding_line_suffix(item) {
                        out.push(line_suffix_boundary());
                    }
                    if needs_space_between_elements(&hdr[idx - 1], item, self.comments) {
                        out.push(space());
                    }
                }
                self.push_element(item, depth, &mut out);
            }
        }

        if let Some(ref block) = unwrapped_block
            && body_items.is_empty()
        {
            let mut block_comments = self.comments.format_leading(block);
            block_comments.extend(self.comments.format_dangling(block));
            block_comments.extend(self.comments.format_trailing(block));
            if !block_comments.is_empty() {
                let mut body_ir = vec![hard_line()];
                body_ir.extend(block_comments);
                out.push(indent(list(body_ir)));
                out.push(hard_line());
            }
            if let Some(ref close) = close_brace {
                out.push(format_token(close, self.comments));
            }
            return list(out);
        }

        if !body_items.is_empty() {
            let mut body_ir = Vec::with_capacity(body_items.len() * 2 + 2);
            if multi_stmt {
                body_ir.push(hard_line());
            } else {
                body_ir.push(soft_line_or_space());
            }
            if let Some(ref block) = unwrapped_block {
                body_ir.extend(self.comments.format_leading(block));
            }
            let mut prev_node: Option<SyntaxNode> = None;
            for (idx, item) in body_items.iter().enumerate() {
                if idx > 0 {
                    let blank = match (&prev_node, item) {
                        (Some(prev), NodeOrToken::Node(curr)) => {
                            newlines_between_nodes(prev, curr, self.comments) >= 2
                        }
                        _ => false,
                    };
                    if error_continues_line(prev_node.as_ref(), item, self.comments) {
                        body_ir.push(space());
                    } else if blank {
                        body_ir.push(empty_line());
                    } else {
                        body_ir.push(hard_line());
                    }
                }
                match item {
                    NodeOrToken::Node(n) => {
                        body_ir.push(self.format_node(n, depth));
                        prev_node = Some(n.clone());
                    }
                    NodeOrToken::Token(tok) => {
                        body_ir.push(format_token(tok, self.comments));
                        prev_node = None;
                    }
                }
            }
            if let Some(ref block) = unwrapped_block {
                body_ir.extend(self.comments.format_trailing(block));
            }
            out.push(indent(list(body_ir)));
        }

        if multi_stmt {
            out.push(hard_line());
        } else {
            out.push(soft_line_or_space());
        }

        if let Some(ref close) = close_brace {
            out.push(format_token(close, self.comments));
        }

        if multi_stmt {
            expand_group(list(out))
        } else {
            group(list(out))
        }
    }

    /// Formats left-nested `KT_BINARY_EXPR` chains iteratively (`REQ-9889`),
    /// respecting Kotlin ASI rules: `&&` and `||` break before the operator,
    /// while arithmetic/comparison operators break after the operator so a
    /// newline never splits an expression into two statements.
    pub(super) fn format_binary_chain(&self, root: &SyntaxNode, depth: usize) -> FormatElement {
        let mut chain_nodes: Vec<SyntaxNode> = Vec::new();
        let mut steps: Vec<(SyntaxNode, Vec<SyntaxElement>)> = Vec::new();
        let mut cur = root.clone();

        loop {
            chain_nodes.push(cur.clone());
            let children = significant_children(&cur);
            if let Some(NodeOrToken::Node(left)) = children.first()
                && left.kind() == SyntaxKind::KT_BINARY_EXPR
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
            self.push_kt_binary_children(&base_children, depth + 1, &mut group_parts);
            if &base_node != root {
                group_parts.extend(self.comments.format_trailing(&base_node));
            }
        }

        let mut suffix_parts = Vec::new();
        while let Some((step_node, rest)) = steps.pop() {
            for item in &rest {
                if let NodeOrToken::Token(tok) = item {
                    if kt_allows_newline_before_op(tok.kind()) {
                        suffix_parts.push(soft_line_or_space());
                        suffix_parts.push(format_token(tok, self.comments));
                        suffix_parts.push(space());
                    } else {
                        suffix_parts.push(space());
                        suffix_parts.push(format_token(tok, self.comments));
                        suffix_parts.push(soft_line_or_space());
                    }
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

    fn push_kt_binary_children(
        &self,
        children: &[SyntaxElement],
        depth: usize,
        out: &mut Vec<FormatElement>,
    ) {
        let mut suffix = Vec::new();
        for (idx, item) in children.iter().enumerate() {
            if idx == 0 {
                self.push_element(item, depth, out);
            } else if let NodeOrToken::Token(tok) = item {
                if kt_allows_newline_before_op(tok.kind()) {
                    suffix.push(soft_line_or_space());
                    suffix.push(format_token(tok, self.comments));
                    if idx + 1 < children.len() {
                        suffix.push(space());
                    }
                } else {
                    suffix.push(space());
                    suffix.push(format_token(tok, self.comments));
                    if idx + 1 < children.len() {
                        suffix.push(soft_line_or_space());
                    }
                }
            } else {
                self.push_element(item, depth, &mut suffix);
            }
        }
        if !suffix.is_empty() {
            out.push(indent(list(suffix)));
        }
    }

    pub(super) fn format_spaced_infix(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        let mut suffix = Vec::new();
        for (idx, item) in children.iter().enumerate() {
            if idx == 0 {
                self.push_element(item, depth, &mut out);
            } else if idx == 1 {
                if matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::ELVIS) {
                    suffix.push(soft_line_or_space());
                    self.push_element(item, depth, &mut suffix);
                    suffix.push(space());
                } else {
                    suffix.push(space());
                    self.push_element(item, depth, &mut suffix);
                    suffix.push(soft_line_or_space());
                }
            } else {
                self.push_element(item, depth, &mut suffix);
            }
        }
        if !suffix.is_empty() {
            out.push(indent(list(suffix)));
        }
        group(list(out))
    }

    pub(super) fn format_is_or_in(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                let negated_kw = matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::BANG)
                    && matches!(
                        item,
                        NodeOrToken::Token(t)
                            if matches!(t.kind(), SyntaxKind::KT_IS_KW | SyntaxKind::KT_IN_KW)
                    );
                if !negated_kw {
                    out.push(line_suffix_boundary());
                    out.push(space());
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    /// Formats chained Kotlin calls and dot/safe-dot accesses iteratively
    /// (`REQ-8211`, `REQ-9889`), breaking before each `.` or `?.` when a
    /// multi-step chain exceeds remaining line width.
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
            if !matches!(
                kind,
                SyntaxKind::KT_CALL_EXPR
                    | SyntaxKind::KT_DOT_EXPR
                    | SyntaxKind::KT_SAFE_ACCESS_EXPR
            ) {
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
                Some(NodeOrToken::Token(t))
                    if matches!(t.kind(), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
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
                if let Some(first_rest) = step.rest.first()
                    && is_trailing_lambda_element(first_rest)
                {
                    suffix_parts.push(space());
                }
            }
            for (idx, item) in step.rest.iter().enumerate() {
                if idx > 0 {
                    suffix_parts.push(line_suffix_boundary());
                    if is_trailing_lambda_element(item)
                        || needs_space_between_elements(&step.rest[idx - 1], item, self.comments)
                    {
                        suffix_parts.push(space());
                    }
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

    pub(super) fn format_value_arg_list(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        format_argument_list(
            node,
            self.comments,
            |arg| {
                arg.children().any(|child| {
                    matches!(
                        child.kind(),
                        SyntaxKind::KT_LAMBDA_EXPR | SyntaxKind::KT_OBJECT_LITERAL
                    )
                })
            },
            |child| self.format_node(child, depth),
        )
    }

    pub(super) fn format_jump_or_receiver(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                let is_at_label = matches!(item, NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_LABEL)
                    || matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::AT);
                let prev_is_at =
                    matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::AT);
                let is_type_args = matches!(item, NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_TYPE_ARG_LIST);
                if !is_at_label && !prev_is_at && !is_type_args {
                    out.push(line_suffix_boundary());
                    out.push(space());
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    pub(super) fn format_annotated_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (index, child) in children.iter().enumerate() {
            if index > 0 {
                // A newline binds Kotlin expression annotations to the full
                // expression. An inline annotation binds to the postfix operand.
                if let (Some(prev), Some(next)) = (children[index - 1].as_node(), child.as_node())
                    && newlines_between_nodes(prev, next, self.comments) > 0
                {
                    out.push(hard_line());
                } else {
                    out.push(line_suffix_boundary());
                    out.push(space());
                }
            }
            self.push_element(child, depth, &mut out);
        }
        list(out)
    }

    pub(super) fn format_labeled_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                let is_at = matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::AT);
                if !is_at {
                    out.push(line_suffix_boundary());
                    if matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::AT)
                        || matches!(prev, NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_LABEL)
                    {
                        out.push(space());
                    }
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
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
                if matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA) {
                    out.push(space());
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    pub(super) fn format_colon_spaced(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                if !allows_preceding_line_suffix(item) {
                    out.push(line_suffix_boundary());
                }
                let is_colon =
                    matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON);
                if is_colon || needs_space_between_elements(&children[idx - 1], item, self.comments)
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
            if idx > 0
                && let Some(prev) = last_sig_token(&children[idx - 1])
                && let Some(next) = first_sig_token(item)
                && tokens_would_join(&prev, &next)
            {
                out.push(space());
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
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
