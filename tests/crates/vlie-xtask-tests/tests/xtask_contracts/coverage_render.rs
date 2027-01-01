// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_xtask::ci::coverage::combine::Unit;
    use vlie_xtask::ci::coverage::combine::{CrateEvidence, SCHEMA};
    use vlie_xtask::ci::coverage::model::{Count, FileCoverage};
    use vlie_xtask::ci::coverage::render::*;
    use vlie_xtask::ci::coverage::{
        combine::{CrateReport, Gold, Merged, Report, Slice, UnitCrate},
        model::{Figures, Files},
    };
    use vlie_xtask_verify::verify::coverage_plan::Mode;

    fn lines(covered: u64, total: u64) -> Figures {
        Figures {
            lines: Count { covered, total },
            ..Figures::default()
        }
    }

    fn report(mode: Mode, covered: u64) -> Report {
        let krate = UnitCrate {
            report: CrateReport {
                total: lines(covered, 10),
                modules: BTreeMap::new(),
            },
            tests: 4,
            seconds: 1.25,
        };
        let comparison = CrateEvidence {
            dir: "crates/a".to_owned(),
            tests: BTreeMap::from([(
                "vlie-a-tests".to_owned(),
                Some((0..4).map(|n| format!("it::test_{n}")).collect()),
            )]),
            report: krate.report.clone(),
        };
        Report {
            schema: SCHEMA,
            commit: format!("commit{covered}"),
            tree: "t".to_owned(),
            mode,
            unit: Unit {
                total: lines(covered, 10),
                crates: BTreeMap::from([("vlie-a".to_owned(), krate)]),
                test_crates: BTreeMap::new(),
            },
            gold: (mode == Mode::Full).then(|| Gold {
                all: Slice {
                    total: lines(9, 10),
                    crates: BTreeMap::new(),
                },
                ..Gold::default()
            }),
            integration_tests: BTreeMap::new(),
            damaged_profiles: BTreeMap::new(),
            comparison_crates: BTreeMap::from([("vlie-a".to_owned(), comparison)]),
            gold_inputs: BTreeMap::from([
                (
                    "all".to_owned(),
                    BTreeSet::from(["layers:kotlin:a.kt".to_owned()]),
                ),
                (
                    "kind:layers".to_owned(),
                    BTreeSet::from(["layers:kotlin:a.kt".to_owned()]),
                ),
            ]),
        }
    }

    #[test]
    fn a_lower_figure_is_said_at_the_top_and_the_sets_are_never_added() {
        let before = report(Mode::Full, 8);
        let text = brief(&report(Mode::Full, 5), Some(&before), None);
        let top = text.lines().take(5).collect::<Vec<_>>().join("\n");
        assert!(top.contains("[!WARNING]"), "{text}");
        assert!(top.contains("unit tests of vlie-a"), "{text}");
        let row = "| vlie-a | 50.0% (5/10) | 80.0% (8/10) | – | – | – | – | 4 | 1.2 s |";
        assert!(text.contains(row), "{text}");
        assert!(!text.contains("(14/20)"), "{text}");
        let higher = brief(&report(Mode::Full, 9), Some(&before), None);
        assert!(!higher.contains("[!WARNING]"), "{higher}");
    }

    #[test]
    fn a_pull_request_names_the_changed_lines_that_no_test_reaches() {
        let mut coverage = FileCoverage::default();
        for line in 1..=9 {
            coverage.lines.add(line, line == 2);
        }
        let unit = Files::from([("src/a.rs".to_owned(), coverage)]);
        let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n\
                    @@ -1,0 +2,4 @@ fn f() {\n+x\n@@ -9 +8 @@\n+y\n@@ -12,2 +40,0 @@\n\
                    +++ b/README.md\n@@ -0,0 +1 @@\n";
        let changed = changed_lines(diff, &unit);
        assert_eq!((changed.covered, changed.total), (1, 5));
        let text = brief(&report(Mode::Changed, 5), None, Some(&changed));
        assert!(text.contains("- `src/a.rs`: 3-5, 8"), "{text}");
        assert!(text.contains("Not measured"), "{text}");
    }

    #[test]
    fn the_files_of_both_reports_are_written() {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        std::fs::write(root.join("a.rs"), "fn a() {}\n// <b>\n").expect("a source");
        let mut coverage = FileCoverage::default();
        coverage.lines.add(1, true);
        let merged = Merged {
            unit: Files::from([("a.rs".to_owned(), coverage.clone())]),
            tools: Files::from([("tool.rs".to_owned(), coverage)]),
            gold: Files::new(),
        };
        let out = root.join("out");
        write(root, &out, &report(Mode::Full, 5), &merged, None, None).expect("written");
        let read = |name: &str| std::fs::read_to_string(out.join(name)).expect(name);
        assert_eq!(
            read("unit.lcov"),
            "SF:a.rs\nDA:1,1\nLF:1\nLH:1\nend_of_record\n"
        );
        assert_eq!(read("gold.lcov"), "");
        assert!(read("tools.lcov").starts_with("SF:tool.rs\n"));
        assert!(!read("html/unit/index.html").contains("tool.rs"));
        assert!(read("html/unit/0.html").contains("// &lt;b&gt;"));
        assert!(read("summary.md").contains("Unit tests by module"));
    }

    /// A fall of the regions or functions alone, in a module of one kind of
    /// fixture, is said and shown beside the earlier figure.
    #[test]
    fn every_figure_of_every_division_is_compared() {
        let with = |covered: u64| {
            let figures = Figures {
                lines: Count {
                    covered: 5,
                    total: 5,
                },
                regions: Count { covered, total: 9 },
                functions: Count { covered, total: 9 },
            };
            let mut report = report(Mode::Full, 5);
            let slice = Slice {
                total: figures,
                crates: BTreeMap::from([(
                    "vlie-a".to_owned(),
                    CrateReport {
                        total: figures,
                        modules: BTreeMap::from([("m.rs".to_owned(), figures)]),
                    },
                )]),
            };
            report.gold = Some(Gold {
                kinds: BTreeMap::from([("layers".to_owned(), slice)]),
                ..Gold::default()
            });
            report
        };
        let (before, now) = (with(8), with(7));
        let text = summary(&now, Some(&before), &brief(&now, Some(&before), None));
        assert!(text.contains("layers fixtures of m.rs"), "{text}");
        let row = "| m.rs | 100.0% (5/5) | 100.0% (5/5) | 77.7% (7/9) | 88.8% (8/9) | \
                   77.7% (7/9) | 88.8% (8/9) |";
        assert!(text.contains(row), "{text}");
    }
}
