// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Markdown structure javac's documentation comment parser reads in a
//! `///` comment (JEP 467): only enough of CommonMark's blocks to know where
//! literal code stands, so the tags in a code span or a code block are text.
//!
//! javac's `DocCommentParser.Markdown` keeps the open container blocks, list
//! items and block quotes, the kind of the current leaf block, and a serial
//! number that changes at every line that starts a new block, which ends a
//! code span left open. Each line is classified by its start alone, as its
//! `LineKind` patterns do; lists aren't modelled as a whole, so each item's
//! indentation is its own.

/// A container block that is open.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Container {
    /// A list item whose content starts at this indentation.
    ListItem(usize),
    /// A block quote whose content starts at this indentation.
    Quote(usize),
}

impl Container {
    fn indent(self) -> usize {
        match self {
            Container::ListItem(indent) | Container::Quote(indent) => indent,
        }
    }
}

/// The kind of the current leaf block.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub(super) enum Leaf {
    /// A heading, a thematic break, a blank line or nothing yet.
    #[default]
    None,
    Paragraph,
    FencedCode,
    IndentedCode,
}

/// The block state of a Markdown comment as its parser reads on.
#[derive(Clone, Debug, Default)]
pub(super) struct Blocks {
    pub(super) containers: Vec<Container>,
    pub(super) leaf: Leaf,
    /// Changes whenever a line starts a new block.
    pub(super) block_id: u32,
}

/// What a line is, read from its start (`DocCommentParser.LineKind`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum LineKind {
    Blank,
    AtxHeader,
    SetextUnderline,
    ThematicBreak,
    CodeFence,
    BulletedListItem,
    OrderedListItem,
    BlockQuote,
    Other,
}

/// What `line` is, tried in javac's order of the kinds, the first that
/// matches the whole line winning.
fn line_kind(line: &[char]) -> LineKind {
    if line.iter().all(|c| c.is_whitespace()) {
        return LineKind::Blank;
    }
    if !matches!(
        line[0],
        '#' | '=' | '-' | '+' | '*' | '_' | '`' | '~' | '>' | '0'..='9'
    ) {
        return LineKind::Other;
    }
    let white = |c: &char| matches!(c, ' ' | '\t');
    if is_atx_header(line) {
        LineKind::AtxHeader
    } else if is_setext_underline(line, white) {
        LineKind::SetextUnderline
    } else if is_thematic_break(line, white) {
        LineKind::ThematicBreak
    } else if is_code_fence(line) {
        LineKind::CodeFence
    } else if matches!(line[0], '-' | '+' | '*') && line.get(1).is_some_and(white) {
        LineKind::BulletedListItem
    } else if is_ordered_list_item(line, white) {
        LineKind::OrderedListItem
    } else if line[0] == '>' {
        LineKind::BlockQuote
    } else {
        LineKind::Other
    }
}

/// `#{1,6}([ \t].*|$)`.
fn is_atx_header(line: &[char]) -> bool {
    let hashes = line.iter().take_while(|c| **c == '#').count();
    (1..=6).contains(&hashes) && line.get(hashes).is_none_or(|c| matches!(c, ' ' | '\t'))
}

/// `(=+|-+)[ \t]*`.
fn is_setext_underline(line: &[char], white: impl Fn(&char) -> bool) -> bool {
    let mark = line[0];
    if mark != '=' && mark != '-' {
        return false;
    }
    let run = line.iter().take_while(|c| **c == mark).count();
    line[run..].iter().all(white)
}

/// Three or more of one of `*`, `-` and `_`, each followed by spaces or tabs.
fn is_thematic_break(line: &[char], white: impl Fn(&char) -> bool) -> bool {
    let mark = line[0];
    if !matches!(mark, '*' | '-' | '_') {
        return false;
    }
    let marks = line.iter().filter(|c| **c == mark).count();
    marks >= 3 && line.iter().all(|c| *c == mark || white(c))
}

/// `` (`{3,}[^`]*+)|(~{3,}.*+) ``.
fn is_code_fence(line: &[char]) -> bool {
    let mark = line[0];
    if mark != '`' && mark != '~' {
        return false;
    }
    let run = line.iter().take_while(|c| **c == mark).count();
    run >= 3 && (mark == '~' || !line[run..].contains(&'`'))
}

/// `[0-9]{1,9}[.)][ \t].*`.
fn is_ordered_list_item(line: &[char], white: impl Fn(&char) -> bool) -> bool {
    let digits = line.iter().take_while(|c| c.is_ascii_digit()).count();
    (1..=9).contains(&digits)
        && line.get(digits).is_some_and(|c| matches!(c, '.' | ')'))
        && line.get(digits + 1).is_some_and(white)
}

impl Blocks {
    /// The indentation at which a line is an indented code block.
    pub(super) fn code_indent(&self) -> usize {
        self.containers.last().map_or(0, |c| c.indent()) + 4
    }
}

impl super::scan::Scanner<'_> {
    /// At the start of a line of a Markdown comment: reads the line's block
    /// structure, and emits an indented code block node when the line is in
    /// an indented code block (`DocCommentParser.initMarkdownLine`).
    pub(super) fn markdown_line(&mut self, nodes: &mut Vec<super::tree::DocNode>) {
        let had_text = self.text_start != -1;
        let prev_last = self.last_non_white;
        if !had_text {
            self.text_start = self.bp as isize;
        }
        let (leaf, block) = (self.blocks().leaf, self.blocks().block_id);
        self.update_blocks();
        if leaf != Leaf::Paragraph || self.blocks().block_id != block {
            self.paragraph_text = false;
        }
        if self.blocks().leaf == Leaf::Paragraph && !self.paragraph_text {
            self.link_definition();
        }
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
                nodes.push(super::tree::DocNode::MarkdownCode {
                    kind: super::tree::MarkdownCodeKind::IndentedBlock,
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
    /// block, whose content is emitted as [`super::tree::DocNode::MarkdownCode`],
    /// or else the character as text.
    pub(super) fn code(&mut self, nodes: &mut Vec<super::tree::DocNode>) {
        self.newline = false;
        let start = self.bp;
        let fenced = self.blocks().leaf == Leaf::FencedCode;
        if self.ch == '`' || fenced {
            let saved_text_start = self.text_start;
            // A failed span probe may cross container boundaries before rewinding.
            let saved_blocks = (!fenced).then(|| self.blocks().clone());
            match self.skip_code() {
                Some(end) => {
                    self.text_start = saved_text_start;
                    self.pending(start as isize - 1, nodes);
                    nodes.push(super::tree::DocNode::MarkdownCode {
                        kind: if fenced {
                            super::tree::MarkdownCodeKind::FencedBlock
                        } else {
                            super::tree::MarkdownCodeKind::Span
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
                    nodes.push(super::tree::DocNode::MarkdownCode {
                        kind: super::tree::MarkdownCodeKind::FencedBlock,
                        text: self.slice(start, end),
                        range: self.range(start, end),
                    });
                    self.text_start = -1;
                    self.last_non_white = -1;
                }
                None => {
                    self.markdown = saved_blocks;
                    self.bp = start;
                    self.ch = self.at(self.bp);
                    self.newline = false;
                    self.text_start = if saved_text_start == -1 {
                        start as isize
                    } else {
                        saved_text_start
                    };
                    self.last_non_white = start as isize;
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
                let line_break = self.bp;
                let before_line = fenced.then(|| self.blocks().clone());
                self.next();
                self.update_blocks();
                if fenced {
                    let closes = self.blocks().leaf == Leaf::FencedCode
                        && self.ch == term
                        && self.count_run(term) >= count;
                    if self.blocks().block_id != initial_block {
                        // The next line belongs to a different block. Read it
                        // again in content(), with the preceding fence closed.
                        self.markdown = before_line;
                        self.blocks().leaf = Leaf::None;
                        self.bp = line_break;
                        self.ch = self.at(line_break);
                        return Some(line_break);
                    }
                    if closes {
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
        let mut previous = self.blocks().leaf;
        let mut indent = self.read_indent(0);
        let mut index = 0;
        loop {
            let kind = line_kind(&self.peek_line());
            if index < self.blocks().containers.len() {
                let container = self.blocks().containers[index];
                let continues = match container {
                    Container::ListItem(item_indent) => {
                        indent >= item_indent || kind == LineKind::Blank
                    }
                    Container::Quote(_) => kind == LineKind::BlockQuote,
                };
                if continues {
                    index += 1;
                    if matches!(container, Container::Quote(_)) {
                        indent = self.read_quote(indent);
                    }
                    continue;
                }
                if kind == LineKind::Other && previous == Leaf::Paragraph {
                    return;
                }
                let blocks = self.blocks();
                blocks.containers.truncate(index);
                blocks.block_id += 1;
                previous = Leaf::None;
                continue;
            }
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
            match kind {
                LineKind::BulletedListItem | LineKind::OrderedListItem => {
                    while self.more() && !matches!(self.ch, ' ' | '\t') {
                        indent += 1;
                        self.next();
                    }
                    indent = self.read_indent(indent);
                    let blocks = self.blocks();
                    blocks.containers.push(Container::ListItem(indent));
                    blocks.block_id += 1;
                    index += 1;
                }
                LineKind::BlockQuote => {
                    // Consume the marker and its optional separator before
                    // classifying the content at its actual visual column.
                    let content_indent = self.quote_content_indent(indent);
                    indent = self.read_indent(content_indent);
                    let blocks = self.blocks();
                    blocks.containers.push(Container::Quote(content_indent));
                    blocks.block_id += 1;
                    index += 1;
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
        }
    }

    fn quote_content_indent(&mut self, indent: usize) -> usize {
        self.next();
        let column = indent + 1;
        match self.ch {
            ' ' => {
                self.next();
                column + 1
            }
            '\t' => {
                self.next();
                column + 4 - column % 4
            }
            _ => column,
        }
    }

    fn read_quote(&mut self, indent: usize) -> usize {
        let content_indent = self.quote_content_indent(indent);
        self.read_indent(content_indent)
    }
}
