// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::Value;
    use std::path::PathBuf;
    use vlie_xtask::ci::coverage::combine::{CrateReport, Gold, Merged, Slice, Unit, UnitCrate};
    use vlie_xtask::ci::coverage::model::{FileCoverage, Files};
    use vlie_xtask::ci::coverage::reuse::*;
    use vlie_xtask::ci::{
        coverage::{
            combine::{Report, read_report},
            render,
            source::Counted,
        },
        exact_build::{Current, newest_of},
    };
    use vlie_xtask_verify::verify::coverage_plan::{self, Mode, Plan};

    fn artifact(id: u64, expired: bool) -> Value {
        json!({
            "name": "reports", "created_at": "2026-12-30T10:00:00Z", "expired": expired,
            "workflow_run": {"id": id},
        })
    }

    fn run(event: &str, commit: &str, repository: u64) -> Value {
        json!({
            "event": event, "head_branch": "gh-readonly-queue/main/pr-1", "head_sha": commit,
            "head_repository": {"id": repository},
        })
    }

    fn push() -> Current {
        Current {
            run: 99,
            event: "push".to_owned(),
            reference: "refs/heads/main".to_owned(),
            commit: "sha".to_owned(),
            branch: "main".to_owned(),
            repository: 42,
        }
    }

    /// What a push to `main` takes, of the artifacts and their runs.
    fn taken(artifacts: Vec<Value>, run: &Value) -> Option<u64> {
        let current = push();
        let now = "2026-12-30T12:00:00Z".parse().expect("a time");
        newest_of(artifacts, "reports", now, OLDEST, |id| {
            current.accepts(id, || Ok(run.clone()))
        })
        .expect("a search")
    }

    #[test]
    fn main_takes_the_report_of_its_merge_group() {
        let queue = run("merge_group", "sha", 42);
        assert_eq!(taken(vec![artifact(7, false)], &queue), Some(7));
    }

    #[test]
    fn a_missing_report_is_made_again() {
        assert_eq!(taken(Vec::new(), &run("merge_group", "sha", 42)), None);
    }

    /// A cancelled run has uploaded no report, and one that has expired is gone.
    #[test]
    fn a_cancelled_group_and_an_expired_report_leave_nothing_to_take() {
        let mut cancelled = run("merge_group", "sha", 42);
        cancelled["conclusion"] = json!("cancelled");
        assert_eq!(taken(Vec::new(), &cancelled), None);
        assert_eq!(taken(vec![artifact(7, true)], &cancelled), None);
    }

    #[test]
    fn a_foreign_report_is_not_taken() {
        // Artifact names identify the tree. A producer with an adjacent
        // commit of that same tree is still foreign.
        let mut adjacent = run("merge_group", "other", 42);
        adjacent["head_branch"] = json!("gh-readonly-queue/main/pr-2");
        for foreign in [
            run("pull_request", "sha", 42),
            adjacent,
            run("merge_group", "sha", 7),
            run("push", "sha", 42),
            run("schedule", "sha", 42),
            run("workflow_dispatch", "sha", 42),
        ] {
            assert_eq!(taken(vec![artifact(7, false)], &foreign), None, "{foreign}");
        }
    }

    #[test]
    fn a_push_waits_for_the_group_that_is_still_measuring() {
        let mut asked = 0;
        let found = awaited(
            || Ok(true),
            || {
                asked += 1;
                Ok((asked == 3).then_some(7))
            },
            || true,
        );
        assert_eq!(found.expect("a search"), Some(7));
        assert_eq!(asked, 3);
    }

    /// The push then measures itself.
    #[test]
    fn a_push_stops_waiting_without_a_report() {
        let mut states = [true, true, false].into_iter();
        let mut pauses = 0;
        let ended = awaited(
            || Ok(states.next().expect("no question after the end")),
            || Ok(None),
            || {
                pauses += 1;
                true
            },
        );
        assert_eq!((ended.expect("a search"), pauses), (None, 2));
        let late = awaited(|| Ok(true), || Ok(None), || false);
        assert_eq!(late.expect("a search"), None);
    }

    #[test]
    fn only_an_unfinished_run_that_is_trusted_is_waited_for() {
        let going = |id: u64, event: &str, commit: &str| {
            let mut run = run(event, commit, 42);
            run["id"] = json!(id);
            run["status"] = json!("in_progress");
            run
        };
        let unfinished = |run: Value| any_unfinished(&[run], &push()).expect("runs");
        assert!(unfinished(going(7, "merge_group", "sha")));
        assert!(!unfinished(going(99, "merge_group", "sha")), "this run");
        assert!(!unfinished(going(7, "pull_request", "sha")));
        assert!(!unfinished(going(7, "merge_group", "other")));
        assert!(!unfinished(going(7, "push", "sha")));
        let mut foreign = going(7, "merge_group", "sha");
        foreign["head_repository"]["id"] = json!(7);
        assert!(!unfinished(foreign));
        let mut ended = going(7, "merge_group", "sha");
        ended["status"] = json!("completed");
        assert!(!unfinished(ended));
    }

    fn gold_inventory() -> BTreeMap<String, BTreeSet<String>> {
        ["all", "kind:diagnostics", "language:java"]
            .into_iter()
            .map(|division| {
                (
                    division.to_owned(),
                    BTreeSet::from([
                        "diagnostics:java:tests/diagnostics/java/Example.java".to_owned()
                    ]),
                )
            })
            .collect()
    }

    /// A checkout with a crate and a tool crate, and whole reports of it.
    fn reports() -> (tempfile::TempDir, Plan, Counted, PathBuf) {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        for (path, text) in [
            (".config/coverage.toml", "exclude = []\n"),
            ("crates/a/src/lib.rs", "fn a() {}\n"),
            ("crates/t/src/lib.rs", "fn t() {}\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
            std::fs::write(path, text).expect("a file");
        }
        let counted = Counted::read(root, &["crates/a", "crates/t"]).expect("the sources");
        let tools = coverage_plan::CrateInfo {
            dir: "crates/t".to_owned(),
            test_crate: true,
            ..coverage_plan::CrateInfo::default()
        };
        let info = coverage_plan::CrateInfo {
            dir: "crates/a".to_owned(),
            ..coverage_plan::CrateInfo::default()
        };
        let work = coverage_plan::Work::Unit {
            crates: vec!["a".to_owned(), "t".to_owned()],
        };
        let plan = Plan {
            commit: "c".to_owned(),
            tree: "t".to_owned(),
            mode: Mode::Full,
            jobs: vec![coverage_plan::Job {
                name: "unit".to_owned(),
                work,
                mise: String::new(),
                sync: String::new(),
                tools: BTreeSet::new(),
                filter: String::new(),
                partition: String::new(),
                gold_fixtures: Vec::new(),
                edits: String::new(),
            }],
            crates: BTreeMap::from([("a".to_owned(), info), ("t".to_owned(), tools)]),
        };
        let mut coverage = FileCoverage::default();
        coverage.lines.add(1, true);
        coverage.regions.add([1, 1, 1, 9], true);
        coverage.functions.add([1, 1], true);
        let figures = coverage.figures();
        let krate = |name: &str| CrateReport {
            total: figures,
            modules: BTreeMap::from([(format!("crates/{name}/src/lib.rs"), figures)]),
        };
        let unit = |name: &str| {
            let report = UnitCrate {
                report: krate(name),
                tests: 1,
                seconds: 1.0,
            };
            BTreeMap::from([(name.to_owned(), report)])
        };
        let gold_slice = || Slice {
            total: figures,
            crates: BTreeMap::from([("a".to_owned(), krate("a"))]),
        };
        let report = Report {
            schema: vlie_xtask::ci::coverage::combine::SCHEMA,
            commit: "c".to_owned(),
            tree: "t".to_owned(),
            mode: Mode::Full,
            unit: Unit {
                total: figures,
                crates: unit("a"),
                test_crates: unit("t"),
            },
            gold: Some(Gold {
                all: gold_slice(),
                kinds: BTreeMap::from([("diagnostics".to_owned(), gold_slice())]),
                languages: BTreeMap::from([("java".to_owned(), gold_slice())]),
                ..Gold::default()
            }),
            integration_tests: BTreeMap::new(),
            comparison_crates: BTreeMap::new(),
            gold_inputs: gold_inventory(),
            damaged_profiles: BTreeMap::new(),
        };
        let files = Files::from([("crates/a/src/lib.rs".to_owned(), coverage.clone())]);
        let merged = Merged {
            unit: files.clone(),
            tools: Files::from([("crates/t/src/lib.rs".to_owned(), coverage)]),
            gold: files,
        };
        let out = root.join("out");
        render::write(root, &out, &report, &merged, None, None).expect("written");
        (checkout, plan, counted, out)
    }

    #[test]
    fn whole_reports_of_the_content_are_restored() {
        let (_checkout, mut plan, counted, out) = reports();
        ensure_restorable(&out, &plan, &counted, &gold_inventory()).expect("whole");
        assert!(
            render::page(&out)
                .expect("a page")
                .contains("## Test coverage")
        );
        plan.commit = "adjacent-commit".to_owned();
        assert!(ensure_restorable(&out, &plan, &counted, &gold_inventory()).is_err());
        plan.commit = "c".to_owned();
        plan.tree = "other".to_owned();
        assert!(ensure_restorable(&out, &plan, &counted, &gold_inventory()).is_err());
    }

    #[test]
    fn a_report_that_lacks_a_file_or_a_figure_is_not_restored() {
        for name in [
            "report.json",
            "brief.md",
            "summary.md",
            "unit.lcov",
            "gold.lcov",
            "tools.lcov",
            "html/unit/index.html",
            "html/tools/index.html",
            "html/gold/index.html",
        ] {
            let (_checkout, plan, counted, out) = reports();
            std::fs::remove_file(out.join(name)).expect(name);
            assert!(
                ensure_restorable(&out, &plan, &counted, &gold_inventory()).is_err(),
                "{name}"
            );
        }
        let (_checkout, plan, counted, out) = reports();
        std::fs::write(out.join("unit.lcov"), "SF:other.rs\n").expect("a file");
        assert!(ensure_restorable(&out, &plan, &counted, &gold_inventory()).is_err());
        // Reports of the changed crates alone, and without the gold report.
        let partial: [fn(&mut Report); 2] = [
            |report| report.mode = Mode::Changed,
            |report| report.gold = None,
        ];
        for change in partial {
            let (_checkout, plan, counted, out) = reports();
            let mut report = read_report(&out).expect("read").expect("a report");
            change(&mut report);
            let text = serde_json::to_string(&report).expect("JSON");
            std::fs::write(out.join("report.json"), text).expect("a file");
            let error =
                ensure_restorable(&out, &plan, &counted, &gold_inventory()).expect_err("a part");
            assert!(error.to_string().contains("of a part"), "{error}");
        }
        let (_checkout, plan, counted, out) = reports();
        let mut report = read_report(&out).expect("read").expect("a report");
        report.unit.crates.clear();
        report.gold = Some(Gold::default());
        let text = serde_json::to_string(&report).expect("JSON");
        std::fs::write(out.join("report.json"), text).expect("a file");
        assert!(ensure_restorable(&out, &plan, &counted, &gold_inventory()).is_err());

        let (_checkout, plan, counted, out) = reports();
        let mut report = read_report(&out).expect("read").expect("a report");
        report.gold_inputs.clear();
        std::fs::write(
            out.join("report.json"),
            serde_json::to_string(&report).unwrap(),
        )
        .unwrap();
        assert!(ensure_restorable(&out, &plan, &counted, &gold_inventory()).is_err());
    }

    /// An older commit that finished later, and a newer one than the parent,
    /// aren't what a change is compared with, and a night is compared with
    /// the one before.
    #[test]
    fn the_baseline_is_of_the_nearest_ancestor_or_the_night_before() {
        let artifact = |run: u64, sha: &str, created: &str| {
            json!({
                "name": "reports", "created_at": created, "expired": false,
                "workflow_run": {"id": run, "head_sha": sha},
            })
        };
        let artifacts = [
            artifact(3, "newer", "2026-12-30T11:00:00Z"),
            artifact(2, "parent", "2026-12-30T09:00:00Z"),
            artifact(1, "older", "2026-12-30T10:00:00Z"),
        ];
        let now = "2026-12-30T12:00:00Z".parse().expect("a time");
        let pick = |before: Before<'_>| {
            chosen(&artifacts, "reports", now, &before, |_| Ok(true)).expect("a search")
        };
        let commits = ["parent".to_owned(), "older".to_owned()];
        assert_eq!(pick(Before::Commit(&commits)), Some(2));
        assert_eq!(pick(Before::Commit(&commits[1..])), Some(1));
        assert_eq!(pick(Before::Run(3)), Some(2));
        assert_eq!(pick(Before::Run(1)), None);
    }
}
