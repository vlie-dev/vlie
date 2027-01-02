// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench_harness::soak::{COMPLETION_EVERY, EDITS, space_edit};
use vlie_bench_harness::{facts::schema::Pos, outcome::Outcome};
use vlie_bench_servers::servers::scenarios::stress::{
    offset,
    soak::{flat_memory_outcome, window_figure, window_of},
};

/// Applies one edit to `text`, as the server would.
fn apply(text: &str, (start, end, insert): (Pos, Pos, &str)) -> String {
    let mut text = text.to_string();
    let range = offset(&text, start)..offset(&text, end);
    text.replace_range(range, insert);
    text
}

#[test]
fn the_space_edits_return_the_text_to_its_original_every_second_edit() {
    let original = "class A {\r\n\r\n    void f() { a.size(); }\r\n}\r\n";
    for line in [1, 2] {
        let mut text = original.to_string();
        for n in 0..COMPLETION_EVERY {
            text = apply(&text, space_edit(n, line));
            assert_eq!(text == original, n % 2 == 1, "line {line}, edit {n}");
        }
    }
}

#[test]
fn edits_fall_in_ten_windows_of_five_hundred() {
    for (edit, window) in [(0, 0), (499, 0), (500, 1), (999, 1), (EDITS - 1, 9)] {
        assert_eq!(window_of(edit), window, "edit {edit}");
    }
    assert_eq!(window_figure(0), "window 1");
    assert_eq!(window_figure(9), "window 10");
}

/// REQ-4014: only the first and the last window are compared.
#[test]
fn memory_within_ten_percent_of_the_first_window_passes() {
    for (resident, verdict) in [
        (
            &[(0, 1_000), (5, 9_000), (9, 1_100)][..],
            Some(Outcome::Passed),
        ),
        (&[(0, 1_000), (9, 900)][..], Some(Outcome::Passed)),
        (&[(0, 1_000), (9, 1_101)][..], Some(Outcome::Failed)),
        (&[(0, 0), (9, 900)][..], Some(Outcome::Failed)),
        // A session that ended early read no last window, and one whose
        // first reading is missing has nothing to compare with.
        (&[(0, 1_000), (8, 1_000)][..], None),
        (&[(1, 1_000), (9, 1_000)][..], None),
        (&[][..], None),
    ] {
        assert_eq!(flat_memory_outcome(resident), verdict, "{resident:?}");
    }
}
