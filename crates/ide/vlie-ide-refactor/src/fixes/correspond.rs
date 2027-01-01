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

/// One diagnostic of one file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Finding {
    pub(super) file: usize,
    pub(super) code: &'static str,
    pub(super) args: Vec<SmolStr>,
    pub(super) range: TextRange,
}

/// One file's text before and after an edit, and the edits between them,
/// sorted and non-overlapping. A file no edit touches has none.
pub(super) struct Change<'a> {
    pub(super) before: &'a str,
    pub(super) after: &'a str,
    pub(super) edits: &'a [TextEdit],
}

/// The edits of one file by their places in both texts, each found without
/// reading the others.
pub(super) struct Edits<'a> {
    edits: &'a [TextEdit],
    /// The indices of the edits that replace text.
    replacing: Vec<usize>,
    /// The range of the new text each edit wrote.
    written: Vec<TextRange>,
}

impl<'a> Edits<'a> {
    /// `edits` are sorted and don't overlap.
    pub(super) fn new(edits: &'a [TextEdit]) -> Self {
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
    #[cfg(test)]
    pub(super) fn written(&self) -> &[TextRange] {
        &self.written
    }

    /// Where `range` of the original text lies once the edits are applied.
    /// Text inserted at either end stays outside a range that has a length.
    pub(super) fn moved(&self, range: TextRange) -> TextRange {
        let start = self.moved_offset(range.start(), false);
        let end = self.moved_offset(range.end(), true);
        TextRange::new(start, end.max(start))
    }

    /// Where the start or the end of a range at `offset` lies.
    fn moved_offset(&self, offset: TextSize, is_end: bool) -> TextSize {
        // The edits before the offset. Those that insert at the end of a range
        // come after it.
        let before = self.edits.partition_point(|edit| {
            #[cfg(test)]
            tests::step();
            let inserted_after = is_end && edit.range.is_empty() && edit.range.end() == offset;
            edit.range.end() <= offset && !inserted_after
        });
        if let Some(edit) = self.edits.get(before)
            && edit.range.start() < offset
        {
            // Inside replaced text: the replacement holds the position.
            let written = self.written[before];
            return if is_end {
                written.end()
            } else {
                written.start()
            };
        }
        match before.checked_sub(1) {
            Some(last) => self.written[last].end() + (offset - self.edits[last].range.end()),
            None => offset,
        }
    }

    /// The first edit that replaces the text `range` of the original stands in.
    fn replacing(&self, range: TextRange) -> Option<usize> {
        let first = self.replacing.partition_point(|&i| {
            #[cfg(test)]
            tests::step();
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
        let first = self.written.partition_point(|written| {
            #[cfg(test)]
            tests::step();
            written.end() < range.end()
        });
        let end = self.written.partition_point(|written| {
            #[cfg(test)]
            tests::step();
            written.start() <= range.start()
        });
        first..end.max(first)
    }
}

/// Whether `diagnostic` stands at the edited position `at`. A diagnostic that
/// only touches it belongs to the neighboring text, such as the next unused
/// import after a removed one.
#[cfg(test)]
pub(super) fn stands_at(diagnostic: TextRange, at: TextRange) -> bool {
    if diagnostic.is_empty() {
        at.contains_inclusive(diagnostic.start())
    } else if at.is_empty() {
        diagnostic.start() < at.start() && at.start() < diagnostic.end()
    } else {
        diagnostic.start() < at.end() && at.start() < diagnostic.end()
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
        let key = (old.file, old.code, old.args.as_slice());
        let edits = &edits[old.file];
        let indices = match edits.replacing(old.range) {
            Some(edit) => originals
                .within
                .entry((key, line_of(changes[old.file].before, old.range)))
                .or_default()
                .entry(edit)
                .or_default(),
            None => originals
                .at
                .entry((key, edits.moved(old.range)))
                .or_default(),
        };
        indices.push(index);
    }
    let mut survived = vec![false; before.len()];
    let known = after
        .iter()
        .map(|new| {
            let key = (new.file, new.code, new.args.as_slice());
            let inside = edits[new.file].writing(new.range);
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
pub(super) fn introduced(
    changes: &[Change<'_>],
    before: &[Finding],
    after: &[Finding],
) -> Vec<Finding> {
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
pub(super) fn resolved_count(
    changes: &[Change<'_>],
    before: &[Finding],
    after: &[Finding],
) -> usize {
    let (survived, _) = matched(changes, before, after, |_, _| None);
    survived.into_iter().filter(|survived| !survived).count()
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::transaction::apply;

    thread_local! {
        static STEPS: Cell<usize> = const { Cell::new(0) };
    }

    /// Counts one edit read.
    pub(super) fn step() {
        STEPS.set(STEPS.get() + 1);
    }

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(start.into(), end.into())
    }

    fn edit(start: u32, end: u32, text: &str) -> TextEdit {
        TextEdit {
            range: range(start, end),
            new_text: text.into(),
        }
    }

    fn finding(start: u32, end: u32) -> Finding {
        Finding {
            file: 0,
            code: "E",
            args: vec!["x".into()],
            range: range(start, end),
        }
    }

    /// The findings of `after` new to `before`, once `edits` change `text`.
    fn new_to(
        text: &str,
        edits: &[TextEdit],
        before: &[Finding],
        after: &[Finding],
    ) -> Vec<Finding> {
        let changed = apply(text, edits);
        let change = Change {
            before: text,
            after: &changed,
            edits,
        };
        introduced(&[change], before, after)
    }

    #[test]
    fn a_range_moves_with_the_edits_around_and_inside_it() {
        // Offsets in "0123456789": one replacement grows by two, one
        // deletion shrinks by two.
        let edits = [edit(1, 2, "abc"), edit(6, 8, "")];
        for (from, to) in [
            ((0, 1), (0, 1)),
            ((3, 5), (5, 7)),
            ((8, 10), (8, 10)),
            ((0, 10), (0, 10)),
            // Inside the replaced and the deleted text.
            ((6, 8), (8, 8)),
            ((7, 9), (8, 9)),
        ] {
            assert_eq!(
                Edits::new(&edits).moved(range(from.0, from.1)),
                range(to.0, to.1),
                "{from:?}"
            );
        }
        let insertion = [edit(4, 4, "++")];
        for (from, to) in [((2, 4), (2, 4)), ((4, 6), (6, 8)), ((4, 4), (6, 6))] {
            assert_eq!(
                Edits::new(&insertion).moved(range(from.0, from.1)),
                range(to.0, to.1),
                "{from:?}"
            );
        }
    }

    #[test]
    fn written_ranges_count_the_earlier_edits() {
        let edits = [edit(1, 2, "abc"), edit(4, 4, "d"), edit(6, 8, "")];
        assert_eq!(
            Edits::new(&edits).written(),
            [range(1, 4), range(6, 7), range(9, 9)]
        );
    }

    #[test]
    fn a_neighbor_does_not_stand_at_the_edited_position() {
        for (diagnostic, at, stands) in [
            ((2, 4), (3, 5), true),
            ((2, 4), (4, 6), false),
            ((4, 6), (2, 4), false),
            // A deletion point: inside, and at either edge.
            ((2, 6), (4, 4), true),
            ((4, 6), (4, 4), false),
            ((2, 4), (4, 4), false),
            // An empty diagnostic.
            ((4, 4), (4, 4), true),
            ((4, 4), (2, 4), true),
            ((5, 5), (2, 4), false),
        ] {
            assert_eq!(
                stands_at(range(diagnostic.0, diagnostic.1), range(at.0, at.1)),
                stands,
                "{diagnostic:?} at {at:?}"
            );
        }
    }

    #[test]
    fn a_shifted_finding_is_not_new() {
        // "x" moves from 4 to 6.
        let found = new_to(
            "a = x;",
            &[edit(0, 1, "abc")],
            &[finding(4, 5)],
            &[finding(6, 7)],
        );
        assert_eq!(found, []);
    }

    #[test]
    fn exchanged_sites_are_new_across_edits_and_within_one() {
        // "f(x)\ng(0)\n" becomes "f(0)\ng(x)\n".
        for edits in [
            vec![edit(2, 3, "0"), edit(7, 8, "x")],
            vec![edit(0, 10, "f(0)\ng(x)\n")],
        ] {
            let found = new_to("f(x)\ng(0)\n", &edits, &[finding(2, 3)], &[finding(7, 8)]);
            assert_eq!(found, [finding(7, 8)], "{edits:?}");
        }
    }

    #[test]
    fn a_reordered_line_keeps_its_finding() {
        let found = new_to(
            "x;\ny;\n",
            &[edit(0, 6, "y;\nx;\n")],
            &[finding(0, 1)],
            &[finding(3, 4)],
        );
        assert_eq!(found, []);
    }

    #[test]
    fn one_original_accounts_for_one_occurrence() {
        let found = new_to(
            "x\nx\n",
            &[edit(0, 4, "x\nx\n")],
            &[finding(0, 1)],
            &[finding(0, 1), finding(2, 3)],
        );
        assert_eq!(found, [finding(2, 3)]);
    }

    #[test]
    fn a_finding_that_stays_in_rewritten_text_is_not_resolved() {
        // Two findings in the replaced "x + x", of which one is left on
        // another line and column.
        let (text, edits) = ("x + x;", [edit(0, 5, "f(\n  x)")]);
        let changed = apply(text, &edits);
        let change = Change {
            before: text,
            after: &changed,
            edits: &edits,
        };
        let before = [finding(0, 1), finding(4, 5)];
        for (after, resolved) in [(vec![finding(5, 6)], 1), (Vec::new(), 2)] {
            let count = resolved_count(std::slice::from_ref(&change), &before, &after);
            assert_eq!(count, resolved, "{after:?}");
        }
    }

    #[test]
    fn another_file_code_or_argument_is_new() {
        let text = "x";
        let unchanged = [
            Change {
                before: text,
                after: text,
                edits: &[],
            },
            Change {
                before: text,
                after: text,
                edits: &[],
            },
        ];
        let old = finding(0, 1);
        let others = [
            Finding {
                file: 1,
                ..old.clone()
            },
            Finding {
                code: "F",
                ..old.clone()
            },
            Finding {
                args: Vec::new(),
                ..finding(0, 1)
            },
        ];
        assert_eq!(introduced(&unchanged, &[old], &others), others);
    }

    /// `n` sites `x;`, each with a finding and an edit that `rewrite` makes.
    fn many(n: u32, rewrite: impl Fn(u32) -> TextEdit) -> (String, Vec<TextEdit>, Vec<Finding>) {
        let edits = (0..n).map(|site| rewrite(2 * site)).collect();
        let findings = (0..n).map(|site| finding(2 * site, 2 * site + 1));
        ("x;".repeat(n as usize), edits, findings.collect())
    }

    /// Matching findings reads a number of edits near the number of findings
    /// and not its product with the number of edits.
    #[test]
    fn matching_findings_reads_each_edit_a_bounded_number_of_times() {
        let n = 1_000;
        for rewrite in [
            // Replaced sites, insertions before them, and deletions that
            // leave every site at one place.
            |at| edit(at, at + 1, "yy"),
            |at| edit(at, at, "+"),
            |at| edit(at, at + 2, ""),
        ] {
            let (text, edits, before) = many(n, rewrite);
            let changed = apply(&text, &edits);
            let change = Change {
                before: &text,
                after: &changed,
                edits: &edits,
            };
            let deleted = changed.is_empty();
            let after: Vec<Finding> = (0..n)
                .map(|site| {
                    let at = if deleted { 0 } else { 3 * site };
                    finding(at, at + u32::from(!deleted))
                })
                .collect();
            STEPS.set(0);
            introduced(std::slice::from_ref(&change), &before, &after);
            resolved_count(&[change], &before, &after);
            let steps = STEPS.get();
            assert!(steps < 200 * n as usize, "{steps} edits read for {edits:?}");
        }
    }

    /// [`matched`] for one changed file, by reading every edit for every
    /// finding and comparing no lines.
    fn scanned(edits: &[TextEdit], before: &[Finding], after: &[Finding]) -> Vec<bool> {
        let grown =
            |edit: &TextEdit| edit.new_text.len() as i64 - i64::from(u32::from(edit.range.len()));
        let shift = |edits: &[TextEdit]| edits.iter().map(grown).sum::<i64>();
        let at = |offset: TextSize, shift: i64| (i64::from(u32::from(offset)) + shift) as u32;
        let wrote = |index: usize| {
            let start = at(edits[index].range.start(), shift(&edits[..index]));
            range(start, start + edits[index].new_text.len() as u32)
        };
        let moved = |old: TextRange| {
            let passed = |edit: &TextEdit, offset: TextSize, is_end: bool| {
                edit.range.end() <= offset && !(is_end && edit.range == TextRange::empty(offset))
            };
            let offset = |offset: TextSize, is_end: bool| {
                let before = edits
                    .iter()
                    .take_while(|edit| passed(edit, offset, is_end))
                    .count();
                match edits.get(before) {
                    Some(edit) if edit.range.start() < offset && is_end => wrote(before).end(),
                    Some(edit) if edit.range.start() < offset => wrote(before).start(),
                    _ => at(offset, shift(&edits[..before])).into(),
                }
            };
            let start = offset(old.start(), false);
            TextRange::new(start, offset(old.end(), true).max(start))
        };
        let place = |old: TextRange| {
            let replaced = edits
                .iter()
                .position(|edit| !edit.range.is_empty() && edit.range.contains_range(old));
            replaced.ok_or_else(|| moved(old))
        };
        let mut left: Vec<_> = before.iter().map(|old| Some(place(old.range))).collect();
        for new in after {
            let mut places = std::iter::once(Err(new.range)).chain(
                (0..edits.len())
                    .filter(|&i| wrote(i).contains_range(new.range))
                    .map(Ok),
            );
            let taken = places.find_map(|place| left.iter().position(|old| *old == Some(place)));
            if let Some(index) = taken {
                left[index] = None;
            }
        }
        left.into_iter().map(|old| old.is_none()).collect()
    }

    /// Edits that touch each other or a finding, and empty findings between
    /// them, match as reading every edit for every finding does.
    #[test]
    fn touching_edits_and_empty_findings_match_as_in_a_full_scan() {
        let text = "abcdefgh";
        let all = |len: usize| -> Vec<Finding> {
            let len = len as u32;
            (0..=len)
                .flat_map(|start| (start..=len).map(move |end| finding(start, end)))
                .collect()
        };
        for edits in [
            vec![],
            vec![edit(0, 2, ""), edit(2, 4, ""), edit(4, 5, "X")],
            vec![edit(2, 2, "+"), edit(2, 4, "yyy"), edit(4, 4, "-")],
            vec![edit(1, 3, "x"), edit(3, 3, "+"), edit(5, 8, "")],
            vec![edit(0, 0, "++"), edit(0, 1, ""), edit(7, 8, "zz")],
        ] {
            let changed = apply(text, &edits);
            let change = Change {
                before: text,
                after: &changed,
                edits: &edits,
            };
            let (before, after) = (all(text.len()), all(changed.len()));
            let (survived, _) = matched(&[change], &before, &after, |_, _| None);
            assert_eq!(survived, scanned(&edits, &before, &after), "{edits:?}");
        }
    }
}
