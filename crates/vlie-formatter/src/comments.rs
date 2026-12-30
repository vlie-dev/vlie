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

use rowan::NodeOrToken;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use text_size::{TextRange, TextSize};
use vlie_common::SyntaxKind;
use vlie_parser::{SyntaxNode, SyntaxToken};

use crate::cst::{
    SyntaxElement, first_token_of, is_significant_token, last_token_of, next_token_of,
};
use crate::ir::{
    FormatElement, empty_line, hard_line, indent, inline_suffix, line_suffix, line_suffix_boundary,
    list, source_text, space,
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
    /// The ranges of the non-trivia tokens in source order.
    tokens: Vec<TextRange>,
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
        let (tokens, verbatim) = scan(root);
        let mut verbatim = verbatim.iter().peekable();
        let mut this = Self {
            all: Vec::new(),
            tokens,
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
                let range = token.text_range();
                while verbatim
                    .next_if(|extent| extent.end() <= range.start())
                    .is_some()
                {}
                if verbatim
                    .peek()
                    .is_some_and(|extent| extent.contains_range(range))
                {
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
    /// `node`, excluding leading and trailing trivia.
    pub fn trimmed_range(&self, node: &SyntaxNode) -> Option<TextRange> {
        trim(&self.tokens, node.text_range())
    }

    /// Whether `node` carries any dangling comments.
    pub(crate) fn has_dangling(&self, node: &SyntaxNode) -> bool {
        self.dangling_node
            .get(node)
            .is_some_and(|ids| !ids.is_empty())
    }

    /// Whether `node` has a trailing line comment or own-line trailing comment
    /// that requires a line break before the following sibling keyword.
    pub(crate) fn has_trailing_line_break(&self, node: &SyntaxNode) -> bool {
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
    pub(crate) fn has_leading(&self, node: &SyntaxNode) -> bool {
        self.leading_node
            .get(node)
            .is_some_and(|ids| !ids.is_empty())
    }

    /// Whether `node` has any trailing comments.
    pub(crate) fn has_trailing(&self, node: &SyntaxNode) -> bool {
        self.trailing_node.contains_key(node)
    }

    /// Whether a comment of its own prints in front of `element`.
    pub(crate) fn leads(&self, element: &SyntaxElement) -> bool {
        match element {
            NodeOrToken::Node(node) => self.has_leading(node),
            NodeOrToken::Token(token) => self.has_token_leading(token),
        }
    }

    /// Whether a comment prints behind `token` on its line, as a comment of the
    /// token or of a node that ends with it.
    pub(crate) fn trails_on_line(&self, token: &SyntaxToken) -> bool {
        let end = token.text_range().end();
        let nodes = token
            .parent_ancestors()
            .take_while(|node| node.text_range().end() == end);
        self.trailing_token
            .get(token)
            .into_iter()
            .chain(nodes.filter_map(|node| self.trailing_node.get(&node)))
            .flatten()
            .any(|&id| self.all[id].position != CommentPosition::OwnLine)
    }

    /// Earliest byte offset of `node` including any attached leading comments.
    pub(crate) fn start_with_leading(&self, node: &SyntaxNode) -> Option<TextSize> {
        let base = self.trimmed_range(node)?.start();
        let leading = self
            .leading_node
            .get(node)
            .and_then(|ids| ids.first())
            .map(|&id| self.all[id].range.start());
        Some(leading.map_or(base, |start| start.min(base)))
    }

    /// Latest byte offset of `node` including any same-line trailing comments.
    pub(crate) fn end_with_same_line_trailing(&self, node: &SyntaxNode) -> Option<TextSize> {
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

    /// Whether nothing, not even a comment, stands between `first` and `second`.
    pub(crate) fn touch(&self, first: &SyntaxElement, second: &SyntaxElement) -> bool {
        self.end_with_trailing(first) == self.start_with_comments(second)
    }

    /// Where `element` starts with its leading comments.
    fn start_with_comments(&self, element: &SyntaxElement) -> Option<TextSize> {
        match element {
            NodeOrToken::Node(node) => self.start_with_leading(node),
            NodeOrToken::Token(token) => {
                let first = self
                    .leading_token
                    .get(token)
                    .and_then(|ids| ids.first().copied())
                    .or_else(|| self.dangling_close.get(token).map(|ids| ids.start));
                Some(
                    first
                        .map_or(token.text_range(), |id| self.all[id].range)
                        .start(),
                )
            }
        }
    }

    /// Where `element` ends with its trailing comments on the same line.
    fn end_with_trailing(&self, element: &SyntaxElement) -> Option<TextSize> {
        match element {
            NodeOrToken::Node(node) => self.end_with_same_line_trailing(node),
            NodeOrToken::Token(token) => {
                let ids = self.trailing_token.get(token);
                let last = ids
                    .into_iter()
                    .flatten()
                    .rfind(|&&id| self.all[id].position != CommentPosition::OwnLine);
                Some(
                    last.map_or(token.text_range(), |&id| self.all[id].range)
                        .end(),
                )
            }
        }
    }

    /// Formats all leading comments attached to `node`.
    pub(crate) fn format_leading(&self, node: &SyntaxNode) -> Vec<FormatElement> {
        let Some(ids) = self.leading_node.get(node) else {
            return Vec::new();
        };
        self.format_leading_ids(ids)
    }

    /// Formats all trailing comments attached to `node`.
    pub(crate) fn format_trailing(&self, node: &SyntaxNode) -> Vec<FormatElement> {
        let Some(ids) = self.trailing_node.get(node) else {
            return Vec::new();
        };
        self.format_trailing_ids(ids)
    }

    /// Formats all dangling comments attached to `node`.
    pub(crate) fn format_dangling(&self, node: &SyntaxNode) -> Vec<FormatElement> {
        let Some(ids) = self.dangling_node.get(node) else {
            return Vec::new();
        };
        self.format_dangling_ids(ids.iter().copied())
    }

    fn format_dangling_ids(&self, ids: impl ExactSizeIterator<Item = usize>) -> Vec<FormatElement> {
        let mut out = Vec::with_capacity(ids.len() * 2);
        for (idx, id) in ids.enumerate() {
            let comment = &self.all[id];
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
    pub(crate) fn format_token_leading(&self, token: &SyntaxToken) -> Vec<FormatElement> {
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
    pub(crate) fn has_token_trailing(&self, token: &SyntaxToken) -> bool {
        self.trailing_token
            .get(token)
            .is_some_and(|ids| !ids.is_empty())
    }

    /// Formats any trailing comments attached directly to `token`.
    pub(crate) fn format_token_trailing(&self, token: &SyntaxToken) -> Vec<FormatElement> {
        let Some(ids) = self.trailing_token.get(token) else {
            return Vec::new();
        };
        self.format_trailing_ids(ids)
    }

    fn format_leading_ids(&self, ids: &[usize]) -> Vec<FormatElement> {
        let mut out = Vec::with_capacity(ids.len() * 2);
        // A wrapped list can put a break before an inline comment. The next
        // pass must not take that break for one the comment needs.
        let inline = ids.iter().all(|&id| {
            let comment = &self.all[id];
            comment.kind != CommentKind::Line && comment.lines_after == 0
        });
        for (idx, &id) in ids.iter().enumerate() {
            let comment = &self.all[id];
            if idx == 0
                && !inline
                && comment.position == CommentPosition::OwnLine
                && comment.lines_before > 0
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
            let comment = &self.all[id];
            match comment.position {
                CommentPosition::EndOfLine => {
                    let text = list(vec![
                        space(),
                        source_text(comment.text.clone(), comment.range),
                    ]);
                    out.push(if comment.kind == CommentKind::Line {
                        line_suffix(text)
                    } else {
                        inline_suffix(text)
                    });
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

        // The highest nodes below `enclosing` that end with the token before
        // the run and start with the token after it.
        let highest = |token: &SyntaxToken, inside: &dyn Fn(TextRange) -> bool| {
            token
                .parent_ancestors()
                .take_while(|node| node != &enclosing && inside(node.text_range()))
                .last()
        };
        let run_start = prev_sig.map_or(TextSize::default(), |tok| tok.text_range().end());
        let run_end = next_sig.map_or(root.text_range().end(), |tok| tok.text_range().start());
        let preceding_node = prev_sig.and_then(|tok| highest(tok, &|range| range.end() <= run_end));
        let following_node =
            next_sig.and_then(|tok| highest(tok, &|range| run_start <= range.start()));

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

        // A comment on the line of the token before the run trails it. The
        // others belong to the nearest node, and to the one below first.
        let before = preceding_node
            .clone()
            .map(NodeOrToken::Node)
            .or_else(|| prev_sig.cloned().map(NodeOrToken::Token));
        // A comment before closing punctuation belongs to what it closes.
        let next_tok = next_sig.filter(|tok| {
            prev_sig.is_none()
                || !matches!(
                    tok.kind(),
                    SyntaxKind::COMMA
                        | SyntaxKind::SEMICOLON
                        | SyntaxKind::R_PAREN
                        | SyntaxKind::R_BRACKET
                )
        });
        let below = match (following_node, preceding_node) {
            (Some(node), _) => Some(NodeOrToken::Node(node)),
            (None, Some(_)) => None,
            (None, None) => next_tok.cloned().map(NodeOrToken::Token),
        };

        // Pure inline block comments on one line between two tokens.
        let inline = prev_sig.is_some()
            && next_sig.is_some()
            && run
                .iter()
                .all(|c| c.lines_before == 0 && c.lines_after == 0 && c.kind != CommentKind::Line);
        for raw in run.drain(..) {
            let trails = raw.same_line_as_prev && !inline;
            let position = if inline {
                CommentPosition::SameLine
            } else if !trails {
                CommentPosition::OwnLine
            } else if raw.kind == CommentKind::Line || raw.lines_after > 0 || next_sig.is_none() {
                CommentPosition::EndOfLine
            } else {
                CommentPosition::SameLine
            };
            let id = self.push_comment(raw, position);
            let ids = match (&before, &below) {
                (Some(owner), _) if trails => self.trailing_ids(owner),
                (_, Some(owner)) => self.leading_ids(owner),
                (Some(owner), None) => self.trailing_ids(owner),
                // Without a token on either side the root is empty.
                (None, None) => self.dangling_node.entry(enclosing.clone()).or_default(),
            };
            ids.push(id);
        }
    }

    fn leading_ids(&mut self, owner: &SyntaxElement) -> &mut Vec<usize> {
        match owner {
            NodeOrToken::Node(node) => self.leading_node.entry(node.clone()).or_default(),
            NodeOrToken::Token(token) => self.leading_token.entry(token.clone()).or_default(),
        }
    }

    fn trailing_ids(&mut self, owner: &SyntaxElement) -> &mut Vec<usize> {
        match owner {
            NodeOrToken::Node(node) => self.trailing_node.entry(node.clone()).or_default(),
            NodeOrToken::Token(token) => self.trailing_token.entry(token.clone()).or_default(),
        }
    }
}

/// Whether `node` prints as the source has it: an `ERROR` region, a Kotlin
/// string template, a damaged Kotlin parameter list, or a node that misses
/// a closing `)`, `]` or `>`. Where such a node ends can depend on the line
/// breaks inside it.
pub(crate) fn is_verbatim(node: &SyntaxNode) -> bool {
    let kind = node.kind();
    if matches!(
        kind,
        SyntaxKind::ERROR | SyntaxKind::KT_STRING_TEMPLATE_EXPR
    ) {
        return true;
    }
    // A parameter may have taken tokens of a declaration where a list did
    // not close. Reflowing that list can make the apparent next declaration
    // start on its own line and change where the parser recovers it.
    if matches!(
        kind,
        SyntaxKind::KT_PARAM_LIST | SyntaxKind::KT_CLASS_PARAM_LIST
    ) && node.children().any(|child| {
        child.kind() == SyntaxKind::ERROR
            || (matches!(
                child.kind(),
                SyntaxKind::KT_PARAM | SyntaxKind::KT_CLASS_PARAM
            ) && child
                .children()
                .any(|part| part.kind() == SyntaxKind::ERROR))
    }) {
        return true;
    }
    // Elsewhere `<` is an operator.
    let angles = matches!(
        kind,
        SyntaxKind::TYPE_PARAM_LIST
            | SyntaxKind::TYPE_ARG_LIST
            | SyntaxKind::KT_TYPE_PARAM_LIST
            | SyntaxKind::KT_TYPE_ARG_LIST
    );
    let mut open = 0usize;
    for child in node.children_with_tokens() {
        match child.kind() {
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => open += 1,
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET => open = open.saturating_sub(1),
            SyntaxKind::LT if angles => open += 1,
            SyntaxKind::GT if angles => open = open.saturating_sub(1),
            _ => {}
        }
    }
    open > 0
}

/// The ranges of the non-trivia tokens of `root`, and the trimmed ranges of its
/// outermost verbatim subtrees, both in source order.
fn scan(root: &SyntaxNode) -> (Vec<TextRange>, Vec<TextRange>) {
    let mut tokens = Vec::new();
    let mut verbatim: Vec<TextRange> = Vec::new();
    for element in root.descendants_with_tokens() {
        let range = element.text_range();
        if range.is_empty() {
            continue;
        }
        match element {
            NodeOrToken::Token(token) if is_significant_token(&token) => tokens.push(range),
            NodeOrToken::Node(node)
                if verbatim
                    .last()
                    .is_none_or(|last| last.end() <= range.start())
                    && is_verbatim(&node) =>
            {
                verbatim.push(range);
            }
            _ => {}
        }
    }
    let verbatim = verbatim
        .into_iter()
        .filter_map(|range| trim(&tokens, range))
        .collect();
    (tokens, verbatim)
}

/// `range` without the trivia at its edges, or `None` when it holds no token.
fn trim(tokens: &[TextRange], range: TextRange) -> Option<TextRange> {
    let first = tokens.partition_point(|token| token.start() < range.start());
    let after = tokens.partition_point(|token| token.end() <= range.end());
    let inside = tokens.get(first..after)?;
    Some(inside.first()?.cover(*inside.last()?))
}

fn lowest_common_ancestor(a: &SyntaxToken, b: &SyntaxToken) -> Option<SyntaxNode> {
    b.parent_ancestors()
        .find(|ancestor| ancestor.text_range().contains_range(a.text_range()))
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
/// comment) and `second` (before any leading comment) using O(gap) token hops,
/// up to two.
pub(crate) fn newlines_between(
    first: &SyntaxElement,
    second: &SyntaxElement,
    comments: &Comments,
) -> u32 {
    let Some(first_end) = comments.end_with_trailing(first) else {
        return 0;
    };
    let Some(second_start) = comments.start_with_comments(second) else {
        return 0;
    };
    let mut token = match first {
        NodeOrToken::Node(node) => last_token_of(node),
        NodeOrToken::Token(token) => Some(token.clone()),
    };
    let mut lines = 0u32;
    while let Some(tok) = token {
        let start = tok.text_range().start();
        if start >= second_start || lines >= 2 {
            break;
        }
        if start >= first_end && tok.kind() == SyntaxKind::NEWLINE {
            lines = lines.saturating_add(count_newlines(tok.text()));
        }
        token = next_token_of(&tok);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::Language;
    use vlie_parser::ParseMode;

    fn parse(source: &str) -> SyntaxNode {
        vlie_parser::parse_text("A.java", source, Language::Java, ParseMode::Full).cst()
    }

    fn first(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
        root.descendants()
            .find(|node| node.kind() == kind)
            .expect("the source holds the node")
    }

    /// The texts of the comments that `owners` attaches to `node`.
    fn texts<'a>(
        comments: &'a Comments,
        owners: &FxHashMap<SyntaxNode, Vec<usize>>,
        node: &SyntaxNode,
    ) -> Vec<&'a str> {
        let ids = owners.get(node).into_iter().flatten();
        ids.map(|&id| comments.all[id].text.as_str()).collect()
    }

    fn all(comments: &Comments) -> Vec<&str> {
        comments.all.iter().map(|c| c.text.as_str()).collect()
    }

    /// REQ-1421, REQ-8203: a comment attaches to the declaration below it, the
    /// statement before it on its line, or the empty body around it.
    #[test]
    fn comments_attach_to_what_they_describe() {
        let root = parse(concat!(
            "// header\n/* block */\nclass A { void f() {\n// empty\n}\n",
            "void g() { int x = 1; // on x\n} }\n",
        ));
        let comments = Comments::from_root(&root);
        let class = first(&root, SyntaxKind::CLASS_DECL);
        assert_eq!(
            texts(&comments, &comments.leading_node, &class),
            ["// header", "/* block */"]
        );
        let local = first(&root, SyntaxKind::LOCAL_VAR_DECL);
        assert_eq!(
            texts(&comments, &comments.trailing_node, &local),
            ["// on x"]
        );
        let empty = first(&root, SyntaxKind::BLOCK);
        assert_eq!(
            texts(&comments, &comments.dangling_node, &empty),
            ["// empty"]
        );
        assert_eq!(
            all(&comments),
            ["// header", "/* block */", "// empty", "// on x"]
        );
    }

    /// REQ-8203: an inline comment before closing punctuation belongs to what
    /// the punctuation closes, and any other one to what follows it.
    #[test]
    fn inline_comments_attach_inside_their_punctuation() {
        let root = parse("class A { void f() { g(/* name */ x); break /* why */; } }");
        let comments = Comments::from_root(&root);
        let argument = first(&root, SyntaxKind::NAME_EXPR);
        let argument = argument
            .parent()
            .and_then(|call| {
                call.descendants()
                    .find(|node| node.kind() == SyntaxKind::ARG_LIST)
            })
            .and_then(|list| list.first_child())
            .expect("the call has an argument");
        assert_eq!(
            texts(&comments, &comments.leading_node, &argument),
            ["/* name */"]
        );
        let word = first(&root, SyntaxKind::BREAK_STMT)
            .first_token()
            .and_then(|token| {
                std::iter::successors(Some(token), next_token_of).find(is_significant_token)
            })
            .expect("the statement has a keyword");
        assert!(comments.has_token_trailing(&word));
    }

    /// REQ-1422: a comment inside a region that prints as the source has it
    /// belongs to the region and is never attached.
    #[test]
    fn comments_inside_verbatim_regions_stay_unattached() {
        let root = parse("class A { void f() { g(a, /* inside */ b\n; } } // after\n");
        let comments = Comments::from_root(&root);
        assert_eq!(all(&comments), ["// after"]);
    }

    /// A node's trimmed range leaves out the trivia the parser puts in front of
    /// its first token, and a node without a token has none.
    #[test]
    fn trimmed_ranges_hold_no_trivia() {
        let source = "class A { /* c */  int  x ; }";
        let root = parse(source);
        let comments = Comments::from_root(&root);
        let field = first(&root, SyntaxKind::FIELD_DECL);
        let range = comments.trimmed_range(&field).expect("the field has text");
        assert_eq!(&source[std::ops::Range::<usize>::from(range)], "int  x ;");
        let modifiers = first(&root, SyntaxKind::MODIFIER_LIST);
        assert_eq!(comments.trimmed_range(&modifiers), None);
    }
}
