// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Layouts of the constructs that nest once per link: operator chains, call
//! chains and `else if` ladders. Each is lowered with a loop, so a long chain
//! never grows the call stack (`REQ-9889`).

use rowan::NodeOrToken;
use vlie_syntax::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::ir::{FormatElement, group, indent, list, soft_line};

use super::{Frontend, Gap, SyntaxElement, wrap_comments};

/// How a language writes a chain of calls and member accesses.
pub(crate) struct CallChain {
    /// The kinds of the nodes that extend a receiver, their first child.
    pub(crate) links: &'static [SyntaxKind],
    /// The tokens that start a member access.
    pub(crate) dots: &'static [SyntaxKind],
    /// Whether a space goes in front of an element of a link, as before a
    /// trailing lambda.
    pub(crate) spaced: fn(&SyntaxElement) -> bool,
}

/// Formats a left-nested chain of `root.kind()` nodes as one group. `gap`
/// says what goes around an operator.
pub(crate) fn operator_chain<F: Frontend>(
    frontend: &F,
    root: &SyntaxNode,
    depth: usize,
    gap: impl Fn(&SyntaxElement, &SyntaxElement) -> Gap,
) -> FormatElement {
    let comments = frontend.comments();
    let mut links: Vec<(SyntaxNode, Vec<SyntaxElement>)> = Vec::new();
    let mut next = Some((root.clone(), frontend.children(root)));
    while let Some((node, children)) = next.take() {
        if let Some(NodeOrToken::Node(left)) = children.first()
            && left.kind() == root.kind()
            && children.len() >= 2
        {
            next = frontend
                .unwrapped(left)
                .map(|children| (left.clone(), children));
        }
        links.push((node, children));
    }

    let mut out = Vec::new();
    for (node, _) in &links {
        out.extend(comments.format_leading(node));
    }

    let mut chain = Vec::new();
    let mut operators = Vec::new();
    for (index, (node, children)) in links.iter().rev().enumerate() {
        // The root and each unwrapped left link were selected as a
        // significant child, so each has at least one significant child.
        let Some((left, rest)) = children.split_first() else {
            continue;
        };
        if index == 0 {
            chain.push(frontend.format_element(left, depth));
        }
        if let Some(operator) = rest.first() {
            frontend.push_gap(gap(left, operator), operator, &mut operators);
        }
        frontend.push_sequence(rest, depth, &gap, &mut operators);
        if node != root {
            operators.extend(comments.format_trailing(node));
        }
    }
    if !operators.is_empty() {
        chain.push(indent(list(operators)));
    }
    out.push(group(list(chain)));
    out.extend(comments.format_trailing(root));
    list(out)
}

/// Formats chained calls and member accesses, breaking before each dot when a
/// chain of two or more exceeds the line width (`REQ-8211`).
pub(crate) fn call_chain<F: Frontend>(
    frontend: &F,
    root: &SyntaxNode,
    depth: usize,
    rules: &CallChain,
) -> FormatElement {
    let comments = frontend.comments();
    let is_dot = |element: &SyntaxElement| rules.dots.contains(&element.kind());
    let mut links: Vec<(SyntaxNode, Vec<SyntaxElement>)> = Vec::new();
    let mut receiver = root.clone();
    while rules.links.contains(&receiver.kind())
        && let Some(children) = frontend.unwrapped(&receiver)
    {
        let mut children = children.into_iter();
        let (Some(NodeOrToken::Node(inner)), rest) = (children.next(), children) else {
            break;
        };
        let rest: Vec<_> = rest.collect();
        if rest.is_empty() {
            break;
        }
        links.push((receiver, rest));
        receiver = inner;
    }
    if links.is_empty() {
        return wrap_comments(root, comments, frontend.format_spaced(root, depth));
    }

    let dots = links.iter().filter(|(_, rest)| is_dot(&rest[0])).count();
    let break_before_dots = dots >= 2;

    let mut out = Vec::new();
    for (node, _) in &links {
        out.extend(comments.format_leading(node));
    }
    let mut chain = vec![frontend.format_node(&receiver, depth)];
    let mut steps = Vec::new();
    for (node, rest) in links.iter().rev() {
        // Each stored link has at least one element after its receiver.
        let first = &rest[0];
        if break_before_dots && is_dot(first) {
            steps.push(soft_line());
        } else {
            frontend.push_gap(Gap::space_if((rules.spaced)(first)), first, &mut steps);
        }
        frontend.push_sequence(
            rest,
            depth,
            |prev, next| {
                if (rules.spaced)(next) {
                    Gap::Space
                } else {
                    frontend.spacing(prev, next)
                }
            },
            &mut steps,
        );
        if node != root {
            steps.extend(comments.format_trailing(node));
        }
    }

    if break_before_dots {
        chain.push(indent(list(steps)));
        out.push(group(list(chain)));
    } else {
        chain.extend(steps);
        out.push(list(chain));
    }
    out.extend(comments.format_trailing(root));
    list(out)
}

/// Formats an `if` and the `else if` ladder below it, whose links have the
/// kind of `root` and follow `else_kind`.
pub(crate) fn if_ladder<F: Frontend>(
    frontend: &F,
    root: &SyntaxNode,
    depth: usize,
    else_kind: SyntaxKind,
) -> FormatElement {
    let comments = frontend.comments();
    let gap = |prev: &SyntaxElement, next: &SyntaxElement| {
        if next.kind() == else_kind {
            clause_gap(frontend, prev)
        } else if prev.kind() == else_kind || prev.kind() == SyntaxKind::R_PAREN {
            Gap::Space
        } else {
            frontend.spacing(prev, next)
        }
    };
    let mut out = Vec::new();
    let mut links = Vec::new();
    let mut current = Some((root.clone(), frontend.children(root)));
    while let Some((node, children)) = current.take() {
        out.extend(comments.format_leading(&node));
        let mut own = children.as_slice();
        if let [head @ .., keyword, NodeOrToken::Node(next)] = own
            && keyword.kind() == else_kind
            && next.kind() == root.kind()
            && let Some(children) = frontend.unwrapped(next)
        {
            own = &own[..=head.len()];
            current = Some((next.clone(), children));
        }
        frontend.push_sequence(own, depth, gap, &mut out);
        if let Some((next, _)) = &current {
            frontend.push_gap(Gap::Space, &NodeOrToken::Node(next.clone()), &mut out);
        }
        links.push(node);
    }
    for node in links.iter().rev() {
        out.extend(comments.format_trailing(node));
    }
    list(out)
}

/// What goes before a clause, such as `else` or `catch`, that follows `prev`:
/// a line break when a comment ends the line there.
pub(crate) fn clause_gap<F: Frontend + ?Sized>(frontend: &F, prev: &SyntaxElement) -> Gap {
    match prev {
        NodeOrToken::Node(node) if frontend.comments().has_trailing_line_break(node) => Gap::Line,
        _ => Gap::Space,
    }
}
