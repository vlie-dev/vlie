// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core scanner for Java documentation comment text, matching javac's
//! `DocCommentParser`: a main description followed by block tags, with HTML,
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
use vlie_diagnostics::DiagnosticKind;

use super::DocProblem;
use super::markdown::Blocks;
use super::reference::{Mode, ParsedReference, parse_reference};
use super::text::CommentText;
use super::tree::{BlockTag, DocNode, DocParamType, DocReference};
use vlie_core::{is_java_identifier_ignorable, is_java_identifier_part, is_java_identifier_start};

/// The character the scanner reads past the end of the text.
pub(super) const EOI: char = '\u{1A}';

/// Where a run of rich text ends.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// The main description or a block tag's content, which ends at the
    /// next block tag.
    Body,
    /// An inline tag's content, which ends at its unmatched `}`.
    Inline,
}

/// How far the records of a scan reached when a construct began.
#[derive(Copy, Clone, Debug)]
pub(super) struct Mark {
    problems: usize,
    links: usize,
}

/// A problem that ends the construct being read: its code and the index
/// javac reports it at, or `None` for the last character the construct read.
pub(super) type Failure = (DiagnosticKind, Option<usize>);

/// What a whole comment holds after scanning.
pub(super) struct Scanned {
    pub(super) problems: Vec<DocProblem>,
    pub(super) main_description: Vec<DocNode>,
    pub(super) block_tags: Vec<BlockTag>,
    pub(super) markdown_links: Vec<DocReference>,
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
        links: Vec::new(),
        defined: Vec::new(),
        paragraph_text: false,
        label_at: None,
    };
    let (main_description, _) = s.content(Phase::Body);
    let mut block_tags = Vec::new();
    while s.more() && s.ch == '@' {
        block_tags.push(s.block_tag());
    }
    // A link definition holds for the whole comment, before it too.
    let defined = s.defined;
    let markdown_links = s
        .links
        .into_iter()
        .filter(|(label, _)| !defined.contains(label))
        .map(|(_, reference)| reference)
        .collect();
    Scanned {
        markdown_links,
        problems: s.problems,
        main_description,
        block_tags,
    }
}

pub(super) struct Scanner<'a> {
    pub(super) chars: &'a [char],
    pub(super) offsets: &'a [u32],
    pub(super) bp: usize,
    pub(super) ch: char,
    /// Whether only white space stands between the last line break and the
    /// current character, so an `@` here starts a block tag.
    pub(super) newline: bool,
    /// Where the pending run of plain text starts, or -1.
    pub(super) text_start: isize,
    /// The last character of the pending text that isn't white space, or -1.
    pub(super) last_non_white: isize,
    pub(super) problems: Vec<DocProblem>,
    /// The block state of a Markdown comment, `None` for a `/** */` one.
    pub(super) markdown: Option<Blocks>,
    /// The references of Markdown reference links, each with its label.
    links: Vec<(String, DocReference)>,
    /// The labels a Markdown comment defines a link for, in lower case.
    defined: Vec<String>,
    /// Whether the open paragraph holds text already, after which a line
    /// can define no link.
    pub(super) paragraph_text: bool,
    /// The `[` of the label of the reference link read last.
    label_at: Option<usize>,
}

/// The `]` that closes the `[` at `open` with no other bracket between
/// them, an escaped one aside, as a link's label has none.
fn closing_bracket(chars: &[char], open: usize) -> Option<usize> {
    let mut i = open + 1;
    while let Some(&c) = chars.get(i) {
        match c {
            '\\' => i += 1,
            '[' => return None,
            ']' => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// A link label as a definition and a use of it compare: in lower case,
/// with each run of white space one space.
fn normalized_label(label: &[char]) -> String {
    let text: String = label.iter().collect();
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

pub(super) fn is_white(c: char) -> bool {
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

pub(super) fn is_horizontal_white(c: char) -> bool {
    c == ' ' || c == '\t'
}

pub(super) fn is_identifier_start(c: char) -> bool {
    unicode_ident::is_xid_start(c)
}

pub(super) fn is_identifier_part(c: char) -> bool {
    unicode_ident::is_xid_continue(c) || is_java_identifier_ignorable(c)
}

pub(super) fn is_unquoted_attribute_end(c: char) -> bool {
    matches!(
        c,
        '\u{000C}' | '\n' | '\r' | '\t' | ' ' | '"' | '\'' | '`' | '=' | '<' | '>'
    )
}

impl Scanner<'_> {
    pub(super) fn more(&self) -> bool {
        self.bp < self.chars.len()
    }

    pub(super) fn at(&self, i: usize) -> char {
        self.chars.get(i).copied().unwrap_or(EOI)
    }

    pub(super) fn offset(&self, i: usize) -> TextSize {
        TextSize::from(self.offsets[i.min(self.chars.len())])
    }

    pub(super) fn range(&self, start: usize, end: usize) -> TextRange {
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
            .unwrap_or_else(|| {
                if self.markdown.is_some() && i >= self.chars.len() {
                    start
                } else {
                    start.saturating_add(1)
                }
            });
        TextRange::new(start.into(), end.into())
    }

    pub(super) fn slice(&self, start: usize, end: usize) -> SmolStr {
        let s = start.min(self.chars.len());
        let e = end.min(self.chars.len()).max(s);
        self.chars[s..e].iter().copied().collect()
    }

    pub(super) fn next(&mut self) {
        if self.bp < self.chars.len() {
            self.bp += 1;
        }
        self.ch = self.at(self.bp);
        if self.ch == '\n' || self.ch == '\r' {
            self.newline = true;
        }
    }

    pub(super) fn peek(&self) -> char {
        if self.more() {
            self.at(self.bp + 1)
        } else {
            EOI
        }
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            problems: self.problems.len(),
            links: self.links.len(),
        }
    }

    pub(super) fn discard(&mut self, mark: Mark) {
        self.problems.truncate(mark.problems);
        self.links.truncate(mark.links);
    }

    pub(super) fn skip_white(&mut self) {
        while self.more() && is_white(self.ch) {
            self.next();
        }
    }

    /// Ends the pending text at `end`, pushing a [`DocNode::Text`] when
    /// non-empty.
    pub(super) fn pending(&mut self, end: isize, out: &mut Vec<DocNode>) {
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

    pub(super) fn plain(&mut self) {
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
    pub(super) fn erroneous(
        &mut self,
        kind: DiagnosticKind,
        pos: usize,
        pref: Option<usize>,
    ) -> DocNode {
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

    /// Reads rich text up to where `phase` ends it, returning its nodes and
    /// whether a `Phase::Inline` run closed with a matching `}`.
    pub(super) fn content(&mut self, phase: Phase) -> (Vec<DocNode>, bool) {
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
                '[' if markdown => {
                    self.reference_link();
                    self.plain();
                }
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
                            return (nodes, true);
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
            return (vec![err], false);
        }
        (nodes, true)
    }

    /// An entity in rich text: the pending text ends before it.
    pub(super) fn entity_node(&mut self, out: &mut Vec<DocNode>) {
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
    pub(super) fn inline_tag_or_brace(&mut self, out: &mut Vec<DocNode>) -> bool {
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

    /// Reads a reference, a type or a member, up to white space outside its
    /// `()` and `<>`, or the end of the tag. Returns `Ok(None)` when `}`
    /// stands immediately at the reference's start, matching javac's
    /// `DocCommentParser.reference`.
    pub(super) fn reference(&mut self, mode: Mode) -> Result<Option<DocReference>, Failure> {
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
        let at: Vec<usize> = (pos..=end).collect();
        Ok(Some(self.doc_reference(&signature, &at, parsed)))
    }

    /// The reference `parsed` from `signature`, whose `i`th character stands
    /// at the index `at[i]` of the text; `at` holds its end too.
    fn doc_reference(
        &self,
        signature: &[char],
        at: &[usize],
        parsed: ParsedReference,
    ) -> DocReference {
        let text = |a: usize, b: usize| signature[a..b].iter().copied().collect::<SmolStr>();
        let range = |a: usize, b: usize| self.range(at[a], at[b]);
        let part = |span: Option<(usize, usize)>| span.map(|(a, b)| (text(a, b), range(a, b)));
        let (module, module_range) = part(parsed.module).unzip();
        let (type_text, type_range) = part(parsed.type_span).unzip();
        let (member, member_range) = part(parsed.member).unzip();
        let (fragment, fragment_range) = part(parsed.fragment).unzip();
        let params = parsed.params.map(|list| {
            list.into_iter()
                .map(|p| DocParamType {
                    type_text: SmolStr::new(p.type_text),
                    type_range: range(p.type_start, p.type_end),
                    name: p.name.map(SmolStr::new),
                    name_range: p.name_span.map(|(a, b)| range(a, b)),
                    range: range(p.start, p.end),
                })
                .collect()
        });
        DocReference {
            text: text(0, signature.len()),
            range: range(0, signature.len()),
            module,
            module_range,
            type_text,
            type_range,
            member,
            member_range,
            fragment,
            fragment_range,
            params,
        }
    }

    /// Records the reference a Markdown reference link at the current `[`
    /// names, as javac's `MarkdownTransformer` does: `[ref]`, `[ref][]` or
    /// `[text][ref]`, where the label reads as a reference. A link
    /// definition of the comment takes it back.
    fn reference_link(&mut self) {
        let open = self.bp;
        if self.label_at == Some(open) {
            return;
        }
        let Some(close) = closing_bracket(self.chars, open) else {
            return;
        };
        let (open, close) = match self.at(close + 1) {
            // `[text](url)` is an inline link.
            '(' => return,
            '[' => match closing_bracket(self.chars, close + 1) {
                Some(end) => {
                    self.label_at = Some(close + 1);
                    if end == close + 2 {
                        (open, close)
                    } else {
                        (close + 1, end)
                    }
                }
                None => (open, close),
            },
            _ => (open, close),
        };
        let label = normalized_label(&self.chars[open + 1..close]);
        // A label escapes the brackets of an array type.
        let mut signature = Vec::new();
        let mut at = Vec::new();
        for i in open + 1..close {
            let c = self.chars[i];
            if c == '\n' || c == '\r' {
                return;
            }
            if c == '\\' && matches!(self.at(i + 1), '[' | ']') {
                continue;
            }
            signature.push(c);
            at.push(i);
        }
        at.push(close);
        if let Ok(parsed) = parse_reference(&signature, Mode::TypeOrMember) {
            let reference = self.doc_reference(&signature, &at, parsed);
            self.links.push((label, reference));
        }
    }

    /// Records the link definition `[label]: destination` the current line
    /// of a paragraph holds, or that the paragraph holds text: a definition
    /// can't interrupt one.
    pub(super) fn link_definition(&mut self) {
        let mut open = self.bp;
        while matches!(self.at(open), ' ' | '\t' | '>') {
            open += 1;
        }
        let close = (self.at(open) == '[')
            .then(|| closing_bracket(self.chars, open))
            .flatten()
            .filter(|close| self.at(close + 1) == ':');
        match close {
            Some(close) => {
                self.defined
                    .push(normalized_label(&self.chars[open + 1..close]));
                self.label_at = Some(open);
            }
            None => self.paragraph_text = true,
        }
    }

    pub(super) fn identifier(&mut self) -> Result<(String, usize, usize), Failure> {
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
    pub(super) fn quoted_string(&mut self) -> Option<(usize, usize)> {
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
    pub(super) fn inline_word(&mut self) -> Option<(usize, usize)> {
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

    pub(super) fn read_identifier(&mut self) {
        self.next();
        while self.more() && is_identifier_part(self.ch) {
            self.next();
        }
    }

    pub(super) fn read_attribute_name(&mut self) {
        self.next();
        while self.more() && (is_identifier_part(self.ch) || self.ch == '-') {
            self.next();
        }
    }

    pub(super) fn read_tag_name(&mut self) -> String {
        let start = self.bp;
        self.next();
        while self.more() && (is_identifier_part(self.ch) || matches!(self.ch, '.' | '-' | ':')) {
            self.next();
        }
        self.chars[start..self.bp].iter().collect()
    }
}
