// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Layout of the regions a tree splice changed (`REQ-8359`, `REQ-1442`).
//!
//! One print pass lays out the spliced tree, and only the bytes of each region
//! are taken from it, so the text around a splice stays as it was.

use text_size::{TextRange, TextSize};
use vlie_common::{Language, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::comments::{Comments, is_verbatim_node};
use crate::{FormatError, FormatOptions, Printed, SourceMapEntry, TextEdit};

const BLANK: [char; 5] = [' ', '\t', '\r', '\n', '\x0c'];

/// One region of a spliced tree's text.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SplicedRegion {
    /// The text the splice put there, without surrounding whitespace. Empty
    /// where the splice deleted.
    pub range: TextRange,
    /// Whether the splice added text without removing any.
    pub insertion: bool,
}

/// Lays out each of `regions` in `source`, the text of the spliced tree `root`.
///
/// An edit for an inserted or replaced region covers exactly the region. It
/// carries the formatter's layout inside it, rebased onto the indentation the
/// file has there, and the separator on a side that had no whitespace. An edit
/// for a deletion covers the whitespace around the deleted text. A region the
/// source map can't isolate, such as one inside verbatim output, gives `None`.
///
/// # Errors
///
/// Returns [`FormatError::UnsupportedLanguage`] for languages other than
/// Java, Kotlin and Kotlin scripts.
pub fn format_splices(
    root: &SyntaxNode,
    source: &str,
    regions: &[SplicedRegion],
    language: Language,
    options: &FormatOptions,
) -> Result<Vec<Option<TextEdit>>, FormatError> {
    let comments = Comments::from_root(root);
    let printed = crate::format_with_comments(root, source, language, options, &comments)?;
    let layout = Layout::new(source, &printed);
    Ok(regions
        .iter()
        .map(|region| {
            if region.range.is_empty() {
                let at = region.range.start();
                (!inside_verbatim(root, at))
                    .then(|| layout.deletion(at))
                    .flatten()
            } else {
                layout.replacement(*region)
            }
        })
        .collect())
}

struct Layout<'a> {
    source: &'a str,
    printed: &'a str,
    spans: &'a [[SourceMapEntry; 2]],
    eol: &'static str,
}

/// How formatter indentation maps onto the file's at one splice.
struct Rebase<'a> {
    file: &'a str,
    formatter: &'a str,
}

impl Rebase<'_> {
    /// `text` with the indentation after each newline rebased.
    fn apply(&self, text: &str, out: &mut String) {
        for (index, line) in text.split('\n').enumerate() {
            if index == 0 {
                out.push_str(line);
                continue;
            }
            out.push('\n');
            let rest = line.trim_start_matches([' ', '\t']);
            // A line that ends here is blank, unless a token follows the gap.
            if rest.starts_with(['\r', '\n']) {
                out.push_str(rest);
                continue;
            }
            let indent = &line[..line.len() - rest.len()];
            if let Some(deeper) = indent.strip_prefix(self.formatter) {
                out.push_str(self.file);
                out.push_str(deeper);
            } else {
                let shallower = self.formatter.len().saturating_sub(indent.len());
                out.push_str(&self.file[..self.file.len().saturating_sub(shallower)]);
            }
            out.push_str(rest);
        }
    }
}

impl<'a> Layout<'a> {
    fn new(source: &'a str, printed: &'a Printed) -> Self {
        Layout {
            source,
            printed: &printed.code,
            spans: printed.source_map.as_chunks::<2>().0,
            eol: if source.contains("\r\n") {
                "\r\n"
            } else {
                "\n"
            },
        }
    }

    /// Where the last token before `offset` ends.
    fn previous_end(&self, offset: usize) -> usize {
        self.source[..offset].trim_end_matches(BLANK).len()
    }

    /// Where the first token at or after `offset` starts.
    fn next_start(&self, offset: usize) -> usize {
        self.source.len() - self.source[offset..].trim_start_matches(BLANK).len()
    }

    /// The formatter's whitespace between the token ending at `end` and the
    /// one starting at `start`.
    fn gap(&self, end: usize, start: usize) -> Option<&'a str> {
        if end == 0 || start == self.source.len() {
            return Some("");
        }
        let from = self
            .spans
            .iter()
            .find(|[_, last]| usize::from(last.source_offset) == end)?[1]
            .output_offset;
        let to = self
            .spans
            .iter()
            .find(|[first, _]| usize::from(first.source_offset) == start)?[0]
            .output_offset;
        let gap = self.printed.get(usize::from(from)..usize::from(to))?;
        gap.trim_matches(BLANK).is_empty().then_some(gap)
    }

    /// Whether the source map has the token ending at `previous` and the one
    /// starting at `next` apart, with nothing mapped across `offset`.
    fn isolates(&self, previous: usize, offset: usize, next: usize) -> bool {
        let ends = |[_, last]: &[SourceMapEntry; 2]| usize::from(last.source_offset) == previous;
        let starts = |[first, _]: &[SourceMapEntry; 2]| usize::from(first.source_offset) == next;
        let across = |[first, last]: &[SourceMapEntry; 2]| {
            usize::from(first.source_offset) < offset && offset < usize::from(last.source_offset)
        };
        (previous == 0 || self.spans.iter().any(ends))
            && (next == self.source.len() || self.spans.iter().any(starts))
            && !self.spans.iter().any(across)
    }

    fn with_line_endings(&self, text: String) -> String {
        if self.eol == "\n" {
            text
        } else {
            text.replace("\r\n", "\n").replace('\n', self.eol)
        }
    }

    fn replacement(&self, region: SplicedRegion) -> Option<TextEdit> {
        let start = usize::from(region.range.start());
        let end = usize::from(region.range.end());
        let inside: Vec<_> = self
            .spans
            .iter()
            .filter(|[first, last]| {
                region.range.start() <= first.source_offset
                    && last.source_offset <= region.range.end()
                    && first.source_offset < last.source_offset
            })
            .collect();

        // Every token of the region must have its own place in the output.
        let mut covered = start;
        for [first, last] in &inside {
            let gap = self.source.get(covered..usize::from(first.source_offset));
            if gap.is_some_and(|gap| !gap.trim_matches(BLANK).is_empty()) {
                return None;
            }
            covered = covered.max(usize::from(last.source_offset));
        }
        if !self
            .source
            .get(covered..end)?
            .trim_matches(BLANK)
            .is_empty()
        {
            return None;
        }
        let out_start = inside.iter().map(|[first, _]| first.output_offset).min()?;
        let out_end = inside.iter().map(|[_, last]| last.output_offset).max()?;
        let foreign = self.spans.iter().any(|[first, last]| {
            first.output_offset < out_end
                && out_start < last.output_offset
                && (first.source_offset < region.range.start()
                    || last.source_offset > region.range.end())
        });
        if foreign {
            return None;
        }
        let out_start = usize::from(out_start);
        let out_end = usize::from(out_end);

        let previous = self.previous_end(start);
        let next = self.next_start(end);
        // Whitespace the file already has next to a splice stays.
        let separator = |from: usize, to: usize, at: usize| -> Option<Option<&str>> {
            let adjacent = from == to && from != 0 && to != self.source.len();
            let glued = adjacent && glues(&self.source[..at], &self.source[at..]);
            if !adjacent || (!region.insertion && !glued) {
                return Some(None);
            }
            let (left, right) = if at == start { (from, at) } else { (at, to) };
            let gap = self.gap(left, right)?;
            Some(Some(if gap.is_empty() && glued { " " } else { gap }))
        };
        let lead = separator(previous, start, start)?;
        let trail = separator(end, next, end)?;

        let rebase = if lead.is_some_and(|gap| gap.contains('\n')) {
            let from = self
                .spans
                .iter()
                .find(|[_, last]| usize::from(last.source_offset) == previous)?[1]
                .output_offset;
            Rebase {
                file: indent_at(self.source, previous),
                formatter: indent_at(self.printed, usize::from(from)),
            }
        } else {
            Rebase {
                file: indent_at(self.source, start),
                formatter: indent_at(self.printed, out_start),
            }
        };

        let mut text = String::new();
        rebase.apply(lead.unwrap_or_default(), &mut text);
        // Token text is copied as printed; only the gaps between are rebased.
        let mut copied = out_start;
        for [first, last] in &inside {
            let token_start = usize::from(first.output_offset).max(copied);
            let token_end = usize::from(last.output_offset).max(copied);
            rebase.apply(self.printed.get(copied..token_start)?, &mut text);
            text.push_str(self.printed.get(token_start..token_end)?);
            copied = token_end;
        }
        rebase.apply(self.printed.get(copied..out_end)?, &mut text);
        rebase.apply(trail.unwrap_or_default(), &mut text);
        Some(TextEdit {
            range: region.range,
            new_text: self.with_line_endings(text),
        })
    }

    /// Keep one of the two whitespace runs a deletion brought together.
    fn deletion(&self, at: TextSize) -> Option<TextEdit> {
        let offset = usize::from(at);
        let previous = self.previous_end(offset);
        let next = self.next_start(offset);
        if !self.isolates(previous, offset, next) {
            return None;
        }
        let before = &self.source[previous..offset];
        let after = &self.source[offset..next];
        let newlines = |text: &str| text.matches('\n').count();
        let text = if previous == 0 {
            String::new()
        } else if newlines(before) > 0 && newlines(after) > 0 {
            let count = if self.source[..previous].ends_with('{') {
                newlines(before)
            } else if self.source[next..].starts_with('}') {
                newlines(after)
            } else {
                newlines(before).max(newlines(after))
            };
            let indent = after.rsplit('\n').next().unwrap_or_default();
            format!("{}{indent}", self.eol.repeat(count))
        } else if newlines(before) > 0 {
            before.to_owned()
        } else if newlines(after) > 0 {
            after.to_owned()
        } else {
            let gap = self.gap(previous, next)?;
            let glued = gap.is_empty() && glues(&self.source[..previous], &self.source[next..]);
            self.with_line_endings(if glued { " " } else { gap }.to_owned())
        };
        Some(TextEdit {
            range: TextRange::new(
                TextSize::try_from(previous).ok()?,
                TextSize::try_from(next).ok()?,
            ),
            new_text: text,
        })
    }
}

/// Whether `offset` lies in a subtree the formatter reproduces as written.
///
/// An `ERROR` node counts from its first trivia through its last token, so
/// deleting its first or last child is inside it.
fn inside_verbatim(root: &SyntaxNode, offset: TextSize) -> bool {
    root.descendants()
        .filter(|node| is_verbatim_node(node.kind()))
        .any(|node| {
            let range = node.text_range();
            if node.kind() == SyntaxKind::ERROR {
                return range.contains_inclusive(offset);
            }
            node.descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|token| !token.kind().is_trivia())
                .is_some_and(|first| first.text_range().start() < offset && offset < range.end())
        })
}

/// The leading spaces and tabs of the line holding `offset`.
fn indent_at(text: &str, offset: usize) -> &str {
    let line = text[..offset].rfind('\n').map_or(0, |at| at + 1);
    let rest = &text[line..];
    &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
}

/// Whether writing `right` straight after `left` would join two words.
pub fn glues(left: &str, right: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    left.chars().next_back().is_some_and(word) && right.chars().next().is_some_and(word)
}
