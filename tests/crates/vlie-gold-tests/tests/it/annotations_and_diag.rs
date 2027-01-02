// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_gold::annotations::{
    Expectation, StatedEdit, check_fixture_expectations, parse_annotations, split_edits,
};
use vlie_gold::{FileText, GoldWriter, LineCol};

fn exp(code: &str, line: usize, column: Option<usize>) -> Expectation {
    Expectation {
        code: code.to_string(),
        line,
        column,
        condition: None,
    }
}

#[test]
fn a_caret_marks_its_column_on_the_line_above() {
    let source = "class A {\n  int x = \"a\";\n  //      ^^^ J08001 incompatible-initializer\n}\n";
    let found = parse_annotations(source).unwrap();
    assert_eq!(
        found,
        vec![Expectation {
            code: "J08001".into(),
            line: 2,
            column: Some(11),
            condition: Some("incompatible-initializer".into()),
        }]
    );
}

#[test]
fn stacked_carets_all_mark_the_same_code_line() {
    let source = "f(a, b);\n// ^ J08001\n//    ^ J08001\n";
    let found = parse_annotations(source).unwrap();
    assert_eq!(
        found,
        vec![exp("J08001", 1, Some(4)), exp("J08001", 1, Some(7))]
    );
}

#[test]
fn tilde_forms_mark_lines_above_below_and_the_same_line() {
    let source = "a();\n//~^ J08001\n//~v J06004\nb();\nc(); //~ J06005\n";
    let found = parse_annotations(source).unwrap();
    assert_eq!(
        found,
        vec![
            exp("J08001", 1, None),
            exp("J06004", 4, None),
            exp("J06005", 5, None),
        ]
    );
}

#[test]
fn malformed_annotations_are_rejected_with_their_line() {
    for (source, line) in [
        ("// ^ J99999\n", 1),
        ("a();\n// ^ J08001 Not-Lower\n", 2),
        ("a();\n// ^\n", 2),
        ("//~^ J08001\n", 1),
        ("  //~ J08001\n", 1),
    ] {
        let error = parse_annotations(source).unwrap_err();
        assert_eq!(error.line, line, "{source:?}: {error}");
    }
}

#[test]
fn matching_reports_both_directions() {
    let expected = [exp("J08001", 2, Some(11)), exp("J06004", 5, None)];
    let reported = [
        (
            "J08001".to_string(),
            LineCol {
                line: 2,
                column: 11,
            },
        ),
        ("J06005".to_string(), LineCol { line: 7, column: 1 }),
    ];
    let problem = check_fixture_expectations(false, false, &expected, &reported)
        .expect("both missing and unstated expectations must fail");
    assert!(problem.contains("J06004"), "{problem}");
    assert!(problem.contains("J06005@7:1"), "{problem}");
    assert!(!problem.contains("J08001"), "{problem}");
}

#[test]
fn a_line_only_expectation_matches_any_column() {
    let expected = [exp("J08001", 2, None)];
    let reported = [(
        "J08001".to_string(),
        LineCol {
            line: 2,
            column: 30,
        },
    )];
    assert!(check_fixture_expectations(false, false, &expected, &reported).is_none());
}

#[test]
fn split_edits_parses_unnamed_and_named_edits_and_rejects_malformed_markers() {
    let plain = "class A {}\n";
    assert_eq!(split_edits(plain).unwrap(), (plain, Vec::new()));

    let multi = "class A {}\n// ===== after edit =====\nclass A { int x; }\n// ===== after edit: B.java =====\nclass B {}\n";
    let (head, edits) = split_edits(multi).unwrap();
    assert_eq!(head, "class A {}\n");
    assert_eq!(
        edits,
        vec![
            StatedEdit {
                file: None,
                text: "class A { int x; }\n".into(),
            },
            StatedEdit {
                file: Some("B.java".into()),
                text: "class B {}\n".into(),
            },
        ]
    );

    let missing_close = "class A {}\n// ===== after edit\nclass B {}\n";
    assert!(
        split_edits(missing_close)
            .unwrap_err()
            .contains("malformed edit marker")
    );

    let no_colon = "class A {}\n// ===== after edit B.java =====\nclass B {}\n";
    assert!(
        split_edits(no_colon)
            .unwrap_err()
            .contains("malformed edit marker")
    );

    for empty_name in [
        "class A {}\n// ===== after edit: =====\nclass B {}\n",
        "class A {}\n// ===== after edit:    =====\nclass B {}\n",
    ] {
        assert!(
            split_edits(empty_name)
                .unwrap_err()
                .contains("edit marker names no file"),
            "{empty_name:?}"
        );
    }
}

#[test]
fn check_fixture_expectations_reports_all_unstated_diagnostics_for_compilation_only_fixtures() {
    assert!(check_fixture_expectations(false, true, &[], &[]).is_none());

    let reported = vec![
        ("J06007".to_string(), LineCol { line: 2, column: 5 }),
        ("J08001".to_string(), LineCol { line: 4, column: 9 }),
    ];
    let problem = check_fixture_expectations(false, true, &[], &reported)
        .expect("unstated diagnostics must fail compilation-only fixture");
    assert!(problem.contains("J06007@2:5"), "{problem}");
    assert!(problem.contains("J08001@4:9"), "{problem}");

    assert!(
        check_fixture_expectations(true, true, &[], &[])
            .expect("expect: none cannot combine with compilation")
            .contains("can't be combined")
    );
    assert!(
        check_fixture_expectations(true, false, &[exp("J08001", 1, None)], &[])
            .expect("expect: none cannot combine with annotations")
            .contains("can't be combined")
    );
    assert!(
        check_fixture_expectations(false, false, &[], &[])
            .expect("missing expectations must fail")
            .contains("states no expectation")
    );
}

#[test]
fn diag_line_col_clamps_past_end_and_mid_utf8_character_and_respects_first_line() {
    let text = FileText {
        content: "aé\nb😀c",
        first_line: 10,
    };
    assert_eq!(
        text.line_col(0),
        LineCol {
            line: 11,
            column: 1
        }
    );
    assert_eq!(text.line_col(0).to_string(), "11:1");
    // 'é' occupies bytes 1..3; byte 2 is inside 'é' and clamps back to byte 1 (column 2).
    assert_eq!(
        text.line_col(2),
        LineCol {
            line: 11,
            column: 2
        }
    );
    assert_eq!(
        text.line_col(3),
        LineCol {
            line: 11,
            column: 3
        }
    );
    // Second line starts at byte 4 ('b' = col 1, '😀' = bytes 5..9 = col 2, 'c' = byte 9 = col 3).
    assert_eq!(
        text.line_col(4),
        LineCol {
            line: 12,
            column: 1
        }
    );
    assert_eq!(
        text.line_col(6),
        LineCol {
            line: 12,
            column: 2
        }
    );
    assert_eq!(
        text.line_col(9),
        LineCol {
            line: 12,
            column: 3
        }
    );
    // Offset past end of embedded file clamps to end of file.
    assert_eq!(
        text.line_col(9999),
        LineCol {
            line: 12,
            column: 4
        }
    );
}

#[test]
fn caret_annotations_and_diagnostics_count_columns_identically_across_tabs_non_bmp_and_crlf() {
    let source = concat!(
        "class A {\r\n",
        "\tString s = \"😀\"; int x = 1;\r\n",
        "\t//                  ^ J08001\r\n",
        "//                   ^ J06004\r\n",
        "int y = 2;\r\n",
        "//  ^ J06005\r\n",
        "}\r\n",
    );
    let x_offset = source.find("x = 1").expect("x on line 2");
    let y_offset = source.find("y = 2").expect("y on line 5");

    let text = FileText {
        content: source,
        first_line: 0,
    };
    let writer = GoldWriter::new(source, "Columns.java", Language::Java);
    let diag_x = Diagnostic::new(
        DiagnosticKind::UnresolvedName,
        TextRange::new(
            TextSize::try_from(x_offset).unwrap(),
            TextSize::try_from(x_offset + 1).unwrap(),
        ),
    );
    let diag_y = Diagnostic::new(
        DiagnosticKind::UnresolvedName,
        TextRange::new(
            TextSize::try_from(y_offset).unwrap(),
            TextSize::try_from(y_offset + 1).unwrap(),
        ),
    );

    // On line 2, `\t` and `😀` each count as 1 Unicode scalar value, so `x` is
    // at column 22 (not byte column 25, UTF-16 column 23, or tab-expanded 29).
    let expected_x = LineCol {
        line: 2,
        column: 22,
    };
    let expected_y = LineCol { line: 5, column: 5 };
    assert_eq!(text.line_col(x_offset), expected_x);
    assert_eq!(writer.start_of(&diag_x), expected_x);
    assert_eq!(text.line_col(y_offset), expected_y);
    assert_eq!(writer.start_of(&diag_y), expected_y);

    let annotations = parse_annotations(source).unwrap();
    assert_eq!(
        annotations,
        vec![
            exp("J08001", expected_x.line, Some(expected_x.column)),
            exp("J06004", expected_x.line, Some(expected_x.column)),
            exp("J06005", expected_y.line, Some(expected_y.column)),
        ]
    );
    let reported = [
        ("J08001".to_owned(), writer.start_of(&diag_x)),
        ("J06004".to_owned(), writer.start_of(&diag_x)),
        ("J06005".to_owned(), writer.start_of(&diag_y)),
    ];
    assert!(check_fixture_expectations(false, false, &annotations, &reported).is_none());
}

#[test]
fn format_diagnostics_escapes_whitespace_and_renders_reported_at_and_related_locations() {
    let source = "// ===== file: A.java =====\nclass A {}\n// ===== file: B.java =====\nclass B {\t\r\nint x;\n}\n";
    let writer = GoldWriter::new(source, "Multi.java", Language::Java);
    let db = writer.test_db().db();
    let file_a = writer.source_file(0).file_id(db);

    let diag = Diagnostic::new(
        DiagnosticKind::UnresolvedName,
        TextRange::new(TextSize::from(0), TextSize::from(12)),
    )
    .with_reported_at(TextSize::from(6))
    .with_related(
        file_a,
        TextRange::new(TextSize::from(0), TextSize::from(5)),
        "in other file",
    )
    .with_related(
        FileId::new(9999),
        TextRange::new(TextSize::from(1), TextSize::from(4)),
        "in unknown file",
    );
    let gold = writer.format_diagnostics("Diagnostics", &[diag]);
    assert!(gold.contains("\\t\\r\\n"), "{gold}");
    assert!(gold.contains("reported  4:7"), "{gold}");
    assert!(
        gold.contains("related  2:1..2:6  \"in other file\""),
        "{gold}"
    );
    assert!(
        gold.contains("related  bytes 1..4  \"in unknown file\""),
        "{gold}"
    );
}
