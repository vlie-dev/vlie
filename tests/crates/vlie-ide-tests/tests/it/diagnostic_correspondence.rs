// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_ide_edit::diagnostic_correspondence::{Change, Edits, Finding, edit_reads, introduced, resolved_count, surviving_findings};
use vlie_ide_edit::transaction::{TextEdit, apply};

/// Whether `diagnostic` stands at the edited position `at`. A diagnostic that
/// only touches it belongs to the neighboring text, such as the next unused
/// import after a removed one.
pub(super) fn stands_at(diagnostic: TextRange, at: TextRange) -> bool {
    if diagnostic.is_empty() {
        at.contains_inclusive(diagnostic.start())
    } else if at.is_empty() {
        diagnostic.start() < at.start() && at.start() < diagnostic.end()
    } else {
        diagnostic.start() < at.end() && at.start() < diagnostic.end()
    }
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
        edit_reads::reset();
        introduced(std::slice::from_ref(&change), &before, &after);
        resolved_count(&[change], &before, &after);
        let steps = edit_reads::count();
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
        let survived = surviving_findings(&[change], &before, &after);
        assert_eq!(survived, scanned(&edits, &before, &after), "{edits:?}");
    }
}
