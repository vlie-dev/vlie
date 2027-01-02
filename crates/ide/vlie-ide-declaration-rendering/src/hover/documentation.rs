// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Doc comments as CommonMark (REQ-8768): the comment a declaration takes,
//! its lines without their frame, and its block tags as labelled sections.

use vlie_core::Language;
use vlie_parse_queries::doc_comment::AttachedComment;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::LinkUri;

mod markup;
mod regions;
use markup::{code_span, convert, split_reference};
use regions::{Regions, inline_tag_ends};

/// How the text of a comment is written.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Markup {
    /// A Java `/** */` comment: HTML and inline tags.
    Javadoc,
    /// A Kotlin `/** */` comment: Markdown, whose HTML is converted.
    Kdoc,
    /// A Java `///` comment: Markdown and inline tags, whose HTML stays.
    Markdown,
}

/// The doc comment `node` takes: the `/** */` or `///` comment javac
/// attaches to it, or a doc comment just before it.
fn documenting_comment(node: &SyntaxNode, language: Language) -> Option<AttachedComment> {
    // Only Java reads `///` lines as a comment; KDoc is `/** */` alone.
    if language == Language::Java
        && let Some(comment) = vlie_parse_queries::doc_comment::attached_comment(node)
    {
        return Some(comment);
    }
    doc_token(node).map(AttachedComment::Block)
}

/// The doc comment `node` takes, as CommonMark.
pub fn node_documentation(node: &SyntaxNode, language: Language) -> Option<String> {
    documentation(node, language, None)
}

/// [`node_documentation`], with the references `links` resolves as links.
pub(super) fn documentation(
    node: &SyntaxNode,
    language: Language,
    links: Option<&DocLinks<'_>>,
) -> Option<String> {
    Some(match documenting_comment(node, language)? {
        AttachedComment::Block(token) => {
            let markup = if language == Language::Java {
                Markup::Javadoc
            } else {
                Markup::Kdoc
            };
            render(&block_lines(token.text()), markup, links)
        }
        AttachedComment::Markdown { first, rest } => {
            render(&markdown_lines(&first, &rest), Markup::Markdown, links)
        }
    })
}

/// The `/** */` comment in the leading trivia of `node`, or just before it.
pub fn doc_token(node: &SyntaxNode) -> Option<SyntaxToken> {
    // The leading trivia sits in whichever child starts the declaration: a
    // modifier list, or a type when there are no modifiers.
    let inside = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .take_while(|t| t.kind().is_trivia())
        .filter(|t| t.kind() == SyntaxKind::DOC_COMMENT)
        .last();
    let before = || {
        let mut token: Option<SyntaxToken> = node.first_token()?.prev_token();
        while let Some(t) = token {
            match t.kind() {
                SyntaxKind::DOC_COMMENT => return Some(t),
                kind if kind.is_trivia() => token = t.prev_token(),
                _ => return None,
            }
        }
        None
    };
    inside.or_else(before)
}

/// The documentation references of one doc comment that a hover links.
pub(super) struct DocLinks<'a> {
    db: &'a dyn Db,
    file: SourceFile,
    doc: SyntaxToken,
    uri: LinkUri<'a>,
}

impl<'a> DocLinks<'a> {
    /// The links of the comment that documents `node` in `file`, when a
    /// client target is given and the comment is workspace source.
    pub(super) fn new(
        db: &'a dyn Db,
        file: SourceFile,
        node: &SyntaxNode,
        uri: Option<LinkUri<'a>>,
    ) -> Option<Self> {
        Some(Self {
            db,
            file,
            uri: uri?,
            doc: documenting_comment(node, file.language(db))?
                .first_token()
                .clone(),
        })
    }

    /// `label`, Markdown, as a link to the declaration `reference` names.
    fn link(&self, reference: &str, label: &str) -> Option<String> {
        let found = crate::documentation_targets::resolve_reference(
            self.db, self.file, &self.doc, reference,
        )?;
        let target = (self.uri)(&found)?;
        Some(format!("[{label}]({target})"))
    }
}

/// The lines of a `/** */` comment without their frame: the `*` run a line
/// after the first starts with, one space after it, and the closing `**/`.
fn block_lines(raw: &str) -> Vec<&str> {
    let body = raw
        .strip_suffix("*/")
        .map_or(raw, |body| body.trim_end_matches('*'));
    let body = body.strip_prefix("/**").unwrap_or(body);
    body.trim_start_matches('*')
        .lines()
        .enumerate()
        .map(|(index, line)| {
            let line = line.trim_start();
            let text = line.trim_start_matches('*');
            if index == 0 || text.len() == line.len() {
                line
            } else {
                text.strip_prefix(' ').unwrap_or(text)
            }
        })
        .collect()
}

/// The lines of a JEP 467 Markdown comment without their `///` and their
/// common indentation.
fn markdown_lines<'a>(first: &'a SyntaxToken, rest: &'a [SyntaxToken]) -> Vec<&'a str> {
    let stripped: Vec<&str> = std::iter::once(first)
        .chain(rest)
        .map(|line| {
            let text = line.text();
            text.strip_prefix("///").unwrap_or(text).trim_end()
        })
        .collect();
    let indent = stripped
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    stripped
        .iter()
        .map(|line| line.get(indent..).unwrap_or(""))
        .collect()
}

/// What a line of Markdown is.
#[derive(Copy, Clone, PartialEq, Eq)]
enum LineKind {
    /// Prose, whose markup is read.
    Text,
    /// Code: a line of a fenced block, or of an indented one after a blank
    /// line (CommonMark).
    Code,
    /// A line of an HTML block that a line starts with `<pre>` and
    /// `</pre>` ends. Its blank and indented lines and its fences mean
    /// nothing to Markdown.
    Preformatted,
}

/// What each of `lines` is in Markdown. A `<pre>` that no line ends starts no
/// block, so the lines after it keep their meaning.
fn line_kinds<'a>(lines: impl DoubleEndedIterator<Item = &'a str> + Clone) -> Vec<LineKind> {
    let ends_block = |line: &str| {
        let lower = line.to_ascii_lowercase();
        lower
            .match_indices("</pre")
            .any(|(at, _)| lower[at + 5..].trim_start().starts_with('>'))
    };
    let after_last = lines.clone().rev().position(ends_block);
    let count = lines.clone().count();
    // The number of lines up to the last that can end a block.
    let closed = after_last.map_or(0, |after| count - after);
    let mut fence: Option<(char, usize)> = None;
    let (mut blank, mut indented, mut block) = (true, false, false);
    let mut out = Vec::with_capacity(count);
    for (index, line) in lines.enumerate() {
        let trimmed = line.trim();
        let columns = line.starts_with("    ") || line.starts_with('\t');
        if block || fence.is_none() && index < closed && !columns && starts_preformatted(trimmed) {
            block = !ends_block(line);
            (blank, indented) = (false, false);
            out.push(LineKind::Preformatted);
            continue;
        }
        let marker = trimmed
            .chars()
            .next()
            .filter(|c| matches!(c, '`' | '~'))
            .map(|c| (c, trimmed.chars().take_while(|&d| d == c).count()))
            .filter(|&(_, run)| run >= 3);
        let code = match (fence, marker) {
            (Some((open, length)), Some((c, run))) => {
                if c == open && run >= length && trimmed.chars().all(|d| d == c) {
                    fence = None;
                }
                true
            }
            (Some(_), None) => true,
            // Four-space indentation begins a code block, including a fence marker.
            (None, _) if columns && (blank || indented) => {
                indented = !trimmed.is_empty();
                indented
            }
            // Text after the ticks that holds a tick makes it a code span.
            (None, Some((c, run))) if !columns && (c == '~' || !trimmed[run..].contains('`')) => {
                fence = Some((c, run));
                true
            }
            (None, _) => {
                indented = false;
                false
            }
        };
        blank = trimmed.is_empty();
        out.push(if code { LineKind::Code } else { LineKind::Text });
    }
    out
}

/// Whether `line` starts with the start tag of a `pre` element.
fn starts_preformatted(line: &str) -> bool {
    line.get(..4)
        .is_some_and(|tag| tag.eq_ignore_ascii_case("<pre"))
        && !line[4..].starts_with(|c: char| c != '>' && !c.is_whitespace())
}

/// A line of a comment, and whether it is Markdown code, which is text: no
/// tag starts in it and no markup is converted.
#[derive(Copy, Clone)]
struct Line<'a> {
    text: &'a str,
    code: bool,
}

/// How a block tag's text reads in its section.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Form {
    /// Text after the title.
    Text,
    /// A list entry.
    Entry,
    /// A list entry that starts with the name it describes.
    Named,
    /// A list entry that starts with a reference.
    Reference,
}

/// The sections block tags make, in the order they are shown: the title, the
/// tags and the form of their text. Any other tag is left out.
const SECTIONS: [(&str, &[&str], Form); 9] = [
    ("Receiver", &["receiver"], Form::Text),
    ("Parameters", &["param"], Form::Named),
    ("Returns", &["return", "returns"], Form::Text),
    ("Throws", &["throws", "exception"], Form::Named),
    ("See also", &["see"], Form::Reference),
    ("Properties", &["property"], Form::Named),
    ("Constructor", &["constructor"], Form::Text),
    ("Samples", &["sample"], Form::Entry),
    ("Suppress", &["suppress"], Form::Text),
];

/// The Markdown of a comment's `lines`, their frame already removed: the
/// description, then the block tags as labelled sections.
fn render(lines: &[&str], markup: Markup, links: Option<&DocLinks<'_>>) -> String {
    let mut description = Vec::new();
    let mut tags: Vec<(&str, Vec<Line<'_>>)> = Vec::new();
    for (line, inside) in classified(lines, markup) {
        if !line.code
            && !inside
            && let Some((tag, text)) = block_tag(line.text)
        {
            tags.push((tag, vec![Line { text, code: false }]));
        } else if let Some((_, body)) = tags.last_mut() {
            body.push(line);
        } else {
            description.push(line);
        }
    }
    let mut out = markdown(&description, markup, links);
    for (title, names, form) in SECTIONS {
        let bodies: Vec<String> = tags
            .iter()
            .filter(|(tag, _)| names.contains(tag))
            .map(|(_, body)| match form {
                Form::Text => flowed(&markdown(body, markup, links)),
                Form::Entry => entry(&flowed(&markdown(body, markup, links))),
                Form::Named => entry(&named(body, markup, links)),
                Form::Reference => entry(&reference(body, markup, links)),
            })
            .filter(|body| !body.is_empty())
            .collect();
        if bodies.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        let title = format!("**{title}**");
        let body = bodies.join("\n");
        if form == Form::Text {
            out.push_str(&headed(&title, &body));
        } else {
            out.push_str(&title);
            out.push('\n');
            out.push_str(&body);
        }
    }
    out
}

/// Each line with whether it is Markdown code, and whether it starts inside
/// markup that can hold a line that starts with `@` and is no tag: an inline
/// tag, code that has an end, or a comment. The javadoc tool ends an element
/// at such a line and drops what follows it. Here the example an author wrote
/// stays whole.
fn classified<'a>(lines: &[&'a str], markup: Markup) -> Vec<(Line<'a>, bool)> {
    let kinds = if markup == Markup::Javadoc {
        vec![LineKind::Text; lines.len()]
    } else {
        line_kinds(lines.iter().copied())
    };
    let mut out: Vec<(Line<'a>, bool)> = lines
        .iter()
        .zip(kinds)
        .map(|(&text, kind)| {
            let code = kind == LineKind::Code;
            (Line { text, code }, false)
        })
        .collect();
    let mut text = String::new();
    let mut starts = Vec::with_capacity(out.len());
    for (line, _) in &out {
        starts.push(text.len());
        if !line.code {
            text.push_str(line.text);
        }
        text.push('\n');
    }
    let mut opaque = Regions::of(&text, markup).opaque().into_iter().peekable();
    let mut hidden = 0;
    for ((_, inside), start) in out.iter_mut().zip(starts) {
        while let Some(range) = opaque.next_if(|range| range.start < start) {
            hidden = range.end;
        }
        *inside = start < hidden;
    }
    out
}

/// The name of the block tag `line` starts and the text after it. A subject
/// in brackets can follow the name at once, as in KDoc's `@param[name]`.
fn block_tag(line: &str) -> Option<(&str, &str)> {
    let rest = line.trim_start().strip_prefix('@')?;
    if !rest.starts_with(char::is_alphabetic) {
        return None;
    }
    let end = rest
        .find(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-' | '.' | ':'))
        .unwrap_or(rest.len());
    Some(rest.split_at(end))
}

/// `lines` as Markdown, their code as written.
fn markdown(lines: &[Line<'_>], markup: Markup, links: Option<&DocLinks<'_>>) -> String {
    let mut out = String::new();
    let mut prose = String::new();
    for line in lines {
        if line.code && !prose.is_empty() {
            out.push_str(&convert(&prose, markup, links));
            prose.clear();
        }
        let part = if line.code { &mut out } else { &mut prose };
        part.push_str(line.text);
        part.push('\n');
    }
    out.push_str(&convert(&prose, markup, links));
    let text = out.trim_end();
    if lines
        .iter()
        .find(|line| !line.text.trim().is_empty())
        .is_some_and(|line| line.code)
    {
        // Remove the initial blank lines while preserving the indentation
        // of a code block that is the first content of a block tag.
        let start = text
            .split_inclusive('\n')
            .take_while(|line| line.trim().is_empty())
            .map(str::len)
            .sum::<usize>();
        text[start..].to_owned()
    } else {
        text.trim_start().to_owned()
    }
}

/// The Markdown `text` of a block tag with the lines of each paragraph
/// joined, which the indentation of the comment would otherwise break up.
fn flowed(text: &str) -> String {
    let mut out = String::new();
    let mut apart = true;
    for (line, kind) in text.lines().zip(line_kinds(text.lines())) {
        let prose = line.trim();
        let code = kind != LineKind::Text;
        let starts = code || prose.is_empty() || prose.starts_with("- ");
        if !out.is_empty() {
            out.push(if apart || starts { '\n' } else { ' ' });
        }
        out.push_str(if code { line } else { prose });
        apart = code || prose.is_empty();
    }
    out
}

/// `text` after `head`, on lines of its own when it starts with a block,
/// which Markdown reads only at the start of a line.
fn headed(head: &str, text: &str) -> String {
    let block = ["```", "~~~", "- ", "    ", "\t"]
        .iter()
        .any(|marker| text.starts_with(marker));
    let gap = if block { "\n\n" } else { " " };
    format!("{head}{gap}{text}")
}

/// `text` as a list entry, its later lines indented into it.
fn entry(text: &str) -> String {
    let mut out = String::new();
    for line in text.trim_end().lines() {
        if out.is_empty() {
            out.push_str("- ");
        } else {
            out.push('\n');
            if !line.is_empty() {
                out.push_str("  ");
            }
        }
        out.push_str(line);
    }
    out
}

/// A tag's text that starts with the name it describes: `name text`, KDoc's
/// `[name] text`, or an inline tag in place of the name.
fn named(body: &[Line<'_>], markup: Markup, links: Option<&DocLinks<'_>>) -> String {
    let Some((at, first)) = first_line(body) else {
        return String::new();
    };
    let (name, rest) = if let Some((name, rest)) = first
        .strip_prefix('[')
        .and_then(|inner| inner.split_once(']'))
    {
        let code = code_span(name);
        let link = links.and_then(|links| links.link(name, &code));
        (link.unwrap_or(code), rest)
    } else if let Some(&end) = inline_tag_ends(first).get(&0) {
        let (tag, rest) = first.split_at(end + 1);
        (convert(tag, markup, links), rest)
    } else {
        let end = first.find(char::is_whitespace).unwrap_or(first.len());
        let (name, rest) = first.split_at(end);
        (code_span(name), rest)
    };
    let text = after_first(body, at, rest, markup, links);
    headed(&name, &text)
}

/// A `@see` tag's text, its reference a link where one resolves.
fn reference(body: &[Line<'_>], markup: Markup, links: Option<&DocLinks<'_>>) -> String {
    if let Some(links) = links
        && let Some((at, first)) = first_line(body)
        && !first.starts_with(['<', '"', '`', '[', '{'])
    {
        let (reference, rest) = split_reference(first);
        if let Some(link) = links.link(reference, &code_span(&reference.replace('#', "."))) {
            let text = after_first(body, at, rest, markup, Some(links));
            return headed(&link, &text);
        }
    }
    flowed(&markdown(body, markup, links))
}

/// The first line of `body` that isn't blank, with its index.
fn first_line<'a>(body: &[Line<'a>]) -> Option<(usize, &'a str)> {
    body.iter()
        .map(|line| line.text.trim())
        .enumerate()
        .find(|(_, text)| !text.is_empty())
}

/// The Markdown of `rest`, what is left of line `at` of `body`, and of the
/// lines after it.
fn after_first(
    body: &[Line<'_>],
    at: usize,
    rest: &str,
    markup: Markup,
    links: Option<&DocLinks<'_>>,
) -> String {
    let first = Line {
        text: rest,
        code: false,
    };
    let lines: Vec<Line<'_>> = std::iter::once(first)
        .chain(body[at + 1..].iter().copied())
        .collect();
    flowed(&markdown(&lines, markup, links))
}

#[cfg(feature = "test-utils")]
pub use regions::work::taken as take_documentation_work;
