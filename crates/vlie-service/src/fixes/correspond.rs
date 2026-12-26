// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which findings of an edited file are findings the original had, told
//! apart by their places and not only by their counts.

use rowan::TextRange;
use smol_str::SmolStr;

use crate::transaction::TextEdit;

/// One diagnostic of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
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

/// Where `range` of the original text lies once `edits` are applied. Text
/// inserted at either end stays outside a range that has a length.
pub(super) fn moved(edits: &[TextEdit], range: TextRange) -> TextRange {
    let map = |offset: u32, is_end: bool| {
        let mut delta = 0i64;
        for edit in edits {
            let start = u32::from(edit.range.start());
            let end = u32::from(edit.range.end());
            let inserted_after = is_end && start == end && end == offset;
            if end <= offset && !inserted_after {
                delta += edit.new_text.len() as i64 - i64::from(end - start);
            } else if start < offset {
                // Inside replaced text: the replacement holds the position.
                let at = if is_end {
                    start as usize + edit.new_text.len()
                } else {
                    start as usize
                };
                return (at as i64 + delta) as u32;
            } else {
                break;
            }
        }
        (i64::from(offset) + delta) as u32
    };
    let start = map(range.start().into(), false);
    let end = map(range.end().into(), true);
    TextRange::new(start.into(), end.max(start).into())
}

/// The ranges of the new text the edits wrote.
pub(super) fn written(edits: &[TextEdit]) -> Vec<TextRange> {
    let mut delta = 0i64;
    edits
        .iter()
        .map(|edit| {
            let start = (i64::from(u32::from(edit.range.start())) + delta) as u32;
            let len = edit.new_text.len() as u32;
            delta += i64::from(len) - i64::from(u32::from(edit.range.len()));
            TextRange::at(start.into(), len.into())
        })
        .collect()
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
    let mut used = vec![false; before.len()];
    after
        .iter()
        .filter(|new| {
            let change = &changes[new.file];
            let same = before.iter().enumerate().find(|&(index, old)| {
                !used[index]
                    && old.file == new.file
                    && old.code == new.code
                    && old.args == new.args
                    && survives(change, old.range, new.range)
            });
            match same {
                Some((index, _)) => {
                    used[index] = true;
                    false
                }
                None => true,
            }
        })
        .cloned()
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
    let mut used_after = vec![false; after.len()];
    before
        .iter()
        .filter(|old| {
            let change = &changes[old.file];
            let matched = after.iter().enumerate().find(|&(index, new)| {
                !used_after[index]
                    && old.file == new.file
                    && old.code == new.code
                    && old.args == new.args
                    && survives_for_resolution(change, old.range, new.range)
            });
            match matched {
                Some((index, _)) => {
                    used_after[index] = true;
                    false
                }
                None => true,
            }
        })
        .count()
}

fn survives_for_resolution(change: &Change<'_>, old: TextRange, new: TextRange) -> bool {
    let replaced = change
        .edits
        .iter()
        .position(|edit| !edit.range.is_empty() && edit.range.contains_range(old));
    match replaced {
        Some(index) => written(change.edits)[index].contains_range(new),
        None => moved(change.edits, old) == new,
    }
}

/// Whether the text at `old` of the original is the text at `new`.
fn survives(change: &Change<'_>, old: TextRange, new: TextRange) -> bool {
    let replaced = change
        .edits
        .iter()
        .position(|edit| !edit.range.is_empty() && edit.range.contains_range(old));
    match replaced {
        Some(index) => {
            written(change.edits)[index].contains_range(new)
                && lines(change.before, old) == lines(change.after, new)
        }
        None => moved(change.edits, old) == new,
    }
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
    use super::*;
    use crate::transaction::apply;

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
                moved(&edits, range(from.0, from.1)),
                range(to.0, to.1),
                "{from:?}"
            );
        }
        let insertion = [edit(4, 4, "++")];
        for (from, to) in [((2, 4), (2, 4)), ((4, 6), (6, 8)), ((4, 4), (6, 6))] {
            assert_eq!(
                moved(&insertion, range(from.0, from.1)),
                range(to.0, to.1),
                "{from:?}"
            );
        }
    }

    #[test]
    fn written_ranges_count_the_earlier_edits() {
        let edits = [edit(1, 2, "abc"), edit(4, 4, "d"), edit(6, 8, "")];
        assert_eq!(written(&edits), [range(1, 4), range(6, 7), range(9, 9)]);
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
}
