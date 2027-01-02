// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The inline markup of a doc comment as CommonMark: Javadoc's inline tags
//! and HTML elements, and KDoc's links.
//!
//! The text is read once from its start to its end. Each step moves past
//! what it read, and what doesn't read as markup is kept as text.

use super::regions::{Content, Element, InlineTag, MARKUP, Regions, Token};
use super::{DocLinks, Markup};

/// `text` as CommonMark.
pub(super) fn convert(text: &str, markup: Markup, links: Option<&DocLinks<'_>>) -> String {
    let mut converter = Converter {
        text,
        markup,
        links,
        regions: Regions::of(text, markup),
        at: 0,
        out: String::with_capacity(text.len()),
        open: Vec::new(),
        fresh: false,
    };
    while let Some(next) = converter.next_markup() {
        converter.prose(&text[converter.at..next]);
        converter.at = next;
        converter.markup();
    }
    converter.prose(&text[converter.at..]);
    converter.out
}

/// A `{@link}` value as its reference and its label: the reference ends at
/// the first space outside its parameter list, as in
/// `Strings#pad(String, int) the padder`.
pub(super) fn split_reference(value: &str) -> (&str, &str) {
    let mut depth = 0usize;
    for (at, c) in value.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            c if c.is_whitespace() && depth == 0 => {
                return (&value[..at], value[at..].trim());
            }
            _ => {}
        }
    }
    (value, "")
}

/// `text` as a code span on one line, with more backticks around it than it
/// holds in a row. Empty for blank text, which no span can hold.
pub(super) fn code_span(text: &str) -> String {
    let text = text.trim();
    let line = if text.contains('\n') {
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        std::borrow::Cow::Owned(lines.collect::<Vec<_>>().join(" "))
    } else {
        std::borrow::Cow::Borrowed(text)
    };
    if line.is_empty() {
        return String::new();
    }
    let ticks = "`".repeat(longest_tick_run(&line) + 1);
    let space = if line.starts_with('`') || line.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{ticks}{space}{line}{space}{ticks}")
}

fn longest_tick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// Part of a code element's text.
enum Piece {
    Text(String),
    Link(String),
}

struct Converter<'a> {
    text: &'a str,
    markup: Markup,
    links: Option<&'a DocLinks<'a>>,
    /// Where the markup of the text is.
    regions: Regions<'a>,
    /// The offset read up to.
    at: usize,
    out: String,
    /// The tags being read whose text is prose: the offset of the closing
    /// brace and what stands in its place, the innermost last.
    open: Vec<(usize, &'static str)>,
    /// Whether a paragraph just started, whose leading blanks don't show.
    fresh: bool,
}

impl Converter<'_> {
    /// The offset of the next character that can start markup, or of the
    /// brace that ends the innermost open tag.
    fn next_markup(&mut self) -> Option<usize> {
        while self.open.pop_if(|&mut (end, _)| end < self.at).is_some() {}
        let end = self.open.last().map(|&(end, _)| end);
        self.regions
            .find(self.at..end.unwrap_or(self.text.len()), MARKUP)
            .or(end)
    }

    /// Reads the markup at the current offset, or its first character as
    /// text.
    fn markup(&mut self) {
        let rest = &self.text[self.at..];
        if let Some((_, suffix)) = self.open.pop_if(|&mut (end, _)| end == self.at) {
            self.push(suffix);
            self.at += 1;
            return;
        }
        // The HTML of a Markdown comment stays.
        let html = self.markup != Markup::Markdown;
        let read = match self.regions.token(self.at) {
            Some(Token::InlineTag { close }) => self.inline_tag(close),
            Some(Token::Comment { end }) if html => {
                self.at = end;
                true
            }
            Some(Token::Element(element)) if html => self.element(element),
            Some(Token::Ticks {
                length,
                close,
                fence,
            }) => self.ticks(length, close, fence),
            Some(Token::Escape) => self.escape(),
            None if html && rest.starts_with('<') => self.angle_bracket(),
            None if self.markup == Markup::Kdoc && rest.starts_with('[') => self.kdoc_link(),
            _ => false,
        };
        if !read && let Some(c) = rest.chars().next() {
            self.push(&rest[..c.len_utf8()]);
            self.at += c.len_utf8();
        }
    }

    /// Adds Markdown.
    fn push(&mut self, markdown: &str) {
        self.fresh = false;
        self.out.push_str(markdown);
    }

    /// Adds text, with no more than one blank line in a row.
    fn prose(&mut self, text: &str) {
        let text = if self.fresh { text.trim_start() } else { text };
        if text.is_empty() {
            return;
        }
        self.fresh = false;
        for line in text.split_inclusive('\n') {
            if line != "\n" || !self.out.ends_with("\n\n") {
                self.out.push_str(line);
            }
        }
    }

    /// Starts a paragraph, unless a list entry just started.
    fn paragraph(&mut self) {
        if !self.out.ends_with("\n- ") {
            self.out.truncate(self.out.trim_end().len());
            if !self.out.is_empty() {
                self.out.push_str("\n\n");
            }
        }
        self.fresh = true;
    }

    /// Adds a code block.
    fn block(&mut self, code: &str) {
        self.paragraph();
        let code = code.trim_start_matches('\n').trim_end();
        if !code.is_empty() {
            let ticks = "`".repeat((longest_tick_run(code) + 1).max(3));
            self.push(&format!("{ticks}\n{code}\n{ticks}"));
            self.paragraph();
        }
    }

    /// A `<` that starts no element, which Markdown would read as one where a
    /// name follows it.
    fn angle_bracket(&mut self) -> bool {
        let rest = &self.text[self.at + 1..];
        let name = rest.trim_start_matches('/');
        let after = name.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
        // `<https://...>` and `<name@host>` are links.
        if after.len() == name.len() || after.starts_with([':', '@', '.']) {
            return false;
        }
        self.push("\\<");
        self.at += 1;
        true
    }

    /// The start or end tag of an element, and with a start tag the code the
    /// element holds.
    fn element(&mut self, element: Element) -> bool {
        let Element {
            name,
            closing,
            end,
            content,
        } = element;
        self.at = end;
        match name {
            "pre" if !closing => {
                let (stop, after) = match content {
                    Content::Closed { start, end } => (start, end),
                    Content::Reopened(next) => (next, next),
                    Content::Open => (self.text.len(), self.text.len()),
                };
                let code = self.pieces(end, stop, None);
                self.block(&code.into_iter().map(Piece::into_text).collect::<String>());
                self.at = after;
            }
            "code" | "tt" if !closing => {
                if let Content::Closed { start, end: after } = content {
                    self.code(end, start);
                    self.at = after;
                }
            }
            "p" | "br" if !closing => self.paragraph(),
            "b" | "strong" => self.push("**"),
            "i" | "em" => self.push("*"),
            "li" if !closing => {
                let apart = self.out.ends_with("\n\n");
                self.push(if apart { "- " } else { "\n- " });
            }
            _ => {}
        }
        true
    }

    /// Adds the text from `start` to `end` as code spans, with the links in
    /// it between them.
    fn code(&mut self, start: usize, end: usize) {
        for piece in self.pieces(start, end, self.links) {
            match piece {
                Piece::Text(text) => self.push(&code_span(&text)),
                Piece::Link(link) => self.push(&link),
            }
        }
    }

    /// The text from `start` to `end` as code shows it: without its
    /// elements, with its entities decoded and its inline tags as their
    /// text, and the references `links` resolves as links.
    fn pieces(&self, start: usize, end: usize, links: Option<&DocLinks<'_>>) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut at = start;
        while let Some(found) = self.regions.find(at..end, &['{', '<', '&']) {
            text.push_str(&self.text[at..found]);
            at = found;
            if let Some(close) = self.regions.tag_end(at).filter(|&close| close < end) {
                let tag = InlineTag::read(self.text, at, close);
                let shown = shown(&tag);
                let link = links.filter(|_| tag.is_link()).and_then(|links| {
                    let (reference, _) = split_reference(tag.value.trim());
                    links.link(reference, &code_span(&shown))
                });
                if let Some(link) = link {
                    pieces.push(Piece::Text(std::mem::take(&mut text)));
                    pieces.push(Piece::Link(link));
                } else {
                    text.push_str(&shown);
                }
                at = close + 1;
            } else if let Some((c, length)) = entity(&self.text[at..end]) {
                text.push(c);
                at += length;
            } else if let Some(element) = self.regions.element(at).filter(|e| e.end <= end) {
                at = element.end;
            } else {
                text.push_str(&self.text[at..at + 1]);
                at += 1;
            }
        }
        text.push_str(&self.text[at..end]);
        pieces.push(Piece::Text(text));
        pieces
    }

    /// An inline tag, whose closing brace is at `end`.
    fn inline_tag(&mut self, end: usize) -> bool {
        let tag = InlineTag::read(self.text, self.at, end);
        let value = tag.value.trim();
        match tag.name {
            _ if value.is_empty() => self.push(&code_span(&self.text[self.at..=end])),
            "return" | "summary" => {
                let returns = tag.name == "return";
                self.push(if returns { "Returns " } else { "" });
                self.open.push((end, if returns { "." } else { "" }));
                self.at = end - tag.value.trim_start().len();
                return true;
            }
            "snippet" => match snippet_body(value) {
                Some(code) => self.block(code),
                None => self.push(&code_span(value)),
            },
            "link" | "linkplain" => {
                let (reference, label) = split_reference(value);
                let shown = if label.is_empty() {
                    shown(&tag)
                } else {
                    let stop = end - (tag.value.len() - tag.value.trim_end().len());
                    let label = self.pieces(stop - label.len(), stop, None);
                    label.into_iter().map(Piece::into_text).collect()
                };
                let code = code_span(&shown);
                let link = self.links.and_then(|links| links.link(reference, &code));
                self.push(&link.unwrap_or(code));
            }
            _ => self.push(&code_span(value)),
        }
        self.at = end + 1;
        true
    }

    /// Code between `length` backticks and those at `close`, kept as
    /// written. In Javadoc backticks have no meaning of their own, so the
    /// tags in it are read; an unclosed fence takes the rest of the text, as
    /// Markdown reads it.
    fn ticks(&mut self, length: usize, close: Option<usize>, fence: bool) -> bool {
        let inner = self.at + length;
        let Some(close) = close else {
            let end = if fence { self.text.len() } else { inner };
            self.push(&self.text[self.at..end]);
            self.at = end;
            return true;
        };
        let text = &self.text[self.at..close + length];
        if self.markup != Markup::Javadoc || !text.contains("{@") {
            self.push(text);
        } else if let Some(line) = text.find('\n').filter(|_| fence) {
            let code = self.pieces(self.at + line, close, None);
            self.push(&text[..line]);
            self.push(&code.into_iter().map(Piece::into_text).collect::<String>());
            self.push(&text[..length]);
        } else {
            self.code(inner, close);
        }
        self.at = close + length;
        true
    }

    /// A KDoc `[name]` or `[label][name]` whose declaration a link leads to.
    fn kdoc_link(&mut self) -> bool {
        let Some(links) = self.links else {
            return false;
        };
        let close = |start: usize| {
            self.regions
                .find(start..self.text.len(), &['[', ']'])
                .filter(|&end| self.text[end..].starts_with(']'))
        };
        let start = self.at + 1;
        let Some(end) = close(start) else {
            return false;
        };
        let first = &self.text[start..end];
        let (reference, label, end) = if self.text[end + 1..].starts_with('[') {
            let start = end + 2;
            let Some(end) = close(start) else {
                return false;
            };
            (&self.text[start..end], first.to_owned(), end)
        } else {
            (first, code_span(first), end)
        };
        if self.text[end + 1..].starts_with(['[', '(']) {
            return false;
        }
        // The resolver validates the complete KDoc reference, including
        // quoted names and optional member signatures.
        let Some(link) = links.link(reference, &label) else {
            return false;
        };
        self.push(&link);
        self.at = end + 1;
        true
    }

    /// A Markdown escape, whose character starts no markup. One that ends the
    /// innermost tag still does.
    fn escape(&mut self) -> bool {
        let ends_tag = self.open.last().is_some_and(|&(end, _)| end == self.at + 1);
        if !ends_tag {
            self.push(&self.text[self.at..self.at + 2]);
            self.at += 2;
        }
        !ends_tag
    }
}

impl Piece {
    fn into_text(self) -> String {
        match self {
            Piece::Text(text) | Piece::Link(text) => text,
        }
    }
}

/// A tag's text as code shows it: a link's label or its reference with `#` as
/// a dot, and another tag's value as written.
fn shown(tag: &InlineTag<'_>) -> String {
    if !tag.is_link() {
        return tag.value.to_owned();
    }
    let (reference, label) = split_reference(tag.value.trim());
    if label.is_empty() {
        reference.trim_start_matches('#').replace('#', ".")
    } else {
        label.to_owned()
    }
}

/// The code of a `{@snippet}`: what follows the line of the colon that ends
/// its attributes. `None` for one that names a file.
fn snippet_body(value: &str) -> Option<&str> {
    let mut quote = None;
    for (at, c) in value.char_indices() {
        match (quote, c) {
            (None, ':') => {
                let body = &value[at + 1..];
                return Some(match body.split_once('\n') {
                    Some((blank, code)) if blank.trim().is_empty() => code,
                    _ => body,
                });
            }
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            _ => {}
        }
    }
    None
}

/// The character the entity `text` starts with stands for, and the entity's
/// length: a numeric one or one of the few names code needs.
fn entity(text: &str) -> Option<(char, usize)> {
    const NAMES: [(&str, char); 7] = [
        ("amp", '&'),
        ("apos", '\''),
        ("commat", '@'),
        ("gt", '>'),
        ("lt", '<'),
        ("nbsp", ' '),
        ("quot", '"'),
    ];
    let rest = text.strip_prefix('&')?;
    let length = rest
        .bytes()
        .take(10)
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'#')
        .count();
    if !rest[length..].starts_with(';') {
        return None;
    }
    let name = &rest[..length];
    let c = if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        char::from_u32(code.ok()?)?
    } else {
        NAMES.iter().find(|(known, _)| *known == name)?.1
    };
    Some((c, length + 2))
}
