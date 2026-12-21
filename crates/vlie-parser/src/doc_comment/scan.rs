// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The grammar of a `/** */` comment's text, as javac's documentation
//! comment parser reads it: a main description, then block tags, with HTML,
//! entities and inline tags in both.
//!
//! javac builds a tree and reports each problem as an erroneous node of it,
//! so a problem inside a construct javac throws away, such as the content of
//! a tag whose syntax it rejects, is never reported. The scanner keeps the
//! same rule: what it finds inside a construct is recorded past a mark, and
//! dropping the construct truncates the record back to the mark.

use vlie_common::DiagnosticKind;

use super::markdown::{Blocks, Container, Leaf, LineKind, line_kind};
use super::reference::{Mode, check_reference};
use crate::lexer::java::{
    is_java_identifier_ignorable, is_java_identifier_part, is_java_identifier_start,
};

/// The character the scanner reads past the end of the text.
const EOI: char = '\u{1A}';

/// One fact the scanner finds, in the order it finds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fact {
    /// A problem, at the index of the character javac reports it at.
    Problem(DiagnosticKind, usize),
    /// An `{@inheritDoc}` tag.
    InheritDoc,
}

/// What a block tag is, as far as the checks of missing documentation read
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TagKind {
    /// `@param name` or `@param <name>`.
    Param { type_parameter: bool, name: String },
    /// `@deprecated`.
    Deprecated,
    /// Any other tag, an erroneous one included.
    Other,
}

/// The tags of a comment javac reads specially.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Tag {
    Author,
    Code,
    Deprecated,
    DocRoot,
    Exception,
    Hidden,
    Index,
    InheritDoc,
    Link,
    LinkPlain,
    Literal,
    Param,
    Provides,
    Return,
    See,
    SerialData,
    SerialField,
    Serial,
    Since,
    Snippet,
    Spec,
    Summary,
    SystemProperty,
    Throws,
    Uses,
    Value,
    Version,
}

impl Tag {
    fn named(name: &str) -> Option<Tag> {
        Some(match name {
            "author" => Tag::Author,
            "code" => Tag::Code,
            "deprecated" => Tag::Deprecated,
            "docRoot" => Tag::DocRoot,
            "exception" => Tag::Exception,
            "hidden" => Tag::Hidden,
            "index" => Tag::Index,
            "inheritDoc" => Tag::InheritDoc,
            "link" => Tag::Link,
            "linkplain" => Tag::LinkPlain,
            "literal" => Tag::Literal,
            "param" => Tag::Param,
            "provides" => Tag::Provides,
            "return" => Tag::Return,
            "see" => Tag::See,
            "serialData" => Tag::SerialData,
            "serialField" => Tag::SerialField,
            "serial" => Tag::Serial,
            "since" => Tag::Since,
            "snippet" => Tag::Snippet,
            "spec" => Tag::Spec,
            "summary" => Tag::Summary,
            "systemProperty" => Tag::SystemProperty,
            "throws" => Tag::Throws,
            "uses" => Tag::Uses,
            "value" => Tag::Value,
            "version" => Tag::Version,
            _ => return None,
        })
    }

    fn inline_only(self) -> bool {
        matches!(
            self,
            Tag::Code
                | Tag::DocRoot
                | Tag::Index
                | Tag::InheritDoc
                | Tag::Link
                | Tag::LinkPlain
                | Tag::Literal
                | Tag::Snippet
                | Tag::Summary
                | Tag::SystemProperty
                | Tag::Value
        )
    }

    fn block_only(self) -> bool {
        !self.inline_only() && self != Tag::Return
    }

    fn keeps_white_space(self) -> bool {
        matches!(self, Tag::Code | Tag::Literal)
    }
}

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

/// What a whole comment holds.
pub(super) struct Scanned {
    pub(super) facts: Vec<Fact>,
    /// Whether anything precedes the first block tag.
    pub(super) has_main_description: bool,
    /// Each block tag with the index of its `@`.
    pub(super) tags: Vec<(TagKind, usize)>,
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

/// Reads the text `chars` of a documentation comment of `style`.
pub(super) fn scan(chars: &[char], style: Style) -> Scanned {
    let mut s = Scanner {
        chars,
        bp: 0,
        ch: chars.first().copied().unwrap_or(EOI),
        newline: true,
        text_start: -1,
        last_non_white: -1,
        facts: Vec::new(),
        markdown: (style == Style::Markdown).then(Blocks::default),
    };
    let body = s.content(Phase::Body);
    let mut tags = Vec::new();
    while s.more() && s.ch == '@' {
        let at = s.bp;
        tags.push((s.block_tag(), at));
    }
    Scanned {
        facts: s.facts,
        has_main_description: body > 0,
        tags,
    }
}

struct Scanner<'a> {
    chars: &'a [char],
    bp: usize,
    ch: char,
    /// Whether only white space stands between the last line break and the
    /// current character, so an `@` here starts a block tag.
    newline: bool,
    /// Where the pending run of plain text starts, or -1.
    text_start: isize,
    /// The last character of the pending text that isn't white space, or -1.
    last_non_white: isize,
    facts: Vec<Fact>,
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
        self.facts.len()
    }

    fn discard(&mut self, mark: usize) {
        self.facts.truncate(mark);
    }

    fn skip_white(&mut self) {
        while self.more() && is_white(self.ch) {
            self.next();
        }
    }

    /// Ends the pending text at `end`, and says whether it made a node.
    fn pending(&mut self, end: isize) -> usize {
        if self.text_start == -1 {
            return 0;
        }
        let made = self.text_start <= end;
        self.text_start = -1;
        usize::from(made)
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
    /// last character when `pref` is `None`. Passing a line break back marks
    /// a new line, as javac does.
    fn erroneous(&mut self, kind: DiagnosticKind, pos: usize, pref: Option<usize>) {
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
        self.text_start = -1;
        self.facts.push(Fact::Problem(kind, at));
    }

    /// Reads rich text up to where `phase` ends it, and returns how many
    /// nodes it made.
    fn content(&mut self, phase: Phase) -> usize {
        let mut nodes = 0;
        self.text_start = -1;
        let mut depth = 1;
        let pos = self.bp;
        let mark = self.mark();
        let markdown = self.markdown.is_some();
        if markdown {
            self.markdown_line();
        }
        while self.more() {
            match self.ch {
                '\n' | '\r' => {
                    self.next();
                    if markdown {
                        self.markdown_line();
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
                '`' | '~' if markdown => self.code(),
                '&' => {
                    nodes += self.entity_node();
                }
                '<' => {
                    self.newline = false;
                    nodes += self.pending(self.bp as isize - 1);
                    self.html();
                    nodes += 1;
                    if self.text_start == -1 {
                        self.text_start = self.bp as isize;
                        self.last_non_white = -1;
                    }
                }
                '{' => {
                    let (made, tag) = self.inline_tag_or_brace();
                    nodes += made;
                    if phase == Phase::Inline && !tag {
                        depth += 1;
                    }
                }
                '}' => {
                    if phase == Phase::Inline {
                        self.newline = false;
                        depth -= 1;
                        if depth == 0 {
                            nodes += self.pending(self.bp as isize - 1);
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
                            nodes += self.pending(self.bp as isize - 1);
                            self.next();
                            nodes += 1;
                            self.newline = false;
                            self.next();
                            self.text_start = self.bp as isize;
                            continue;
                        } else if phase == Phase::Body {
                            nodes += self.pending(self.last_non_white);
                            break;
                        }
                    } else if self.text_start != -1
                        && self.bp > 0
                        && self.at(self.bp - 1) == '*'
                        && self.peek() == '/'
                    {
                        nodes += self.pending(self.bp as isize - 1);
                        self.next();
                        nodes += 1;
                        self.newline = false;
                        self.next();
                        self.text_start = self.bp as isize;
                        continue;
                    }
                    self.plain();
                }
                _ => self.plain(),
            }
        }
        if self.last_non_white != -1 {
            nodes += self.pending(self.last_non_white);
        }
        if phase == Phase::Inline {
            // javac replaces an inline tag's content with one erroneous node
            // when the comment ends before its `}`.
            self.discard(mark);
            self.erroneous(DiagnosticKind::DocUnterminatedInlineTag, pos, None);
            return 1;
        }
        nodes
    }

    /// At the start of a line of a Markdown comment: reads the line's block
    /// structure, and skips the line when it is in an indented code block
    /// (`DocCommentParser.initMarkdownLine`).
    fn markdown_line(&mut self) {
        if self.text_start == -1 {
            self.text_start = self.bp as isize;
        }
        self.update_blocks();
        if self.blocks().leaf == Leaf::IndentedCode {
            while self.more() && self.ch != '\n' && self.ch != '\r' {
                self.next();
            }
            self.last_non_white = self.bp as isize - 1;
        }
    }

    fn blocks(&mut self) -> &mut Blocks {
        self.markdown
            .as_mut()
            .expect("a Markdown comment has its blocks")
    }

    /// A `` ` `` or a `~` in a Markdown comment: a code span or a fenced code
    /// block, whose content is skipped, or else the character as text.
    fn code(&mut self) {
        self.newline = false;
        if self.text_start == -1 {
            self.text_start = self.bp as isize;
        }
        self.last_non_white = self.bp as isize;
        let fenced = self.blocks().leaf == Leaf::FencedCode;
        if self.ch == '`' || fenced {
            match self.skip_code() {
                Some(end) => self.last_non_white = end as isize - 1,
                // An unclosed fence runs to the end of the comment, and an
                // unclosed span is text from the character after its first.
                None if fenced => self.last_non_white = self.chars.len() as isize - 1,
                None => {
                    self.bp = self.last_non_white as usize;
                    self.ch = self.at(self.bp);
                    self.newline = false;
                    self.next();
                }
            }
        } else {
            self.next();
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
    fn entity_node(&mut self) -> usize {
        self.newline = false;
        let made = self.pending(self.bp as isize - 1);
        self.entity();
        if self.text_start == -1 {
            self.text_start = self.bp as isize;
            self.last_non_white = -1;
        }
        made + 1
    }

    /// Reads after a `{`: an inline tag, the `{@@` escape or a plain brace.
    /// Returns how many nodes it made and whether it read an inline tag.
    fn inline_tag_or_brace(&mut self) -> (usize, bool) {
        self.newline = false;
        self.next();
        if self.ch == '@' {
            if self.peek() == '@' {
                if self.text_start == -1 {
                    self.text_start = self.bp as isize - 1;
                }
                let made = self.pending(self.bp as isize - 1);
                self.next();
                self.next();
                self.text_start = -1;
                self.last_non_white = self.bp as isize;
                (made + 1, false)
            } else {
                let made = self.pending(self.bp as isize - 2);
                self.inline_tag();
                self.text_start = self.bp as isize;
                self.last_non_white = -1;
                (made + 1, true)
            }
        } else {
            if self.text_start == -1 {
                self.text_start = self.bp as isize - 1;
            }
            self.last_non_white = self.bp as isize;
            (0, false)
        }
    }

    /// Reads an inline tag, standing at its `@`.
    fn inline_tag(&mut self) {
        let p = self.bp - 1;
        let mark = self.mark();
        self.next();
        if !is_identifier_start(self.ch) {
            let pref = self.bp;
            self.erroneous(DiagnosticKind::DocNoTagName, p, Some(pref));
            return;
        }
        let name = self.read_tag_name();
        let result = match Tag::named(&name) {
            None => {
                self.skip_white();
                self.inline_text(Leading::RemoveAll).map(|()| self.next())
            }
            Some(tag) => {
                if !tag.keeps_white_space() {
                    self.skip_white();
                }
                if tag.block_only() {
                    // A block tag written inline is read as unknown text.
                    self.inline_text(Leading::RemoveAll).map(|()| self.next())
                } else {
                    self.inline_tag_body(tag)
                }
            }
        };
        if let Err((kind, pref)) = result {
            self.discard(mark);
            self.erroneous(kind, p, pref);
        }
    }

    fn inline_tag_body(&mut self, tag: Tag) -> Result<(), Failure> {
        match tag {
            Tag::Code | Tag::Literal => {
                self.inline_text(Leading::RemoveFirstSpace)?;
                self.next();
            }
            Tag::DocRoot => {
                if self.ch == '}' {
                    self.next();
                } else {
                    let at = self.bp;
                    self.inline_text(Leading::RemoveAll)?;
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, Some(at)));
                }
            }
            Tag::Index => {
                self.skip_white();
                if self.ch == '}' {
                    return Err((DiagnosticKind::DocNoContent, None));
                }
                let term = if self.ch == '"' {
                    self.quoted_string()
                } else {
                    self.inline_word().is_some()
                };
                if !term {
                    return Err((DiagnosticKind::DocNoContent, None));
                }
                self.skip_white();
                if self.ch == '}' {
                    self.next();
                } else {
                    self.inline_content();
                }
            }
            Tag::InheritDoc => {
                self.reference(Mode::TypeOnly)?;
                self.skip_white();
                if self.ch == '}' {
                    self.next();
                    self.facts.push(Fact::InheritDoc);
                } else {
                    let at = self.bp;
                    self.inline_text(Leading::RemoveAll)?;
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, Some(at)));
                }
            }
            Tag::Link | Tag::LinkPlain => {
                self.reference(Mode::TypeOrMember)?;
                self.inline_content();
            }
            Tag::Return | Tag::Summary => {
                self.inline_content();
            }
            Tag::Snippet => self.snippet()?,
            Tag::SystemProperty => {
                self.skip_white();
                if self.ch == '}' {
                    return Err((DiagnosticKind::DocNoContent, None));
                }
                self.next();
                while (self.more() && is_identifier_part(self.ch)) || self.ch == '.' {
                    self.next();
                }
                self.skip_white();
                if self.ch != '}' {
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, None));
                }
                self.next();
            }
            Tag::Value => {
                self.skip_white();
                match self.ch {
                    '%' => {
                        self.inline_word();
                        self.skip_white();
                    }
                    '"' => {
                        self.quoted_string();
                        self.skip_white();
                    }
                    _ => {}
                }
                self.reference(Mode::Member)?;
                self.skip_white();
                if self.ch != '}' {
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, None));
                }
                self.next();
            }
            _ => unreachable!("{tag:?} is a block tag"),
        }
        Ok(())
    }

    fn snippet(&mut self) -> Result<(), Failure> {
        self.skip_white();
        self.snippet_attributes();
        let at_end = |s: &Self| !s.more();
        match self.ch {
            '}' => {
                self.next();
                Ok(())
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
                self.inline_text(Leading::RetainAll)?;
                self.next();
                Ok(())
            }
            _ if at_end(self) => Err((DiagnosticKind::DocNoContent, None)),
            _ => Err((DiagnosticKind::DocUnexpectedContent, None)),
        }
    }

    fn snippet_attributes(&mut self) {
        self.skip_white();
        while self.more() && is_identifier_start(self.ch) {
            self.read_attribute_name();
            self.skip_white();
            if self.ch == '=' {
                self.next();
                self.skip_white();
                if self.ch == '\'' || self.ch == '"' {
                    self.newline = false;
                    let quote = self.ch;
                    self.next();
                    while self.more() && self.ch != quote {
                        self.next();
                    }
                    self.next();
                } else {
                    while self.more()
                        && self.ch != '}'
                        && self.ch != ':'
                        && !is_unquoted_attribute_end(self.ch)
                    {
                        self.next();
                    }
                }
                self.text_start = -1;
                self.skip_white();
            }
        }
    }

    /// Reads a block tag, standing at its `@`.
    fn block_tag(&mut self) -> TagKind {
        self.newline = false;
        let p = self.bp;
        let mark = self.mark();
        self.next();
        let result = if is_identifier_start(self.ch) {
            let name = self.read_tag_name();
            match Tag::named(&name) {
                None => {
                    self.block_content();
                    Ok(TagKind::Other)
                }
                Some(tag) if tag.inline_only() => {
                    self.erroneous(DiagnosticKind::DocBadInlineTag, p, None);
                    Ok(TagKind::Other)
                }
                Some(tag) => self.block_tag_body(tag),
            }
        } else {
            let pref = self.bp;
            self.block_content();
            self.discard(mark);
            self.erroneous(DiagnosticKind::DocNoTagName, p, Some(pref));
            Ok(TagKind::Other)
        };
        match result {
            Ok(kind) => kind,
            Err((kind, pref)) => {
                self.block_content();
                self.discard(mark);
                self.erroneous(kind, p, pref);
                TagKind::Other
            }
        }
    }

    fn block_tag_body(&mut self, tag: Tag) -> Result<TagKind, Failure> {
        match tag {
            Tag::Exception | Tag::Throws | Tag::Provides | Tag::Uses => {
                self.skip_white();
                self.reference(Mode::TypeOnly)?;
                self.block_content();
            }
            Tag::Param => {
                self.skip_white();
                let type_parameter = self.ch == '<';
                if type_parameter {
                    self.next();
                }
                let name = self.identifier()?;
                if type_parameter {
                    if self.ch != '>' {
                        return Err((DiagnosticKind::DocGtExpected, Some(self.bp)));
                    }
                    self.next();
                }
                self.skip_white();
                self.block_content();
                return Ok(TagKind::Param {
                    type_parameter,
                    name,
                });
            }
            Tag::See => self.see()?,
            Tag::SerialField => {
                self.skip_white();
                self.identifier()?;
                self.skip_white();
                self.reference(Mode::TypeOnly)?;
                if is_white(self.ch) {
                    self.skip_white();
                    self.block_content();
                }
            }
            Tag::Spec => {
                self.skip_white();
                let url = self.inline_word();
                if url.is_none_or(|u| u.chars().all(char::is_whitespace)) {
                    return Err((DiagnosticKind::DocNoUrl, None));
                }
                self.skip_white();
                if self.block_content() == 0 {
                    return Err((DiagnosticKind::DocNoTitle, None));
                }
            }
            Tag::Deprecated => {
                self.block_content();
                return Ok(TagKind::Deprecated);
            }
            _ => {
                self.block_content();
            }
        }
        Ok(TagKind::Other)
    }

    fn see(&mut self) -> Result<(), Failure> {
        self.skip_white();
        match self.ch {
            '"' => {
                if self.quoted_string() {
                    self.skip_white();
                    if self.ch == '@' || !self.more() {
                        return Ok(());
                    }
                }
            }
            '<' => {
                self.block_content();
                return Ok(());
            }
            '@' if self.newline => return Err((DiagnosticKind::DocNoContent, None)),
            _ if !self.more() => return Err((DiagnosticKind::DocNoContent, None)),
            c if is_java_identifier_start(c) || c == '#' => {
                self.reference(Mode::TypeOrMember)?;
                self.block_content();
                return Ok(());
            }
            _ => {}
        }
        Err((DiagnosticKind::DocUnexpectedContent, None))
    }

    fn block_content(&mut self) -> usize {
        while self.more() && is_horizontal_white(self.ch) {
            self.next();
        }
        self.content(Phase::Body)
    }

    fn inline_content(&mut self) {
        self.skip_white();
        self.content(Phase::Inline);
    }

    /// Reads an inline tag's plain text up to its unmatched `}`, which it
    /// stands at after.
    fn inline_text(&mut self, leading: Leading) -> Result<(), Failure> {
        match leading {
            Leading::RemoveAll => self.skip_white(),
            Leading::RemoveFirstSpace => {
                if self.ch == ' ' {
                    self.next();
                }
            }
            Leading::RetainAll => {}
        }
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
                        return Ok(());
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
    /// `()` and `<>`, or the end of the tag.
    fn reference(&mut self, mode: Mode) -> Result<(), Failure> {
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
                        return Ok(());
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
        let signature: Vec<char> = self.chars[pos..self.bp].to_vec();
        check_reference(&signature, mode)
            .map_err(|(kind, at)| (kind, Some((pos as isize + at).max(0) as usize)))
    }

    fn identifier(&mut self) -> Result<String, Failure> {
        self.skip_white();
        if !is_java_identifier_start(self.ch) {
            return Err((DiagnosticKind::DocIdentifierExpected, None));
        }
        let start = self.bp;
        self.next();
        while self.more() && is_java_identifier_part(self.ch) {
            self.next();
        }
        Ok(self.chars[start..self.bp].iter().collect())
    }

    /// Reads a quoted string, standing at its opening `"`, and says whether
    /// it closed before the next block tag or the end of the text.
    fn quoted_string(&mut self) -> bool {
        self.newline = false;
        self.next();
        while self.more() {
            match self.ch {
                '"' => {
                    self.next();
                    return true;
                }
                '@' if self.newline => return false,
                _ => {}
            }
            self.next();
        }
        false
    }

    /// Reads one word, up to white space or an unmatched `}`, or `None` when
    /// the next block tag or the end of the text comes first.
    fn inline_word(&mut self) -> Option<String> {
        let pos = self.bp;
        let mut depth = 0;
        while self.more() {
            match self.ch {
                '\n' | '\r' | '\u{000C}' | ' ' | '\t' => {
                    return Some(self.chars[pos..self.bp].iter().collect());
                }
                '@' if self.newline => return None,
                '{' => depth += 1,
                '}' => {
                    if depth == 0 {
                        return Some(self.chars[pos..self.bp].iter().collect());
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

    fn entity(&mut self) {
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
            self.erroneous(DiagnosticKind::DocBadEntity, p, None);
        } else if self.ch != ';' {
            self.erroneous(DiagnosticKind::DocMissingSemicolon, p, None);
        } else {
            self.next();
        }
    }

    /// Reads an HTML construct, standing at its `<`. A malformed one is read
    /// again as text from the character after the `<`.
    fn html(&mut self) {
        let p = self.bp;
        self.next();
        if is_identifier_start(self.ch) {
            self.read_identifier();
            // javac's `-Xdoclint` never reads inside an attribute's value,
            // so nothing found there is reported.
            let mark = self.mark();
            self.html_attributes();
            self.discard(mark);
            if self.ch == '/' {
                self.next();
            }
            if self.ch == '>' {
                self.next();
                return;
            }
        } else if self.ch == '/' {
            self.next();
            if is_identifier_start(self.ch) {
                self.read_identifier();
                self.skip_white();
                if self.ch == '>' {
                    self.next();
                    return;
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
                            return;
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
                        return;
                    }
                    self.next();
                }
            } else {
                for c in "[CDATA[".chars() {
                    if self.ch == c {
                        self.next();
                    } else {
                        self.erroneous(DiagnosticKind::DocInvalidHtml, p, None);
                        return;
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
                            return;
                        }
                    } else {
                        self.next();
                    }
                }
                self.erroneous(DiagnosticKind::DocInvalidHtml, p, None);
                return;
            }
        }
        self.bp = p + 1;
        self.ch = self.at(self.bp);
        self.erroneous(DiagnosticKind::DocMalformedHtml, p, None);
    }

    fn html_attributes(&mut self) {
        self.skip_white();
        while self.more() && is_identifier_start(self.ch) {
            self.read_attribute_name();
            self.skip_white();
            if self.ch == '=' {
                self.next();
                self.skip_white();
                if self.ch == '\'' || self.ch == '"' {
                    self.newline = false;
                    let quote = self.ch;
                    self.next();
                    self.text_start = self.bp as isize;
                    while self.more() && self.ch != quote {
                        self.attribute_value_char();
                    }
                    self.pending(self.bp as isize - 1);
                    self.next();
                } else {
                    self.text_start = self.bp as isize;
                    while self.more() && !is_unquoted_attribute_end(self.ch) {
                        self.attribute_value_char();
                    }
                    self.pending(self.bp as isize - 1);
                }
                self.skip_white();
            }
        }
    }

    fn attribute_value_char(&mut self) {
        match self.ch {
            '&' => {
                self.entity_node();
            }
            '{' => {
                self.inline_tag_or_brace();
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
