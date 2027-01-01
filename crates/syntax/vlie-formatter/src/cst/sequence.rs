// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The two ways a frontend lays out sibling elements: beside each other
//! ([`Frontend::push_sequence`]) and one per line ([`Frontend::push_items`]).
//!
//! Every list of children goes through one of them, so what holds for all
//! siblings has one owner: neighboring `ERROR` nodes print as one region
//! (`REQ-1422`), and a queued line comment ends its line before the next token
//! (`REQ-8203`).

use rowan::NodeOrToken;
use vlie_syntax::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::comments::{Comments, is_verbatim, newlines_between};
use crate::ir::{
    FormatElement, empty_line, hard_line, line_suffix_boundary, list, soft_line_or_space, space,
};

use super::{
    SyntaxElement, allows_preceding_line_suffix, clause_gap, format_token,
    needs_space_between_elements, significant_children, verbatim_run,
};

/// What a frontend puts between two siblings.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Gap {
    /// Nothing.
    Tight,
    /// One space.
    Space,
    /// A space, or a line break when the enclosing group breaks.
    SoftLineOrSpace,
    /// A line break.
    Line,
}

impl Gap {
    pub(crate) fn space_if(space: bool) -> Self {
        if space { Self::Space } else { Self::Tight }
    }
}

/// How the items of a one-per-line list relate.
#[derive(Copy, Clone)]
pub(crate) struct ItemRules {
    /// Whether a line break ends a statement, as in Kotlin.
    pub(crate) newlines_end_statements: bool,
    /// Whether two items always have a blank line between them.
    pub(crate) blank_between: fn(SyntaxKind, SyntaxKind) -> bool,
}

impl ItemRules {
    /// Items keep the blank lines the source has.
    pub(crate) fn preserving(newlines_end_statements: bool) -> Self {
        Self {
            newlines_end_statements,
            blank_between: |_, _| false,
        }
    }
}

/// A language's lowering from CST nodes to the document IR.
pub(crate) trait Frontend {
    /// The text the tree was parsed from.
    fn source(&self) -> &str;

    /// The comments of the tree.
    fn comments(&self) -> &Comments;

    /// Lowers `node`, which `depth` nodes enclose.
    fn format_node(&self, node: &SyntaxNode, depth: usize) -> FormatElement;

    fn format_element(&self, element: &SyntaxElement, depth: usize) -> FormatElement {
        match element {
            NodeOrToken::Node(node) => self.format_node(node, depth),
            NodeOrToken::Token(token) => format_token(token, self.comments()),
        }
    }

    /// The significant children of `node`.
    fn children(&self, node: &SyntaxNode) -> Vec<SyntaxElement> {
        significant_children(node, self.comments())
    }

    /// The children of `node` for a layout that takes `node` apart itself
    /// instead of passing it to [`Frontend::format_node`]. `None` for a node
    /// that prints as the source has it.
    fn unwrapped(&self, node: &SyntaxNode) -> Option<Vec<SyntaxElement>> {
        (!is_verbatim(node)).then(|| self.children(node))
    }

    /// The default spacing between two siblings.
    fn spacing(&self, prev: &SyntaxElement, next: &SyntaxElement) -> Gap {
        Gap::space_if(needs_space_between_elements(prev, next, self.comments()))
    }

    /// The gap between two siblings of which one is an `ERROR` region: what
    /// the source has there. Recovery depends on it, so the next parse finds
    /// the same regions.
    fn recovery_gap(&self, prev: &SyntaxElement, next: &SyntaxElement) -> Option<Gap> {
        if prev.kind() != SyntaxKind::ERROR && next.kind() != SyntaxKind::ERROR {
            return None;
        }
        Some(if self.comments().touch(prev, next) {
            Gap::Tight
        } else if newlines_between(prev, next, self.comments()) == 0 {
            Gap::Space
        } else {
            Gap::Line
        })
    }

    /// Emits what separates `next` from the sibling before it.
    fn push_gap(&self, gap: Gap, next: &SyntaxElement, out: &mut Vec<FormatElement>) {
        match gap {
            Gap::Line => out.push(hard_line()),
            Gap::SoftLineOrSpace => out.push(soft_line_or_space()),
            Gap::Tight | Gap::Space => {
                if !allows_preceding_line_suffix(next, self.comments()) {
                    out.push(line_suffix_boundary());
                }
                if gap == Gap::Space {
                    out.push(space());
                }
            }
        }
    }

    /// Emits `elements` beside each other, with `gap` between each two.
    fn push_sequence(
        &self,
        elements: &[SyntaxElement],
        depth: usize,
        gap: impl Fn(&SyntaxElement, &SyntaxElement) -> Gap,
        out: &mut Vec<FormatElement>,
    ) {
        let gap = |prev: &SyntaxElement, next: &SyntaxElement| {
            self.recovery_gap(prev, next)
                .unwrap_or_else(|| gap(prev, next))
        };
        let mut prev: Option<&SyntaxElement> = None;
        for run in recovery_runs(elements) {
            let span = verbatim_run(run, self.source(), self.comments());
            let whole = span.is_some();
            if let (Some(prev), Some(first)) = (prev, run.first()) {
                self.push_gap(gap(prev, first), first, out);
            }
            out.extend(span);
            for (index, element) in run.iter().enumerate() {
                if !whole {
                    if index > 0 {
                        self.push_gap(gap(&run[index - 1], element), element, out);
                    }
                    out.push(self.format_element(element, depth));
                }
                prev = Some(element);
            }
        }
    }

    /// Lowers the children of `node` with `gap` between each two.
    fn format_sequence(
        &self,
        node: &SyntaxNode,
        depth: usize,
        gap: impl Fn(&SyntaxElement, &SyntaxElement) -> Gap,
    ) -> FormatElement {
        let mut out = Vec::new();
        self.push_sequence(&self.children(node), depth, gap, &mut out);
        list(out)
    }

    /// Lowers the children of `node` with the default spacing.
    fn format_spaced(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        self.format_sequence(node, depth, |prev, next| self.spacing(prev, next))
    }

    /// Lowers a `do` statement. Without its `while` or its braces, the
    /// statements below the body read as part of it, and only their line breaks
    /// keep them apart: `continue` and `b` would join into `continue b`.
    fn format_do_while(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let is_while =
            |kind: SyntaxKind| matches!(kind, SyntaxKind::WHILE_KW | SyntaxKind::KT_WHILE_KW);
        let clause = node
            .children_with_tokens()
            .find(|child| is_while(child.kind()))
            .map_or(node.text_range().end(), |child| child.text_range().start());
        self.format_sequence(node, depth, |prev, next| {
            if is_while(next.kind()) {
                clause_gap(self, prev)
            } else if next.text_range().start() < clause
                && !matches!(prev.kind(), SyntaxKind::DO_KW | SyntaxKind::KT_DO_KW)
                && newlines_between(prev, next, self.comments()) > 0
            {
                Gap::Line
            } else {
                self.spacing(prev, next)
            }
        })
    }

    /// Emits `items` one per line, with one blank line where the source or
    /// `rules` has any. A `;` stays on the line of the item before it.
    fn push_items(
        &self,
        items: &[SyntaxElement],
        depth: usize,
        rules: ItemRules,
        out: &mut Vec<FormatElement>,
    ) {
        let mut prev: Option<&SyntaxElement> = None;
        // The kind of the last item that isn't a `;`.
        let mut before = SyntaxKind::SEMICOLON;
        for run in recovery_runs(items) {
            let Some(first) = run.first() else { continue };
            if let Some(prev) = prev {
                let recovery_gap = self.recovery_gap(prev, first);
                if first.kind() == SyntaxKind::SEMICOLON || recovery_gap == Some(Gap::Tight) {
                    self.push_gap(Gap::Tight, first, out);
                } else if rules.newlines_end_statements && recovery_gap == Some(Gap::Space) {
                    self.push_gap(Gap::Space, first, out);
                } else if (rules.blank_between)(before, first.kind())
                    || newlines_between(prev, first, self.comments()) >= 2
                {
                    out.push(empty_line());
                } else {
                    out.push(hard_line());
                }
            }
            match verbatim_run(run, self.source(), self.comments()) {
                Some(span) => out.push(span),
                None => out.extend(run.iter().map(|item| self.format_element(item, depth))),
            }
            prev = run.last();
            if first.kind() != SyntaxKind::SEMICOLON {
                before = first.kind();
            }
        }
    }
}

/// Splits `elements` into runs of neighboring `ERROR` nodes and single other
/// elements.
pub(crate) fn recovery_runs(elements: &[SyntaxElement]) -> impl Iterator<Item = &[SyntaxElement]> {
    elements.chunk_by(|a, b| a.kind() == SyntaxKind::ERROR && b.kind() == SyntaxKind::ERROR)
}
