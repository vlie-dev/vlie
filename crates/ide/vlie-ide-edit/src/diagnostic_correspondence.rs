// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which findings of an edited file are findings the original had, told
//! apart by their places and not only by their counts.

use std::collections::BTreeMap;
use std::ops::Range;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::transaction::TextEdit;

#[cfg(feature = "test-utils")]
pub mod edit_reads {
    //! Counts edit comparisons during diagnostic correspondence.
    use std::cell::Cell;
    thread_local! {
        static STEPS: Cell<usize> = const { Cell::new(0) };
    }
    pub(super) fn step() {
        STEPS.set(STEPS.get() + 1);
    }
    /// Clear the current thread's comparison count.
    pub fn reset() {
        STEPS.set(0);
    }
    /// Read the current thread's comparison count.
    pub fn count() -> usize {
        STEPS.get()
    }
}

/// One diagnostic of one file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Finding {
    /// Index of the edited file.
    pub file: usize,
    /// Diagnostic code.
    pub code: &'static str,
    /// Diagnostic arguments.
    pub args: Vec<SmolStr>,
    /// Diagnostic location.
    pub range: TextRange,
}

/// One file's text before and after an edit, and the edits between them,
/// sorted and non-overlapping. A file no edit touches has none.
pub struct Change<'a> {
    /// Original text.
    pub before: &'a str,
    /// Edited text.
    pub after: &'a str,
    /// Sorted, non-overlapping edits.
    pub edits: &'a [TextEdit],
}

/// The edits of one file by their places in both texts, each found without
/// reading the others.
pub struct Edits<'a> {
    edits: &'a [TextEdit],
    /// The indices of the edits that replace text.
    replacing: Vec<usize>,
    /// The range of the new text each edit wrote.
    written: Vec<TextRange>,
}

impl<'a> Edits<'a> {
    /// `edits` are sorted and don't overlap.
    pub fn new(edits: &'a [TextEdit]) -> Self {
        let mut delta = 0i64;
        let written = edits
            .iter()
            .map(|edit| {
                let start = (i64::from(u32::from(edit.range.start())) + delta) as u32;
                let len = edit.new_text.len() as u32;
                delta += i64::from(len) - i64::from(u32::from(edit.range.len()));
                TextRange::at(start.into(), len.into())
            })
            .collect();
        let replacing = (0..edits.len())
            .filter(|&i| !edits[i].range.is_empty())
            .collect();
        Edits {
            edits,
            replacing,
            written,
        }
    }

    /// The ranges of the new text the edits wrote.
    pub fn written(&self) -> &[TextRange] {
        &self.written
    }

    /// Where `range` of the original text lies once the edits are applied.
    /// Text inserted at either end stays outside a range that has a length.
    pub fn moved(&self, range: TextRange) -> TextRange {
        let start = self.moved_offset(range.start(), false);
        let end = self.moved_offset(range.end(), true);
        TextRange::new(start, end.max(start))
    }

    /// Where the start or the end of a range at `offset` lies.
    fn moved_offset(&self, offset: TextSize, is_end: bool) -> TextSize {
        // The edits before the offset. Those that insert at the end of a range
        // come after it.
        let before = self.edits.partition_point(|edit| {
            #[cfg(feature = "test-utils")]
            edit_reads::step();
            let inserted_after = is_end && edit.range.is_empty() && edit.range.end() == offset;
            edit.range.end() <= offset && !inserted_after
        });
        if let Some(edit) = self.edits.get(before)
            && edit.range.start() < offset
        {
            // Inside replaced text: the replacement holds the position.
            let written = self.written()[before];
            return if is_end {
                written.end()
            } else {
                written.start()
            };
        }
        match before.checked_sub(1) {
            Some(last) => self.written()[last].end() + (offset - self.edits[last].range.end()),
            None => offset,
        }
    }

    /// The first edit that replaces the text `range` of the original stands in.
    fn replacing(&self, range: TextRange) -> Option<usize> {
        let first = self.replacing.partition_point(|&i| {
            #[cfg(feature = "test-utils")]
            edit_reads::step();
            self.edits[i].range.end() < range.end()
        });
        self.replacing
            .get(first)
            .copied()
            .filter(|&i| self.edits[i].range.contains_range(range))
    }

    /// The edits whose new text has `range`. Only an empty range at a
    /// boundary has several.
    fn writing(&self, range: TextRange) -> Range<usize> {
        let first = self.written().partition_point(|written| {
            #[cfg(feature = "test-utils")]
            edit_reads::step();
            written.end() < range.end()
        });
        let end = self.written().partition_point(|written| {
            #[cfg(feature = "test-utils")]
            edit_reads::step();
            written.start() <= range.start()
        });
        first..end.max(first)
    }
}

/// What two findings share when they can be the same one: file, code and
/// arguments.
type Key<'a> = (usize, &'static str, &'a [SmolStr]);

/// The whole lines a finding covers, and the column it starts at.
type Lines<'a> = Option<(&'a str, usize)>;

/// The findings of the original text that no later one has taken, by where
/// they stand once a change is applied.
#[derive(Default)]
struct Originals<'a> {
    /// Those outside replaced text, by their range.
    at: FxHashMap<(Key<'a>, TextRange), Vec<usize>>,
    /// Those in what an edit wrote, by their lines and the index of the edit.
    within: FxHashMap<(Key<'a>, Lines<'a>), BTreeMap<usize, Vec<usize>>>,
}

impl<'a> Originals<'a> {
    /// Takes the first finding that the later one at `range`, whose lines are
    /// `lines` and which stands in what `edits` wrote, can be.
    fn take(
        &mut self,
        key: Key<'a>,
        range: TextRange,
        lines: Lines<'a>,
        edits: Range<usize>,
    ) -> Option<usize> {
        if let Some(index) = self.at.get_mut(&(key, range)).and_then(Vec::pop) {
            return Some(index);
        }
        let within = self.within.get_mut(&(key, lines))?;
        let (&edit, indices) = within.range_mut(edits).next()?;
        let index = indices.pop();
        if indices.is_empty() {
            within.remove(&edit);
        }
        index
    }
}

/// The lines to compare for a finding in replaced text: a function of the text
/// and the finding's range in it.
type LineOf = for<'a> fn(&'a str, TextRange) -> Lines<'a>;

/// Which findings of `before` have a later one, and which of `after` an
/// original one, each accounting for at most one other.
fn matched(
    changes: &[Change<'_>],
    before: &[Finding],
    after: &[Finding],
    line_of: LineOf,
) -> (Vec<bool>, Vec<bool>) {
    let edits: Vec<Edits<'_>> = changes.iter().map(|c| Edits::new(c.edits)).collect();
    let mut originals = Originals::default();
    // The first finding is the last of its list, where it is taken first.
    for (index, old) in before.iter().enumerate().rev() {
        let Some(file_edits) = edits.get(old.file) else {
            continue;
        };
        let key = (old.file, old.code, old.args.as_slice());
        let indices = match file_edits.replacing(old.range) {
            Some(edit) => originals
                .within
                .entry((key, line_of(changes[old.file].before, old.range)))
                .or_default()
                .entry(edit)
                .or_default(),
            None => originals
                .at
                .entry((key, file_edits.moved(old.range)))
                .or_default(),
        };
        indices.push(index);
    }
    let mut survived = vec![false; before.len()];
    let known = after
        .iter()
        .map(|new| {
            let Some(file_edits) = edits.get(new.file) else {
                return false;
            };
            let key = (new.file, new.code, new.args.as_slice());
            let inside = file_edits.writing(new.range);
            let lines = if inside.is_empty() {
                None
            } else {
                line_of(changes[new.file].after, new.range)
            };
            let original = originals.take(key, new.range, lines, inside);
            if let Some(index) = original {
                survived[index] = true;
            }
            original.is_some()
        })
        .collect();
    (survived, known)
}

/// The findings of `after` that are none of `before`. Each original finding
/// accounts for at most one later one of its file, code and arguments:
///
/// - outside replaced text, the one at the range the edits move it to;
/// - inside replaced text, one in what the same edit wrote, on the same
///   lines at the same column, as a reordered import line keeps its error.
pub fn introduced(changes: &[Change<'_>], before: &[Finding], after: &[Finding]) -> Vec<Finding> {
    let (_, known) = matched(changes, before, after, lines);
    after
        .iter()
        .zip(known)
        .filter(|(_, known)| !known)
        .map(|(new, _)| new.clone())
        .collect()
}

/// Count how many findings in `before` were resolved by `changes` (do not
/// correspond to any surviving finding in `after`).
///
/// Outside replaced text, a finding survives at its moved range. Inside
/// replaced text, a finding with the same `(file, code, args)` that still
/// appears inside what that edit wrote (such as a deferred inner overlapping
/// diagnostic on the same line as an outer rewrite) also counts as surviving
/// so it is not double-counted when a later pass resolves it.
pub fn resolved_count(changes: &[Change<'_>], before: &[Finding], after: &[Finding]) -> usize {
    surviving_findings(changes, before, after)
        .into_iter()
        .filter(|survived| !survived)
        .count()
}

/// Which original findings survive the edits, without comparing their line text.
/// Each later finding can account for only one original finding.
pub fn surviving_findings(
    changes: &[Change<'_>],
    before: &[Finding],
    after: &[Finding],
) -> Vec<bool> {
    matched(changes, before, after, |_, _| None).0
}

/// The whole lines `range` covers, and the column it starts at.
fn lines(text: &str, range: TextRange) -> Option<(&str, usize)> {
    let (start, end) = (usize::from(range.start()), usize::from(range.end()));
    let from = text.get(..start)?.rfind('\n').map_or(0, |at| at + 1);
    let to = text
        .get(end..)?
        .find('\n')
        .map_or(text.len(), |at| end + at);
    Some((text.get(from..to)?, start - from))
}
