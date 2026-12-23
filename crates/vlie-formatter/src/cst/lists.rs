// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared Java and Kotlin layouts for brace bodies and delimited lists.

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::{SyntaxNode, SyntaxToken};

use crate::comments::Comments;
use crate::ir::{
    FormatElement, best_fitting, empty_line, expand_group, group, hard_line, indent,
    line_suffix_boundary, list, soft_line, soft_line_or_space, space,
};

use super::{
    SyntaxElement, allows_preceding_line_suffix, error_continues_line, format_token,
    last_sig_token, needs_space_between_elements, significant_children, verbatim_run,
};

/// Formats a brace-delimited block or body (`{ items... }`) with line breaks
/// between items and single preserved blank lines where the source had one.
pub(crate) fn format_brace_body<F>(
    node: &SyntaxNode,
    source: &str,
    comments: &Comments,
    mut format_child: F,
) -> FormatElement
where
    F: FnMut(&SyntaxNode) -> FormatElement,
{
    let children = significant_children(node);
    let mut open_brace: Option<SyntaxToken> = None;
    let mut close_brace: Option<SyntaxToken> = None;
    let mut items: Vec<SyntaxElement> = Vec::new();
    // Recovery can put a broken header region inside the body, before its `{`.
    let mut header: Vec<SyntaxElement> = Vec::new();

    for child in children {
        match &child {
            NodeOrToken::Token(tok)
                if tok.kind() == SyntaxKind::L_BRACE
                    && open_brace.is_none()
                    && items.iter().all(|item| item.kind() == SyntaxKind::ERROR) =>
            {
                header = std::mem::take(&mut items);
                open_brace = Some(tok.clone());
            }
            NodeOrToken::Token(tok) if tok.kind() == SyntaxKind::R_BRACE => {
                if let Some(prev_close) = close_brace.replace(tok.clone()) {
                    items.push(NodeOrToken::Token(prev_close));
                }
            }
            _ => items.push(child),
        }
    }

    let mut out = Vec::new();
    if !header.is_empty() {
        if let Some(span) = verbatim_run(&header, source, comments) {
            out.push(span);
        } else {
            out.extend(
                header
                    .iter()
                    .filter_map(NodeOrToken::as_node)
                    .map(&mut format_child),
            );
        }
        out.push(line_suffix_boundary());
        out.push(space());
    }
    if let Some(ref open) = open_brace {
        out.push(format_token(open, comments));
    }

    if items.is_empty() {
        if open_brace
            .as_ref()
            .is_some_and(|tok| comments.has_token_trailing(tok))
        {
            out.push(hard_line());
        }
    } else {
        let mut body = vec![hard_line()];
        let (entries, members) = items.split_at(enum_entry_count(node.kind(), &items));
        if !entries.is_empty() {
            body.push(enum_entries(entries, source, comments, &mut format_child));
            if !members.is_empty() {
                body.push(empty_line());
            }
        }
        let mut prev_node: Option<SyntaxNode> = None;
        let newlines_end_statements = matches!(
            node.kind(),
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_CLASS_BODY
        );
        let runs =
            members.chunk_by(|a, b| a.kind() == SyntaxKind::ERROR && b.kind() == SyntaxKind::ERROR);
        for (idx, run) in runs.enumerate() {
            let item = &run[0];
            if idx > 0 && item.kind() != SyntaxKind::SEMICOLON {
                let blank = match (&prev_node, item) {
                    (Some(prev), NodeOrToken::Node(curr)) => {
                        crate::comments::newlines_between_nodes(prev, curr, comments) >= 2
                    }
                    _ => false,
                };
                if blank {
                    body.push(empty_line());
                } else if newlines_end_statements
                    && error_continues_line(prev_node.as_ref(), item, comments)
                {
                    body.push(space());
                } else {
                    body.push(hard_line());
                }
            }
            if let Some(span) = verbatim_run(run, source, comments) {
                body.push(span);
                prev_node = run.last().and_then(NodeOrToken::as_node).cloned();
                continue;
            }
            for item in run {
                match item {
                    NodeOrToken::Node(child) => {
                        body.push(format_child(child));
                        prev_node = Some(child.clone());
                    }
                    NodeOrToken::Token(tok) => {
                        body.push(format_token(tok, comments));
                        prev_node = None;
                    }
                }
            }
        }
        out.push(indent(list(body)));
        out.push(hard_line());
    }

    if let Some(ref close) = close_brace {
        out.push(format_token(close, comments));
    }

    expand_group(list(out))
}

/// Java stores separators directly in the body. Kotlin usually includes
/// the separator in the entry, except after a trailing comma.
fn enum_entry_count(body: SyntaxKind, items: &[SyntaxElement]) -> usize {
    match body {
        SyntaxKind::ENUM_BODY => items
            .iter()
            .position(|item| item.kind() == SyntaxKind::SEMICOLON)
            .map_or(items.len(), |index| index + 1),
        SyntaxKind::KT_CLASS_BODY => {
            let Some(last) = items
                .iter()
                .rposition(|item| item.kind() == SyntaxKind::KT_ENUM_ENTRY)
            else {
                return 0;
            };
            let end = last + 1;
            end + usize::from(
                items
                    .get(end)
                    .is_some_and(|item| item.kind() == SyntaxKind::SEMICOLON),
            )
        }
        _ => 0,
    }
}

fn enum_entries(
    entries: &[SyntaxElement],
    source: &str,
    comments: &Comments,
    format_child: &mut impl FnMut(&SyntaxNode) -> FormatElement,
) -> FormatElement {
    // During class member recovery a call can parse as an enum entry
    // between errors. Only comma-separated entries have reliable boundaries.
    if entries
        .iter()
        .any(|entry| entry.kind() == SyntaxKind::ERROR)
        && let Some(span) = verbatim_run(entries, source, comments)
    {
        return span;
    }
    let multiline = entries
        .iter()
        .filter_map(NodeOrToken::as_node)
        .any(|entry| {
            entry.children().any(|child| {
                matches!(
                    child.kind(),
                    SyntaxKind::CLASS_BODY | SyntaxKind::KT_CLASS_BODY
                )
            }) || comments.has_leading(entry)
                || !comments.trailing_comments(entry).is_empty()
                || entry.descendants_with_tokens().any(|el| {
                    matches!(
                        el.kind(),
                        SyntaxKind::LINE_COMMENT
                            | SyntaxKind::BLOCK_COMMENT
                            | SyntaxKind::DOC_COMMENT
                    )
                })
        });
    let mut parts = Vec::new();
    for (index, item) in entries.iter().enumerate() {
        if index > 0 {
            let prev = &entries[index - 1];
            if last_sig_token(prev).is_some_and(|token| token.kind() == SyntaxKind::COMMA)
                && item.kind() != SyntaxKind::SEMICOLON
            {
                parts.push(if multiline {
                    hard_line()
                } else {
                    soft_line_or_space()
                });
            } else if !allows_preceding_line_suffix(item) {
                parts.push(line_suffix_boundary());
                if needs_space_between_elements(prev, item, comments) {
                    parts.push(space());
                }
            }
        }
        parts.push(match item {
            NodeOrToken::Node(node) => format_child(node),
            NodeOrToken::Token(token) => format_token(token, comments),
        });
    }
    group(list(parts))
}

/// A single block-like argument can share the parentheses' lines unless
/// an attached comment needs a break at either edge.
pub(crate) fn format_argument_list(
    node: &SyntaxNode,
    comments: &Comments,
    can_hug: impl FnOnce(&SyntaxNode) -> bool,
    format_child: impl FnMut(&SyntaxNode) -> FormatElement,
) -> FormatElement {
    format_list(
        node,
        (SyntaxKind::L_PAREN, SyntaxKind::R_PAREN),
        comments,
        can_hug,
        format_child,
    )
}

/// Formats a comma-separated delimited list (`(...)`, `[...]`, `<...>`) using
/// a collapsible [`FormatElement::Group`] that breaks onto indented lines when
/// exceeding remaining line width (`REQ-8207`).
pub(crate) fn format_delimited_list<F>(
    node: &SyntaxNode,
    open_kind: SyntaxKind,
    close_kind: SyntaxKind,
    comments: &Comments,
    format_child: F,
) -> FormatElement
where
    F: FnMut(&SyntaxNode) -> FormatElement,
{
    format_list(
        node,
        (open_kind, close_kind),
        comments,
        |_| false,
        format_child,
    )
}

fn format_list(
    node: &SyntaxNode,
    (open_kind, close_kind): (SyntaxKind, SyntaxKind),
    comments: &Comments,
    can_hug: impl FnOnce(&SyntaxNode) -> bool,
    mut format_child: impl FnMut(&SyntaxNode) -> FormatElement,
) -> FormatElement {
    let children = significant_children(node);
    if let [
        NodeOrToken::Token(open),
        NodeOrToken::Node(arg),
        NodeOrToken::Token(close),
    ] = children.as_slice()
        && open.kind() == open_kind
        && close.kind() == close_kind
        && can_hug(arg)
        && !comments.has_token_trailing(open)
        && !comments.has_leading(arg)
        && !comments.has_trailing_line_break(arg)
    {
        let open = format_token(open, comments);
        let arg = format_child(arg);
        let close = format_token(close, comments);
        // Both layouts reuse the same lowered argument and delimiters.
        let hugged = list(vec![open.clone(), arg.clone(), close.clone()]);
        let broken = list(vec![
            open,
            indent(list(vec![hard_line(), arg])),
            hard_line(),
            close,
        ]);
        return best_fitting(vec![hugged, broken]);
    }

    let mut open_tok: Option<SyntaxToken> = None;
    let mut close_tok: Option<SyntaxToken> = None;
    let mut prefix: Vec<SyntaxElement> = Vec::new();
    let mut inner: Vec<SyntaxElement> = Vec::new();

    for child in children {
        match &child {
            NodeOrToken::Token(tok) if tok.kind() == open_kind && open_tok.is_none() => {
                open_tok = Some(tok.clone());
                // The annotations of a parenthesized Kotlin type come first.
                prefix = std::mem::take(&mut inner);
            }
            NodeOrToken::Token(tok) if tok.kind() == close_kind => {
                if let Some(prev) = close_tok.replace(tok.clone()) {
                    inner.push(NodeOrToken::Token(prev));
                }
            }
            _ => inner.push(child),
        }
    }

    let mut out = Vec::new();
    for (idx, item) in prefix.iter().enumerate() {
        out.push(match item {
            NodeOrToken::Node(child) => format_child(child),
            NodeOrToken::Token(tok) => format_token(tok, comments),
        });
        let next = prefix
            .get(idx + 1)
            .cloned()
            .or_else(|| open_tok.clone().map(NodeOrToken::Token));
        if let Some(next) = next {
            out.push(line_suffix_boundary());
            if needs_space_between_elements(item, &next, comments) {
                out.push(space());
            }
        }
    }
    if let Some(ref open) = open_tok {
        out.push(format_token(open, comments));
    }

    if !inner.is_empty() {
        let mut body = vec![soft_line()];
        for (idx, item) in inner.iter().enumerate() {
            if idx > 0 {
                let prev = &inner[idx - 1];
                if matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA || t.kind() == SyntaxKind::SEMICOLON)
                {
                    body.push(soft_line_or_space());
                } else if !allows_preceding_line_suffix(item) {
                    body.push(line_suffix_boundary());
                    if needs_space_between_elements(prev, item, comments) {
                        body.push(space());
                    }
                }
            }
            match item {
                NodeOrToken::Node(child) => body.push(format_child(child)),
                NodeOrToken::Token(tok) => body.push(format_token(tok, comments)),
            }
        }
        out.push(indent(list(body)));
        out.push(soft_line());
    }

    if let Some(ref close) = close_tok {
        out.push(format_token(close, comments));
    }

    group(list(out))
}
