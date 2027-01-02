// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case and multi-file unit tests for `vlie_ide_edit::diagnostic_correspondence`.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_ide_edit::diagnostic_correspondence::{
    Change, Edits, Finding, introduced, resolved_count, surviving_findings,
};
use vlie_ide_edit::transaction::{TextEdit, apply};

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

fn edit(start: u32, end: u32, text: &str) -> TextEdit {
    TextEdit {
        range: range(start, end),
        new_text: text.into(),
    }
}

fn finding(file: usize, code: &'static str, args: &[&str], start: u32, end: u32) -> Finding {
    Finding {
        file,
        code,
        args: args.iter().map(SmolStr::new).collect(),
        range: range(start, end),
    }
}

#[test]
fn multi_file_changes_track_each_file_independently() {
    let text0 = "int a = x;\n";
    let edits0 = [edit(0, 3, "long")];
    let after0 = apply(text0, &edits0); // "long a = x;\n" -> x shifted +1 (8..9 -> 9..10)

    let text1 = "int b = y;\n";
    let edits1: [TextEdit; 0] = [];
    let after1 = text1.to_owned();

    let text2 = "int c = z;\n";
    let edits2 = [edit(8, 9, "w")];
    let after2 = apply(text2, &edits2); // "int c = w;\n"

    let changes = [
        Change {
            before: text0,
            after: &after0,
            edits: &edits0,
        },
        Change {
            before: text1,
            after: &after1,
            edits: &edits1,
        },
        Change {
            before: text2,
            after: &after2,
            edits: &edits2,
        },
    ];

    let before = [
        finding(0, "E1", &["x"], 8, 9),
        finding(1, "E1", &["y"], 8, 9),
        finding(2, "E1", &["z"], 8, 9),
    ];
    let after = [
        finding(0, "E1", &["x"], 9, 10), // survives shifted
        finding(1, "E1", &["y"], 8, 9),  // survives untouched
        finding(2, "E1", &["w"], 8, 9),  // new finding in file 2
    ];

    assert_eq!(
        introduced(&changes, &before, &after),
        vec![after[2].clone()]
    );
    assert_eq!(
        surviving_findings(&changes, &before, &after),
        vec![true, true, false]
    );
    assert_eq!(resolved_count(&changes, &before, &after), 1);
}

#[test]
fn out_of_bounds_finding_file_index_does_not_panic() {
    let text = "class A {}\n";
    let changes = [Change {
        before: text,
        after: text,
        edits: &[],
    }];

    // Out-of-bounds file index in before only.
    let oob_before = [finding(5, "E1", &[], 0, 5)];
    assert_eq!(
        introduced(&changes, &oob_before, &[]),
        Vec::<Finding>::new()
    );
    assert_eq!(surviving_findings(&changes, &oob_before, &[]), vec![false]);
    assert_eq!(resolved_count(&changes, &oob_before, &[]), 1);

    // Out-of-bounds file index in after only.
    let oob_after = [finding(9, "E1", &[], 0, 5)];
    assert_eq!(introduced(&changes, &[], &oob_after), oob_after.to_vec());
    assert_eq!(resolved_count(&changes, &[], &oob_after), 0);

    // Out-of-bounds file index in both before and after.
    let both_oob = [finding(3, "E2", &["a"], 1, 2)];
    assert_eq!(
        introduced(&changes, &both_oob, &both_oob),
        both_oob.to_vec()
    );
    assert_eq!(
        surviving_findings(&changes, &both_oob, &both_oob),
        vec![false]
    );
    assert_eq!(resolved_count(&changes, &both_oob, &both_oob), 1);

    // Empty changes slice with non-empty findings.
    assert_eq!(introduced(&[], &both_oob, &both_oob), both_oob.to_vec());
    assert_eq!(resolved_count(&[], &both_oob, &both_oob), 1);
}

#[test]
fn edits_moved_handles_empty_edits_and_identity_ranges() {
    let empty: [TextEdit; 0] = [];
    let edits = Edits::new(&empty);
    assert!(edits.written().is_empty());
    for (s, e) in [(0, 0), (0, 5), (3, 3), (10, 25)] {
        assert_eq!(edits.moved(range(s, e)), range(s, e));
    }
}

#[test]
fn edits_moved_handles_empty_ranges_inside_and_at_boundaries_of_replaced_text() {
    // Replace 2..6 (len 4) with "ab" (len 2).
    let list = [edit(2, 6, "ab")];
    let edits = Edits::new(&list);
    assert_eq!(edits.written(), &[range(2, 4)]);

    // Empty range strictly inside replaced text maps to the replacement span.
    assert_eq!(edits.moved(range(4, 4)), range(2, 4));
    assert_eq!(edits.moved(range(3, 3)), range(2, 4));
    assert_eq!(edits.moved(range(5, 5)), range(2, 4));

    // Empty range at start stays at start; at end moves to written end.
    assert_eq!(edits.moved(range(2, 2)), range(2, 2));
    assert_eq!(edits.moved(range(6, 6)), range(4, 4));

    // Deletion 2..6 -> "" collapses interior empty range to 2..2.
    let del_list = [edit(2, 6, "")];
    let del_edits = Edits::new(&del_list);
    assert_eq!(del_edits.written(), &[range(2, 2)]);
    assert_eq!(del_edits.moved(range(4, 4)), range(2, 2));
    assert_eq!(del_edits.moved(range(6, 6)), range(2, 2));
}

#[test]
fn edits_moved_handles_partial_overlaps_and_multi_edit_spans() {
    // Replace 2..6 with "ab" (written 2..4), replace 8..10 with "wxyz" (written 6..10).
    let list = [edit(2, 6, "ab"), edit(8, 10, "wxyz")];
    let edits = Edits::new(&list);
    assert_eq!(edits.written(), &[range(2, 4), range(6, 10)]);

    // Starts before first edit, ends inside first edit.
    assert_eq!(edits.moved(range(0, 4)), range(0, 4));
    // Starts inside first edit, ends after first edit.
    assert_eq!(edits.moved(range(4, 7)), range(2, 5));
    // Starts inside first edit, ends inside second edit.
    assert_eq!(edits.moved(range(4, 9)), range(2, 10));
    // Encloses both edits.
    assert_eq!(edits.moved(range(1, 12)), range(1, 12));
    // Between the two edits.
    assert_eq!(edits.moved(range(6, 8)), range(4, 6));
    // After both edits.
    assert_eq!(edits.moved(range(10, 15)), range(10, 15));
}

#[test]
fn edits_moved_keeps_boundary_insertions_outside_non_empty_ranges() {
    // Insertion at 4 and insertion at 6.
    let at_start = [edit(4, 4, "++")];
    let at_end = [edit(6, 6, "--")];
    let inside = [edit(5, 5, "**")];
    let both_ends = [edit(4, 4, "++"), edit(6, 6, "--")];

    assert_eq!(Edits::new(&at_start).moved(range(4, 6)), range(6, 8));
    assert_eq!(Edits::new(&at_end).moved(range(4, 6)), range(4, 6));
    assert_eq!(Edits::new(&inside).moved(range(4, 6)), range(4, 8));
    assert_eq!(Edits::new(&both_ends).moved(range(4, 6)), range(6, 8));

    // Empty range at insertion point moves past the insertion.
    assert_eq!(Edits::new(&at_start).moved(range(4, 4)), range(6, 6));
    assert_eq!(Edits::new(&at_end).moved(range(6, 6)), range(8, 8));
}

#[test]
fn resolved_count_and_introduced_handle_duplicate_identical_findings_one_to_one() {
    let text = "int x;\n";
    let changes = [Change {
        before: text,
        after: text,
        edits: &[],
    }];
    let dup = finding(0, "DUP", &["a"], 4, 5);

    // 2 identical before, 1 after -> 1 survives, 1 resolved, 0 introduced.
    let before_two = [dup.clone(), dup.clone()];
    let after_one = [dup.clone()];
    assert_eq!(resolved_count(&changes, &before_two, &after_one), 1);
    assert_eq!(
        introduced(&changes, &before_two, &after_one),
        Vec::<Finding>::new()
    );
    let survived = surviving_findings(&changes, &before_two, &after_one);
    assert_eq!(survived.iter().filter(|&&s| s).count(), 1);

    // 1 before, 2 identical after -> 1 survives, 0 resolved, 1 introduced.
    let before_one = [dup.clone()];
    let after_two = [dup.clone(), dup.clone()];
    assert_eq!(resolved_count(&changes, &before_one, &after_two), 0);
    assert_eq!(introduced(&changes, &before_one, &after_two), vec![dup]);
    assert_eq!(
        surviving_findings(&changes, &before_one, &after_two),
        vec![true]
    );
}

#[test]
fn resolved_count_handles_partial_resolution_across_edited_and_unedited_regions() {
    let before_text = "int a = 1;\nint b = 2;\nint c = 3;\n";
    let edits = [edit(11, 21, "long b = 2L;")];
    let after_text = apply(before_text, &edits);
    let changes = [Change {
        before: before_text,
        after: &after_text,
        edits: &edits,
    }];

    // Finding on line 1 (before edit), line 2 (inside edit), line 3 (after edit).
    let f1 = finding(0, "W", &["a"], 4, 5);
    let f2 = finding(0, "W", &["b"], 15, 16);
    let f3 = finding(0, "W", &["c"], 26, 27);
    let before = [f1.clone(), f2, f3];

    // Only f1 and shifted f3 survive; f2 is resolved.
    let f3_shifted = finding(0, "W", &["c"], 28, 29);
    let after = [f1, f3_shifted];

    assert_eq!(
        surviving_findings(&changes, &before, &after),
        vec![true, false, true]
    );
    assert_eq!(resolved_count(&changes, &before, &after), 1);
    assert!(introduced(&changes, &before, &after).is_empty());
}

#[test]
fn multi_line_ranges_inside_replaced_text_compare_full_covered_lines_and_column() {
    let before_text = "alpha(\n  x,\n  y\n);\n";
    let edits = [edit(
        0,
        before_text.len() as u32,
        "beta();\nalpha(\n  x,\n  y\n);\n",
    )];
    let after_text = apply(before_text, &edits);
    let changes = [Change {
        before: before_text,
        after: &after_text,
        edits: &edits,
    }];

    // Multi-line range covering "x,\n  y" starts at col 2 in both before and after.
    let x_before = before_text.find('x').unwrap() as u32;
    let y_before = before_text.find('y').unwrap() as u32 + 1;
    let x_after = after_text.find('x').unwrap() as u32;
    let y_after = after_text.find('y').unwrap() as u32 + 1;

    let old = [finding(0, "ML", &[], x_before, y_before)];
    let new = [finding(0, "ML", &[], x_after, y_after)];
    assert!(introduced(&changes, &old, &new).is_empty());
    assert_eq!(resolved_count(&changes, &old, &new), 0);

    // If indentation changes (column shifts from 2 to 4), introduced treats it as new.
    let shifted_edits = [edit(
        0,
        before_text.len() as u32,
        "alpha(\n    x,\n    y\n);\n",
    )];
    let shifted_after = apply(before_text, &shifted_edits);
    let shifted_changes = [Change {
        before: before_text,
        after: &shifted_after,
        edits: &shifted_edits,
    }];
    let x_shift = shifted_after.find('x').unwrap() as u32;
    let y_shift = shifted_after.find('y').unwrap() as u32 + 1;
    let shifted_new = [finding(0, "ML", &[], x_shift, y_shift)];
    assert_eq!(
        introduced(&shifted_changes, &old, &shifted_new),
        shifted_new.to_vec()
    );
    // resolved_count ignores line text/column and still matches inside the same edit.
    assert_eq!(resolved_count(&shifted_changes, &old, &shifted_new), 0);
}

#[test]
fn bof_eof_and_crlf_ranges_are_matched_without_panicking() {
    // BOF and EOF ranges on CRLF text.
    let before_text = "foo\r\nbar\r\nbaz";
    let edits = [edit(0, before_text.len() as u32, "bar\r\nfoo\r\nbaz")];
    let after_text = apply(before_text, &edits);
    let changes = [Change {
        before: before_text,
        after: &after_text,
        edits: &edits,
    }];

    // "foo" at BOF (0..3) moved to line 2 (5..8) with same CRLF line "foo\r" and col 0.
    let before = [
        finding(0, "E", &["foo"], 0, 3),
        finding(0, "E", &["baz"], 10, 13),
    ];
    let after = [
        finding(0, "E", &["foo"], 5, 8),
        finding(0, "E", &["baz"], 10, 13),
    ];
    assert!(introduced(&changes, &before, &after).is_empty());
    assert_eq!(resolved_count(&changes, &before, &after), 0);

    // Empty ranges at BOF (0..0) and EOF (len..len).
    let len = before_text.len() as u32;
    let boundary_before = [
        finding(0, "BOF", &[], 0, 0),
        finding(0, "EOF", &[], len, len),
    ];
    let boundary_after = [
        finding(0, "BOF", &[], 0, 0),
        finding(0, "EOF", &[], len, len),
    ];
    assert_eq!(
        resolved_count(&changes, &boundary_before, &boundary_after),
        0
    );
}

#[test]
fn out_of_bounds_and_non_char_boundary_ranges_in_replaced_text_do_not_panic() {
    // "Ω" is 2 bytes (0..2), so offset 1 is NOT a UTF-8 char boundary.
    let before_text = "Ωabc";
    let edits = [edit(0, 5, "Ωxyz")];
    let after_text = "Ωxyz";
    let changes = [Change {
        before: before_text,
        after: after_text,
        edits: &edits,
    }];

    // Non-char-boundary range inside replaced text.
    let mid_utf8_before = [finding(0, "U", &[], 1, 2)];
    let mid_utf8_after = [finding(0, "U", &[], 1, 2)];
    // lines() returns None for both, so they match on Lines = None without panicking.
    assert!(introduced(&changes, &mid_utf8_before, &mid_utf8_after).is_empty());
    assert_eq!(
        resolved_count(&changes, &mid_utf8_before, &mid_utf8_after),
        0
    );

    // Out-of-bounds range beyond text length does not panic.
    let oob_before = [finding(0, "OOB", &[], 50, 60)];
    let oob_after = [finding(0, "OOB", &[], 50, 60)];
    let _ = introduced(&changes, &oob_before, &oob_after);
    let _ = resolved_count(&changes, &oob_before, &oob_after);
    let _ = surviving_findings(&changes, &oob_before, &oob_after);
}

#[test]
fn multiple_findings_in_different_edits_do_not_cross_match_in_introduced() {
    let before_text = "a();\nb();\n";
    let edits = [edit(0, 4, "c();"), edit(5, 9, "a();")];
    let after_text = apply(before_text, &edits);
    let changes = [Change {
        before: before_text,
        after: &after_text,
        edits: &edits,
    }];

    // Original finding was in edit 0 ("a();"), new finding is in edit 1 ("a();").
    // Because they belong to different edits, introduced must report it as new!
    let before = [finding(0, "CALL", &["a"], 0, 1)];
    let after = [finding(0, "CALL", &["a"], 5, 6)];
    assert_eq!(introduced(&changes, &before, &after), after.to_vec());
    assert_eq!(resolved_count(&changes, &before, &after), 1);
}
