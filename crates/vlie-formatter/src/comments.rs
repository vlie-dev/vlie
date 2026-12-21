// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lossless CST comment attachment (`REQ-1421`, `REQ-8203`).
//!
//! Vlie's parser attaches trivia tokens before each significant token inside
//! the currently open CST node. Before lowering a CST into [`FormatElement`]
//! IR, [`Comments::from_root`] scans the token stream once and classifies every
//! line, block, and documentation comment outside verbatim subtrees as a
//! leading, trailing, or dangling comment of its nearest meaningful node (or
//! token for intra-node comments between direct sibling tokens).
//!
//! Every comment run between two significant tokens splits monotonically at the
//! first newline, preserving original relative order across all comments.

use std::cell::Cell;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use text_size::{TextRange, TextSize};
use vlie_common::SyntaxKind;
use vlie_parser::{SyntaxNode, SyntaxToken};

use crate::cst::{first_token_of, last_token_of, next_token_of, prev_token_of};
use crate::ir::{
    FormatElement, empty_line, hard_line, indent, line_suffix, line_suffix_boundary, list,
    source_text, space,
};

/// Kind of source comment.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CommentKind {
    /// `// ...`
    Line,
    /// `/* ... */`
    Block,
    /// `/** ... */`
    Doc,
}

impl CommentKind {
    fn from_syntax(kind: SyntaxKind) -> Option<Self> {
        match kind {
            SyntaxKind::LINE_COMMENT => Some(Self::Line),
            SyntaxKind::BLOCK_COMMENT => Some(Self::Block),
            SyntaxKind::DOC_COMMENT => Some(Self::Doc),
            _ => None,
        }
    }
}

/// Position of a comment relative to its surrounding tokens.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CommentPosition {
    /// Stands on its own line(s) separated from the preceding token by at least
    /// one newline.
    OwnLine,
    /// Appears on the same line after the preceding token and ends the line
    /// (followed by a newline, another end-of-line comment, or EOF).
    EndOfLine,
    /// Inline block/doc comment on the same line between two tokens.
    SameLine,
}

/// One comment extracted from a CST with its source span and newline counts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceComment {
    /// Exact text of the comment token (normalized to `\n` line endings).
    pub text: SmolStr,
    /// Byte range of the comment token in the original source.
    pub range: TextRange,
    /// Line, block, or doc comment.
    pub kind: CommentKind,
    /// Relative placement around neighboring tokens.
    pub position: CommentPosition,
    /// Newlines immediately before this comment (from the previous comment or
    /// previous significant token).
    pub lines_before: u32,
    /// Newlines immediately after this comment (before the next comment or
    /// next significant token).
    pub lines_after: u32,
}

/// Precomputed leading, trailing, and dangling comments for one CST.
pub struct Comments {
    all: Vec<SourceComment>,
    emitted: Vec<Cell<bool>>,
    leading_node: FxHashMap<SyntaxNode, Vec<usize>>,
    trailing_node: FxHashMap<SyntaxNode, Vec<usize>>,
    dangling_node: FxHashMap<SyntaxNode, Vec<usize>>,
    // A single node can own multiple empty pairs, as in int[][].
    dangling_close: FxHashMap<SyntaxToken, std::ops::Range<usize>>,
    leading_token: FxHashMap<SyntaxToken, Vec<usize>>,
    trailing_token: FxHashMap<SyntaxToken, Vec<usize>>,
}

/// Raw comment token observed while scanning a run of trivia between two
/// significant tokens.
struct RawComment {
    text: SmolStr,
    range: TextRange,
    kind: CommentKind,
    lines_before: u32,
    lines_after: u32,
    same_line_as_prev: bool,
}

impl Comments {
    /// Scans `root` once and attaches every comment outside verbatim subtrees.
    pub fn from_root(root: &SyntaxNode) -> Self {
        let mut this = Self {
            all: Vec::new(),
            emitted: Vec::new(),
            leading_node: FxHashMap::default(),
            trailing_node: FxHashMap::default(),
            dangling_node: FxHashMap::default(),
            dangling_close: FxHashMap::default(),
            leading_token: FxHashMap::default(),
            trailing_token: FxHashMap::default(),
        };

        let mut prev_sig: Option<SyntaxToken> = None;
        let mut run: Vec<RawComment> = Vec::new();
        let mut newlines_since_last: u32 = 0;
        let mut saw_newline_since_prev_sig = false;

        let mut token_opt = first_token_of(root);
        while let Some(token) = token_opt {
            token_opt = next_token_of(&token);
            let kind = token.kind();
            if kind == SyntaxKind::EOF
                || (token.text_range().start() == TextSize::default() && token.text() == "\u{feff}")
            {
                continue;
            }
            if let Some(comment_kind) = CommentKind::from_syntax(kind) {
                if token_is_inside_verbatim(&token) {
                    continue;
                }
                if let Some(last) = run.last_mut() {
                    last.lines_after = newlines_since_last;
                }
                let normalized = normalize_comment_newlines(token.text());
                run.push(RawComment {
                    text: normalized,
                    range: token.text_range(),
                    kind: comment_kind,
                    lines_before: newlines_since_last,
                    lines_after: 0,
                    same_line_as_prev: prev_sig.is_some() && !saw_newline_since_prev_sig,
                });
                newlines_since_last = 0;
                continue;
            }
            if kind == SyntaxKind::NEWLINE {
                if !run.is_empty() || !saw_newline_since_prev_sig {
                    newlines_since_last =
                        newlines_since_last.saturating_add(count_newlines(token.text()));
                }
                saw_newline_since_prev_sig = true;
                continue;
            }
            if kind == SyntaxKind::WHITESPACE {
                continue;
            }

            // Significant token reached: flush any accumulated comments before it.
            if !run.is_empty() {
                if let Some(last) = run.last_mut() {
                    last.lines_after = newlines_since_last;
                }
                this.attach_run(root, prev_sig.as_ref(), Some(&token), &mut run);
            }
            prev_sig = Some(token);
            newlines_since_last = 0;
            saw_newline_since_prev_sig = false;
        }

        if !run.is_empty() {
            if let Some(last) = run.last_mut() {
                last.lines_after = newlines_since_last;
            }
            this.attach_run(root, prev_sig.as_ref(), None, &mut run);
        }

        this
    }

    /// Returns the trimmed byte range `(first_sig_start..last_sig_end)` of
    /// `node`, excluding leading and trailing trivia, in O(1) amortized steps.
    pub fn trimmed_range(&self, node: &SyntaxNode) -> Option<TextRange> {
        node_trimmed_range(node)
    }

    /// Returns all collected comments in original source order.
    pub fn all(&self) -> &[SourceComment] {
        &self.all
    }

    /// Number of comments not yet marked emitted (zero after formatting the
    /// full tree).
    pub fn unemitted_count(&self) -> usize {
        self.emitted.iter().filter(|flag| !flag.get()).count()
    }

    /// Leading comments attached directly to `node`.
    pub fn leading_comments(&self, node: &SyntaxNode) -> Vec<&SourceComment> {
        self.leading_node
            .get(node)
            .map(|ids| ids.iter().map(|&id| &self.all[id]).collect())
            .unwrap_or_default()
    }

    /// Trailing comments attached directly to `node`.
    pub fn trailing_comments(&self, node: &SyntaxNode) -> Vec<&SourceComment> {
        self.trailing_node
            .get(node)
            .map(|ids| ids.iter().map(|&id| &self.all[id]).collect())
            .unwrap_or_default()
    }

    /// Dangling comments attached to an empty container `node`.
    pub fn dangling_comments(&self, node: &SyntaxNode) -> Vec<&SourceComment> {
        self.dangling_node
            .get(node)
            .map(|ids| ids.iter().map(|&id| &self.all[id]).collect())
            .unwrap_or_default()
    }

    /// Whether `node` carries any dangling comments.
    pub fn has_dangling(&self, node: &SyntaxNode) -> bool {
        self.dangling_node
            .get(node)
            .is_some_and(|ids| !ids.is_empty())
    }

    /// Whether `node` has a trailing line comment or own-line trailing comment
    /// that requires a line break before the following sibling keyword.
    pub fn has_trailing_line_break(&self, node: &SyntaxNode) -> bool {
        self.trailing_node.get(node).is_some_and(|ids| {
            ids.iter().any(|&id| {
                let comment = &self.all[id];
                comment.kind == CommentKind::Line
                    || comment.position == CommentPosition::OwnLine
                    || comment.position == CommentPosition::EndOfLine
            })
        })
    }

    /// Whether `node` has any leading comments.
    pub fn has_leading(&self, node: &SyntaxNode) -> bool {
        self.leading_node
            .get(node)
            .is_some_and(|ids| !ids.is_empty())
    }

    /// Earliest byte offset of `node` including any attached leading comments.
    pub fn start_with_leading(&self, node: &SyntaxNode) -> Option<TextSize> {
        let base = self.trimmed_range(node)?.start();
        let leading = self
            .leading_node
            .get(node)
            .and_then(|ids| ids.first())
            .map(|&id| self.all[id].range.start());
        Some(leading.map_or(base, |start| start.min(base)))
    }

    /// Latest byte offset of `node` including any same-line trailing comments.
    pub fn end_with_same_line_trailing(&self, node: &SyntaxNode) -> Option<TextSize> {
        let mut end = self.trimmed_range(node)?.end();
        if let Some(ids) = self.trailing_node.get(node) {
            for &id in ids {
                let comment = &self.all[id];
                if comment.position != CommentPosition::OwnLine {
                    end = end.max(comment.range.end());
                }
            }
        }
        Some(end)
    }

    /// Formats all leading comments attached to `node` and marks them emitted.
    pub fn format_leading(&self, node: &SyntaxNode) -> Vec<FormatElement> {
        let Some(ids) = self.leading_node.get(node) else {
            return Vec::new();
        };
        self.format_leading_ids(ids)
    }

    /// Formats all trailing comments attached to `node` and marks them emitted.
    pub fn format_trailing(&self, node: &SyntaxNode) -> Vec<FormatElement> {
        let Some(ids) = self.trailing_node.get(node) else {
            return Vec::new();
        };
        self.format_trailing_ids(ids)
    }

    /// Formats all dangling comments attached to `node` and marks them emitted.
    pub fn format_dangling(&self, node: &SyntaxNode) -> Vec<FormatElement> {
        let Some(ids) = self.dangling_node.get(node) else {
            return Vec::new();
        };
        self.format_dangling_ids(ids.iter().copied())
    }

    fn format_dangling_ids(&self, ids: impl ExactSizeIterator<Item = usize>) -> Vec<FormatElement> {
        let mut out = Vec::with_capacity(ids.len() * 2);
        for (idx, id) in ids.enumerate() {
            let comment = self.take(id);
            if idx > 0 {
                if comment.lines_before >= 2 {
                    out.push(empty_line());
                } else {
                    out.push(hard_line());
                }
            }
            out.push(source_text(comment.text.clone(), comment.range));
        }
        out
    }

    pub(crate) fn has_token_leading(&self, token: &SyntaxToken) -> bool {
        self.leading_token.contains_key(token)
    }

    /// Formats leading comments, including the contents of an empty delimiter pair.
    pub fn format_token_leading(&self, token: &SyntaxToken) -> Vec<FormatElement> {
        if let Some(ids) = self.dangling_close.get(token) {
            let mut body = vec![hard_line()];
            body.extend(self.format_dangling_ids(ids.clone()));
            return vec![indent(list(body)), hard_line()];
        }
        let Some(ids) = self.leading_token.get(token) else {
            return Vec::new();
        };
        self.format_leading_ids(ids)
    }

    /// Whether `token` has any trailing comments attached directly to it.
    pub fn has_token_trailing(&self, token: &SyntaxToken) -> bool {
        self.trailing_token
            .get(token)
            .is_some_and(|ids| !ids.is_empty())
    }

    /// Formats any trailing comments attached directly to `token`.
    pub fn format_token_trailing(&self, token: &SyntaxToken) -> Vec<FormatElement> {
        let Some(ids) = self.trailing_token.get(token) else {
            return Vec::new();
        };
        self.format_trailing_ids(ids)
    }

    fn take(&self, id: usize) -> &SourceComment {
        self.emitted[id].set(true);
        &self.all[id]
    }

    fn format_leading_ids(&self, ids: &[usize]) -> Vec<FormatElement> {
        let mut out = Vec::with_capacity(ids.len() * 2);
        for (idx, &id) in ids.iter().enumerate() {
            let comment = self.take(id);
            if idx == 0 && comment.position == CommentPosition::OwnLine && comment.lines_before > 0
            {
                out.push(hard_line());
            } else if idx > 0 {
                if comment.lines_before >= 2 {
                    out.push(empty_line());
                } else if comment.lines_before == 1
                    || self.all[ids[idx - 1]].kind == CommentKind::Line
                {
                    out.push(hard_line());
                } else {
                    out.push(space());
                }
            }
            out.push(source_text(comment.text.clone(), comment.range));
            // A wrapped list can put a break before an inline block
            // comment. Keep the token beside it on subsequent passes.
            if idx + 1 == ids.len() {
                out.push(
                    if comment.lines_after == 0 && comment.kind != CommentKind::Line {
                        space()
                    } else if comment.lines_after >= 2 {
                        empty_line()
                    } else {
                        hard_line()
                    },
                );
            }
        }
        out
    }

    fn format_trailing_ids(&self, ids: &[usize]) -> Vec<FormatElement> {
        let mut out = Vec::with_capacity(ids.len() * 2);
        for &id in ids {
            let comment = self.take(id);
            match comment.position {
                CommentPosition::EndOfLine => {
                    out.push(line_suffix(list(vec![
                        space(),
                        source_text(comment.text.clone(), comment.range),
                    ])));
                }
                CommentPosition::SameLine => {
                    // Punctuation can move ahead of a queued line comment.
                    // An inline comment on that punctuation cannot.
                    out.push(line_suffix_boundary());
                    out.push(space());
                    out.push(source_text(comment.text.clone(), comment.range));
                }
                CommentPosition::OwnLine => {
                    if comment.lines_before >= 2 {
                        out.push(empty_line());
                    } else {
                        out.push(hard_line());
                    }
                    out.push(source_text(comment.text.clone(), comment.range));
                    // The next token can belong to the same declaration.
                    // Its ordinary separator need not end a line comment.
                    out.push(if comment.lines_after >= 2 {
                        empty_line()
                    } else {
                        hard_line()
                    });
                }
            }
        }
        out
    }

    fn push_comment(&mut self, raw: RawComment, position: CommentPosition) -> usize {
        let id = self.all.len();
        self.all.push(SourceComment {
            text: raw.text,
            range: raw.range,
            kind: raw.kind,
            position,
            lines_before: raw.lines_before,
            lines_after: raw.lines_after,
        });
        self.emitted.push(Cell::new(false));
        id
    }

    fn attach_run(
        &mut self,
        root: &SyntaxNode,
        prev_sig: Option<&SyntaxToken>,
        next_sig: Option<&SyntaxToken>,
        run: &mut Vec<RawComment>,
    ) {
        let enclosing = match (prev_sig, next_sig) {
            (Some(prev), Some(next)) => {
                lowest_common_ancestor(prev, next).unwrap_or_else(|| root.clone())
            }
            _ => root.clone(),
        };

        let preceding_node = prev_sig.and_then(|tok| self.highest_ending_node(tok, &enclosing));
        let following_node = next_sig.and_then(|tok| self.highest_starting_node(tok, &enclosing));

        // Empty container (e.g. `{}`, `()`, `[]`, comment-only file): attach as
        // dangling comments of the enclosing container.
        if preceding_node.is_none()
            && following_node.is_none()
            && is_empty_container(&enclosing, prev_sig, next_sig)
        {
            if let Some(close) = next_sig {
                let start = self.all.len();
                self.dangling_close
                    .insert(close.clone(), start..start + run.len());
            }
            for raw in run.drain(..) {
                let position =
                    if raw.kind == CommentKind::Line || raw.lines_before > 0 || raw.lines_after > 0
                    {
                        CommentPosition::OwnLine
                    } else {
                        CommentPosition::SameLine
                    };
                let id = self.push_comment(raw, position);
                self.dangling_node
                    .entry(enclosing.clone())
                    .or_default()
                    .push(id);
            }
            return;
        }

        // Partition the run monotonically into same-line trailing prefix and
        // subsequent own-line comments.
        let has_any_newline = run
            .iter()
            .any(|c| c.lines_before > 0 || c.lines_after > 0 || c.kind == CommentKind::Line);

        if !has_any_newline && prev_sig.is_some() && next_sig.is_some() {
            // Pure inline block/doc comment(s) on one line between two tokens.
            for raw in run.drain(..) {
                let id = self.push_comment(raw, CommentPosition::SameLine);
                if let Some(ref node) = following_node {
                    self.leading_node.entry(node.clone()).or_default().push(id);
                } else if let Some(ref node) = preceding_node {
                    self.trailing_node.entry(node.clone()).or_default().push(id);
                } else if let Some(tok) = next_sig {
                    self.leading_token.entry(tok.clone()).or_default().push(id);
                } else if let Some(tok) = prev_sig {
                    self.trailing_token.entry(tok.clone()).or_default().push(id);
                } else {
                    self.dangling_node
                        .entry(enclosing.clone())
                        .or_default()
                        .push(id);
                }
            }
            return;
        }

        for raw in run.drain(..) {
            if raw.same_line_as_prev {
                let position =
                    if raw.kind == CommentKind::Line || raw.lines_after > 0 || next_sig.is_none() {
                        CommentPosition::EndOfLine
                    } else {
                        CommentPosition::SameLine
                    };
                let id = self.push_comment(raw, position);
                if let Some(ref node) = preceding_node {
                    self.trailing_node.entry(node.clone()).or_default().push(id);
                } else if let Some(tok) = prev_sig {
                    self.trailing_token.entry(tok.clone()).or_default().push(id);
                } else {
                    self.dangling_node
                        .entry(enclosing.clone())
                        .or_default()
                        .push(id);
                }
            } else {
                let id = self.push_comment(raw, CommentPosition::OwnLine);
                if let Some(ref node) = following_node {
                    self.leading_node.entry(node.clone()).or_default().push(id);
                } else if let Some(ref node) = preceding_node {
                    self.trailing_node.entry(node.clone()).or_default().push(id);
                } else if let Some(tok) = next_sig {
                    self.leading_token.entry(tok.clone()).or_default().push(id);
                } else if let Some(tok) = prev_sig {
                    self.trailing_token.entry(tok.clone()).or_default().push(id);
                } else {
                    self.dangling_node
                        .entry(enclosing.clone())
                        .or_default()
                        .push(id);
                }
            }
        }
    }

    /// Walks up from `token`'s parent to find the highest strict descendant of
    /// `enclosing` whose last non-trivia token is `token`.
    fn highest_ending_node(
        &self,
        token: &SyntaxToken,
        enclosing: &SyntaxNode,
    ) -> Option<SyntaxNode> {
        let mut best: Option<SyntaxNode> = None;
        let mut current = token.parent();
        let tok_end = token.text_range().end();
        while let Some(node) = current {
            if &node == enclosing {
                break;
            }
            if node_trimmed_range(&node).is_some_and(|range| range.end() == tok_end) {
                best = Some(node.clone());
            } else {
                break;
            }
            current = node.parent();
        }
        best
    }

    /// Walks up from `token`'s parent to find the highest strict descendant of
    /// `enclosing` whose first non-trivia token is `token`.
    fn highest_starting_node(
        &self,
        token: &SyntaxToken,
        enclosing: &SyntaxNode,
    ) -> Option<SyntaxNode> {
        let mut best: Option<SyntaxNode> = None;
        let mut current = token.parent();
        let tok_start = token.text_range().start();
        while let Some(node) = current {
            if &node == enclosing {
                break;
            }
            if node_trimmed_range(&node).is_some_and(|range| range.start() == tok_start) {
                best = Some(node.clone());
            } else {
                break;
            }
            current = node.parent();
        }
        best
    }
}

/// Returns whether `node` emits its trimmed interior verbatim, so comments
/// strictly inside its significant span are reproduced verbatim instead of
/// detached.
pub(crate) fn is_verbatim_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::ERROR | SyntaxKind::KT_STRING_TEMPLATE_EXPR
    )
}

/// Returns whether `token` lies strictly inside the trimmed span of an
/// enclosing verbatim subtree (`ERROR` or `KT_STRING_TEMPLATE_EXPR`).
fn token_is_inside_verbatim(token: &SyntaxToken) -> bool {
    let range = token.text_range();
    for ancestor in token.parent_ancestors() {
        if is_verbatim_node(ancestor.kind())
            && let Some(trimmed) = node_trimmed_range(&ancestor)
            && trimmed.start() <= range.start()
            && range.end() <= trimmed.end()
        {
            return true;
        }
    }
    false
}

/// Computes trimmed `(first_sig_start..last_sig_end)` of `node` in O(depth)
/// amortized steps without stopping at empty child nodes.
fn node_trimmed_range(node: &SyntaxNode) -> Option<TextRange> {
    let node_range = node.text_range();
    let mut start = None;
    let mut cur = first_token_of(node);
    while let Some(tok) = cur {
        if tok.text_range().start() >= node_range.end() {
            break;
        }
        if !tok.kind().is_trivia() && tok.kind() != SyntaxKind::EOF {
            start = Some(tok.text_range().start());
            break;
        }
        cur = next_token_of(&tok);
    }
    let start = start?;

    let mut end = None;
    let mut cur = last_token_of(node);
    while let Some(tok) = cur {
        if tok.text_range().end() <= node_range.start() {
            break;
        }
        if !tok.kind().is_trivia() && tok.kind() != SyntaxKind::EOF {
            end = Some(tok.text_range().end());
            break;
        }
        cur = prev_token_of(&tok);
    }
    Some(TextRange::new(start, end?))
}

fn lowest_common_ancestor(a: &SyntaxToken, b: &SyntaxToken) -> Option<SyntaxNode> {
    let a_ancestors: Vec<SyntaxNode> = a.parent_ancestors().collect();
    b.parent_ancestors()
        .find(|ancestor| a_ancestors.contains(ancestor))
}

fn is_empty_container(
    enclosing: &SyntaxNode,
    prev_sig: Option<&SyntaxToken>,
    next_sig: Option<&SyntaxToken>,
) -> bool {
    if matches!(
        enclosing.kind(),
        SyntaxKind::SOURCE_FILE | SyntaxKind::KT_SOURCE_FILE
    ) && prev_sig.is_none()
        && next_sig.is_none()
    {
        return true;
    }
    let (Some(prev), Some(next)) = (prev_sig, next_sig) else {
        return false;
    };
    matches!(
        (prev.kind(), next.kind()),
        (SyntaxKind::L_BRACE, SyntaxKind::R_BRACE)
            | (SyntaxKind::L_PAREN, SyntaxKind::R_PAREN)
            | (SyntaxKind::L_BRACKET, SyntaxKind::R_BRACKET)
            | (SyntaxKind::LT, SyntaxKind::GT)
    )
}

fn count_newlines(text: &str) -> u32 {
    let bytes = text.as_bytes();
    let mut count = 0u32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                count = count.saturating_add(1);
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
            }
            b'\n' => count = count.saturating_add(1),
            _ => {}
        }
        i += 1;
    }
    count
}

fn normalize_comment_newlines(text: &str) -> SmolStr {
    if !text.contains('\r') {
        return SmolStr::new(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    SmolStr::from(out)
}

/// Counts newlines strictly between `first` (after any same-line trailing
/// comment) and `second` (before any leading comment) using O(gap) token hops.
pub(crate) fn newlines_between_nodes(
    first: &SyntaxNode,
    second: &SyntaxNode,
    comments: &Comments,
) -> u32 {
    let Some(first_end) = comments.end_with_same_line_trailing(first) else {
        return 0;
    };
    let Some(second_start) = comments.start_with_leading(second) else {
        return 0;
    };
    if second_start <= first_end {
        return 0;
    }
    // Start directly at `last_token_of(first)` and walk forward across the gap.
    let mut token = last_token_of(first);
    while let Some(tok) = token {
        if tok.text_range().start() >= first_end {
            token = Some(tok);
            break;
        }
        token = next_token_of(&tok);
    }
    let mut lines = 0u32;
    while let Some(tok) = token {
        if tok.text_range().start() >= second_start {
            break;
        }
        if tok.kind() == SyntaxKind::NEWLINE {
            lines = lines.saturating_add(count_newlines(tok.text()));
            if lines >= 2 {
                break;
            }
        }
        token = next_token_of(&tok);
    }
    lines
}
