// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Layout of the regions a tree splice changed (`REQ-8359`, `REQ-1442`).
//!
//! One print pass lays out the spliced tree, and only the bytes of each region
//! are taken from it, so the text around a splice stays as it was.

use rowan::{NodeOrToken, WalkEvent};
use text_size::{TextRange, TextSize};
use vlie_common::{Language, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::comments::{Comments, is_verbatim};
use crate::cst::first_sig_token;
use crate::printer::joins;
use crate::{FormatError, FormatOptions, Printed, SourceMapEntry, TextEdit, spans_covering};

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
/// source map can't isolate, such as one inside verbatim output, gives `None`,
/// as does one that isn't a range of `source`.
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
            // The caller's range can lie outside the text or inside a character.
            source.get(std::ops::Range::<usize>::from(region.range))?;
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
    /// The mapped texts in source order. No two overlap.
    spans: &'a [[SourceMapEntry; 2]],
    /// Indices into `spans` in output order. A comment that moved behind a
    /// separator makes the two orders differ.
    by_output: Vec<usize>,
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
        let mut lines = text.split('\n').peekable();
        out.push_str(lines.next().unwrap_or_default());
        while let Some(line) = lines.next() {
            out.push('\n');
            let rest = line.trim_start_matches([' ', '\t']);
            // A line that ends inside the gap is blank. A token follows the
            // last one.
            if rest.is_empty() && lines.peek().is_some() {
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
        let spans = printed.spans();
        let mut by_output: Vec<usize> = (0..spans.len()).collect();
        by_output.sort_unstable_by_key(|&index| spans[index][0].output_offset);
        Layout {
            source,
            printed: &printed.code,
            spans,
            by_output,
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

    /// The output offset of the text that ends at `end` in the source.
    fn output_end(&self, end: usize) -> Option<usize> {
        let index = self
            .spans
            .partition_point(|[_, last]| usize::from(last.source_offset) < end);
        let [_, last] = self.spans.get(index)?;
        (usize::from(last.source_offset) == end).then(|| last.output_offset.into())
    }

    /// The output offset of the text that starts at `start` in the source.
    fn output_start(&self, start: usize) -> Option<usize> {
        let index = self
            .spans
            .partition_point(|[first, _]| usize::from(first.source_offset) < start);
        let [first, _] = self.spans.get(index)?;
        (usize::from(first.source_offset) == start).then(|| first.output_offset.into())
    }

    /// The formatter's whitespace between the token ending at `end` and the
    /// one starting at `start`.
    fn gap(&self, end: usize, start: usize) -> Option<&'a str> {
        if end == 0 || start == self.source.len() {
            return Some("");
        }
        let gap = self
            .printed
            .get(self.output_end(end)?..self.output_start(start)?)?;
        gap.trim_matches(BLANK).is_empty().then_some(gap)
    }

    /// Whether the source map has the token ending at `previous` and the one
    /// starting at `next` apart, with nothing mapped across `offset`.
    fn isolates(&self, previous: usize, offset: usize, next: usize) -> bool {
        let before = self
            .spans
            .partition_point(|[first, _]| usize::from(first.source_offset) < offset);
        let across = self.spans[..before]
            .last()
            .is_some_and(|[_, last]| offset < usize::from(last.source_offset));
        (previous == 0 || self.output_end(previous).is_some())
            && (next == self.source.len() || self.output_start(next).is_some())
            && !across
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
        // Every token of the region must have its own place in the output.
        let selection = spans_covering(self.source, self.spans, region.range)?;
        let inside = self.spans.get(selection.clone())?;
        let out_start = inside.iter().map(|[first, _]| first.output_offset).min()?;
        let out_end = inside.iter().map(|[_, last]| last.output_offset).max()?;
        let overlap = self
            .by_output
            .partition_point(|&index| self.spans[index][1].output_offset <= out_start);
        let foreign = self.by_output[overlap..]
            .iter()
            .take_while(|&&index| self.spans[index][0].output_offset < out_end)
            .any(|index| !selection.contains(index));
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
            Rebase {
                file: indent_at(self.source, previous),
                formatter: indent_at(self.printed, self.output_end(previous)?),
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
        for [first, last] in inside {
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
    let mut walk = root.preorder();
    while let Some(event) = walk.next() {
        let WalkEvent::Enter(node) = event else {
            continue;
        };
        let range = node.text_range();
        if !range.contains_inclusive(offset) {
            walk.skip_subtree();
        } else if node.kind() == SyntaxKind::ERROR
            || (is_verbatim(&node)
                && offset < range.end()
                && first_sig_token(&NodeOrToken::Node(node))
                    .is_some_and(|first| first.text_range().start() < offset))
        {
            return true;
        }
    }
    false
}

/// The leading spaces and tabs of the line holding `offset`.
fn indent_at(text: &str, offset: usize) -> &str {
    let line = text[..offset].rfind('\n').map_or(0, |at| at + 1);
    let rest = &text[line..];
    &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
}

/// Whether writing `right` straight after `left` would join two tokens. A
/// label belongs right after its word, so its `@` doesn't join.
pub fn glues(left: &str, right: &str) -> bool {
    !right.starts_with('@') && joins(left, right)
}
