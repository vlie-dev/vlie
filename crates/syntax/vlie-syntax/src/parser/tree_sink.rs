// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Converts a flat event stream + raw tokens into a Rowan GreenNode.
//!
//! Uses `GreenNode::new` / `GreenToken::new` directly to avoid Rowan's
//! `NodeCache`, which recursively re-hashes subtrees on every HashMap resize
//! and accounts for ~94% of Java parse time in profiles.

use rowan::{GreenNode, GreenToken, NodeOrToken};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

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
pub const MAX_TREE_HEIGHT: usize = 12_000;

type GreenElement = NodeOrToken<GreenNode, GreenToken>;

/// Converts a flat event stream + raw token list into a Rowan GreenNode.
pub struct TreeSink<'t> {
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
            match std::mem::replace(&mut self.events[i], Event::Placeholder) {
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
                    // Skip past trivia to find the next significant token's length.
                    // raw_pos may point at whitespace when the Error event is processed.
                    let mut sig_pos = self.raw_pos;
                    while sig_pos < self.source.raw_len()
                        && self.source.raw_kind(sig_pos).is_trivia()
                    {
                        sig_pos += 1;
                    }
                    let start = rowan::TextSize::from(offset);
                    let diagnostic = match span {
                        ErrorSpan::Over(end) if end > offset => {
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
            let partial_len = Self::split_consumed_len(kind);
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
    fn split_consumed_len(kind: SyntaxKind) -> usize {
        match kind {
            SyntaxKind::GT_GT => 2, // ">>" from ">>>"
            _ => 1,                 // such as ">" from ">>"
        }
    }
}

impl VlieLang {
    /// Convert SyntaxKind to rowan's RawSyntaxKind.
    #[inline]
    pub fn kind_to_raw(kind: SyntaxKind) -> rowan::SyntaxKind {
        rowan::SyntaxKind(kind as u16)
    }
}

