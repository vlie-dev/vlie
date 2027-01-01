// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared Java and Kotlin layouts for brace bodies and delimited lists.

use rowan::NodeOrToken;
use vlie_syntax::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

use crate::comments::newlines_between;
use crate::ir::{
    FormatElement, best_fitting, empty_line, expand_group, group, hard_line, indent, list,
    soft_line, soft_line_or_space,
};

use super::sequence::ItemRules;
use super::{Frontend, Gap, SyntaxElement, format_token, last_sig_token, verbatim_run};

/// The children of a delimited node, split at its delimiters.
pub(crate) struct Delimited {
    /// What stands before the opening delimiter: the annotations of a
    /// parenthesized Kotlin type, or a region that recovery put there.
    pub(crate) before: Vec<SyntaxElement>,
    pub(crate) open: Option<SyntaxToken>,
    pub(crate) inner: Vec<SyntaxElement>,
    /// The closing delimiter and what recovery put after it. Empty when the
    /// source has no closing delimiter.
    pub(crate) tail: Vec<SyntaxElement>,
}

impl Delimited {
    pub(crate) fn new(
        mut children: Vec<SyntaxElement>,
        (open_kind, close_kind): (SyntaxKind, SyntaxKind),
    ) -> Self {
        let opening = children.iter().enumerate().find_map(|(index, child)| {
            let token = child.as_token().filter(|token| token.kind() == open_kind)?;
            Some((index, token.clone()))
        });
        let (before, open) = match opening {
            Some((index, open)) => {
                let inner = children.split_off(index + 1);
                let mut before = std::mem::replace(&mut children, inner);
                before.truncate(index);
                (before, Some(open))
            }
            None => (Vec::new(), None),
        };
        let close = children
            .iter()
            .rposition(|child| child.kind() == close_kind)
            .unwrap_or(children.len());
        let tail = children.split_off(close);
        Self {
            before,
            open,
            inner: children,
            tail,
        }
    }

    /// Emits the closing delimiter. What follows it keeps its line breaks.
    pub(crate) fn push_tail<F: Frontend>(
        &self,
        frontend: &F,
        depth: usize,
        out: &mut Vec<FormatElement>,
    ) {
        let gap = |prev: &SyntaxElement, next: &SyntaxElement| {
            if newlines_between(prev, next, frontend.comments()) > 0 {
                Gap::Line
            } else {
                frontend.spacing(prev, next)
            }
        };
        frontend.push_sequence(&self.tail, depth, gap, out);
    }
}

/// Formats a brace-delimited block or body (`{ items... }`) with line breaks
/// between items and single preserved blank lines where the source had one.
pub(crate) fn brace_body<F: Frontend>(
    frontend: &F,
    node: &SyntaxNode,
    depth: usize,
) -> FormatElement {
    let comments = frontend.comments();
    let parts = Delimited::new(
        frontend.children(node),
        (SyntaxKind::L_BRACE, SyntaxKind::R_BRACE),
    );
    let mut out = Vec::new();
    frontend.push_sequence(&parts.before, depth, |_, _| Gap::Space, &mut out);
    if let Some(open) = &parts.open {
        let has_trailing_comment = comments.has_token_trailing(open);
        let open = NodeOrToken::Token(open.clone());
        if !parts.before.is_empty() {
            frontend.push_gap(Gap::Space, &open, &mut out);
        }
        out.push(frontend.format_element(&open, depth));
        if parts.inner.is_empty() && has_trailing_comment {
            out.push(hard_line());
        }
    }

    if !parts.inner.is_empty() {
        let mut body = vec![hard_line()];
        let (entries, members) = parts
            .inner
            .split_at(enum_entry_count(node.kind(), &parts.inner));
        if !entries.is_empty() {
            body.push(enum_entries(frontend, entries, depth));
            if !members.is_empty() {
                body.push(empty_line());
            }
        }
        let rules = ItemRules::preserving(matches!(
            node.kind(),
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_CLASS_BODY
        ));
        frontend.push_items(members, depth, rules, &mut body);
        out.push(indent(list(body)));
    }

    if !parts.tail.is_empty() {
        if !parts.inner.is_empty() {
            out.push(hard_line());
        }
        parts.push_tail(frontend, depth, &mut out);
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

fn enum_entries<F: Frontend>(
    frontend: &F,
    entries: &[SyntaxElement],
    depth: usize,
) -> FormatElement {
    let comments = frontend.comments();
    // During class member recovery a call can parse as an enum entry
    // between errors. Only comma-separated entries have reliable boundaries.
    if entries
        .iter()
        .any(|entry| entry.kind() == SyntaxKind::ERROR)
        && let Some(span) = verbatim_run(entries, frontend.source(), comments)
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
                || comments.has_trailing(entry)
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
    frontend.push_sequence(
        entries,
        depth,
        |prev, next| {
            let after_comma =
                last_sig_token(prev).is_some_and(|token| token.kind() == SyntaxKind::COMMA);
            match (
                after_comma && next.kind() != SyntaxKind::SEMICOLON,
                multiline,
            ) {
                (true, true) => Gap::Line,
                (true, false) => Gap::SoftLineOrSpace,
                (false, _) => frontend.spacing(prev, next),
            }
        },
        &mut parts,
    );
    group(list(parts))
}

/// Formats an argument list. A single block-like argument that `can_hug`
/// accepts can share the parentheses' lines, unless an attached comment needs
/// a break at either edge.
pub(crate) fn argument_list<F: Frontend>(
    frontend: &F,
    node: &SyntaxNode,
    depth: usize,
    can_hug: impl FnOnce(&SyntaxNode) -> bool,
) -> FormatElement {
    let comments = frontend.comments();
    let delimiters = (SyntaxKind::L_PAREN, SyntaxKind::R_PAREN);
    let children = frontend.children(node);
    if let [
        NodeOrToken::Token(open),
        NodeOrToken::Node(arg),
        NodeOrToken::Token(close),
    ] = children.as_slice()
        && (open.kind(), close.kind()) == delimiters
        && can_hug(arg)
        && !comments.has_token_trailing(open)
        && !comments.has_leading(arg)
        && !comments.has_trailing_line_break(arg)
    {
        let open = format_token(open, comments);
        let arg = frontend.format_node(arg, depth);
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
    delimited_list(frontend, children, delimiters, depth, soft_line)
}

/// Formats a comma-separated delimited list (`(...)`, `[...]`, `<...>`,
/// `{...}`) as a group that breaks onto indented lines when it exceeds the
/// remaining line width (`REQ-8207`), with `edge` inside the delimiters.
pub(crate) fn delimited_list<F: Frontend>(
    frontend: &F,
    children: Vec<SyntaxElement>,
    delimiters: (SyntaxKind, SyntaxKind),
    depth: usize,
    edge: fn() -> FormatElement,
) -> FormatElement {
    let parts = Delimited::new(children, delimiters);
    let spacing = |prev: &SyntaxElement, next: &SyntaxElement| frontend.spacing(prev, next);
    let mut out = Vec::new();
    // The parameter of `x -> y` has no delimiters to break at.
    if parts.open.is_none() && parts.tail.is_empty() {
        frontend.push_sequence(&parts.inner, depth, spacing, &mut out);
        return list(out);
    }
    let mut head = parts.before.clone();
    head.extend(parts.open.clone().map(NodeOrToken::Token));
    frontend.push_sequence(&head, depth, spacing, &mut out);

    if !parts.inner.is_empty() {
        let mut body = vec![edge()];
        frontend.push_sequence(
            &parts.inner,
            depth,
            |prev, next| {
                if matches!(prev.kind(), SyntaxKind::COMMA | SyntaxKind::SEMICOLON) {
                    Gap::SoftLineOrSpace
                } else {
                    spacing(prev, next)
                }
            },
            &mut body,
        );
        out.push(indent(list(body)));
        if !parts.tail.is_empty() {
            out.push(edge());
        }
    }

    parts.push_tail(frontend, depth, &mut out);

    group(list(out))
}

/// The edge of a list whose delimiters stand apart from its elements.
pub(crate) fn spaced_edge() -> FormatElement {
    soft_line_or_space()
}
