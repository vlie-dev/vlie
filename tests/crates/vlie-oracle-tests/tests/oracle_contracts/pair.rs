// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::PathBuf;

    use std::collections::BTreeMap;
    use vlie_oracle::oracle::examples::pair::*;
    use vlie_oracle::oracle::parse::{Related, Span};
    use vlie_oracle::oracle::report::LevelVerdict;
    use vlie_oracle::oracle::{KeyMap, Level, examples::Example, parse::ToolDiagnostic};

    fn example(name: &str, keys: &[&str]) -> Example {
        Example {
            name: name.into(),
            root: PathBuf::new(),
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: keys.iter().map(|k| k.to_string()).collect(),
            options: Vec::new(),
            run: Vec::new(),
        }
    }

    fn diag(
        file: &str,
        line: u32,
        column: u32,
        key: &str,
        level: Level,
        end: Option<(u32, u32)>,
    ) -> ToolDiagnostic {
        let mut d = ToolDiagnostic::new(file.into(), line, column, key.into(), level);
        d.span = end.map(|end| Span {
            end,
            reported: None,
        });
        d
    }

    /// Two javac diagnostics of one key on a line, and a Vlie diagnostic at
    /// each position: each pairs with its own.
    #[test]
    fn two_diagnostics_of_one_key_on_a_line_pair_by_position() {
        let map = KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]);
        let report = pair(
            &example("KindnameRecord", &["already.defined"]),
            &[
                diag(
                    "A.java",
                    1,
                    21,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    1,
                    10,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
            ],
            &[
                diag("A.java", 1, 21, "J05014", Level::Error, Some((1, 22))),
                diag("A.java", 1, 10, "J05014", Level::Error, Some((1, 11))),
            ],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match]);
        assert!(report.vlie_only.is_empty());
    }

    /// javac reports a warning's location as a diagnostic of another key;
    /// Vlie's related location there answers it, and an unanswered location
    /// stays missed.
    #[test]
    fn a_related_location_answers_javacs_location_diagnostic() {
        let map = KeyMap::from_entries(
            &[
                ("possible.this.escape", &["J24011"]),
                ("possible.this.escape.location", &["J24011"]),
            ],
            &[],
            &[],
        );
        let mut ours = diag("A.java", 9, 20, "J24011", Level::Warning, Some((9, 22)));
        ours.related.push(Related {
            file: "A.java".into(),
            start: (13, 9),
            end: (13, 24),
        });
        let report = pair(
            &example("ThisEscape", &["possible.this.escape"]),
            &[
                diag(
                    "A.java",
                    9,
                    20,
                    "compiler.warn.possible.this.escape",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    13,
                    22,
                    "compiler.warn.possible.this.escape.location",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    17,
                    22,
                    "compiler.warn.possible.this.escape.location",
                    Level::Warning,
                    None,
                ),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match, Verdict::Missed]);
    }

    /// A related location never answers a second diagnostic of the key its
    /// own diagnostic answers, which needs a Vlie diagnostic of its own.
    #[test]
    fn a_related_location_does_not_answer_the_same_key() {
        let map = KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]);
        let mut ours = diag("A.java", 1, 21, "J05014", Level::Error, Some((1, 22)));
        ours.related.push(Related {
            file: "A.java".into(),
            start: (1, 10),
            end: (1, 11),
        });
        let report = pair(
            &example("KindnameRecord", &["already.defined"]),
            &[
                diag(
                    "A.java",
                    1,
                    21,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    1,
                    10,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Missed]);
    }

    /// REQ-9998: javac's diagnostic with no position pairs with Vlie's
    /// compilation-level diagnostic of a code naming its key, whatever file
    /// each names, and the Vlie one is then no Vlie-only line.
    #[test]
    fn a_position_less_javac_line_pairs_with_a_compilation_diagnostic() {
        let ex = example("UnsupportedEncoding", &["unsupported.encoding"]);
        let javac = [diag(
            "A.java",
            0,
            0,
            "compiler.err.unsupported.encoding",
            Level::Error,
            None,
        )];
        let ours = diag(".vlie/project.json", 0, 0, "J33001", Level::Error, None);
        let report = pair(&ex, &javac, &[ours], &KeyMap::from_descriptors(), true);
        assert_eq!(report.lines[0].verdict, Verdict::Match);
        assert_eq!(report.lines[0].level_verdict, Some(LevelVerdict::Agree));
        assert!(report.vlie_only.is_empty());
    }

    /// A key that says nothing of the source is compared in no mode.
    #[test]
    fn a_key_outside_the_comparison_is_no_example_line() {
        let javac = [diag(
            "",
            0,
            0,
            "compiler.warn.incubating.modules",
            Level::Warning,
            None,
        )];
        let report = pair(
            &example("IncubatingModules", &["incubating.modules"]),
            &javac,
            &[],
            &KeyMap::from_descriptors(),
            true,
        );
        assert!(report.lines.is_empty(), "{:?}", report.lines);
        assert!(report.not_reported.is_empty());
    }

    /// REQ-9745: no compiler confirms or refutes a code without a
    /// counterpart, so it is no wrong code on javac's line and no Vlie-only
    /// line.
    #[test]
    fn a_code_without_a_counterpart_changes_no_example_figure() {
        let map = KeyMap::from_entries(&[("cant.resolve", &["J06001"])], &[], &["J47001"]);
        let report = pair(
            &example("CantResolve", &["cant.resolve"]),
            &[diag(
                "A.java",
                1,
                1,
                "compiler.err.cant.resolve",
                Level::Error,
                None,
            )],
            &[
                diag("A.java", 1, 1, "J47001", Level::Warning, None),
                diag("A.java", 9, 1, "J47001", Level::Warning, None),
            ],
            &map,
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Missed);
        assert!(report.vlie_only.is_empty(), "{:?}", report.vlie_only);
    }

    /// Line 0 is no place two diagnostics share, so javac's position-less
    /// diagnostic of one key answers no Vlie diagnostic of another.
    #[test]
    fn a_position_less_diagnostic_answers_only_codes_of_its_key() {
        let javac = [diag(
            "",
            0,
            0,
            "compiler.err.unsupported.encoding",
            Level::Error,
            None,
        )];
        let unrelated = diag(".vlie/project.json", 0, 0, "J33002", Level::Error, None);
        let report = pair(
            &example("UnsupportedEncoding", &["unsupported.encoding"]),
            &javac,
            &[unrelated],
            &KeyMap::from_descriptors(),
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Missed);
        assert_eq!(report.vlie_only, ["J33002"]);
    }

    /// A code naming two javac keys, javac reporting both on a line and one
    /// Vlie diagnostic marking the first: the code answers the second too.
    #[test]
    fn a_code_naming_two_keys_answers_javacs_second_diagnostic_on_a_line() {
        let map = KeyMap::from_entries(
            &[
                ("qualified.new.of.static.class", &["J07004"]),
                ("illegal.qual.not.icls", &["J07004"]),
            ],
            &[],
            &[],
        );
        let ex = example(
            "Qualified.java",
            &["qualified.new.of.static.class", "illegal.qual.not.icls"],
        );
        let ours = diag("A.java", 1, 11, "J07004", Level::Error, Some((1, 12)));
        let report = pair(
            &ex,
            &[
                diag(
                    "A.java",
                    1,
                    11,
                    "compiler.err.qualified.new.of.static.class",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    1,
                    21,
                    "compiler.err.illegal.qual.not.icls",
                    Level::Error,
                    None,
                ),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match]);
    }

    /// Two javac diagnostics of one code on a line, and one Vlie diagnostic
    /// marking the first: the second is missed, not misplaced.
    #[test]
    fn a_second_javac_diagnostic_on_a_line_is_missed() {
        let map = KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]);
        let ex = example("Twice.java", &["already.defined"]);
        let ours = diag("A.java", 1, 21, "J05014", Level::Error, Some((1, 22)));
        let report = pair(
            &ex,
            &[
                diag(
                    "A.java",
                    1,
                    21,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    1,
                    10,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Missed]);
    }

    #[test]
    fn a_line_pairs_by_the_key_its_codes_name() {
        let map = KeyMap::from_entries(&[("cant.resolve", &["J06001"])], &[], &[]);
        let ex = example("CantResolve.java", &["cant.resolve"]);
        let report = pair(
            &ex,
            &[
                diag(
                    "A.java",
                    1,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    2,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    3,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
                diag("A.java", 4, 1, "compiler.err.not.stmt", Level::Error, None),
            ],
            &[
                diag("A.java", 1, 1, "J06001", Level::Error, None),
                diag("A.java", 2, 1, "J01001", Level::Error, None),
                diag("A.java", 9, 1, "J01001", Level::Error, None),
            ],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(
            verdicts,
            [
                Verdict::Match,
                Verdict::WrongCode,
                Verdict::Missed,
                Verdict::NoCode
            ]
        );
        assert_eq!(report.vlie_only, ["J01001"]);
        assert!(report.not_reported.is_empty());
    }

    #[test]
    fn warning_only_line_with_matching_warning_and_vlie_error_is_false_positive() {
        let map = KeyMap::from_entries(
            &[("empty.if", &["J29001"]), ("cant.resolve", &["J06001"])],
            &[],
            &[],
        );
        let report = pair(
            &example("MixedWarningLine", &["empty.if"]),
            &[diag(
                "A.java",
                5,
                10,
                "compiler.warn.empty.if",
                Level::Warning,
                None,
            )],
            &[
                diag("A.java", 5, 10, "J29001", Level::Warning, Some((5, 12))),
                diag("A.java", 5, 15, "J06001", Level::Error, Some((5, 20))),
            ],
            &map,
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Match);
        assert_eq!(
            report.lines[0].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
        assert_eq!(report.warning_only_error_lines, ["A.java:5"]);
    }

    #[test]
    fn same_key_multiple_positions_use_exact_positional_counterpart_level() {
        let map = KeyMap::from_entries(
            &[
                ("raw.class.use", &["J09010"]),
                ("cant.resolve", &["J06001"]),
            ],
            &[],
            &[],
        );
        // Line 2 also has a javac error so it is NOT a warning-only line;
        // the two raw.class.use warnings at col 10 and col 25 must each be
        // judged by the Vlie diagnostic at their own position.
        let report = pair(
            &example("MultiPos", &["raw.class.use"]),
            &[
                diag(
                    "A.java",
                    2,
                    10,
                    "compiler.warn.raw.class.use",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    2,
                    25,
                    "compiler.warn.raw.class.use",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    2,
                    40,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
            ],
            &[
                diag("A.java", 2, 10, "J09010", Level::Error, Some((2, 14))),
                diag("A.java", 2, 25, "J09010", Level::Warning, Some((2, 29))),
                diag("A.java", 2, 40, "J06001", Level::Error, Some((2, 45))),
            ],
            &map,
            true,
        );
        let levels: Vec<Option<LevelVerdict>> =
            report.lines.iter().map(|l| l.level_verdict).collect();
        assert_eq!(
            levels,
            [
                Some(LevelVerdict::FalsePositive),
                Some(LevelVerdict::Agree),
                Some(LevelVerdict::Agree),
            ]
        );
        assert!(report.warning_only_error_lines.is_empty());
    }

    #[test]
    fn related_location_level_comes_from_actual_matched_primary_not_unrelated_diagnostic() {
        let map = KeyMap::from_entries(
            &[
                ("possible.this.escape", &["J24011"]),
                ("possible.this.escape.location", &["J24011"]),
                ("cant.resolve", &["J06001"]),
            ],
            &[],
            &[],
        );
        // Primary J24011 (Error!) marks line 9 and has a related location on
        // line 13. An unrelated J24011 (Warning) at line 1 also has a related
        // location on line 13, but does not mark any javac diagnostic at line 1,
        // so it must NOT conceal the Error level of the actual counterpart.
        let mut actual = diag("A.java", 9, 20, "J24011", Level::Error, Some((9, 22)));
        actual.related.push(Related {
            file: "A.java".into(),
            start: (13, 9),
            end: (13, 24),
        });
        let mut unrelated = diag("A.java", 1, 1, "J24011", Level::Warning, Some((1, 5)));
        unrelated.related.push(Related {
            file: "A.java".into(),
            start: (13, 9),
            end: (13, 24),
        });
        let report = pair(
            &example("RelatedLevel", &["possible.this.escape"]),
            &[
                diag(
                    "A.java",
                    9,
                    20,
                    "compiler.warn.possible.this.escape",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    13,
                    22,
                    "compiler.warn.possible.this.escape.location",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    13,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
            ],
            &[
                actual,
                unrelated,
                diag("A.java", 13, 1, "J06001", Level::Error, Some((13, 4))),
            ],
            &map,
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Match);
        assert_eq!(
            report.lines[0].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
        assert_eq!(report.lines[1].verdict, Verdict::Match);
        assert_eq!(
            report.lines[1].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
    }

    #[test]
    fn missed_warning_on_line_with_vlie_error_reports_false_positive() {
        let map = KeyMap::from_entries(&[("raw.class.use", &["J09010"])], &[], &[]);
        // Two raw.class.use warnings on line 4; only the first is answered by
        // J09010 (Error), so the second is Missed — yet because line 4 is a
        // warning-only line carrying a Vlie error, both report FalsePositive.
        let report = pair(
            &example("MissedWithError", &["raw.class.use"]),
            &[
                diag(
                    "A.java",
                    4,
                    10,
                    "compiler.warn.raw.class.use",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    4,
                    25,
                    "compiler.warn.raw.class.use",
                    Level::Warning,
                    None,
                ),
            ],
            &[diag("A.java", 4, 10, "J09010", Level::Error, Some((4, 14)))],
            &map,
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Match);
        assert_eq!(report.lines[1].verdict, Verdict::Missed);
        assert_eq!(
            report.lines[0].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
        assert_eq!(
            report.lines[1].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
        assert_eq!(report.warning_only_error_lines, ["A.java:4"]);
    }

    #[test]
    fn wrong_code_fallback_and_line_0_isolation_and_tally_aggregation() {
        let map = KeyMap::from_entries(
            &[
                ("empty.if", &["J29001"]),
                ("cant.resolve", &["J06001"]),
                ("no.java.lang", &["J33003"]),
                ("option.obsolete.source", &["J33005"]),
            ],
            &[],
            &[],
        );
        let r1 = pair(
            &example("Levels", &[]),
            &[
                diag(
                    "A.java",
                    1,
                    1,
                    "compiler.warn.empty.if",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    2,
                    1,
                    "compiler.warn.empty.if",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    3,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    4,
                    1,
                    "compiler.err.unmapped.key",
                    Level::Error,
                    None,
                ),
                diag("", 0, 0, "compiler.err.no.java.lang", Level::Error, None),
                diag(
                    "",
                    0,
                    0,
                    "compiler.warn.option.obsolete.source",
                    Level::Warning,
                    None,
                ),
            ],
            &[
                diag("A.java", 1, 1, "J29001", Level::Warning, None),
                diag("A.java", 2, 1, "J06001", Level::Error, None),
                diag("A.java", 3, 1, "J06001", Level::Warning, None),
                diag("A.java", 4, 1, "J29001", Level::Warning, None),
                diag(".vlie/project.json", 0, 0, "J33003", Level::Error, None),
                diag(".vlie/project.json", 0, 0, "J33005", Level::Warning, None),
            ],
            &map,
            true,
        );
        let got: Vec<(Verdict, Option<LevelVerdict>)> = r1
            .lines
            .iter()
            .map(|l| (l.verdict, l.level_verdict))
            .collect();
        assert_eq!(
            got,
            [
                (Verdict::Match, Some(LevelVerdict::Agree)),
                (Verdict::WrongCode, Some(LevelVerdict::FalsePositive)),
                (Verdict::Match, Some(LevelVerdict::FalseNegative)),
                (Verdict::WrongCode, Some(LevelVerdict::FalseNegative)),
                (Verdict::Match, Some(LevelVerdict::Agree)),
                (Verdict::Match, Some(LevelVerdict::Agree)),
            ]
        );
        let agg = tally_report("25.0.5", 1, BTreeMap::new(), Vec::new(), vec![r1]);
        assert_eq!(agg.level_agree, 3);
        assert_eq!(agg.level_false_positive, 1);
        assert_eq!(agg.level_false_negative, 2);
        assert_eq!(agg.warning_only_lines_with_vlie_error, 1);
        assert_eq!(
            agg.keys["empty.if"].verdicts.get(&Verdict::WrongCode),
            Some(&1)
        );
    }
}
