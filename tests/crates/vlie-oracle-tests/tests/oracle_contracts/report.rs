// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::BTreeMap;
    use vlie_fixtures::inferred_types::TypeRecord;
    use vlie_oracle::oracle::report::*;
    use vlie_oracle::oracle::{KeyMap, Level, parse::ToolDiagnostic};

    #[test]
    fn oracle_type_comparison_counts_equal_differing_and_unpaired_ranges() {
        use vlie_fixtures::inferred_types::{
            SemanticShape, SemanticType, TypeNullability, TypePosition, TypeRole, TypeSourceRange,
        };
        let record = |file: &str, column, name: &str| TypeRecord {
            range: TypeSourceRange {
                file: file.into(),
                start: TypePosition { line: 1, column },
                end: TypePosition {
                    line: 1,
                    column: column + 1,
                },
            },
            role: TypeRole::Expression,
            ty: SemanticType {
                shape: SemanticShape::Primitive { name: name.into() },
                nullability: TypeNullability::NotNull,
            },
        };
        let compiler = [
            record("A.java", 1, "int"),
            record("A.java", 2, "long"),
            record("A.java", 3, "int"),
        ];
        let vlie = [
            record("A.java", 1, "int"),
            record("A.java", 2, "int"),
            record("B.java", 1, "int"),
        ];
        let names = files(&["A.java", "B.java", "C.java"]);
        let report = compare_file_types(&names, compiler.into(), vlie.into());
        assert_eq!(
            (
                report[0].comparison.compared,
                report[0].comparison.equal,
                report[0].differing
            ),
            (3, 1, 2)
        );
        assert_eq!((report[1].comparison.compared, report[1].differing), (1, 1));
        assert_eq!(report[2].comparison.compared, 0);
        assert!(report[0].comparison.differences[1].vlie.is_empty());
        assert!(report[1].comparison.differences[0].compiler.is_empty());
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json[0]["differing"], 2);
        assert_eq!(json[0]["compiler_records"].as_array().unwrap().len(), 3);
        assert_eq!(json[0]["vlie_records"].as_array().unwrap().len(), 2);
    }

    fn error(file: &str, line: u32, key: &str) -> ToolDiagnostic {
        ToolDiagnostic::new(file.to_string(), line, 1, key.to_string(), Level::Error)
    }

    fn warning(file: &str, line: u32, key: &str) -> ToolDiagnostic {
        ToolDiagnostic::new(file.to_string(), line, 1, key.to_string(), Level::Warning)
    }

    fn key_map() -> KeyMap {
        KeyMap::from_entries(
            &[
                ("prob.found.req", &["J08001"]),
                ("already.defined", &["J05001"]),
                ("override.unchecked.thrown", &["J13006"]),
                ("redundant.cast", &["J46010"]),
                ("possible.this.escape", &["J24011"]),
                ("possible.this.escape.location", &["J24011"]),
            ],
            &[("UNRESOLVED_REFERENCE", &["K06004"])],
            &["J47001"],
        )
    }

    fn files(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// REQ-3771: a Vlie diagnostic's related location answers javac's
    /// diagnostic of another key the code claims there, as
    /// `possible.this.escape.location` follows `possible.this.escape`, and
    /// answers nothing where javac reports no such diagnostic.
    #[test]
    fn a_related_location_answers_javacs_location_line() {
        // javac counts a tab as up to eight columns, so the location's
        // column lies past Vlie's range on a tab-indented line.
        let mut location = warning("A.java", 7, "compiler.warn.possible.this.escape.location");
        location.column = 25;
        let compiler = [
            warning("A.java", 3, "compiler.warn.possible.this.escape"),
            location,
            warning("A.java", 9, "compiler.warn.possible.this.escape.location"),
        ];
        let mut escape = warning("A.java", 3, "J24011");
        escape.related = vec![vlie_oracle::oracle::parse::Related {
            file: "A.java".into(),
            start: (7, 1),
            end: (7, 10),
        }];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &[escape],
            &key_map(),
            BTreeMap::new(),
        );
        assert_eq!(report.summary.position_paired, 2);
        assert_eq!(report.summary.code_match, 2);
        assert_eq!(report.summary.position_compiler_only, 1);
        assert_eq!(report.lines[2].line, 9);
        assert_eq!(report.lines[2].position, "compiler_only");
    }

    #[test]
    fn a_line_only_the_compiler_reports_is_a_compiler_only_line() {
        let compiler = [
            error("A.java", 2, "compiler.err.prob.found.req"),
            error("A.java", 2, "compiler.err.cant.resolve.location.args"),
            error("A.java", 5, "compiler.err.cant.resolve.location.args"),
        ];
        let vlie = [error("A.java", 2, "J08001")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.summary.position_paired, 1);
        assert_eq!(report.summary.position_compiler_only, 1);
        assert_eq!(report.summary.code_match, 1);
        assert_eq!(report.summary.level_agree, 1);
        assert_eq!(report.lines[1].position, "compiler_only");
        assert_eq!(report.files[0].acceptance, "agree");
        assert_eq!(
            report
                .unmapped_keys
                .get("compiler.err.cant.resolve.location.args"),
            Some(&2)
        );
    }

    #[test]
    fn an_unmapped_key_is_never_counted_as_a_match_or_a_mismatch() {
        let compiler = [error(
            "A.java",
            3,
            "compiler.err.cant.resolve.location.args",
        )];
        let vlie = [error("A.java", 3, "J06005")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("unmapped"));
        assert_eq!(report.summary.code_match, 0);
        assert_eq!(report.summary.code_differ, 0);
    }

    #[test]
    fn a_key_outside_the_comparison_enters_no_figure() {
        let compiler = [error("A.java", 0, "compiler.warn.incubating.modules")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &[],
            &key_map(),
            BTreeMap::new(),
        );

        assert!(report.lines.is_empty());
        assert!(report.unmapped_keys.is_empty());
    }

    /// A key left out is named and counted, so the figures say what they
    /// don't cover.
    #[test]
    fn a_key_outside_the_comparison_is_counted() {
        let compiler = [error("A.java", 0, "compiler.warn.incubating.modules")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &[],
            &key_map(),
            BTreeMap::new(),
        );

        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(
            json["outside_comparison"],
            serde_json::json!({"compiler.warn.incubating.modules": 1})
        );
    }

    #[test]
    fn a_mapped_key_with_another_vlie_code_differs_and_lists_its_candidates() {
        let compiler = [error("A.java", 4, "compiler.err.already.defined")];
        let vlie = [error("A.java", 4, "J08001")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("differ"));
        assert_eq!(report.lines[0].candidates, vec!["J05001".to_string()]);
    }

    #[test]
    fn a_key_with_several_codes_matches_any_of_them_and_lists_them_all() {
        let map = KeyMap::from_entries(&[("prob.found.req", &["J20004", "J08001"])], &[], &[]);
        let mut compiler = error("A.java", 2, "compiler.err.prob.found.req");
        compiler.fragment = Some("compiler.misc.inconvertible.types".to_string());
        let vlie = [error("A.java", 2, "J20004")];
        let report = compare(
            &files(&["A.java"]),
            &[compiler],
            &vlie,
            &map,
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(
            report.lines[0].candidates,
            vec!["J08001".to_string(), "J20004".to_string()]
        );
        assert_eq!(
            report.lines[0].compiler[0].fragment.as_deref(),
            Some("compiler.misc.inconvertible.types")
        );
    }

    #[test]
    fn a_compiler_warning_paired_with_a_vlie_error_is_a_level_false_positive() {
        // javac on its `OverrideUncheckedThrown` example: the override is a
        // warning.
        let compiler = [warning(
            "A.java",
            7,
            "compiler.warn.override.unchecked.thrown",
        )];
        let vlie = [error("A.java", 7, "J13006")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(report.lines[0].level, Some(LevelVerdict::FalsePositive));
        assert_eq!(report.summary.level_false_positive, 1);
        assert_eq!(report.summary.level_agree, 0);
        // The compiler only warned, so it accepts the file Vlie rejects.
        assert!(report.files[0].compiler_accepts);
        assert_eq!(report.files[0].acceptance, "false_positive");
    }

    #[test]
    fn a_warning_only_line_with_a_matching_warning_and_a_vlie_error_is_a_level_false_positive() {
        let compiler = [warning("A.java", 3, "compiler.warn.redundant.cast")];
        let vlie = [warning("A.java", 3, "J46010"), error("A.java", 3, "J08001")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(report.lines[0].level, Some(LevelVerdict::FalsePositive));
        assert_eq!(report.summary.level_false_positive, 1);
        assert_eq!(report.summary.level_agree, 0);
        assert!(report.files[0].compiler_accepts);
        assert_eq!(report.files[0].acceptance, "false_positive");
    }

    #[test]
    fn a_compiler_error_paired_with_a_vlie_warning_is_a_level_false_negative() {
        let compiler = [error("A.java", 3, "compiler.err.prob.found.req")];
        let vlie = [warning("A.java", 3, "J08001")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].level, Some(LevelVerdict::FalseNegative));
        assert_eq!(report.summary.level_false_negative, 1);
        assert_eq!(report.files[0].acceptance, "false_negative");
    }

    #[test]
    fn warnings_on_both_sides_agree_and_leave_the_file_accepted() {
        let compiler = [warning("A.java", 3, "compiler.warn.redundant.cast")];
        let vlie = [warning("A.java", 3, "J46010")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(report.lines[0].level, Some(LevelVerdict::Agree));
        assert!(report.files[0].compiler_accepts);
        assert!(report.files[0].vlie_accepts);
        assert_eq!(report.summary.files_compiler_accepts, 1);
    }

    #[test]
    fn a_matching_pair_whose_levels_agree_decides_the_level() {
        let compiler = [
            error("A.java", 3, "compiler.err.prob.found.req"),
            warning("A.java", 3, "compiler.warn.redundant.cast"),
        ];
        let vlie = [warning("A.java", 3, "J46010")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(report.lines[0].level, Some(LevelVerdict::Agree));
    }

    #[test]
    fn a_vlie_only_diagnostic_changes_no_parity_figure() {
        let vlie = [warning("A.java", 2, "J47001"), error("B.java", 1, "J47001")];
        let report = compare(
            &files(&["A.java", "B.java"]),
            &[],
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(
            report.summary,
            Summary {
                files_compiler_accepts: 2,
                acceptance_agree: 2,
                ..Summary::default()
            }
        );
        assert!(report.lines.is_empty());
        assert_eq!(report.vlie_only.len(), 2);
        assert_eq!(report.vlie_only[0].file, "A.java");
        assert_eq!(report.vlie_only[1].code, "J47001");
    }

    #[test]
    fn acceptance_counts_false_positives_on_files_the_compiler_accepts() {
        let compiler = [error("C.kt", 1, "UNRESOLVED_REFERENCE")];
        let vlie = [error("B.java", 1, "J06005")];
        let report = compare(
            &files(&["A.java", "B.java", "C.kt"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.summary.files_compiler_accepts, 2);
        assert_eq!(report.summary.acceptance_agree, 1);
        assert_eq!(report.summary.acceptance_false_positive, 1);
        assert_eq!(report.summary.acceptance_false_negative, 1);
        assert_eq!(report.files[1].acceptance, "false_positive");
        assert_eq!(report.files[2].acceptance, "false_negative");
    }
}
