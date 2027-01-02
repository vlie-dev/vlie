// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where the markup of a doc comment's text starts and ends.
//!
//! [`Regions::of`] finds what closes what before the text is read, so no
//! later step searches past the part it reads, or reads a part again.

use std::ops::Range;

use rustc_hash::FxHashMap;

use super::Markup;

/// The characters that can start markup.
pub(super) const MARKUP: &[char] = &['{', '<', '`', '[', '\\'];

/// The markup of one text.
pub(super) struct Regions<'a> {
    text: &'a str,
    markup: Markup,
    /// The closing brace of each inline tag, by its opening one.
    tags: FxHashMap<usize, usize>,
    /// The tags of HTML elements, by their `<`.
    elements: FxHashMap<usize, Element>,
    /// The offset past each closed HTML comment, by its `<`.
    comments: FxHashMap<usize, usize>,
    /// The runs of backticks by their length, each list in source order.
    ticks: FxHashMap<usize, Vec<usize>>,
    /// The offsets that no code span crosses, in order.
    breaks: Vec<usize>,
}

/// What starts at an offset of the text.
#[derive(Copy, Clone)]
pub(super) enum Token {
    /// An inline tag, with the offset of its closing brace.
    InlineTag { close: usize },
    /// The start or end tag of an element.
    Element(Element),
    /// An HTML comment, with the offset past it.
    Comment { end: usize },
    /// A run of `length` backticks.
    Ticks {
        length: usize,
        /// The offset of the run that closes the code this one opens.
        close: Option<usize>,
        /// Whether the run is a fence: three or more that start a line.
        fence: bool,
    },
    /// A backslash and the character it escapes.
    Escape,
}

/// The start or end tag of an element.
#[derive(Copy, Clone)]
pub(super) struct Element {
    pub(super) name: &'static str,
    pub(super) closing: bool,
    /// The offset past its `>`.
    pub(super) end: usize,
    pub(super) content: Content,
}

/// Where the content of the element a start tag opens ends.
#[derive(Copy, Clone)]
pub(super) enum Content {
    /// At the end tag of this range.
    Closed { start: usize, end: usize },
    /// Nowhere: another start tag of the same name comes first, at this
    /// offset. None of the elements that hold code nests in itself.
    Reopened(usize),
    /// Nowhere.
    Open,
}

impl<'a> Regions<'a> {
    pub(super) fn of(text: &'a str, markup: Markup) -> Self {
        let tags = inline_tag_ends(text);
        let (elements, comments) = elements(text, &tags);
        let mut ticks: FxHashMap<usize, Vec<usize>> = FxHashMap::default();
        let mut at = 0;
        while let Some(start) = find(text, at..text.len(), &['`']) {
            let length = run_length(text, start);
            ticks.entry(length).or_default().push(start);
            at = start + length;
        }
        Self {
            text,
            markup,
            tags,
            elements,
            comments,
            ticks,
            breaks: breaks(text, markup),
        }
    }

    /// The offset of the first of `wanted` in `range`.
    pub(super) fn find(&self, range: Range<usize>, wanted: &[char]) -> Option<usize> {
        find(self.text, range, wanted)
    }

    /// The closing brace of the inline tag that starts at `at`.
    pub(super) fn tag_end(&self, at: usize) -> Option<usize> {
        self.tags.get(&at).copied()
    }

    /// The tag of an element that starts at `at`.
    pub(super) fn element(&self, at: usize) -> Option<Element> {
        self.elements.get(&at).copied()
    }

    /// The markup that starts at `at`. A `{`, `<` or `\` that starts none is
    /// text.
    pub(super) fn token(&self, at: usize) -> Option<Token> {
        Some(match self.text.as_bytes().get(at)? {
            b'{' => Token::InlineTag {
                close: self.tag_end(at)?,
            },
            b'<' => match self.comments.get(&at) {
                Some(&end) => Token::Comment { end },
                None => Token::Element(self.element(at)?),
            },
            b'`' => {
                let length = run_length(self.text, at);
                let line = self.text[..at].trim_end_matches([' ', '\t']);
                let fence = length >= 3 && (line.is_empty() || line.ends_with('\n'));
                Token::Ticks {
                    length,
                    close: self.closing_ticks(at, length, fence),
                    fence,
                }
            }
            // Javadoc has no escape.
            b'\\'
                if self.markup != Markup::Javadoc
                    && self.text[at + 1..].starts_with(|c: char| c.is_ascii_punctuation()) =>
            {
                Token::Escape
            }
            _ => return None,
        })
    }

    /// The next run of exactly `length` backticks after the one at `at`. A
    /// fence runs over any number of lines, and a code span to the next
    /// break.
    fn closing_ticks(&self, at: usize, length: usize, fence: bool) -> Option<usize> {
        let runs = self.ticks.get(&length)?;
        let close = *runs.get(runs.partition_point(|&run| run < at + length))?;
        let next_break = self
            .breaks
            .get(self.breaks.partition_point(|&end| end <= at));
        (fence || next_break.is_none_or(|&end| close < end)).then_some(close)
    }

    /// The parts of the text in which no block tag starts, in order: the
    /// inline tags, the code that has an end, and the comments.
    pub(super) fn opaque(&self) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(start) = self.find(at..self.text.len(), MARKUP) {
            let (hidden, next) = match self.token(start) {
                Some(Token::InlineTag { close }) => (Some(close), close + 1),
                Some(Token::Comment { end }) => (Some(end), end),
                Some(Token::Element(element)) => match element.content {
                    Content::Closed { start, end } if is_code(element.name) => (Some(start), end),
                    _ => (None, element.end),
                },
                Some(Token::Ticks { length, close, .. }) => match close {
                    Some(close) => (Some(close), close + length),
                    None => (None, start + length),
                },
                Some(Token::Escape) => (None, start + 2),
                None => (None, start + 1),
            };
            out.extend(hidden.map(|end| start..end));
            at = next;
        }
        out
    }
}

/// Whether the content of the element `name` is code.
fn is_code(name: &str) -> bool {
    matches!(name, "pre" | "code" | "tt")
}

/// The offset of the first of `wanted` in `range` of `text`.
fn find(text: &str, range: Range<usize>, wanted: &[char]) -> Option<usize> {
    let start = range.start;
    let searched = &text[range];
    let found = searched.find(wanted);
    #[cfg(feature = "test-utils")]
    work::read(found.map_or(searched.len(), |found| found + 1));
    Some(start + found?)
}

/// How many backticks stand in a row at `at`.
fn run_length(text: &str, at: usize) -> usize {
    text[at..].bytes().take_while(|&b| b == b'`').count()
}

/// The offsets no code span crosses. A Markdown one ends with its paragraph,
/// at a blank line. In Javadoc backticks have no meaning of their own, so
/// only two on one line are taken for a span, not the quotes of two phrases.
fn breaks(text: &str, markup: Markup) -> Vec<usize> {
    let mut at = 0;
    let mut out = Vec::new();
    for line in text.split_inclusive('\n') {
        if markup == Markup::Javadoc || line.trim().is_empty() {
            out.push(at);
        }
        at += line.len();
    }
    out
}

/// The offset of the `{` of each inline tag of `text` with that of the `}`
/// that balances it, because a tag's text can hold braces of its own. A tag
/// without one isn't finished and is text.
pub(super) fn inline_tag_ends(text: &str) -> FxHashMap<usize, usize> {
    let mut ends = FxHashMap::default();
    let mut open = Vec::new();
    for (at, brace) in text.match_indices(['{', '}']) {
        if brace == "{" {
            open.push(at);
        } else if let Some(start) = open.pop()
            && text[start + 1..].starts_with('@')
        {
            ends.insert(start, at);
        }
    }
    ends
}

/// An inline tag's name and its text.
pub(super) struct InlineTag<'a> {
    pub(super) name: &'a str,
    pub(super) value: &'a str,
}

impl<'a> InlineTag<'a> {
    /// The tag between the braces at `start` and `end` of `text`.
    pub(super) fn read(text: &'a str, start: usize, end: usize) -> Self {
        let inner = &text[start + 2..end];
        let length = inner
            .find(|c: char| c.is_whitespace() || c == '{')
            .unwrap_or(inner.len());
        let (name, value) = inner.split_at(length);
        // One space separates the text from the name.
        let mut rest = value.chars();
        let value = match rest.next() {
            Some(c) if c.is_whitespace() => rest.as_str(),
            _ => value,
        };
        Self { name, value }
    }

    pub(super) fn is_link(&self) -> bool {
        matches!(self.name, "link" | "linkplain")
    }

    /// Whether the tag's text can hold markup. That of any other tag is
    /// shown as written.
    fn holds_markup(&self) -> bool {
        self.is_link() || matches!(self.name, "return" | "summary")
    }
}

/// The elements of HTML a doc comment uses. A name that isn't one, as the
/// `T` of `List<T>`, starts no element.
const ELEMENTS: &[&str] = &[
    "a",
    "abbr",
    "acronym",
    "address",
    "article",
    "aside",
    "b",
    "bdi",
    "bdo",
    "big",
    "blockquote",
    "body",
    "br",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "details",
    "dfn",
    "dir",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "font",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "i",
    "iframe",
    "img",
    "ins",
    "kbd",
    "li",
    "link",
    "main",
    "mark",
    "menu",
    "meta",
    "nav",
    "nobr",
    "noscript",
    "ol",
    "p",
    "pre",
    "q",
    "s",
    "samp",
    "script",
    "section",
    "small",
    "span",
    "strike",
    "strong",
    "style",
    "sub",
    "summary",
    "sup",
    "svg",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "tt",
    "u",
    "ul",
    "var",
    "wbr",
];

/// The length of the longest name in [`ELEMENTS`], past which a name needs
/// no comparison.
const LONGEST_ELEMENT: usize = 10;

/// The name of the HTML element whose tag starts at `at`, and whether it is
/// an end tag.
fn element_name(text: &str, at: usize) -> Option<(&'static str, bool)> {
    let rest = text[at..].strip_prefix('<')?;
    let (rest, closing) = match rest.strip_prefix('/') {
        Some(rest) => (rest, true),
        None => (rest, false),
    };
    let length = rest
        .bytes()
        .take(LONGEST_ELEMENT + 1)
        .take_while(u8::is_ascii_alphanumeric)
        .count();
    let name = ELEMENTS
        .iter()
        .find(|name| name.eq_ignore_ascii_case(&rest[..length]))?;
    rest[length..]
        .starts_with(|c: char| c.is_whitespace() || matches!(c, '/' | '>'))
        .then_some((*name, closing))
}

/// The next delimiter outside an HTML attribute's quoted value. A less-than
/// sign outside the quotes starts another tag before this one is finished.
fn element_boundary(text: &str, at: usize) -> Option<usize> {
    let searched = &text[at..];
    let mut quote = None;
    let mut value = false;
    let found = searched.char_indices().find_map(|(offset, c)| {
        if let Some(open) = quote {
            if c == open {
                quote = None;
            }
            return None;
        }
        match c {
            '<' | '>' => return Some(offset),
            '=' => value = true,
            '\'' | '"' if value => {
                quote = Some(c);
                value = false;
            }
            c if c.is_whitespace() => {}
            _ => value = false,
        }
        None
    });
    #[cfg(feature = "test-utils")]
    work::read(found.map_or(searched.len(), |found| found + 1));
    found.map(|offset| at + offset)
}

/// The tags of the elements of `text` with the content each start tag opens,
/// and the closed comments. A tag that another `<` starts before its `>`
/// isn't finished and is text.
fn elements(
    text: &str,
    tags: &FxHashMap<usize, usize>,
) -> (FxHashMap<usize, Element>, FxHashMap<usize, usize>) {
    let mut elements: FxHashMap<usize, Element> = FxHashMap::default();
    let mut comments = FxHashMap::default();
    // The start tag of each name that no later tag of the name follows yet.
    let mut open: FxHashMap<&str, usize> = FxHashMap::default();
    let mut comment_ends = true;
    let mut at = 0;
    while let Some(start) = find(text, at..text.len(), &['<', '{']) {
        at = start + 1;
        if let Some(&close) = tags.get(&start) {
            if !InlineTag::read(text, start, close).holds_markup() {
                at = close + 1;
            }
            continue;
        }
        if comment_ends && text[start..].starts_with("<!--") {
            let length = text[start + 4..].find("-->");
            #[cfg(feature = "test-utils")]
            work::read(length.unwrap_or(text.len() - start));
            match length {
                Some(length) => {
                    at = start + 4 + length + 3;
                    comments.insert(start, at);
                }
                None => comment_ends = false,
            }
            continue;
        }
        let Some((name, closing)) = element_name(text, start) else {
            continue;
        };
        let Some(end) = element_boundary(text, at) else {
            break;
        };
        at = end;
        if !text[end..].starts_with('>') {
            continue;
        }
        at = end + 1;
        let earlier = if closing {
            open.remove(name)
        } else {
            open.insert(name, start)
        };
        if let Some(earlier) = earlier.and_then(|earlier| elements.get_mut(&earlier)) {
            earlier.content = if closing {
                Content::Closed { start, end: at }
            } else {
                Content::Reopened(start)
            };
        }
        elements.insert(
            start,
            Element {
                name,
                closing,
                end: at,
                content: Content::Open,
            },
        );
    }
    (elements, comments)
}

/// How much text the searches of this thread read, which a test holds
/// against the length of the text.
#[cfg(feature = "test-utils")]
pub(super) mod work {
    use std::cell::Cell;

    thread_local! {
        static READ: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn read(bytes: usize) {
        READ.set(READ.get() + bytes);
    }

    /// What was read since the last call.
    pub fn taken() -> usize {
        READ.take()
    }
}
