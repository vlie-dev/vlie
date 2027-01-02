// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_suppression::suppression::suppressions;
use vlie_test_mocks::TestDb;

/// Java reads `\u000a` as a line end, so one line of the text can hold
/// two comments, and a range that ends on the line it starts on covers
/// nothing.
#[test]
fn a_checkstyle_range_can_start_and_end_on_one_line() {
    let source = "class Demo {\n// CHECKSTYLE:OFF \\u000a// CHECKSTYLE:ON\nint a;\n}";
    let (db, file) = TestDb::single_java(source);
    let entries = suppressions(db.db(), file);
    assert!(entries.iter().all(|s| s.scope.is_empty()), "{entries:?}");
}

/// Every comment form counts lines alike, by each of Java's terminators:
/// a `noinspection` comment covers the line after its own, and a marker
/// its own.
#[test]
fn a_comment_covers_its_line_after_any_terminator() {
    for end in ["\n", "\r\n", "\r"] {
        let source = format!(
            "class Demo {{{end}// noinspection unused{end}int a;{end}int b;{end}int c; // vlie:ignore{end}int d;{end}}}"
        );
        let (db, file) = TestDb::single_java(&source);
        let covered: Vec<&str> = suppressions(db.db(), file)
            .iter()
            .map(|s| &source[usize::from(s.scope.start())..usize::from(s.scope.end())])
            .collect();
        assert_eq!(covered, ["int a;", "int c; // vlie:ignore"], "{end:?}");
    }
}
