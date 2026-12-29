// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The grammar of a documentation comment's text, as javac's documentation
//! comment parser reads it: a main description, then block tags, with HTML,
//! entities, inline tags, and Markdown code constructs.
//!
//! javac builds a tree and reports each problem as an erroneous node of it,
//! so a problem inside a construct javac throws away, such as the content of
//! a tag whose syntax it rejects, is never reported. The scanner keeps the
//! same rule: what it finds inside a construct is recorded past a mark, and
//! dropping the construct truncates the record back to the mark and yields an
//! erroneous node with no children.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::DiagnosticKind;

use super::DocProblem;
use super::markdown::{Blocks, Container, Leaf, LineKind, line_kind};
use super::reference::{Mode, parse_reference};
use super::tags::{StandardTag, lookup_tag};
use super::text::CommentText;
use super::tree::{
    AttributeValueKind, BlockTag, BlockTagKind, DocNode, DocParamType, DocReference,
    HtmlAttribute, HtmlStartTag, InlineTag, MarkdownCodeKind, Snippet,
};
use crate::lexer::java::{
    is_java_identifier_ignorable, is_java_identifier_part, is_java_identifier_start,
};

/// The character the scanner reads past the end of the text.
const EOI: char = '\u{1A}';

/// Where a run of rich text ends.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Phase {
    /// The main description or a block tag's content, which ends at the
    /// next block tag.
    Body,
    /// An inline tag's content, which ends at its unmatched `}`.
    Inline,
}

/// How an inline tag's plain text treats the white space it starts with.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Leading {
    RemoveAll,
    RemoveFirstSpace,
    RetainAll,
}

/// A problem that ends the construct being read: its code and the index
/// javac reports it at, or `None` for the last character the construct read.
type Failure = (DiagnosticKind, Option<usize>);

/// Parsed payload of an inline tag's body.
struct InlineBody {
    reference: Option<Box<DocReference>>,
    snippet: Option<Snippet>,
    content: Vec<DocNode>,
}

/// What a whole comment holds after scanning.
pub(super) struct Scanned {
    pub(super) problems: Vec<DocProblem>,
    pub(super) main_description: Vec<DocNode>,
    pub(super) block_tags: Vec<BlockTag>,
}

/// How a comment's text reads, as javac's `DocTree.Kind` of its text.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Style {
    /// A `/** */` comment: HTML and entities, with `\` plain.
    Traditional,
    /// A `///` comment (JEP 467): `&` and `<` are plain, `\` escapes the
    /// next character, and code spans and code blocks are skipped.
    Markdown,
}

/// Reads the text of a documentation comment of `style`.
pub(super) fn scan(text: &CommentText, style: Style) -> Scanned {
    let mut s = Scanner {
        chars: &text.chars,
        offsets: &text.offsets,
        bp: 0,
        ch: text.chars.first().copied().unwrap_or(EOI),
        newline: true,
        text_start: -1,
        last_non_white: -1,
        problems: Vec::new(),
        markdown: (style == Style::Markdown).then(Blocks::default),
    };
    let main_description = s.content(Phase::Body);
    let mut block_tags = Vec::new();
    while s.more() && s.ch == '@' {
        block_tags.push(s.block_tag());
    }
    Scanned {
        problems: s.problems,
        main_description,
        block_tags,
    }
}

struct Scanner<'a> {
    chars: &'a [char],
    offsets: &'a [u32],
    bp: usize,
    ch: char,
    /// Whether only white space stands between the last line break and the
    /// current character, so an `@` here starts a block tag.
    newline: bool,
    /// Where the pending run of plain text starts, or -1.
    text_start: isize,
    /// The last character of the pending text that isn't white space, or -1.
    last_non_white: isize,
    problems: Vec<DocProblem>,
    /// The block state of a Markdown comment, `None` for a `/** */` one.
    markdown: Option<Blocks>,
}

fn is_white(c: char) -> bool {
    use unicode_general_category::GeneralCategory as G;
    match c {
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}' => true,
        '\u{00A0}' | '\u{2007}' | '\u{202F}' => false,
        _ => matches!(
            unicode_general_category::get_general_category(c),
            G::SpaceSeparator | G::LineSeparator | G::ParagraphSeparator
        ),
    }
}

fn is_horizontal_white(c: char) -> bool {
    c == ' ' || c == '\t'
}

fn is_identifier_start(c: char) -> bool {
    unicode_ident::is_xid_start(c)
}

fn is_identifier_part(c: char) -> bool {
    unicode_ident::is_xid_continue(c) || is_java_identifier_ignorable(c)
}

fn is_unquoted_attribute_end(c: char) -> bool {
    matches!(
        c,
        '\u{000C}' | '\n' | '\r' | '\t' | ' ' | '"' | '\'' | '`' | '=' | '<' | '>'
    )
}

impl Scanner<'_> {
    fn more(&self) -> bool {
        self.bp < self.chars.len()
    }

    fn at(&self, i: usize) -> char {
        self.chars.get(i).copied().unwrap_or(EOI)
    }

    fn offset(&self, i: usize) -> TextSize {
        TextSize::from(self.offsets[i.min(self.chars.len())])
    }

    fn range(&self, start: usize, end: usize) -> TextRange {
        let s = self.offset(start);
        let e = self.offset(end.max(start));
        TextRange::new(s, e.max(s))
    }

    fn problem_range(&self, i: usize) -> TextRange {
        let start = self.offsets[i.min(self.chars.len())];
        let end = self
            .offsets
            .get(i + 1)
            .copied()
            .filter(|end| *end > start)
            .unwrap_or(start + 1);
        TextRange::new(start.into(), end.into())
    }

    fn slice(&self, start: usize, end: usize) -> SmolStr {
        let s = start.min(self.chars.len());
        let e = end.min(self.chars.len()).max(s);
        self.chars[s..e].iter().copied().collect()
    }

    fn next(&mut self) {
        if self.bp < self.chars.len() {
            self.bp += 1;
        }
        self.ch = self.at(self.bp);
        if self.ch == '\n' || self.ch == '\r' {
            self.newline = true;
        }
    }

    fn peek(&self) -> char {
        if self.more() {
            self.at(self.bp + 1)
        } else {
            EOI
        }
    }

    fn mark(&self) -> usize {
        self.problems.len()
    }

    fn discard(&mut self, mark: usize) {
        self.problems.truncate(mark);
    }

    fn skip_white(&mut self) {
        while self.more() && is_white(self.ch) {
            self.next();
        }
    }

    /// Ends the pending text at `end`, pushing a [`DocNode::Text`] when
    /// non-empty.
    fn pending(&mut self, end: isize, out: &mut Vec<DocNode>) {
        if self.text_start == -1 {
            return;
        }
        if self.text_start <= end {
            let start = self.text_start as usize;
            let stop = (end + 1) as usize;
            out.push(DocNode::Text {
                text: self.slice(start, stop),
                range: self.range(start, stop),
            });
        }
        self.text_start = -1;
    }

    fn plain(&mut self) {
        self.newline = false;
        if self.text_start == -1 {
            self.text_start = self.bp as isize;
        }
        self.last_non_white = self.bp as isize;
        self.next();
    }

    /// Records a problem over the text from `pos` to the last character
    /// before the current one that isn't white space, at `pref`, or at that
    /// last character when `pref` is `None`, and returns an erroneous node
    /// with no children. Passing a line break back marks a new line, as javac
    /// does.
    fn erroneous(&mut self, kind: DiagnosticKind, pos: usize, pref: Option<usize>) -> DocNode {
        let mut i = self.bp as isize - 1;
        while i > pos as isize {
            match self.chars[i as usize] {
                '\u{000C}' | '\n' | '\r' => self.newline = true,
                '\t' | ' ' => {}
                _ => break,
            }
            i -= 1;
        }
        let at = pref.unwrap_or(i.max(0) as usize);
        let end = (i.max(pos as isize) as usize + 1).min(self.chars.len());
        self.text_start = -1;
        self.problems.push(DocProblem {
            kind,
            range: self.problem_range(at),
        });
        DocNode::Erroneous {
            range: self.range(pos, end),
        }
    }

    /// Reads rich text up to where `phase` ends it, returning its nodes.
    fn content(&mut self, phase: Phase) -> Vec<DocNode> {
        let mut nodes = Vec::new();
        self.text_start = -1;
        self.last_non_white = -1;
        let mut depth = 1;
        let pos = self.bp;
        let mark = self.mark();
        let markdown = self.markdown.is_some();
        if markdown {
            self.markdown_line(&mut nodes);
        }
        while self.more() {
            match self.ch {
                '\n' | '\r' => {
                    self.next();
                    if markdown {
                        self.markdown_line(&mut nodes);
                    }
                }
                ' ' | '\t' => {
                    if markdown && self.text_start == -1 {
                        self.text_start = self.bp as isize;
                    }
                    self.next();
                }
                // Markdown has no entities and no HTML of its own to read.
                '&' | '<' if markdown => self.plain(),
                // A backslash escapes the character after it, and javac's
                // parser reads one more as text with it.
                '\\' if markdown => {
                    self.plain();
                    self.next();
                    self.plain();
                }
                '`' | '~' if markdown => self.code(&mut nodes),
                '&' => {
                    self.entity_node(&mut nodes);
                }
                '<' => {
                    self.newline = false;
                    self.pending(self.bp as isize - 1, &mut nodes);
                    let node = self.html();
                    nodes.push(node);
                    if self.text_start == -1 {
                        self.text_start = self.bp as isize;
                        self.last_non_white = -1;
                    }
                }
                '{' => {
                    let tag = self.inline_tag_or_brace(&mut nodes);
                    if phase == Phase::Inline && !tag {
                        depth += 1;
                    }
                }
                '}' => {
                    if phase == Phase::Inline {
                        self.newline = false;
                        depth -= 1;
                        if depth == 0 {
                            self.pending(self.bp as isize - 1, &mut nodes);
                            self.next();
                            return nodes;
                        }
                        self.next();
                    } else {
                        self.plain();
                    }
                }
                '@' => {
                    if self.newline {
                        let after = self.peek();
                        if after == '@' || after == '*' {
                            self.pending(self.bp as isize - 1, &mut nodes);
                            let esc_start = self.bp;
                            self.next();
                            let escaped = self.ch;
                            self.newline = false;
                            self.next();
                            nodes.push(DocNode::Text {
                                text: SmolStr::from(escaped.to_string()),
                                range: self.range(esc_start, self.bp),
                            });
                            self.text_start = self.bp as isize;
                            continue;
                        } else if phase == Phase::Body {
                            self.pending(self.last_non_white, &mut nodes);
                            break;
                        }
                    } else if self.text_start != -1
                        && self.bp > 0
                        && self.at(self.bp - 1) == '*'
                        && self.peek() == '/'
                    {
                        self.pending(self.bp as isize - 1, &mut nodes);
                        let esc_start = self.bp;
                        self.next();
                        self.newline = false;
                        self.next();
                        nodes.push(DocNode::Text {
                            text: SmolStr::new_static("/"),
                            range: self.range(esc_start, self.bp),
                        });
                        self.text_start = self.bp as isize;
                        continue;
                    }
                    self.plain();
                }
                _ => self.plain(),
            }
        }
        if self.last_non_white != -1 {
            self.pending(self.last_non_white, &mut nodes);
        }
        if phase == Phase::Inline {
            // javac replaces an inline tag's content with one erroneous node
            // when the comment ends before its `}`.
            self.discard(mark);
            let err = self.erroneous(DiagnosticKind::DocUnterminatedInlineTag, pos, None);
            return vec![err];
        }
        nodes
    }

    /// At the start of a line of a Markdown comment: reads the line's block
    /// structure, and emits an indented code block node when the line is in
    /// an indented code block (`DocCommentParser.initMarkdownLine`).
    fn markdown_line(&mut self, nodes: &mut Vec<DocNode>) {
        let had_text = self.text_start != -1;
        let prev_last = self.last_non_white;
        if !had_text {
            self.text_start = self.bp as isize;
        }
        self.update_blocks();
        if self.blocks().leaf == Leaf::IndentedCode {
            if had_text && prev_last != -1 {
                self.pending(prev_last, nodes);
            } else {
                self.text_start = -1;
            }
            let code_start = self.bp;
            while self.more() && self.ch != '\n' && self.ch != '\r' {
                self.next();
            }
            let code_end = self.bp;
            if code_start < code_end {
                nodes.push(DocNode::MarkdownCode {
                    kind: MarkdownCodeKind::IndentedBlock,
                    text: self.slice(code_start, code_end),
                    range: self.range(code_start, code_end),
                });
            }
            self.text_start = -1;
            self.last_non_white = -1;
        }
    }

    fn blocks(&mut self) -> &mut Blocks {
        self.markdown
            .as_mut()
            .expect("a Markdown comment has its blocks")
    }

    /// A `` ` `` or a `~` in a Markdown comment: a code span or a fenced code
    /// block, whose content is emitted as [`DocNode::MarkdownCode`], or else
    /// the character as text.
    fn code(&mut self, nodes: &mut Vec<DocNode>) {
        self.newline = false;
        let start = self.bp;
        let fenced = self.blocks().leaf == Leaf::FencedCode;
        if self.ch == '`' || fenced {
            let saved_text_start = self.text_start;
            let saved_last = self.last_non_white;
            match self.skip_code() {
                Some(end) => {
                    self.text_start = saved_text_start;
                    self.pending(start as isize - 1, nodes);
                    nodes.push(DocNode::MarkdownCode {
                        kind: if fenced {
                            MarkdownCodeKind::FencedBlock
                        } else {
                            MarkdownCodeKind::Span
                        },
                        text: self.slice(start, end),
                        range: self.range(start, end),
                    });
                    self.text_start = -1;
                    self.last_non_white = -1;
                }
                // An unclosed fence runs to the end of the comment, and an
                // unclosed span is text from the character after its first.
                None if fenced => {
                    self.text_start = saved_text_start;
                    self.pending(start as isize - 1, nodes);
                    let end = self.chars.len();
                    nodes.push(DocNode::MarkdownCode {
                        kind: MarkdownCodeKind::FencedBlock,
                        text: self.slice(start, end),
                        range: self.range(start, end),
                    });
                    self.text_start = -1;
                    self.last_non_white = -1;
                }
                None => {
                    self.bp = start;
                    self.ch = self.at(self.bp);
                    self.newline = false;
                    self.text_start = if saved_text_start == -1 {
                        start as isize
                    } else {
                        saved_text_start
                    };
                    self.last_non_white = start as isize;
                    let _ = saved_last;
                    self.next();
                }
            }
        } else {
            self.plain();
        }
    }

    /// Skips literal code from its opening run of the current character,
    /// returning where it ends, or `None` when its closing run never comes
    /// (`DocCommentParser.Markdown.skipCode`). A fenced block ends at a line
    /// that starts with as long a run, or where its container ends; a span
    /// ends at a run of the same length, unless its block ends first.
    fn skip_code(&mut self) -> Option<usize> {
        let term = self.ch;
        let count = self.count_run(term);
        let initial_leaf = self.blocks().leaf;
        let fenced = initial_leaf == Leaf::FencedCode;
        let initial_block = self.blocks().block_id;
        while self.more() {
            if self.ch == '\n' || self.ch == '\r' {
                self.next();
                self.update_blocks();
                if fenced {
                    let closes = self.blocks().leaf == Leaf::FencedCode
                        && self.ch == term
                        && self.count_run(term) >= count;
                    if closes || self.blocks().block_id != initial_block {
                        self.blocks().leaf = Leaf::None;
                        return Some(self.bp);
                    }
                } else if self.blocks().block_id != initial_block {
                    return None;
                }
            } else {
                if self.ch == term
                    && initial_leaf != Leaf::FencedCode
                    && self.count_run(term) == count
                {
                    return Some(self.bp);
                }
                self.next();
            }
        }
        None
    }

    /// Reads the run of `c` at the cursor and returns its length.
    fn count_run(&mut self, c: char) -> usize {
        let mut n = 1;
        self.next();
        while self.more() && self.ch == c {
            n += 1;
            self.next();
        }
        n
    }

    /// Reads spaces and tabs, a tab to the next stop of 4, from `initial`.
    fn read_indent(&mut self, initial: usize) -> usize {
        let mut indent = initial;
        while self.more() {
            match self.ch {
                ' ' => indent += 1,
                '\t' => indent += 4 - indent % 4,
                _ => return indent,
            }
            self.next();
        }
        indent
    }

    /// The rest of the current line, from the cursor.
    fn peek_line(&self) -> Vec<char> {
        let end = self.chars[self.bp.min(self.chars.len())..]
            .iter()
            .position(|c| *c == '\n' || *c == '\r')
            .map_or(self.chars.len(), |p| self.bp + p);
        self.chars[self.bp.min(end)..end].to_vec()
    }

    /// Updates the block state at the start of a line: which containers it
    /// continues, closes or opens, and whether it is code
    /// (`DocCommentParser.Markdown.update`).
    fn update_blocks(&mut self) {
        let previous = self.blocks().leaf;
        let indent = self.read_indent(0);
        let line = self.peek_line();
        let rest = |at: usize| &line[at.min(line.len())..];
        let mut peek = 0usize;
        let mut index = 0usize;
        loop {
            if index == self.blocks().containers.len() {
                if previous == Leaf::FencedCode {
                    return;
                }
                if indent >= self.blocks().code_indent() && previous != Leaf::Paragraph {
                    let blocks = self.blocks();
                    blocks.leaf = Leaf::IndentedCode;
                    if previous != Leaf::IndentedCode {
                        blocks.block_id += 1;
                    }
                    return;
                }
                match line_kind(rest(peek)) {
                    LineKind::BulletedListItem | LineKind::OrderedListItem => {
                        let mut count = indent;
                        while self.more() && self.ch != ' ' && self.ch != '\t' {
                            count += 1;
                            self.next();
                        }
                        let item_indent = self.read_indent(count);
                        let blocks = self.blocks();
                        blocks.containers.push(Container::ListItem(item_indent));
                        blocks.block_id += 1;
                        index += 1;
                        peek = item_indent.saturating_sub(indent);
                    }
                    LineKind::BlockQuote => {
                        let blocks = self.blocks();
                        blocks.containers.push(Container::Quote(indent + 1));
                        blocks.block_id += 1;
                        index += 1;
                        peek += 1;
                    }
                    LineKind::Other => {
                        self.blocks().leaf = Leaf::Paragraph;
                        return;
                    }
                    LineKind::AtxHeader
                    | LineKind::SetextUnderline
                    | LineKind::ThematicBreak
                    | LineKind::Blank => {
                        let blocks = self.blocks();
                        blocks.leaf = Leaf::None;
                        blocks.block_id += 1;
                        return;
                    }
                    LineKind::CodeFence => {
                        let blocks = self.blocks();
                        blocks.leaf = Leaf::FencedCode;
                        blocks.block_id += 1;
                        return;
                    }
                }
            } else {
                let container = self.blocks().containers[index];
                let kind = line_kind(rest(peek));
                let continues = match container {
                    Container::ListItem(item_indent) => {
                        indent >= item_indent || kind == LineKind::Blank
                    }
                    Container::Quote(_) => kind == LineKind::BlockQuote,
                };
                if continues {
                    index += 1;
                    if matches!(container, Container::Quote(_)) {
                        peek += 1;
                    }
                } else if kind == LineKind::Other && previous == Leaf::Paragraph {
                    // A lazy continuation line keeps the paragraph.
                    return;
                } else {
                    let blocks = self.blocks();
                    blocks.containers.truncate(index);
                    blocks.block_id += 1;
                }
            }
        }
    }

    /// An entity in rich text: the pending text ends before it.
    fn entity_node(&mut self, out: &mut Vec<DocNode>) {
        self.newline = false;
        self.pending(self.bp as isize - 1, out);
        let node = self.entity();
        out.push(node);
        if self.text_start == -1 {
            self.text_start = self.bp as isize;
            self.last_non_white = -1;
        }
    }

    /// Reads after a `{`: an inline tag, the `{@@` escape, or a plain brace.
    /// Returns whether it read an inline tag.
    fn inline_tag_or_brace(&mut self, out: &mut Vec<DocNode>) -> bool {
        self.newline = false;
        self.next();
        if self.ch == '@' {
            if self.peek() == '@' {
                if self.text_start == -1 {
                    self.text_start = self.bp as isize - 1;
                }
                self.pending(self.bp as isize - 1, out);
                let esc_start = self.bp;
                self.next();
                self.next();
                out.push(DocNode::Text {
                    text: SmolStr::new_static("@"),
                    range: self.range(esc_start, self.bp),
                });
                self.text_start = -1;
                self.last_non_white = self.bp as isize;
                false
            } else {
                self.pending(self.bp as isize - 2, out);
                let node = self.inline_tag();
                out.push(node);
                self.text_start = self.bp as isize;
                self.last_non_white = -1;
                true
            }
        } else {
            if self.text_start == -1 {
                self.text_start = self.bp as isize - 1;
            }
            self.last_non_white = self.bp as isize;
            false
        }
    }

    /// Reads an inline tag, standing at its `@`.
    fn inline_tag(&mut self) -> DocNode {
        let p = self.bp - 1;
        let mark = self.mark();
        self.next();
        if !is_identifier_start(self.ch) {
            let pref = self.bp;
            return self.erroneous(DiagnosticKind::DocNoTagName, p, Some(pref));
        }
        let name_start = self.bp;
        let name = self.read_tag_name();
        let name_end = self.bp;
        let result = match lookup_tag(&name) {
            None => {
                self.skip_white();
                self.inline_text(Leading::RemoveAll).map(|text_node| {
                    self.next();
                    InlineBody {
                        reference: None,
                        snippet: None,
                        content: text_node.into_iter().collect(),
                    }
                })
            }
            Some(spec) => {
                if !spec.tag.keeps_white_space() {
                    self.skip_white();
                }
                if spec.is_block_only() {
                    // A block tag written inline is read as unknown text.
                    self.inline_text(Leading::RemoveAll).map(|text_node| {
                        self.next();
                        InlineBody {
                            reference: None,
                            snippet: None,
                            content: text_node.into_iter().collect(),
                        }
                    })
                } else {
                    self.inline_tag_body(spec.tag)
                }
            }
        };
        match result {
            Ok(body) => DocNode::InlineTag(Box::new(InlineTag {
                name: SmolStr::new(name),
                range: self.range(p, self.bp),
                name_range: self.range(name_start, name_end),
                reference: body.reference,
                snippet: body.snippet,
                content: body.content,
            })),
            Err((kind, pref)) => {
                self.discard(mark);
                self.erroneous(kind, p, pref)
            }
        }
    }

    fn inline_tag_body(&mut self, tag: StandardTag) -> Result<InlineBody, Failure> {
        let mut reference = None;
        let mut snippet = None;
        let mut content = Vec::new();
        match tag {
            StandardTag::Code | StandardTag::Literal => {
                if let Some(text_node) = self.inline_text(Leading::RemoveFirstSpace)? {
                    content.push(text_node);
                }
                self.next();
            }
            StandardTag::DocRoot => {
                if self.ch == '}' {
                    self.next();
                } else {
                    let at = self.bp;
                    self.inline_text(Leading::RemoveAll)?;
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, Some(at)));
                }
            }
            StandardTag::Index => {
                self.skip_white();
                if self.ch == '}' {
                    return Err((DiagnosticKind::DocNoContent, None));
                }
                let term = if self.ch == '"' {
                    self.quoted_string()
                } else {
                    self.inline_word()
                };
                let Some((term_start, term_end)) = term else {
                    return Err((DiagnosticKind::DocNoContent, None));
                };
                content.push(DocNode::Text {
                    text: self.slice(term_start, term_end),
                    range: self.range(term_start, term_end),
                });
                self.skip_white();
                if self.ch == '}' {
                    self.next();
                } else {
                    content.extend(self.inline_content());
                }
            }
            StandardTag::InheritDoc => {
                reference = self.reference(Mode::TypeOnly)?.map(Box::new);
                self.skip_white();
                if self.ch == '}' {
                    self.next();
                } else {
                    let at = self.bp;
                    self.inline_text(Leading::RemoveAll)?;
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, Some(at)));
                }
            }
            StandardTag::Link | StandardTag::LinkPlain => {
                reference = self.reference(Mode::TypeOrMember)?.map(Box::new);
                content = self.inline_content();
            }
            StandardTag::Return | StandardTag::Summary => {
                content = self.inline_content();
            }
            StandardTag::Snippet => {
                snippet = Some(self.snippet()?);
            }
            StandardTag::SystemProperty => {
                self.skip_white();
                if self.ch == '}' {
                    return Err((DiagnosticKind::DocNoContent, None));
                }
                let prop_start = self.bp;
                self.next();
                while (self.more() && is_identifier_part(self.ch)) || self.ch == '.' {
                    self.next();
                }
                let prop_end = self.bp;
                self.skip_white();
                if self.ch != '}' {
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, None));
                }
                self.next();
                content.push(DocNode::Text {
                    text: self.slice(prop_start, prop_end),
                    range: self.range(prop_start, prop_end),
                });
            }
            StandardTag::Value => {
                self.skip_white();
                match self.ch {
                    '%' => {
                        if let Some((fmt_start, fmt_end)) = self.inline_word() {
                            content.push(DocNode::Text {
                                text: self.slice(fmt_start, fmt_end),
                                range: self.range(fmt_start, fmt_end),
                            });
                        }
                        self.skip_white();
                    }
                    '"' => {
                        if let Some((fmt_start, fmt_end)) = self.quoted_string() {
                            content.push(DocNode::Text {
                                text: self.slice(fmt_start, fmt_end),
                                range: self.range(fmt_start, fmt_end),
                            });
                        }
                        self.skip_white();
                    }
                    _ => {}
                }
                reference = self.reference(Mode::Member)?.map(Box::new);
                self.skip_white();
                if self.ch != '}' {
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, None));
                }
                self.next();
            }
            _ => unreachable!("{tag:?} is a block tag"),
        }
        Ok(InlineBody {
            reference,
            snippet,
            content,
        })
    }

    fn snippet(&mut self) -> Result<Snippet, Failure> {
        self.skip_white();
        let attributes = self.snippet_attributes();
        let at_end = |s: &Self| !s.more();
        match self.ch {
            '}' => {
                self.next();
                Ok(Snippet {
                    attributes,
                    body: None,
                    body_range: None,
                })
            }
            ':' => {
                self.newline = false;
                self.next();
                while self.more() && is_horizontal_white(self.ch) {
                    self.next();
                }
                if !self.newline {
                    return Err(if at_end(self) {
                        (DiagnosticKind::DocNoContent, None)
                    } else {
                        (DiagnosticKind::DocUnexpectedContent, None)
                    });
                }
                self.next();
                let body_node = self.inline_text(Leading::RetainAll)?;
                self.next();
                let (body, body_range) = match body_node {
                    Some(DocNode::Text { text, range }) => (Some(text), Some(range)),
                    _ => (Some(SmolStr::new_static("")), None),
                };
                Ok(Snippet {
                    attributes,
                    body,
                    body_range,
                })
            }
            _ if at_end(self) => Err((DiagnosticKind::DocNoContent, None)),
            _ => Err((DiagnosticKind::DocUnexpectedContent, None)),
        }
    }

    fn snippet_attributes(&mut self) -> Vec<HtmlAttribute> {
        let mut attrs = Vec::new();
        self.skip_white();
        while self.more() && is_identifier_start(self.ch) {
            let attr_start = self.bp;
            self.read_attribute_name();
            let name_end = self.bp;
            let name = self.slice(attr_start, name_end);
            let name_range = self.range(attr_start, name_end);
            self.skip_white();
            let (value_kind, value, value_range, attr_end) = if self.ch == '=' {
                self.next();
                self.skip_white();
                if self.ch == '\'' || self.ch == '"' {
                    self.newline = false;
                    let quote = self.ch;
                    let kind = if quote == '\'' {
                        AttributeValueKind::SingleQuoted
                    } else {
                        AttributeValueKind::DoubleQuoted
                    };
                    self.next();
                    let val_start = self.bp;
                    while self.more() && self.ch != quote {
                        self.next();
                    }
                    let val_end = self.bp;
                    let val = self.slice(val_start, val_end);
                    let val_range = self.range(val_start, val_end);
                    self.next();
                    let end = self.bp;
                    self.text_start = -1;
                    self.skip_white();
                    (kind, Some(val), Some(val_range), end)
                } else {
                    let val_start = self.bp;
                    while self.more()
                        && self.ch != '}'
                        && self.ch != ':'
                        && !is_unquoted_attribute_end(self.ch)
                    {
                        self.next();
                    }
                    let val_end = self.bp;
                    let val = self.slice(val_start, val_end);
                    let val_range = self.range(val_start, val_end);
                    self.text_start = -1;
                    self.skip_white();
                    (
                        AttributeValueKind::Unquoted,
                        Some(val),
                        Some(val_range),
                        val_end,
                    )
                }
            } else {
                (AttributeValueKind::Empty, None, None, name_end)
            };
            attrs.push(HtmlAttribute {
                name,
                range: self.range(attr_start, attr_end),
                name_range,
                value_kind,
                value,
                value_range,
            });
        }
        attrs
    }

    /// Reads a block tag, standing at its `@`.
    fn block_tag(&mut self) -> BlockTag {
        self.newline = false;
        let p = self.bp;
        let mark = self.mark();
        self.next();
        if !is_identifier_start(self.ch) {
            let pref = self.bp;
            let _ = self.block_content();
            self.discard(mark);
            let err = self.erroneous(DiagnosticKind::DocNoTagName, p, Some(pref));
            let name_range = self.range(p, p + 1);
            return BlockTag {
                name: SmolStr::new_static(""),
                range: err.range(),
                name_range,
                content_range: TextRange::empty(name_range.end()),
                kind: BlockTagKind::Erroneous,
                content: Vec::new(),
            };
        }
        let name = self.read_tag_name();
        let name_end = self.bp;
        let name_range = self.range(p, name_end);
        let result = match lookup_tag(&name) {
            None => {
                let content = self.block_content();
                Ok((BlockTagKind::Standard, content))
            }
            Some(spec) if spec.is_inline_only() => {
                let err = self.erroneous(DiagnosticKind::DocBadInlineTag, p, None);
                return BlockTag {
                    name: SmolStr::new(name),
                    range: err.range(),
                    name_range,
                    content_range: TextRange::empty(name_range.end()),
                    kind: BlockTagKind::Erroneous,
                    content: Vec::new(),
                };
            }
            Some(spec) => self.block_tag_body(spec.tag),
        };
        match result {
            Ok((kind, content)) => {
                let content_range = block_content_range(&kind, &content, name_range.end());
                let range = TextRange::new(
                    name_range.start(),
                    content_range.end().max(name_range.end()),
                );
                BlockTag {
                    name: SmolStr::new(name),
                    range,
                    name_range,
                    content_range,
                    kind,
                    content,
                }
            }
            Err((kind, pref)) => {
                let _ = self.block_content();
                self.discard(mark);
                let err = self.erroneous(kind, p, pref);
                BlockTag {
                    name: SmolStr::new(name),
                    range: err.range(),
                    name_range,
                    content_range: TextRange::empty(name_range.end()),
                    kind: BlockTagKind::Erroneous,
                    content: Vec::new(),
                }
            }
        }
    }

    fn block_tag_body(
        &mut self,
        tag: StandardTag,
    ) -> Result<(BlockTagKind, Vec<DocNode>), Failure> {
        match tag {
            StandardTag::Exception
            | StandardTag::Throws
            | StandardTag::Provides
            | StandardTag::Uses => {
                self.skip_white();
                let Some(doc_ref) = self.reference(Mode::TypeOnly)? else {
                    return Err((DiagnosticKind::DocRefSyntaxError, Some(self.bp)));
                };
                let content = self.block_content();
                Ok((BlockTagKind::Reference(Box::new(doc_ref)), content))
            }
            StandardTag::Param => {
                self.skip_white();
                let param_start = self.bp;
                let type_parameter = self.ch == '<';
                if type_parameter {
                    self.next();
                }
                let (name, _, _) = self.identifier()?;
                if type_parameter {
                    if self.ch != '>' {
                        return Err((DiagnosticKind::DocGtExpected, Some(self.bp)));
                    }
                    self.next();
                }
                let param_range = self.range(param_start, self.bp);
                self.skip_white();
                let content = self.block_content();
                Ok((
                    BlockTagKind::Param {
                        type_parameter,
                        param_name: SmolStr::new(name),
                        param_range,
                    },
                    content,
                ))
            }
            StandardTag::See => self.see(),
            StandardTag::SerialField => {
                self.skip_white();
                let (field_name, field_start, field_end) = self.identifier()?;
                self.skip_white();
                let Some(field_type) = self.reference(Mode::TypeOnly)? else {
                    return Err((DiagnosticKind::DocRefSyntaxError, Some(self.bp)));
                };
                let content = if is_white(self.ch) {
                    self.skip_white();
                    self.block_content()
                } else {
                    Vec::new()
                };
                Ok((
                    BlockTagKind::SerialField {
                        field_name: SmolStr::new(field_name),
                        field_name_range: self.range(field_start, field_end),
                        field_type: Box::new(field_type),
                    },
                    content,
                ))
            }
            StandardTag::Spec => {
                self.skip_white();
                let Some((url_start, url_end)) = self.inline_word() else {
                    return Err((DiagnosticKind::DocNoUrl, None));
                };
                let url = self.slice(url_start, url_end);
                if url.chars().all(char::is_whitespace) {
                    return Err((DiagnosticKind::DocNoUrl, None));
                }
                let url_range = self.range(url_start, url_end);
                self.skip_white();
                let content = self.block_content();
                if content.is_empty() {
                    return Err((DiagnosticKind::DocNoTitle, None));
                }
                Ok((BlockTagKind::Spec { url, url_range }, content))
            }
            _ => {
                let content = self.block_content();
                Ok((BlockTagKind::Standard, content))
            }
        }
    }

    fn see(&mut self) -> Result<(BlockTagKind, Vec<DocNode>), Failure> {
        self.skip_white();
        match self.ch {
            '"' => {
                if let Some((str_start, str_end)) = self.quoted_string() {
                    self.skip_white();
                    if self.ch == '@' || !self.more() {
                        let node = DocNode::Text {
                            text: self.slice(str_start, str_end),
                            range: self.range(str_start, str_end),
                        };
                        return Ok((BlockTagKind::Standard, vec![node]));
                    }
                }
            }
            '<' => {
                let content = self.block_content();
                return Ok((BlockTagKind::Standard, content));
            }
            '@' if self.newline => return Err((DiagnosticKind::DocNoContent, None)),
            _ if !self.more() => return Err((DiagnosticKind::DocNoContent, None)),
            c if is_java_identifier_start(c) || c == '#' => {
                let Some(doc_ref) = self.reference(Mode::TypeOrMember)? else {
                    return Err((DiagnosticKind::DocRefSyntaxError, Some(self.bp)));
                };
                let content = self.block_content();
                return Ok((BlockTagKind::Reference(Box::new(doc_ref)), content));
            }
            _ => {}
        }
        Err((DiagnosticKind::DocUnexpectedContent, None))
    }

    fn block_content(&mut self) -> Vec<DocNode> {
        while self.more() && is_horizontal_white(self.ch) {
            self.next();
        }
        self.content(Phase::Body)
    }

    fn inline_content(&mut self) -> Vec<DocNode> {
        self.skip_white();
        self.content(Phase::Inline)
    }

    /// Reads an inline tag's plain text up to its unmatched `}`, which it
    /// stands at after.
    fn inline_text(&mut self, leading: Leading) -> Result<Option<DocNode>, Failure> {
        match leading {
            Leading::RemoveAll => self.skip_white(),
            Leading::RemoveFirstSpace => {
                if self.ch == ' ' {
                    self.next();
                }
            }
            Leading::RetainAll => {}
        }
        let start = self.bp;
        let mut depth = 1;
        while self.more() {
            match self.ch {
                '\n' | '\r' | '\u{000C}' | ' ' | '\t' => {}
                '{' => {
                    self.newline = false;
                    self.last_non_white = self.bp as isize;
                    depth += 1;
                }
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let end = self.bp;
                        return Ok((start < end).then(|| DocNode::Text {
                            text: self.slice(start, end),
                            range: self.range(start, end),
                        }));
                    }
                    self.newline = false;
                    self.last_non_white = self.bp as isize;
                }
                _ => {
                    self.newline = false;
                    self.last_non_white = self.bp as isize;
                }
            }
            self.next();
        }
        Err((DiagnosticKind::DocUnterminatedInlineTag, None))
    }

    /// Reads a reference, a type or a member, up to white space outside its
    /// `()` and `<>`, or the end of the tag. Returns `Ok(None)` when the
    /// reference is empty immediately before `}`.
    fn reference(&mut self, mode: Mode) -> Result<Option<DocReference>, Failure> {
        let pos = self.bp;
        let mut depth: i32 = 0;
        while self.more() {
            match self.ch {
                '\n' | '\r' | '\u{000C}' | ' ' | '\t' => {
                    if depth == 0 {
                        break;
                    }
                }
                '(' | '<' => {
                    self.newline = false;
                    depth += 1;
                }
                ')' | '>' => {
                    self.newline = false;
                    depth -= 1;
                }
                '}' => {
                    if self.bp == pos {
                        return Ok(None);
                    }
                    self.newline = false;
                    break;
                }
                '@' => {
                    if self.newline {
                        break;
                    }
                }
                _ => self.newline = false,
            }
            self.next();
        }
        if depth > 0 {
            return Err((DiagnosticKind::DocUnterminatedSignature, None));
        }
        let end = self.bp;
        let signature: Vec<char> = self.chars[pos..end].to_vec();
        let parsed = parse_reference(&signature, mode)
            .map_err(|(kind, at)| (kind, Some((pos as isize + at).max(0) as usize)))?;
        let part = |span: Option<(usize, usize)>| {
            span.map(|(a, b)| (self.slice(pos + a, pos + b), self.range(pos + a, pos + b)))
        };
        let (module, module_range) = part(parsed.module).unzip();
        let (type_text, type_range) = part(parsed.type_span).unzip();
        let (member, member_range) = part(parsed.member).unzip();
        let (fragment, fragment_range) = part(parsed.fragment).unzip();
        let params = parsed.params.map(|list| {
            list.into_iter()
                .map(|p| DocParamType {
                    type_text: SmolStr::new(p.type_text),
                    name: p.name.map(SmolStr::new),
                    range: self.range(pos + p.start, pos + p.end),
                })
                .collect()
        });
        Ok(Some(DocReference {
            text: self.slice(pos, end),
            range: self.range(pos, end),
            module,
            module_range,
            type_text,
            type_range,
            member,
            member_range,
            fragment,
            fragment_range,
            params,
        }))
    }

    fn identifier(&mut self) -> Result<(String, usize, usize), Failure> {
        self.skip_white();
        if !is_java_identifier_start(self.ch) {
            return Err((DiagnosticKind::DocIdentifierExpected, None));
        }
        let start = self.bp;
        self.next();
        while self.more() && is_java_identifier_part(self.ch) {
            self.next();
        }
        Ok((self.chars[start..self.bp].iter().collect(), start, self.bp))
    }

    /// Reads a quoted string, standing at its opening `"`, returning its
    /// `(start, end)` character span when it closes before the next block tag
    /// or the end of the text.
    fn quoted_string(&mut self) -> Option<(usize, usize)> {
        let start = self.bp;
        self.newline = false;
        self.next();
        while self.more() {
            match self.ch {
                '"' => {
                    self.next();
                    return Some((start, self.bp));
                }
                '@' if self.newline => return None,
                _ => {}
            }
            self.next();
        }
        None
    }

    /// Reads one word, up to white space or an unmatched `}`, returning its
    /// `(start, end)` character span, or `None` when the next block tag or
    /// the end of the text comes first.
    fn inline_word(&mut self) -> Option<(usize, usize)> {
        let pos = self.bp;
        let mut depth = 0;
        while self.more() {
            match self.ch {
                '\n' | '\r' | '\u{000C}' | ' ' | '\t' => {
                    return Some((pos, self.bp));
                }
                '@' if self.newline => return None,
                '{' => depth += 1,
                '}' => {
                    if depth == 0 {
                        return Some((pos, self.bp));
                    }
                    depth -= 1;
                }
                _ => {}
            }
            self.newline = false;
            self.next();
        }
        None
    }

    fn entity(&mut self) -> DocNode {
        let p = self.bp;
        self.next();
        let mut named = false;
        if self.ch == '#' {
            self.next();
            if self.ch.is_ascii_digit() {
                while self.more() && self.ch.is_ascii_digit() {
                    self.next();
                }
                named = true;
            } else if self.ch == 'x' || self.ch == 'X' {
                self.next();
                if self.ch.is_ascii_hexdigit() {
                    while self.more() && self.ch.is_ascii_hexdigit() {
                        self.next();
                    }
                    named = true;
                }
            }
        } else if is_identifier_start(self.ch) {
            self.read_identifier();
            named = true;
        }
        if !named {
            self.erroneous(DiagnosticKind::DocBadEntity, p, None)
        } else if self.ch != ';' {
            self.erroneous(DiagnosticKind::DocMissingSemicolon, p, None)
        } else {
            let name = self.slice(p + 1, self.bp);
            self.next();
            DocNode::Entity {
                name,
                range: self.range(p, self.bp),
            }
        }
    }

    /// Reads an HTML construct, standing at its `<`. A malformed one is read
    /// again as text from the character after the `<`.
    fn html(&mut self) -> DocNode {
        let p = self.bp;
        self.next();
        if is_identifier_start(self.ch) {
            let name_start = self.bp;
            self.read_identifier();
            let name_end = self.bp;
            let name = self.slice(name_start, name_end);
            let name_range = self.range(name_start, name_end);
            // javac's `-Xdoclint` never reads inside an attribute's value,
            // so nothing found there is reported.
            let mark = self.mark();
            let attributes = self.html_attributes();
            self.discard(mark);
            let self_closing = if self.ch == '/' {
                self.next();
                true
            } else {
                false
            };
            if self.ch == '>' {
                self.next();
                return DocNode::HtmlStartTag(HtmlStartTag {
                    name,
                    range: self.range(p, self.bp),
                    name_range,
                    attributes,
                    self_closing,
                });
            }
        } else if self.ch == '/' {
            self.next();
            if is_identifier_start(self.ch) {
                let name_start = self.bp;
                self.read_identifier();
                let name_end = self.bp;
                let name = self.slice(name_start, name_end);
                self.skip_white();
                if self.ch == '>' {
                    self.next();
                    return DocNode::HtmlEndTag {
                        name,
                        range: self.range(p, self.bp),
                    };
                }
            }
        } else if self.ch == '!' {
            self.next();
            if self.ch == '-' {
                self.next();
                if self.ch == '-' {
                    self.next();
                    while self.more() {
                        let mut dashes = 0;
                        while self.more() && self.ch == '-' {
                            dashes += 1;
                            self.next();
                        }
                        if dashes >= 2 && self.ch == '>' {
                            self.next();
                            return DocNode::HtmlComment {
                                text: self.slice(p, self.bp),
                                range: self.range(p, self.bp),
                            };
                        }
                        self.next();
                    }
                }
            } else if is_identifier_start(self.ch) && self.word_is("doctype") {
                self.read_identifier();
                self.next();
                self.skip_white();
                while self.more() {
                    if self.ch == '>' {
                        self.next();
                        return DocNode::HtmlRaw {
                            text: self.slice(p, self.bp),
                            range: self.range(p, self.bp),
                        };
                    }
                    self.next();
                }
            } else {
                for c in "[CDATA[".chars() {
                    if self.ch == c {
                        self.next();
                    } else {
                        return self.erroneous(DiagnosticKind::DocInvalidHtml, p, None);
                    }
                }
                while self.more() {
                    if self.ch == ']' {
                        let mut brackets = 0;
                        while self.more() && self.ch == ']' {
                            brackets += 1;
                            self.next();
                        }
                        if brackets >= 2 && self.ch == '>' {
                            self.next();
                            return DocNode::HtmlRaw {
                                text: self.slice(p, self.bp),
                                range: self.range(p, self.bp),
                            };
                        }
                    } else {
                        self.next();
                    }
                }
                return self.erroneous(DiagnosticKind::DocInvalidHtml, p, None);
            }
        }
        self.bp = p + 1;
        self.ch = self.at(self.bp);
        self.erroneous(DiagnosticKind::DocMalformedHtml, p, None)
    }

    fn html_attributes(&mut self) -> Vec<HtmlAttribute> {
        let mut attrs = Vec::new();
        let mut scratch = Vec::new();
        self.skip_white();
        while self.more() && is_identifier_start(self.ch) {
            let attr_start = self.bp;
            self.read_attribute_name();
            let name_end = self.bp;
            let name = self.slice(attr_start, name_end);
            let name_range = self.range(attr_start, name_end);
            self.skip_white();
            let (value_kind, value, value_range, attr_end) = if self.ch == '=' {
                self.next();
                self.skip_white();
                if self.ch == '\'' || self.ch == '"' {
                    self.newline = false;
                    let quote = self.ch;
                    let kind = if quote == '\'' {
                        AttributeValueKind::SingleQuoted
                    } else {
                        AttributeValueKind::DoubleQuoted
                    };
                    self.next();
                    let val_start = self.bp;
                    self.text_start = self.bp as isize;
                    while self.more() && self.ch != quote {
                        self.attribute_value_char(&mut scratch);
                    }
                    let val_end = self.bp;
                    self.pending(self.bp as isize - 1, &mut scratch);
                    let val = self.slice(val_start, val_end);
                    let val_range = self.range(val_start, val_end);
                    self.next();
                    let end = self.bp;
                    self.skip_white();
                    (kind, Some(val), Some(val_range), end)
                } else {
                    let val_start = self.bp;
                    self.text_start = self.bp as isize;
                    while self.more() && !is_unquoted_attribute_end(self.ch) {
                        self.attribute_value_char(&mut scratch);
                    }
                    let val_end = self.bp;
                    self.pending(self.bp as isize - 1, &mut scratch);
                    let val = self.slice(val_start, val_end);
                    let val_range = self.range(val_start, val_end);
                    self.skip_white();
                    (
                        AttributeValueKind::Unquoted,
                        Some(val),
                        Some(val_range),
                        val_end,
                    )
                }
            } else {
                (AttributeValueKind::Empty, None, None, name_end)
            };
            attrs.push(HtmlAttribute {
                name,
                range: self.range(attr_start, attr_end),
                name_range,
                value_kind,
                value,
                value_range,
            });
            scratch.clear();
        }
        attrs
    }

    fn attribute_value_char(&mut self, scratch: &mut Vec<DocNode>) {
        match self.ch {
            '&' => {
                self.entity_node(scratch);
            }
            '{' => {
                self.inline_tag_or_brace(scratch);
            }
            _ => self.next(),
        }
    }

    /// Whether the identifier at the current character is `word`, in any
    /// case.
    fn word_is(&self, word: &str) -> bool {
        let mut end = self.bp + 1;
        while end < self.chars.len() && is_identifier_part(self.chars[end]) {
            end += 1;
        }
        let found: String = self.chars[self.bp..end].iter().collect();
        found.to_lowercase() == word
    }

    fn read_identifier(&mut self) {
        self.next();
        while self.more() && is_identifier_part(self.ch) {
            self.next();
        }
    }

    fn read_attribute_name(&mut self) {
        self.next();
        while self.more() && (is_identifier_part(self.ch) || self.ch == '-') {
            self.next();
        }
    }

    fn read_tag_name(&mut self) -> String {
        let start = self.bp;
        self.next();
        while self.more() && (is_identifier_part(self.ch) || matches!(self.ch, '.' | '-' | ':')) {
            self.next();
        }
        self.chars[start..self.bp].iter().collect()
    }
}

/// Computes a block tag's content range from its structured payload and
/// rich-text content nodes, falling back to an empty range at `fallback`.
fn block_content_range(
    kind: &BlockTagKind,
    content: &[DocNode],
    fallback: TextSize,
) -> TextRange {
    let lead = match kind {
        BlockTagKind::Param { param_range, .. } => Some(*param_range),
        BlockTagKind::Reference(doc_ref) => Some(doc_ref.range),
        BlockTagKind::SerialField {
            field_name_range,
            field_type,
            ..
        } => Some(TextRange::new(
            field_name_range.start(),
            field_type.range.end(),
        )),
        BlockTagKind::Spec { url_range, .. } => Some(*url_range),
        BlockTagKind::Standard | BlockTagKind::Erroneous => None,
    };
    let tail = content
        .first()
        .zip(content.last())
        .map(|(first, last)| TextRange::new(first.range().start(), last.range().end()));
    match (lead, tail) {
        (Some(a), Some(b)) => TextRange::new(a.start().min(b.start()), a.end().max(b.end())),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => TextRange::empty(fallback),
    }
}
