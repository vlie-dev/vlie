// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Apply a notification's sequential position-aware edits as one update.

use gen_lsp_types::TextDocumentContentChangeEvent;
use vlie_parse_queries::LineIndex;

use crate::position::{Encoding, PositionCodec};

/// The bytes a batch of ranged changes replaced: `start..old_end` of the
/// text before the batch became `start..new_end` of the text after it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct ChangedSpan {
    start: usize,
    old_end: usize,
    new_end: usize,
}

impl ChangedSpan {
    /// The span after `replaced`, a range of the text this span leads to,
    /// takes `inserted` bytes.
    fn then(span: Option<Self>, replaced: std::ops::Range<usize>, inserted: usize) -> Self {
        let Some(span) = span else {
            return ChangedSpan {
                start: replaced.start,
                old_end: replaced.end,
                new_end: replaced.start + inserted,
            };
        };
        // Text past `new_end` is the original's, moved, so reaching into it
        // widens the original range by as many bytes.
        let end = span.new_end.max(replaced.end);
        ChangedSpan {
            start: span.start.min(replaced.start),
            old_end: span.old_end + (end - span.new_end),
            new_end: end - replaced.len() + inserted,
        }
    }
}

/// How the changes of one notification reach the database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentUpdate {
    /// One edit of the original text, with no unchanged character at either
    /// end of the range it replaces.
    Edit {
        /// The bytes of the original text it replaces.
        range: std::ops::Range<u32>,
        /// The text it puts there.
        inserted: String,
    },
    /// The whole text: for a batch with a whole-document change, one that
    /// leaves the text as it was, and an empty one.
    Replace(String),
}

/// Apply `changes` to `original` in order, each one's positions read in
/// `encoding` against the text the earlier ones left (REQ-8798), and reduce
/// them to one update (REQ-8019).
pub fn coalesce_changes(
    encoding: Encoding,
    original: &str,
    mut changes: Vec<TextDocumentContentChangeEvent>,
) -> Option<ContentUpdate> {
    let byte_range = |text: &str, range: gen_lsp_types::Range| {
        if (range.start.line, range.start.character) > (range.end.line, range.end.character) {
            return None;
        }
        let lines = LineIndex::new(text);
        let range = PositionCodec::new(encoding, text, &lines).text_range(range);
        Some(range.start as usize..range.end as usize)
    };
    // A keystroke is one ranged change, which needs no copy of the text.
    if let [TextDocumentContentChangeEvent::TextDocumentContentChangePartial(change)] =
        changes.as_mut_slice()
    {
        let range = byte_range(original, change.range)?;
        let inserted = std::mem::take(&mut change.text);
        return Some(
            trimmed_edit(original, range, inserted)
                .unwrap_or_else(|| ContentUpdate::Replace(original.to_owned())),
        );
    }
    let mut text = original.to_owned();
    let mut span = None;
    let mut replaced_whole = false;
    for change in changes {
        match change {
            TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(whole) => {
                text = whole.text;
                replaced_whole = true;
            }
            TextDocumentContentChangeEvent::TextDocumentContentChangePartial(partial) => {
                let range = byte_range(&text, partial.range)?;
                text.replace_range(range.clone(), &partial.text);
                // A whole-document change leaves no edit of `original` to
                // track, and its text may be shorter than the span.
                if !replaced_whole {
                    span = Some(ChangedSpan::then(span, range, partial.text.len()));
                }
            }
        }
    }
    Some(
        span.filter(|_| !replaced_whole)
            .and_then(|span| {
                let inserted = text[span.start..span.new_end].to_owned();
                trimmed_edit(original, span.start..span.old_end, inserted)
            })
            .unwrap_or(ContentUpdate::Replace(text)),
    )
}

/// The edit that replaces `range` of `original` with `inserted`, without the
/// characters both share at its start and end, or `None` when nothing is left.
/// An unchanged character outside a body would otherwise keep the edit from
/// reparsing that body alone.
fn trimmed_edit(
    original: &str,
    range: std::ops::Range<usize>,
    mut inserted: String,
) -> Option<ContentUpdate> {
    let replaced = &original[range.clone()];
    let shared = |pair: &(char, char)| pair.0 == pair.1;
    let prefix: usize = replaced
        .chars()
        .zip(inserted.chars())
        .take_while(shared)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let suffix: usize = replaced[prefix..]
        .chars()
        .rev()
        .zip(inserted[prefix..].chars().rev())
        .take_while(shared)
        .map(|(c, _)| c.len_utf8())
        .sum();
    inserted.truncate(inserted.len() - suffix);
    inserted.drain(..prefix);
    let range = (range.start + prefix) as u32..(range.end - suffix) as u32;
    (!range.is_empty() || !inserted.is_empty()).then_some(ContentUpdate::Edit { range, inserted })
}
