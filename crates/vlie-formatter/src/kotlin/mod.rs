// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin CST-to-[`FormatElement`] frontend (`SPC-0340`).
//!
//! Lowers a Kotlin `rowan` CST into language-agnostic [`FormatElement`] IR
//! with lossless comment attachment (`REQ-1421`, `REQ-8203`), verbatim `ERROR`
//! and string-template preservation (`REQ-1422`), Kotlin ASI-safe line
//! breaking (`REQ-8207`), and break-before-dot call chains (`REQ-8211`).

mod expr;

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::{SyntaxNode, SyntaxToken};

use crate::comments::{Comments, is_verbatim_node, newlines_between_nodes};
use crate::cst::{
    MAX_FORMAT_DEPTH, SyntaxElement, allows_preceding_line_suffix, error_continues_line,
    first_sig_token, format_brace_body, format_children_spaced, format_delimited_list,
    format_token, format_verbatim_node, has_significant_tokens, is_word_like, last_sig_token,
    needs_space_between_elements, significant_children, wrap_comments,
};
use crate::ir::{
    FormatElement, empty_line, expand_group, hard_line, indent, line_suffix_boundary, list, space,
};

/// Lowers a Kotlin [`SyntaxKind::KT_SOURCE_FILE`] CST root into
/// [`FormatElement`] IR.
pub(crate) fn format_root(
    children: &[SyntaxElement],
    source: &str,
    comments: &Comments,
) -> FormatElement {
    let ctx = KotlinCtx { source, comments };
    ctx.format_source_file(children)
}

pub(super) struct KotlinCtx<'a> {
    pub(super) source: &'a str,
    pub(super) comments: &'a Comments,
}

impl<'a> KotlinCtx<'a> {
    fn format_source_file(&self, children: &[SyntaxElement]) -> FormatElement {
        let mut out = Vec::with_capacity(children.len() * 2 + 1);
        let mut prev_node: Option<SyntaxNode> = None;
        let mut prev_kind: Option<SyntaxKind> = None;

        // The declaration parser recovers a top-level expression one token
        // at a time. Treat consecutive recovery nodes as one verbatim span
        // so script calls, strings and their intervening trivia stay intact.
        for run in
            children.chunk_by(|a, b| a.kind() == SyntaxKind::ERROR && b.kind() == SyntaxKind::ERROR)
        {
            let child = &run[0];
            if let NodeOrToken::Token(tok) = child
                && tok.kind() == SyntaxKind::SHEBANG
            {
                out.push(format_token(tok, self.comments));
                out.push(hard_line());
                continue;
            }

            if let Some(pk) = prev_kind {
                let ck = child.kind();
                let blank = if pk == SyntaxKind::KT_IMPORT_DIRECTIVE
                    && ck == SyntaxKind::KT_IMPORT_DIRECTIVE
                {
                    match (&prev_node, child) {
                        (Some(prev), NodeOrToken::Node(curr)) => {
                            newlines_between_nodes(prev, curr, self.comments) >= 2
                        }
                        _ => false,
                    }
                } else {
                    pk == SyntaxKind::KT_PACKAGE_DIRECTIVE
                        || pk == SyntaxKind::KT_IMPORT_DIRECTIVE
                        || is_top_level_decl(pk)
                        || is_top_level_decl(ck)
                        || match (&prev_node, child) {
                            (Some(prev), NodeOrToken::Node(curr)) => {
                                newlines_between_nodes(prev, curr, self.comments) >= 2
                            }
                            _ => false,
                        }
                };
                if error_continues_line(prev_node.as_ref(), child, self.comments) {
                    out.push(space());
                } else if blank {
                    out.push(empty_line());
                } else {
                    out.push(hard_line());
                }
            }

            if let Some(span) = crate::cst::verbatim_run(run, self.source, self.comments)
                && let Some(NodeOrToken::Node(last)) = run.last()
            {
                out.push(span);
                prev_node = Some(last.clone());
                prev_kind = Some(last.kind());
                continue;
            }
            for child in run {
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
        }

        out.push(hard_line());
        list(out)
    }

    pub(super) fn format_node(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        if depth >= MAX_FORMAT_DEPTH || is_verbatim_node(node.kind()) {
            return format_verbatim_node(node, self.source, self.comments);
        }

        let inner = match node.kind() {
            SyntaxKind::KT_CLASS_BODY | SyntaxKind::KT_BLOCK => {
                format_brace_body(node, self.source, self.comments, |child| {
                    self.format_node(child, depth + 1)
                })
            }
            SyntaxKind::KT_MODIFIER_LIST => self.format_modifier_list(node, depth + 1),
            SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_OBJECT_LITERAL
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_TYPEALIAS_DECL
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            | SyntaxKind::KT_INIT_BLOCK
            | SyntaxKind::KT_ENUM_ENTRY
            | SyntaxKind::KT_PRIMARY_CONSTRUCTOR
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR => self.format_declaration(node, depth + 1),
            SyntaxKind::KT_PROPERTY_DECL => self.format_property_decl(node, depth + 1),
            SyntaxKind::KT_DESTRUCTURING_DECL => {
                let bracketed = node
                    .children_with_tokens()
                    .find_map(|el| first_sig_token(&el))
                    .is_some_and(|token| token.kind() == SyntaxKind::L_BRACKET);
                let (open, close) = if bracketed {
                    (SyntaxKind::L_BRACKET, SyntaxKind::R_BRACKET)
                } else {
                    (SyntaxKind::L_PAREN, SyntaxKind::R_PAREN)
                };
                format_delimited_list(node, open, close, self.comments, |child| {
                    self.format_node(child, depth + 1)
                })
            }
            SyntaxKind::KT_PARAM_LIST | SyntaxKind::KT_CLASS_PARAM_LIST => format_delimited_list(
                node,
                SyntaxKind::L_PAREN,
                SyntaxKind::R_PAREN,
                self.comments,
                |child| self.format_node(child, depth + 1),
            ),
            SyntaxKind::KT_VALUE_ARG_LIST => self.format_value_arg_list(node, depth + 1),
            SyntaxKind::KT_TYPE_PARAM_LIST | SyntaxKind::KT_TYPE_ARG_LIST => format_delimited_list(
                node,
                SyntaxKind::LT,
                SyntaxKind::GT,
                self.comments,
                |child| self.format_node(child, depth + 1),
            ),
            SyntaxKind::KT_COLLECTION_LITERAL_EXPR => format_delimited_list(
                node,
                SyntaxKind::L_BRACKET,
                SyntaxKind::R_BRACKET,
                self.comments,
                |child| self.format_node(child, depth + 1),
            ),
            SyntaxKind::KT_LAMBDA_EXPR => self.format_lambda(node, depth + 1),
            SyntaxKind::KT_WHEN_EXPR => self.format_when_expr(node, depth + 1),
            SyntaxKind::KT_WHEN_ENTRY => self.format_when_entry(node, depth + 1),
            SyntaxKind::KT_WHEN_CONDITION => self.format_when_condition(node, depth + 1),
            SyntaxKind::KT_IF_EXPR => return self.format_if_chain(node, depth),
            SyntaxKind::KT_DO_WHILE_STMT => self.format_do_while(node, depth + 1),
            SyntaxKind::KT_TRY_EXPR => self.format_try_expr(node, depth + 1),
            SyntaxKind::KT_BINARY_EXPR => return self.format_binary_chain(node, depth),
            SyntaxKind::KT_INFIX_EXPR | SyntaxKind::KT_ELVIS_EXPR => {
                self.format_spaced_infix(node, depth + 1)
            }
            SyntaxKind::KT_IS_EXPR | SyntaxKind::KT_IN_EXPR => {
                self.format_is_or_in(node, depth + 1)
            }
            SyntaxKind::KT_DOT_EXPR
            | SyntaxKind::KT_SAFE_ACCESS_EXPR
            | SyntaxKind::KT_CALL_EXPR => return self.format_call_chain(node, depth),
            SyntaxKind::KT_POSTFIX_EXPR
            | SyntaxKind::KT_SPREAD_EXPR
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_INDEX_EXPR
            | SyntaxKind::KT_CALLABLE_REF
            | SyntaxKind::KT_LABEL
            | SyntaxKind::KT_RANGE_EXPR
            | SyntaxKind::KT_USER_TYPE => self.format_tight_children(node, depth + 1),
            SyntaxKind::KT_JUMP_EXPR | SyntaxKind::KT_THIS_EXPR | SyntaxKind::KT_SUPER_EXPR => {
                self.format_jump_or_receiver(node, depth + 1)
            }
            SyntaxKind::KT_LABELED_EXPR => self.format_labeled_expr(node, depth + 1),
            SyntaxKind::KT_ANNOTATED_EXPR => self.format_annotated_expr(node, depth + 1),
            SyntaxKind::KT_ANNOTATION | SyntaxKind::KT_ANNOTATION_ENTRY => {
                self.format_annotation(node, depth + 1)
            }
            SyntaxKind::KT_TYPE_CONSTRAINT => self.format_colon_spaced(node, depth + 1),
            SyntaxKind::KT_PAREN_EXPR | SyntaxKind::KT_PAREN_TYPE => format_delimited_list(
                node,
                SyntaxKind::L_PAREN,
                SyntaxKind::R_PAREN,
                self.comments,
                |child| self.format_node(child, depth + 1),
            ),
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
        let of_declaration = modifies_declaration(node);

        let mut out = Vec::with_capacity(children.len() * 2);
        let mut saw_keyword = false;

        for (idx, child) in children.iter().enumerate() {
            if idx > 0 {
                let prev_is_ann = of_declaration
                    && !saw_keyword
                    && matches!(
                        children[idx - 1],
                        NodeOrToken::Node(ref n)
                            if matches!(
                                n.kind(),
                                SyntaxKind::KT_ANNOTATION | SyntaxKind::KT_ANNOTATION_ENTRY
                            )
                    );
                if prev_is_ann {
                    out.push(hard_line());
                } else {
                    out.push(line_suffix_boundary());
                    out.push(space());
                }
            }
            match child {
                NodeOrToken::Node(n) => {
                    if !matches!(
                        n.kind(),
                        SyntaxKind::KT_ANNOTATION | SyntaxKind::KT_ANNOTATION_ENTRY
                    ) {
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
                    && prev_node.kind() == SyntaxKind::KT_MODIFIER_LIST
                    && modifies_declaration(prev_node)
                    && modifier_list_only_annotations(prev_node)
                {
                    out.push(hard_line());
                } else {
                    if !allows_preceding_line_suffix(child) {
                        out.push(line_suffix_boundary());
                    }
                    if kt_declaration_needs_space(node.kind(), prev_el, child, self.comments) {
                        out.push(space());
                    }
                }
            }

            self.push_element(child, depth, &mut out);
            prev = Some(child);
        }

        list(out)
    }

    fn format_property_decl(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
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

            if let NodeOrToken::Node(n) = child
                && matches!(
                    n.kind(),
                    SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER | SyntaxKind::KT_BACKING_FIELD
                )
            {
                out.push(indent(list(vec![hard_line(), self.format_node(n, depth)])));
                prev = Some(child);
                continue;
            }

            if let Some(prev_el) = prev {
                if let NodeOrToken::Node(prev_node) = prev_el
                    && prev_node.kind() == SyntaxKind::KT_MODIFIER_LIST
                    && modifies_declaration(prev_node)
                    && modifier_list_only_annotations(prev_node)
                {
                    out.push(hard_line());
                } else {
                    if !allows_preceding_line_suffix(child) {
                        out.push(line_suffix_boundary());
                    }
                    if kt_declaration_needs_space(
                        SyntaxKind::KT_PROPERTY_DECL,
                        prev_el,
                        child,
                        self.comments,
                    ) {
                        out.push(space());
                    }
                }
            }

            self.push_element(child, depth, &mut out);
            prev = Some(child);
        }

        list(out)
    }

    fn format_when_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let lbrace_pos = children
            .iter()
            .position(|el| matches!(el, NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_BRACE));
        let Some(lb) = lbrace_pos else {
            return format_children_spaced(node, self.comments, |child| {
                self.format_node(child, depth)
            });
        };

        let mut out = Vec::new();
        // `when` and optional `(subject)`
        for (idx, item) in children[..lb].iter().enumerate() {
            if idx > 0 {
                out.push(line_suffix_boundary());
                out.push(space());
            }
            self.push_element(item, depth, &mut out);
        }

        out.push(line_suffix_boundary());
        out.push(space());
        self.push_element(&children[lb], depth, &mut out);

        let rest = &children[lb + 1..];
        let mut close_brace: Option<SyntaxToken> = None;
        let mut entries: Vec<SyntaxElement> = Vec::new();
        for item in rest {
            match item {
                NodeOrToken::Token(t) if t.kind() == SyntaxKind::R_BRACE => {
                    if let Some(prev) = close_brace.replace(t.clone()) {
                        entries.push(NodeOrToken::Token(prev));
                    }
                }
                _ => entries.push(item.clone()),
            }
        }

        if !entries.is_empty() {
            let mut body = vec![hard_line()];
            let mut prev_node: Option<SyntaxNode> = None;
            for (idx, item) in entries.iter().enumerate() {
                if matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::SEMICOLON) {
                    self.push_element(item, depth, &mut body);
                    continue;
                }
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
            out.push(hard_line());
        }

        if let Some(ref close) = close_brace {
            out.push(format_token(close, self.comments));
        }
        expand_group(list(out))
    }

    fn format_when_entry(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let has_arrow = node
            .children_with_tokens()
            .any(|child| child.kind() == SyntaxKind::ARROW);
        let mut prev: Option<SyntaxNode> = None;
        format_children_spaced(node, self.comments, |child| {
            let formatted = self.format_node(child, depth);
            // Without its `->`, only a line break keeps a condition apart from
            // the code below it: `f` and `()` would join into a call.
            let apart = !has_arrow
                && prev
                    .replace(child.clone())
                    .is_some_and(|prev| newlines_between_nodes(&prev, child, self.comments) > 0);
            if apart {
                list(vec![hard_line(), formatted])
            } else {
                formatted
            }
        })
    }

    fn format_when_condition(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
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
                    if needs_space_between_elements(prev, item, self.comments) {
                        out.push(space());
                    }
                }
            }
            self.push_element(item, depth, &mut out);
        }
        list(out)
    }

    /// Formats `if (...) ... else if (...) ... else ...` iteratively
    /// (`REQ-9889`).
    fn format_if_chain(&self, root_if: &SyntaxNode, depth: usize) -> FormatElement {
        let mut out = Vec::new();
        let mut current = Some(root_if.clone());
        let mut trailing_nodes: Vec<SyntaxNode> = Vec::new();

        while let Some(if_node) = current.take() {
            out.extend(self.comments.format_leading(&if_node));
            trailing_nodes.push(if_node.clone());

            let children = significant_children(&if_node);
            let else_pos = children.iter().position(
                |el| matches!(el, NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_ELSE_KW),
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
                for item in &head_and_then[rp + 1..] {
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
                self.push_element(&else_slice[0], depth + 1, &mut out);

                if let Some(after_else) = else_slice.get(1) {
                    out.push(line_suffix_boundary());
                    out.push(space());
                    if else_slice.len() == 2
                        && let NodeOrToken::Node(next_if) = after_else
                        && next_if.kind() == SyntaxKind::KT_IF_EXPR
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

    fn format_do_while(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                let is_while =
                    matches!(item, NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_WHILE_KW);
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

    fn format_try_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = significant_children(node);
        let mut out = Vec::with_capacity(children.len() * 2);
        for (idx, item) in children.iter().enumerate() {
            if idx > 0 {
                let prev = &children[idx - 1];
                let is_clause = matches!(
                    item,
                    NodeOrToken::Node(n)
                        if matches!(
                            n.kind(),
                            SyntaxKind::KT_CATCH_CLAUSE | SyntaxKind::KT_FINALLY_CLAUSE
                        )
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

fn is_top_level_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_TYPEALIAS_DECL
    )
}

/// Whether `mod_list` holds the modifiers of a declaration rather than those of
/// a type that the declaration writes after its keyword.
fn modifies_declaration(mod_list: &SyntaxNode) -> bool {
    mod_list
        .parent()
        .is_some_and(|parent| is_decl_modifier_parent(parent.kind()))
        && !std::iter::successors(mod_list.prev_sibling_or_token(), |element| {
            element.prev_sibling_or_token()
        })
        .any(|element| {
            element
                .as_token()
                .is_some_and(|token| !token.kind().is_trivia())
        })
}

fn is_decl_modifier_parent(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_PROPERTY_DECL
            | SyntaxKind::KT_TYPEALIAS_DECL
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
    )
}

fn modifier_list_only_annotations(mod_list: &SyntaxNode) -> bool {
    let children = significant_children(mod_list);
    !children.is_empty()
        && children.iter().all(|el| {
            matches!(
                el,
                NodeOrToken::Node(n)
                    if matches!(
                        n.kind(),
                        SyntaxKind::KT_ANNOTATION | SyntaxKind::KT_ANNOTATION_ENTRY
                    )
            )
        })
}

fn kt_declaration_needs_space(
    parent_kind: SyntaxKind,
    prev: &SyntaxElement,
    next: &SyntaxElement,
    comments: &Comments,
) -> bool {
    if next.kind() == SyntaxKind::KT_DESTRUCTURING_DECL {
        return true;
    }
    // A supertype list owns its colon. Type annotations keep the colon tight.
    if first_sig_token(next).is_some_and(|token| token.kind() == SyntaxKind::COLON) {
        return matches!(
            parent_kind,
            SyntaxKind::KT_CLASS_DECL
                | SyntaxKind::KT_OBJECT_DECL
                | SyntaxKind::KT_OBJECT_LITERAL
                | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
        );
    }
    // No space between a name and its type parameters or parameter list, or
    // between `KT_RECEIVER_TYPE` and `.`, or between `.` and member name.
    if matches!(
        next,
        NodeOrToken::Node(n)
            if matches!(
                n.kind(),
                SyntaxKind::KT_PARAM_LIST
                    | SyntaxKind::KT_CLASS_PARAM_LIST
                    | SyntaxKind::KT_VALUE_ARG_LIST
                    | SyntaxKind::KT_TYPE_PARAM_LIST
            )
    ) {
        if matches!(
            prev,
            NodeOrToken::Node(p)
                if matches!(p.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF)
        ) {
            return false;
        }
        // `fun <T> foo()` has a space between `fun` and `<T>`.
        if matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_FUN_KW)
            && matches!(next, NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        {
            return true;
        }
        // `constructor(x: Int)` has no space before `(`.
        if matches!(prev, NodeOrToken::Token(t) if t.text() == "constructor") {
            return false;
        }
    }
    // `class Foo(x: Int)` has no space between `Foo` / `<T>` and primary constructor
    // when the primary constructor has no modifiers or `constructor` keyword.
    if matches!(next, NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        && first_sig_token(next).is_some_and(|t| t.kind() == SyntaxKind::L_PAREN)
    {
        return false;
    }
    // Space after `KT_TYPE_PARAM_LIST` in `fun <T> Foo<T>.bar()`.
    if parent_kind == SyntaxKind::KT_FUN_DECL
        && matches!(prev, NodeOrToken::Node(p) if p.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
    {
        let next_first = first_sig_token(next).map(|t| t.kind());
        return next_first.is_some_and(|k| is_word_like(k) || k == SyntaxKind::L_PAREN);
    }
    // Space after `KT_MODIFIER_LIST` before `(` or word.
    if matches!(prev, NodeOrToken::Node(p) if p.kind() == SyntaxKind::KT_MODIFIER_LIST) {
        return last_sig_token(prev).is_some();
    }
    needs_space_between_elements(prev, next, comments)
}
