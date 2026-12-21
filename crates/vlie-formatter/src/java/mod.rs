// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java CST-to-[`FormatElement`] frontend (`SPC-0340`).
//!
//! Lowers a Java `rowan` CST into language-agnostic [`FormatElement`] IR with
//! lossless comment attachment (`REQ-1421`, `REQ-8203`), verbatim `ERROR` and
//! text-block preservation (`REQ-1422`), group line-width breaking
//! (`REQ-8207`), and break-before-dot call chains (`REQ-8211`).

mod expr;

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

use crate::comments::{Comments, is_verbatim_node, newlines_between_nodes};
use crate::cst::{
    MAX_FORMAT_DEPTH, SyntaxElement, allows_preceding_line_suffix, first_sig_token,
    format_brace_body, format_children_spaced, format_delimited_list, format_token,
    format_verbatim_node, has_significant_tokens, is_word_like, needs_space_between_elements,
    significant_children, wrap_comments,
};
use crate::ir::{FormatElement, empty_line, hard_line, indent, line_suffix_boundary, list, space};

/// Lowers a Java [`SyntaxKind::SOURCE_FILE`] CST root into [`FormatElement`] IR.
pub(crate) fn format_root(
    children: &[SyntaxElement],
    source: &str,
    comments: &Comments,
) -> FormatElement {
    let ctx = JavaCtx { source, comments };
    ctx.format_source_file(children)
}

pub(super) struct JavaCtx<'a> {
    pub(super) source: &'a str,
    pub(super) comments: &'a Comments,
}

impl<'a> JavaCtx<'a> {
    fn format_source_file(&self, children: &[SyntaxElement]) -> FormatElement {
        let mut out = Vec::with_capacity(children.len() * 2 + 1);
        let mut prev_node: Option<SyntaxNode> = None;
        let mut prev_kind: Option<SyntaxKind> = None;

        for child in children {
            if let NodeOrToken::Token(tok) = child
                && tok.kind() == SyntaxKind::SHEBANG
            {
                out.push(format_token(tok, self.comments));
                out.push(hard_line());
                continue;
            }

            if let Some(pk) = prev_kind {
                let ck = child.kind();
                let blank = if is_import(pk) && is_import(ck) {
                    match (&prev_node, child) {
                        (Some(prev), NodeOrToken::Node(curr)) => {
                            newlines_between_nodes(prev, curr, self.comments) >= 2
                        }
                        _ => false,
                    }
                } else {
                    pk == SyntaxKind::PACKAGE_DECL
                        || is_import(pk)
                        || is_type_or_module_decl(pk)
                        || is_type_or_module_decl(ck)
                        || match (&prev_node, child) {
                            (Some(prev), NodeOrToken::Node(curr)) => {
                                newlines_between_nodes(prev, curr, self.comments) >= 2
                            }
                            _ => false,
                        }
                };
                if blank {
                    out.push(empty_line());
                } else {
                    out.push(hard_line());
                }
            }

            match child {
                NodeOrToken::Node(node) => {
                    out.push(self.format_node(node, 0));
                    prev_node = Some(node.clone());
                    prev_kind = Some(node.kind());
                }
                NodeOrToken::Token(tok) => {
                    out.push(format_token(tok, self.comments));
                    prev_node = None;
                    prev_kind = Some(tok.kind());
                }
            }
        }

        out.push(hard_line());
        list(out)
    }

    pub(super) fn format_node(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        if depth >= MAX_FORMAT_DEPTH || is_verbatim_node(node.kind()) {
            return format_verbatim_node(node, self.source, self.comments);
        }

        let inner = match node.kind() {
            SyntaxKind::ENUM_BODY
            | SyntaxKind::CLASS_BODY
            | SyntaxKind::MODULE_BODY
            | SyntaxKind::BLOCK => format_brace_body(node, self.source, self.comments, |child| {
                self.format_node(child, depth + 1)
            }),
            SyntaxKind::SWITCH_BODY => {
                format_brace_body(node, self.source, self.comments, |child| {
                    self.format_node(child, depth + 1)
                })
            }
            SyntaxKind::SWITCH_CASE => self.format_switch_case(node, depth + 1),
            SyntaxKind::SWITCH_RULE => self.format_switch_rule(node, depth + 1),
            SyntaxKind::MODIFIER_LIST => self.format_modifier_list(node, depth + 1),
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::FIELD_DECL
            | SyntaxKind::INITIALIZER_BLOCK
            | SyntaxKind::MODULE_DECL
            | SyntaxKind::ENUM_CONSTANT => self.format_declaration(node, depth + 1),
            SyntaxKind::PARAM_LIST | SyntaxKind::RESOURCE_LIST => format_delimited_list(
                node,
                SyntaxKind::L_PAREN,
                SyntaxKind::R_PAREN,
                self.comments,
                |child| self.format_node(child, depth + 1),
            ),
            SyntaxKind::ARG_LIST => self.format_arg_list(node, depth + 1),
            SyntaxKind::TYPE_PARAM_LIST | SyntaxKind::TYPE_ARG_LIST => format_delimited_list(
                node,
                SyntaxKind::LT,
                SyntaxKind::GT,
                self.comments,
                |child| self.format_node(child, depth + 1),
            ),
            SyntaxKind::ARRAY_INIT_EXPR => self.format_array_init(node, depth + 1),
            SyntaxKind::IF_STMT => return self.format_if_chain(node, depth),
            SyntaxKind::FOR_STMT => self.format_for_stmt(node, depth + 1),
            SyntaxKind::FOR_EACH_STMT => self.format_for_each_stmt(node, depth + 1),
            SyntaxKind::WHILE_STMT | SyntaxKind::SYNCHRONIZED_STMT => {
                self.format_header_body_stmt(node, depth + 1)
            }
            SyntaxKind::DO_WHILE_STMT => self.format_do_while_stmt(node, depth + 1),
            SyntaxKind::TRY_STMT => self.format_try_stmt(node, depth + 1),
            SyntaxKind::LABELED_STMT => self.format_labeled_stmt(node, depth + 1),
            SyntaxKind::BINARY_EXPR => return self.format_binary_chain(node, depth),
            SyntaxKind::ASSIGN_EXPR => self.format_assign_expr(node, depth + 1),
            SyntaxKind::TERNARY_EXPR => self.format_ternary_expr(node, depth + 1),
            SyntaxKind::POSTFIX_EXPR => self.format_tight_children(node, depth + 1),
            SyntaxKind::CAST_EXPR => self.format_cast_expr(node, depth + 1),
            SyntaxKind::PAREN_EXPR => format_delimited_list(
                node,
                SyntaxKind::L_PAREN,
                SyntaxKind::R_PAREN,
                self.comments,
                |child| self.format_node(child, depth + 1),
            ),
            SyntaxKind::CALL_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => {
                return self.format_call_chain(node, depth);
            }
            SyntaxKind::ANNOTATION => self.format_annotation(node, depth + 1),
            SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE | SyntaxKind::METHOD_REF_EXPR => {
                self.format_tight_type_or_ref(node, depth + 1)
            }
            SyntaxKind::ASSERT_STMT => self.format_assert_stmt(node, depth + 1),
            SyntaxKind::YIELD_STMT => self.format_yield_stmt(node, depth + 1),
            _ => format_children_spaced(node, self.comments, |child| {
                self.format_node(child, depth + 1)
            }),
        };

        wrap_comments(node, self.comments, inner)
    }

    fn format_modifier_list(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        if children.is_empty() {
            return list(Vec::new());
        }
        let decl_parent = node
            .parent()
            .is_some_and(|p| is_declaration_modifier_parent(p.kind()));

        let mut out = Vec::with_capacity(children.len() * 2);
        let mut saw_keyword = false;

        for (idx, child) in children.iter().enumerate() {
            if idx > 0 {
                let prev_is_leading_ann = decl_parent
                    && !saw_keyword
                    && matches!(children[idx - 1], NodeOrToken::Node(ref n) if n.kind() == SyntaxKind::ANNOTATION);
                if prev_is_leading_ann {
                    out.push(hard_line());
                } else {
                    out.push(line_suffix_boundary());
                    // A direct minus in a modifier list joins the two halves of non-sealed.
                    if child.kind() != SyntaxKind::MINUS
                        && children[idx - 1].kind() != SyntaxKind::MINUS
                    {
                        out.push(space());
                    }
                }
            }
            match child {
                NodeOrToken::Node(n) => {
                    if n.kind() != SyntaxKind::ANNOTATION {
                        saw_keyword = true;
                    }
                    out.push(self.format_node(n, depth));
                }
                NodeOrToken::Token(tok) => {
                    saw_keyword = true;
                    out.push(format_token(tok, self.comments));
                }
            }
        }
        list(out)
    }

    fn format_declaration(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let decl_ann_break = is_declaration_modifier_parent(node.kind());
        let mut out = Vec::with_capacity(children.len() * 2);
        let mut prev: Option<&SyntaxElement> = None;

        for child in &children {
            if let NodeOrToken::Node(n) = child
                && !has_significant_tokens(n, self.comments)
                && !self.comments.has_leading(n)
                && !self.comments.has_dangling(n)
            {
                continue;
            }

            if let Some(prev_el) = prev {
                if let NodeOrToken::Node(prev_node) = prev_el
                    && prev_node.kind() == SyntaxKind::MODIFIER_LIST
                    && decl_ann_break
                    && modifier_list_ends_with_leading_annotation(prev_node)
                {
                    out.push(hard_line());
                } else {
                    if !allows_preceding_line_suffix(child) {
                        out.push(line_suffix_boundary());
                    }
                    if declaration_needs_space(node.kind(), prev_el, child, self.comments) {
                        out.push(space());
                    }
                }
            }

            match child {
                NodeOrToken::Node(n) => out.push(self.format_node(n, depth)),
                NodeOrToken::Token(tok) => out.push(format_token(tok, self.comments)),
            }
            prev = Some(child);
        }

        list(out)
    }

    fn format_switch_case(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let colon_pos = children
            .iter()
            .position(|el| matches!(el, NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON));

        let (header, stmts) = match colon_pos {
            Some(pos) => (&children[..=pos], &children[pos + 1..]),
            None => (&children[..], &[][..]),
        };

        let mut out = Vec::new();
        for (idx, item) in header.iter().enumerate() {
            if idx > 0 {
                if !allows_preceding_line_suffix(item) {
                    out.push(line_suffix_boundary());
                }
                let is_colon =
                    matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON);
                if !is_colon && needs_space_between_elements(&header[idx - 1], item, self.comments)
                {
                    out.push(space());
                }
            }
            match item {
                NodeOrToken::Node(n) => out.push(self.format_node(n, depth)),
                NodeOrToken::Token(tok) => out.push(format_token(tok, self.comments)),
            }
        }

        if !stmts.is_empty() {
            let mut body = vec![hard_line()];
            let mut prev_node: Option<SyntaxNode> = None;
            for (idx, item) in stmts.iter().enumerate() {
                if idx > 0 {
                    let blank = match (&prev_node, item) {
                        (Some(prev), NodeOrToken::Node(curr)) => {
                            newlines_between_nodes(prev, curr, self.comments) >= 2
                        }
                        _ => false,
                    };
                    if blank {
                        body.push(empty_line());
                    } else {
                        body.push(hard_line());
                    }
                }
                match item {
                    NodeOrToken::Node(n) => {
                        body.push(self.format_node(n, depth));
                        prev_node = Some(n.clone());
                    }
                    NodeOrToken::Token(tok) => {
                        body.push(format_token(tok, self.comments));
                        prev_node = None;
                    }
                }
            }
            out.push(indent(list(body)));
        }

        list(out)
    }

    fn format_switch_rule(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        format_children_spaced(node, self.comments, |child| self.format_node(child, depth))
    }

    /// Formats `if (...) ... else if (...) ... else ...` iteratively so long
    /// `else if` ladders never grow the call stack (`REQ-9889`).
    fn format_if_chain(&self, root_if: &SyntaxNode, depth: usize) -> FormatElement {
        let mut out = Vec::new();
        let mut current = Some(root_if.clone());
        let mut trailing_nodes: Vec<SyntaxNode> = Vec::new();

        while let Some(if_node) = current.take() {
            out.extend(self.comments.format_leading(&if_node));
            trailing_nodes.push(if_node.clone());

            let children = significant_children(&if_node);
            let else_pos = children.iter().position(
                |el| matches!(el, NodeOrToken::Token(t) if t.kind() == SyntaxKind::ELSE_KW),
            );

            let (head_and_then, else_part) = match else_pos {
                Some(pos) => (&children[..pos], Some(&children[pos..])),
                None => (&children[..], None),
            };

            let rparen_pos = head_and_then.iter().position(
                |el| matches!(el, NodeOrToken::Token(t) if t.kind() == SyntaxKind::R_PAREN),
            );

            if let Some(rp) = rparen_pos {
                for (idx, item) in head_and_then[..=rp].iter().enumerate() {
                    if idx > 0 {
                        if !allows_preceding_line_suffix(item) {
                            out.push(line_suffix_boundary());
                        }
                        if needs_space_between_elements(
                            &head_and_then[idx - 1],
                            item,
                            self.comments,
                        ) {
                            out.push(space());
                        }
                    }
                    self.push_element(item, depth + 1, &mut out);
                }
                let then_items = &head_and_then[rp + 1..];
                for item in then_items {
                    out.push(line_suffix_boundary());
                    out.push(space());
                    self.push_element(item, depth + 1, &mut out);
                }
            } else {
                out.push(format_children_spaced(&if_node, self.comments, |child| {
                    self.format_node(child, depth + 1)
                }));
                break;
            }

            if let Some(else_slice) = else_part {
                let prev_then = head_and_then.last();
                let need_break = matches!(
                    prev_then,
                    Some(NodeOrToken::Node(n)) if self.comments.has_trailing_line_break(n)
                );
                if need_break {
                    out.push(hard_line());
                } else {
                    out.push(line_suffix_boundary());
                    out.push(space());
                }
                // `else` token
                self.push_element(&else_slice[0], depth + 1, &mut out);

                if let Some(after_else) = else_slice.get(1) {
                    out.push(line_suffix_boundary());
                    out.push(space());
                    if else_slice.len() == 2
                        && let NodeOrToken::Node(next_if) = after_else
                        && next_if.kind() == SyntaxKind::IF_STMT
                    {
                        current = Some(next_if.clone());
                        continue;
                    }
                    for (idx, item) in else_slice[1..].iter().enumerate() {
                        if idx > 0 {
                            out.push(line_suffix_boundary());
                            if needs_space_between_elements(&else_slice[idx], item, self.comments) {
                                out.push(space());
                            }
                        }
                        self.push_element(item, depth + 1, &mut out);
                    }
                }
            }
        }

        for node in trailing_nodes.into_iter().rev() {
            out.extend(self.comments.format_trailing(&node));
        }

        list(out)
    }

    fn format_for_stmt(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                if !allows_preceding_line_suffix(item) {
                    out.push(line_suffix_boundary());
                }
                let prev = &children[idx - 1];
                let is_semi =
                    matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::SEMICOLON);
                let is_rparen =
                    matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::R_PAREN);
                if !is_semi && !is_rparen && needs_space_between_elements(prev, item, self.comments)
                {
                    out.push(space());
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    fn format_for_each_stmt(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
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

    fn format_header_body_stmt(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        format_children_spaced(node, self.comments, |child| self.format_node(child, depth))
    }

    fn format_do_while_stmt(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                let is_while =
                    matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::WHILE_KW);
                if is_while
                    && matches!(prev, NodeOrToken::Node(n) if self.comments.has_trailing_line_break(n))
                {
                    out.push(hard_line());
                } else {
                    if !allows_preceding_line_suffix(item) {
                        out.push(line_suffix_boundary());
                    }
                    if needs_space_between_elements(prev, item, self.comments) {
                        out.push(space());
                    }
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    fn format_try_stmt(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                let is_clause = matches!(
                    item,
                    NodeOrToken::Node(n)
                        if matches!(n.kind(), SyntaxKind::CATCH_CLAUSE | SyntaxKind::FINALLY_CLAUSE)
                );
                if is_clause
                    && matches!(prev, NodeOrToken::Node(n) if self.comments.has_trailing_line_break(n))
                {
                    out.push(hard_line());
                } else {
                    if !allows_preceding_line_suffix(item) {
                        out.push(line_suffix_boundary());
                    }
                    if needs_space_between_elements(prev, item, self.comments) {
                        out.push(space());
                    }
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    fn format_labeled_stmt(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                if matches!(children[idx - 1], NodeOrToken::Token(ref t) if t.kind() == SyntaxKind::COLON)
                {
                    out.push(hard_line());
                } else {
                    out.push(line_suffix_boundary());
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    fn format_assert_stmt(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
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

    fn format_yield_stmt(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                if !allows_preceding_line_suffix(item) {
                    out.push(line_suffix_boundary());
                }
                let is_semi =
                    matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::SEMICOLON);
                if !is_semi {
                    out.push(space());
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    pub(super) fn push_element(
        &self,
        el: &SyntaxElement,
        depth: usize,
        out: &mut Vec<FormatElement>,
    ) {
        match el {
            NodeOrToken::Node(n) => out.push(self.format_node(n, depth)),
            NodeOrToken::Token(tok) => out.push(format_token(tok, self.comments)),
        }
    }
}

fn is_import(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::IMPORT_DECL | SyntaxKind::IMPORT_MODULE_DECL
    )
}

fn is_type_or_module_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::MODULE_DECL
    )
}

fn is_declaration_modifier_parent(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::FIELD_DECL
            | SyntaxKind::ENUM_CONSTANT
            | SyntaxKind::MODULE_DECL
    )
}

fn modifier_list_ends_with_leading_annotation(mod_list: &SyntaxNode) -> bool {
    let children = significant_children(mod_list);
    !children.is_empty()
        && children
            .iter()
            .all(|el| matches!(el, NodeOrToken::Node(n) if n.kind() == SyntaxKind::ANNOTATION))
}

fn declaration_needs_space(
    parent_kind: SyntaxKind,
    prev: &SyntaxElement,
    next: &SyntaxElement,
    comments: &Comments,
) -> bool {
    // `@interface` has no space between `@` and `interface`.
    if parent_kind == SyntaxKind::ANNOTATION_DECL
        && matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::AT)
    {
        return false;
    }
    // No space between a type/record/method/constructor name and `<...>` or `(...)`.
    if matches!(
        next,
        NodeOrToken::Node(n)
            if matches!(
                n.kind(),
                SyntaxKind::PARAM_LIST | SyntaxKind::ARG_LIST | SyntaxKind::TYPE_PARAM_LIST
            )
    ) && matches!(
        prev,
        NodeOrToken::Node(p) if matches!(p.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF)
    ) {
        return false;
    }
    // Space after `TYPE_PARAM_LIST` in generic methods (`<T> void f()`).
    if matches!(prev, NodeOrToken::Node(p) if p.kind() == SyntaxKind::TYPE_PARAM_LIST) {
        let next_first = first_sig_token(next).map(|t| t.kind());
        return next_first
            .is_some_and(|k| is_word_like(k) || k == SyntaxKind::L_BRACE || k == SyntaxKind::AT);
    }
    needs_space_between_elements(prev, next, comments)
}
