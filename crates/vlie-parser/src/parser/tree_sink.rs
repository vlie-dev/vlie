// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Converts a flat event stream + raw tokens into a Rowan GreenNode.
//!
//! Uses `GreenNode::new` / `GreenToken::new` directly to avoid Rowan's
//! `NodeCache`, which recursively re-hashes subtrees on every HashMap resize
//! and accounts for ~94% of Java parse time in profiles.

use rowan::{GreenNode, GreenToken, NodeOrToken};
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};

use super::event::{ErrorSpan, Event};
use super::token_source::TokenSource;
use crate::parser::{KOTLIN_FILE_KIND, VlieLang};

/// The most nodes that may stand open inside each other.
///
/// Dropping a green tree recurses once per level, at about 100 bytes of a
/// debug build's stack, so this keeps a tree droppable on a default 2 MiB
/// thread (REQ-9889). The parser's own budgets bound the nesting it recurses
/// into, but a chain such as `a.b.b` or `a + a + a` nests to the left, one node
/// per link, with no nesting in the parser.
const MAX_TREE_HEIGHT: usize = 12_000;

type GreenElement = NodeOrToken<GreenNode, GreenToken>;

/// Converts a flat event stream + raw token list into a Rowan GreenNode.
pub(crate) struct TreeSink<'t> {
    source: TokenSource<'t>,
    text: &'t str,
    events: Vec<Event>,
    /// Flat children buffer shared across all open nodes.
    children: Vec<GreenElement>,
    /// Stack of open nodes: (kind, first_child_index_in_children), or `None`
    /// for a node past [`MAX_TREE_HEIGHT`], whose children go to its parent.
    parents: Vec<Option<(rowan::SyntaxKind, usize)>>,
    /// Number of `Some` entries in `parents`.
    open: usize,
    /// The largest `open` so far.
    height: usize,
    errors: Vec<Diagnostic>,
    /// Current position in raw token stream.
    raw_pos: usize,
    /// Current byte offset in source text.
    text_pos: rowan::TextSize,
}

impl<'t> TreeSink<'t> {
    /// Create a new TreeSink.
    pub fn new(source: TokenSource<'t>, text: &'t str, events: Vec<Event>) -> Self {
        TreeSink {
            source,
            text,
            events,
            children: Vec::new(),
            parents: Vec::new(),
            open: 0,
            height: 0,
            errors: Vec::new(),
            raw_pos: 0,
            text_pos: 0.into(),
        }
    }

    /// Process all events and produce the green tree + errors.
    pub fn finish(self) -> (GreenNode, Vec<Diagnostic>) {
        let (green, errors, _) = self.finish_measured();
        (green, errors)
    }

    /// [`finish`](Self::finish), with the height of the tree.
    pub fn finish_measured(mut self) -> (GreenNode, Vec<Diagnostic>, usize) {
        let mut forward_parents_buf = Vec::new();

        let mut i = 0;
        while i < self.events.len() {
            match self.events[i].clone() {
                Event::Start {
                    kind,
                    forward_parent,
                } => {
                    // Walk forward_parent chain, collecting outermost-first.
                    forward_parents_buf.clear();
                    forward_parents_buf.push((i, kind));
                    let mut idx = i;
                    let mut fp = forward_parent;
                    while let Some(delta) = fp {
                        idx += delta as usize;
                        match &self.events[idx] {
                            Event::Start {
                                kind,
                                forward_parent,
                            } => {
                                forward_parents_buf.push((idx, *kind));
                                fp = *forward_parent;
                            }
                            _ => unreachable!("forward_parent points to non-Start event"),
                        }
                    }

                    for &(event_idx, kind) in forward_parents_buf.iter().rev() {
                        if event_idx != i {
                            self.events[event_idx] = Event::Placeholder;
                        }
                        self.open_node(kind);
                    }
                }
                Event::Token { kind, n_raw_tokens } => {
                    self.emit_trivia();
                    self.emit_token(kind, n_raw_tokens);
                }
                Event::Finish => {
                    if self.parents.len() == 1 {
                        self.emit_trivia();
                    }
                    let parent = self.parents.pop().expect(
                        "invariant: only `Marker::complete` emits a `Finish`, after turning \
                         its own earlier placeholder into the `Start` that opened this parent",
                    );
                    if let Some((kind, first_child)) = parent {
                        self.open -= 1;
                        let node = GreenNode::new(kind, self.children.drain(first_child..));
                        self.children.push(node.into());
                    }
                }
                Event::Placeholder => {}
                Event::Error {
                    offset,
                    kind,
                    expected,
                    span,
                    reported_at,
                } => {
                    let err_offset = if let Some(o) = offset {
                        o
                    } else {
                        u32::from(self.text_pos)
                    };
                    // Skip past trivia to find the next significant token's length.
                    // raw_pos may point at whitespace when the Error event is processed.
                    let mut sig_pos = self.raw_pos;
                    while sig_pos < self.source.raw_len()
                        && self.source.raw_kind(sig_pos).is_trivia()
                    {
                        sig_pos += 1;
                    }
                    let start = rowan::TextSize::from(err_offset);
                    let diagnostic = match span {
                        ErrorSpan::Over(end) if end > err_offset => {
                            Diagnostic::new(kind, rowan::TextRange::new(start, end.into()))
                        }
                        ErrorSpan::Point => Diagnostic::at_point(kind, start),
                        ErrorSpan::NextToken | ErrorSpan::Over(_) => {
                            if sig_pos < self.source.raw_len() {
                                let len = rowan::TextSize::from(
                                    self.source.raw_text(sig_pos).len() as u32,
                                );
                                Diagnostic::new(kind, rowan::TextRange::at(start, len))
                            } else {
                                let eof = self.source.raw_offset(sig_pos);
                                Diagnostic::at_point(kind, eof.into())
                            }
                        }
                    };
                    let diagnostic = if expected.is_empty() {
                        diagnostic
                    } else {
                        diagnostic.with_expected_tokens(expected)
                    };
                    let diagnostic = match reported_at {
                        Some(at) => diagnostic.with_reported_at(at.into()),
                        None => diagnostic,
                    };
                    self.errors.push(diagnostic);
                }
            }
            i += 1;
        }

        let Some(NodeOrToken::Node(root)) = self.children.pop() else {
            unreachable!(
                "invariant: every parse entry point wraps the whole event stream in one \
                 completed root marker, so the last child left is the root node"
            );
        };
        (root, self.errors, self.height)
    }

    /// Open a node, or, past [`MAX_TREE_HEIGHT`], leave its children to the
    /// node it's in. The first such node reports the limit.
    fn open_node(&mut self, kind: SyntaxKind) {
        if self.open < MAX_TREE_HEIGHT {
            self.parents
                .push(Some((VlieLang::kind_to_raw(kind), self.children.len())));
            self.open += 1;
            self.height = self.height.max(self.open);
            return;
        }
        self.parents.push(None);
        if self.height > MAX_TREE_HEIGHT {
            return;
        }
        self.height = MAX_TREE_HEIGHT + 1;
        let root = self.parents[0].map(|(kind, _)| kind);
        let limit = if root == Some(VlieLang::kind_to_raw(KOTLIN_FILE_KIND)) {
            DiagnosticKind::KInternalLimit
        } else {
            DiagnosticKind::JInternalLimit
        };
        self.errors.push(Diagnostic::at_point(limit, self.text_pos));
    }

    /// Emit trivia tokens (whitespace, comments, newlines) up to the next
    /// meaningful token as leaf nodes.
    fn emit_trivia(&mut self) {
        while self.raw_pos < self.source.raw_len() {
            let kind = self.source.raw_kind(self.raw_pos);
            if !kind.is_trivia() {
                break;
            }
            let text = self.source.raw_text(self.raw_pos);
            self.push_token(VlieLang::kind_to_raw(kind), text);
            self.text_pos += rowan::TextSize::from(text.len() as u32);
            self.raw_pos += 1;
        }
    }

    /// Emit a meaningful token (advancing raw_pos by n_raw_tokens).
    fn emit_token(&mut self, kind: SyntaxKind, n_raw_tokens: u8) {
        if n_raw_tokens == 0 {
            let raw_text = self.source.raw_text(self.raw_pos);
            let partial_len = Self::split_consumed_len(kind, raw_text);
            let partial_text = &raw_text[..partial_len];
            self.push_token(VlieLang::kind_to_raw(kind), partial_text);
            self.text_pos += rowan::TextSize::from(partial_len as u32);
        } else {
            let raw_text = self.source.raw_text(self.raw_pos);
            let actual_end = self.source.raw_offset(self.raw_pos) + raw_text.len() as u32;
            let remaining_text = &self.text[u32::from(self.text_pos) as usize..actual_end as usize];
            let remaining_len = actual_end - u32::from(self.text_pos);
            self.push_token(VlieLang::kind_to_raw(kind), remaining_text);
            self.text_pos += rowan::TextSize::from(remaining_len);
            self.raw_pos += n_raw_tokens as usize;
        }
    }

    #[inline]
    fn push_token(&mut self, kind: rowan::SyntaxKind, text: &str) {
        self.children.push(GreenToken::new(kind, text).into());
    }

    /// Determine how many bytes the consumed part of a split token takes.
    fn split_consumed_len(kind: SyntaxKind, _raw_text: &str) -> usize {
        match kind {
            SyntaxKind::GT => 1,    // ">" from ">>" or ">>>"
            SyntaxKind::GT_GT => 2, // ">>" from ">>>"
            _ => 1,
        }
    }
}

impl VlieLang {
    /// Convert SyntaxKind to rowan's RawSyntaxKind.
    #[inline]
    pub(crate) fn kind_to_raw(kind: SyntaxKind) -> rowan::SyntaxKind {
        rowan::SyntaxKind(kind as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SyntaxNode;
    use crate::lexer;

    const START: fn(SyntaxKind) -> Event = |kind| Event::Start {
        kind,
        forward_parent: None,
    };
    const TOKEN: Event = Event::Token {
        kind: SyntaxKind::IDENT,
        n_raw_tokens: 1,
    };

    /// Replay `events` over the Kotlin tokens of `text`: the tree, the errors
    /// and the measured height.
    fn replay(text: &str, events: Vec<Event>) -> (SyntaxNode, Vec<Diagnostic>, usize) {
        let lexed = lexer::kotlin::token_stream(text);
        let source = TokenSource::new(&lexed.tokens, text);
        let (green, errors, height) = TreeSink::new(source, text, events).finish_measured();
        (SyntaxNode::new_root(green), errors, height)
    }

    /// The number of nodes on the longest way down from `root`.
    fn height_of(root: &SyntaxNode) -> usize {
        let mut height = 0;
        let mut open = 0;
        for step in root.preorder() {
            match step {
                rowan::WalkEvent::Enter(_) => open += 1,
                rowan::WalkEvent::Leave(_) => open -= 1,
            }
            height = height.max(open);
        }
        height
    }

    /// `nodes` nodes inside a root of `root`, the innermost around one token.
    fn nested(root: SyntaxKind, nodes: usize) -> Vec<Event> {
        let mut events = vec![START(root)];
        events.extend(std::iter::repeat_n(START(SyntaxKind::KT_BLOCK), nodes));
        events.push(TOKEN);
        events.extend(std::iter::repeat_n(Event::Finish, nodes + 1));
        events
    }

    #[test]
    fn nodes_up_to_the_height_limit_all_open() {
        let events = nested(KOTLIN_FILE_KIND, MAX_TREE_HEIGHT - 1);
        let (root, errors, height) = replay(" a // end\n", events);
        assert_eq!(height, MAX_TREE_HEIGHT);
        assert_eq!(height_of(&root), MAX_TREE_HEIGHT);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(root.text(), " a // end\n");
    }

    #[test]
    fn a_node_past_the_height_limit_leaves_its_children_to_its_parent() {
        for (file, limit) in [
            (KOTLIN_FILE_KIND, DiagnosticKind::KInternalLimit),
            (SyntaxKind::SOURCE_FILE, DiagnosticKind::JInternalLimit),
        ] {
            // Three nodes past the limit, then a sibling of the outermost node
            // that is past it as well.
            let mut events = nested(file, MAX_TREE_HEIGHT + 2);
            let sibling_at = events.len() - MAX_TREE_HEIGHT;
            events.splice(
                sibling_at..sibling_at,
                [START(SyntaxKind::KT_BLOCK), TOKEN, Event::Finish],
            );
            let (root, errors, height) = replay("a b // end\n", events);

            assert_eq!(height, MAX_TREE_HEIGHT + 1, "a cut tree says so");
            assert_eq!(height_of(&root), MAX_TREE_HEIGHT);
            assert_eq!(root.text(), "a b // end\n");
            let innermost = root.descendants().last().expect("the root is a node");
            assert_eq!(innermost.text(), "a b", "both tokens go to the same parent");
            // The `Finish` of a node that never opened closes no other, so the
            // root is the one that takes the trivia at the end.
            let last = root.last_token().and_then(|token| token.parent());
            assert_eq!(last, Some(root));
            let kinds: Vec<_> = errors.iter().map(|error| error.kind).collect();
            assert_eq!(kinds, [limit], "one report for the whole tree");
        }
    }

    #[test]
    fn a_forward_parent_chain_crosses_the_height_limit() {
        // `a + b + c`: each link is the forward parent of the one before it, so all
        // of them open at the first `Start`, outermost first.
        let links = MAX_TREE_HEIGHT + 2;
        let mut events = vec![START(KOTLIN_FILE_KIND)];
        for link in 0..links {
            events.push(Event::Start {
                kind: SyntaxKind::KT_INFIX_EXPR,
                forward_parent: (link + 1 < links).then_some(3),
            });
            events.push(TOKEN);
            events.push(Event::Finish);
        }
        events.push(Event::Finish);
        let text = "a ".repeat(links);
        let (root, errors, height) = replay(&text, events);

        assert_eq!(height, MAX_TREE_HEIGHT + 1);
        assert_eq!(root.text(), text.as_str());
        assert_eq!(height_of(&root), MAX_TREE_HEIGHT);
        assert_eq!(errors.len(), 1);
        assert_eq!(
            errors[0].range.start(),
            0.into(),
            "at the start of the chain"
        );
    }

    #[test]
    fn the_limit_is_reported_in_the_order_of_the_events() {
        let error = |kind| Event::Error {
            offset: None,
            kind,
            expected: Box::from([]),
            span: ErrorSpan::Point,
            reported_at: None,
        };
        let mut events = nested(KOTLIN_FILE_KIND, MAX_TREE_HEIGHT);
        events.insert(1, error(DiagnosticKind::KExpectedType));
        let end = events.len() - 1;
        events.insert(end, error(DiagnosticKind::KExpectedRParen));
        let (_, errors, _) = replay("a", events);
        let kinds: Vec<_> = errors.iter().map(|error| error.kind).collect();
        assert_eq!(
            kinds,
            [
                DiagnosticKind::KExpectedType,
                DiagnosticKind::KInternalLimit,
                DiagnosticKind::KExpectedRParen,
            ]
        );
    }
}
