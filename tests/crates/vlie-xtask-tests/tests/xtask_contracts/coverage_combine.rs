// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::BTreeSet;

    use anyhow::Result;
    use std::collections::BTreeMap;
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask::ci::coverage::combine::*;
    use vlie_xtask::ci::coverage::model::FileCoverage;
    use vlie_xtask::ci::coverage::{
        model::{Figures, Files, Measured, Part},
        source::Counted,
    };
    use vlie_xtask_verify::verify::coverage_plan::{CrateInfo, Job, Suite};
    use vlie_xtask_verify::verify::coverage_plan::{Mode, Plan, Work};

    fn job(name: &str, work: Work) -> Job {
        Job {
            name: name.to_owned(),
            work,
            mise: String::new(),
            sync: String::new(),
            tools: BTreeSet::new(),
            filter: String::new(),
            partition: String::new(),
            gold_fixtures: Vec::new(),
            edits: String::new(),
        }
    }

    fn gold_job(suite: Suite, language: &str) -> Job {
        let work = Work::Gold {
            suite,
            language: language.to_owned(),
            shard: 1,
            shards: 1,
        };
        job(&format!("{}-{language}", suite.name()), work)
    }

    fn plan() -> Plan {
        let info = |dir: &str, test_crate, analysis| CrateInfo {
            dir: dir.to_owned(),
            test_crate,
            analysis,
            integration_targets: vec!["it".to_owned()],
            test_dependencies: BTreeSet::new(),
        };
        let crates = ["a", "tools"].map(str::to_owned).to_vec();
        Plan {
            commit: "c".to_owned(),
            tree: "t".to_owned(),
            mode: Mode::Full,
            jobs: vec![
                job("unit", Work::Unit { crates }),
                gold_job(Suite::Diagnostics, "java"),
                gold_job(Suite::Layers, "kotlin"),
            ],
            crates: BTreeMap::from([
                ("a".to_owned(), info("crates/a", false, true)),
                ("tools".to_owned(), info("crates/tools", true, false)),
            ]),
        }
    }

    fn files(path: &str, lines: &[u32], hit: &[u32]) -> Files {
        let mut coverage = FileCoverage::default();
        for &line in lines {
            let ran = hit.contains(&line);
            coverage.lines.add(line, ran);
            coverage.regions.add([line, 1, line, 9], ran);
            coverage.functions.add([line, 1], ran);
        }
        BTreeMap::from([(path.to_owned(), coverage)])
    }

    /// No download creates the folder when every job failed to upload.
    #[test]
    fn a_run_without_any_part_names_the_jobs_that_left_none() {
        let files = MemoryFileSystem::default();
        let parts = read_parts_with(&files, Path::new("parts")).expect("no part");
        let error = merge(&plan(), &parts, &Counted::default()).expect_err("no part");
        assert_eq!(
            error.to_string(),
            "parts are missing: diagnostics-java, layers-kotlin, unit a, unit tools"
        );
    }

    fn part(job: &str, measured: Measured, files: Files) -> Part {
        Part {
            commit: "c".to_owned(),
            tree: "t".to_owned(),
            job: job.to_owned(),
            test_ids: match &measured {
                Measured::Unit { tests, .. } => {
                    Some((0..*tests).map(|test| format!("it::test_{test}")).collect())
                }
                Measured::Gold { .. } => None,
            },
            measured,
            damaged_profiles: 0,
            files,
        }
    }

    fn unit(krate: &str, files: Files) -> Part {
        let measured = Measured::Unit {
            krate: krate.to_owned(),
            tests: 2,
            seconds: 0.5,
            integration: 3,
        };
        part("unit", measured, files)
    }

    fn gold(job: &str, files: Files) -> Part {
        part(job, Measured::Gold { fixtures: 3 }, files)
    }

    fn parts() -> Vec<Part> {
        let module = "crates/a/src/lib.rs";
        let mut java = files(module, &[1, 2, 3, 4], &[3]);
        java.extend(files("crates/a/src/dead.rs", &[1], &[]));
        vec![
            unit("a", files(module, &[1, 2, 3, 4], &[1])),
            unit("tools", files("crates/tools/src/lib.rs", &[1, 2], &[1, 2])),
            gold("diagnostics-java", java),
            gold("layers-kotlin", files(module, &[1, 2, 3, 4], &[3, 4])),
        ]
    }

    fn merged(parts: &[Part]) -> Result<Report> {
        merge(&plan(), parts, &Counted::default()).map(|(report, _)| report)
    }

    #[test]
    fn gold_never_counts_for_unit_tests_and_tools_never_for_the_product() {
        let report = merged(&parts()).expect("a report");
        // The module that only a gold build has is in both reports.
        assert_eq!(report.unit.total.lines.show(), "20.0% (1/5)");
        assert_eq!(
            report.unit.test_crates["tools"].report.total.lines.covered,
            2
        );
        assert_eq!(report.unit.crates["a"].tests, 2);
        let gold = report.gold.expect("the gold report");
        assert_eq!(gold.all.total.lines.show(), "40.0% (2/5)");
        assert_eq!(gold.kinds["diagnostics"].total.lines.show(), "20.0% (1/5)");
        assert_eq!(gold.languages["kotlin"].total.lines.show(), "40.0% (2/5)");
        let modules = &gold.languages["java"].crates["a"].modules;
        assert_eq!(modules["crates/a/src/lib.rs"].lines.covered, 1);
        assert_eq!(gold.unreached, ["crates/a/src/dead.rs"]);
        let dead = &report.unit.crates["a"].report.modules["crates/a/src/dead.rs"];
        assert_eq!(dead.lines.show(), "0.0% (0/1)");
        let totals = |f: Figures| [f.lines.total, f.regions.total, f.functions.total];
        assert_eq!(totals(report.unit.total), totals(gold.all.total));
        assert!(!gold.all.crates.contains_key("tools"));
        assert_eq!(report.integration_tests["a"], 3);
    }

    #[test]
    fn a_missing_a_doubled_and_a_foreign_part_fail_the_merge() {
        for left_out in 0..parts().len() {
            let mut some = parts();
            some.remove(left_out);
            let error = merged(&some).expect_err("a missing part");
            assert!(error.to_string().contains("missing"), "{error}");
        }
        let mut doubled = parts();
        doubled.extend(parts().drain(..1));
        assert!(merged(&doubled).is_err());
        let mut foreign = parts();
        foreign[0].tree = "other".to_owned();
        assert!(merged(&foreign).is_err());
    }

    #[test]
    fn an_empty_part_and_an_empty_plan_fail() {
        let mut empty = parts();
        empty[2].files.clear();
        assert!(merged(&empty).is_err());
        let mut plan = plan();
        plan.jobs.clear();
        assert!(merge(&plan, &[], &Counted::default()).is_err());
        plan.mode = Mode::Changed;
        let (report, _) = merge(&plan, &[], &Counted::default()).expect("nothing changed");
        assert!(report.gold.is_none());
    }

    #[test]
    fn a_crate_with_code_and_without_a_figure_fails() {
        let counted = checkout(&[("crates/a/src/lib.rs", "fn product() {}\n")]);
        let mut parts = parts();
        parts[0].files.clear();
        let error = merge(&plan(), &parts, &counted).expect_err("no figure");
        assert!(error.to_string().contains("no figure"), "{error}");
    }

    #[test]
    fn a_companion_requires_covered_product_code_but_a_test_only_tool_does_not() {
        let counted = checkout(&[("crates/a/src/lib.rs", "fn a() {}\n")]);
        let mut plan = plan();
        let mut parts = parts();
        parts[1].files.clear();
        assert!(
            merge(&plan, &parts, &counted).is_ok(),
            "a test-only tool has no product to cover"
        );
        plan.crates
            .get_mut("tools")
            .unwrap()
            .test_dependencies
            .insert("a".to_owned());
        let error = merge(&plan, &parts, &counted).expect_err("a companion with no figures");
        assert!(error.to_string().contains("tools"), "{error}");
        parts[1].files = files("crates/a/src/lib.rs", &[1], &[]);
        let error = merge(&plan, &parts, &counted).expect_err("a companion with no covered file");
        assert!(error.to_string().contains("tools"), "{error}");
        parts[1].files = files("crates/a/src/lib.rs", &[1], &[1]);
        assert!(merge(&plan, &parts, &counted).is_ok());
    }

    fn checkout(files: &[(&str, &str)]) -> Counted {
        let mut checkout = MemoryFileSystem::default();
        let root = Path::new("repo");
        let list = [(".config/coverage.toml", "exclude = []\n")];
        for (path, text) in list.iter().chain(files) {
            checkout.put_file(root.join(path), text);
        }
        Counted::read_with(&checkout, root, &["crates/a", "crates/b"]).expect("the sources")
    }

    /// A crate and an analysis module that no gold binary has, and a module
    /// that no build instrumented, are counted as not reached.
    #[test]
    fn code_that_an_export_lacks_is_counted_as_not_reached() {
        let counted = checkout(&[
            ("crates/a/src/lib.rs", "mod forgotten;\n"),
            ("crates/a/src/forgotten.rs", "fn lost() {\n}\n"),
            ("crates/b/src/lib.rs", "fn b() {}\n"),
        ]);
        let mut plan = plan();
        let info = CrateInfo {
            dir: "crates/b".to_owned(),
            ..CrateInfo::default()
        };
        plan.crates.insert("b".to_owned(), info);
        plan.jobs[0] = job(
            "unit",
            Work::Unit {
                crates: ["a", "b", "tools"].map(str::to_owned).to_vec(),
            },
        );
        let mut parts = parts();
        parts.push(unit("b", files("crates/b/src/lib.rs", &[1], &[1])));
        let (report, merged) = merge(&plan, &parts, &counted).expect("a report");
        let gold = report.gold.expect("gold");
        assert_eq!(gold.all.crates["b"].total.lines.show(), "0.0% (0/1)");
        assert_eq!(gold.kinds["layers"].crates["b"].total.lines.total, 1);
        assert!(
            gold.unreached
                .contains(&"crates/a/src/forgotten.rs".to_owned())
        );
        assert_eq!(
            report.unit.crates["a"].report.total.lines.show(),
            "14.2% (1/7)"
        );
        let product = report.unit.total;
        assert_eq!(product.lines.total, gold.all.total.lines.total);
        assert_eq!(product.regions.total, gold.all.total.regions.total);
        assert_eq!(product.functions.total, gold.all.total.functions.total);
        assert!(!merged.unit.contains_key("crates/tools/src/lib.rs"));
        assert!(merged.tools.contains_key("crates/tools/src/lib.rs"));
    }

    #[test]
    fn a_part_with_empty_or_impossible_figures_fails() {
        let counted = checkout(&[("crates/a/src/lib.rs", "fn a() {}\n")]);
        let fails = |change: &dyn Fn(&mut Vec<Part>)| {
            let mut parts = parts();
            change(&mut parts);
            merge(&plan(), &parts, &counted).expect_err("a broken part");
        };
        let module = "crates/a/src/lib.rs";
        // Files without a single figure.
        let hollow = Files::from([(module.to_owned(), FileCoverage::default())]);
        fails(&|parts| parts[2].files = hollow.clone());
        fails(&|parts| parts[0].files = hollow.clone());
        // Lines alone.
        fails(&|parts| {
            let coverage = parts[0].files.get_mut(module).expect("a file");
            coverage.regions = Default::default();
        });
        fails(&|parts| {
            let coverage = parts[2].files.get_mut(module).expect("a file");
            coverage.functions = Default::default();
        });
        // Something ran that isn't instrumented.
        fails(&|parts| {
            let coverage = parts[0].files.get_mut(module).expect("a file");
            coverage.lines.hit.insert(99);
        });
        // A file of another crate.
        fails(&|parts| parts[1].files = files(module, &[1], &[1]));

        // The crate at the root owns its sources, not every other path.
        let mut plan = plan();
        let root = CrateInfo::default();
        plan.crates.insert("root".to_owned(), root);
        plan.jobs[0] = job(
            "unit",
            Work::Unit {
                crates: ["a", "root", "tools"].map(str::to_owned).to_vec(),
            },
        );
        let owned = |path: &str| {
            let mut parts = parts();
            parts.push(unit("root", files(path, &[1], &[1])));
            merge(&plan, &parts, &counted).map(|_| ())
        };
        owned("src/lib.rs").expect("its own source");
        for foreign in ["other/file.rs", "fuzz/src/lib.rs", "tests/it/foo.rs"] {
            assert!(owned(foreign).is_err(), "{foreign}");
            let mut parts = parts();
            parts.push(unit("root", Files::new()));
            parts[2].files.extend(files(foreign, &[1], &[1]));
            assert!(merge(&plan, &parts, &counted).is_err(), "gold: {foreign}");
        }
    }

    #[test]
    fn a_part_that_cannot_be_read_fails_the_merge() {
        let mut files = MemoryFileSystem::default();
        files.put_file("parts/unit.json", "{");
        assert!(read_parts_with(&files, Path::new("parts")).is_err());
    }

    #[test]
    fn artifact_traversal_refuses_symlinks_and_reads_only_regular_json_parts() {
        let mut files = MemoryFileSystem::default();
        files.put_file(
            "parts/unit/part.json",
            serde_json::to_string(&parts()[0]).unwrap(),
        );
        files.put_file("parts/unit/log.txt", "not JSON");
        assert_eq!(
            read_parts_with(&files, Path::new("parts")).unwrap().len(),
            1
        );
        files.put_symlink("parts/cycle", ".");
        assert!(read_parts_with(&files, Path::new("parts")).is_err());
        files.put_symlink("report/report.json", "../parts/unit/part.json");
        assert!(read_report_with(&files, Path::new("report")).is_err());
    }
}
