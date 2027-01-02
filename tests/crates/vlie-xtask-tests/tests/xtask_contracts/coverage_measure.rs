// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use vlie_test_mocks::xtask_files::MemoryFiles;
    use vlie_xtask::ci::coverage::measure::*;
    use vlie_xtask_core::filesystem::OsFiles;
    use vlie_xtask_core::workspace::workspace_root;
    use vlie_xtask_verify::verify::coverage_plan::Plan;
    use vlie_xtask_verify::verify::coverage_plan::{CrateInfo, Mode};

    #[test]
    fn companion_tests_count_toward_their_package() {
        let plan = Plan {
            commit: String::new(),
            tree: String::new(),
            mode: Mode::Changed,
            jobs: Vec::new(),
            crates: BTreeMap::from([
                ("owner".to_owned(), CrateInfo::default()),
                (
                    "owner-tests".to_owned(),
                    CrateInfo {
                        test_crate: true,
                        integration_targets: vec!["it".to_owned()],
                        ..CrateInfo::default()
                    },
                ),
            ]),
        };
        let crates = ["owner".to_owned(), "owner-tests".to_owned()];
        let junit = r#"<testsuites tests="3" time="1"><testsuite name="owner-tests::it">
            <testcase name="a" time="0.25"/><testcase name="b" time="0.5"/>
            <testcase name="c" time="0"><skipped/></testcase>
            </testsuite></testsuites>"#;
        let counts = unit_times(junit, &plan, &crates).expect("the test results");
        assert_eq!(counts["owner"], (0, 0.0, 0));
        assert_eq!(counts["owner-tests"], (2, 0.75, 2));
        let wrong = junit.replace("owner-tests::it", "different::it");
        assert!(unit_times(&wrong, &plan, &crates).is_err());
    }

    #[test]
    fn the_times_are_read_from_the_head_of_the_results() {
        let junit = "<?xml version=\"1.0\"?>\n<testsuites name=\"nextest-run\" tests=\"12\" \
                     failures=\"0\" time=\"3.25\">\n<testsuite tests=\"1\" time=\"9\"/>\n</testsuites>";
        assert_eq!(times(junit).expect("times"), (12, 3.25));
        assert!(times("<testsuite/>").is_err());
    }

    #[test]
    fn missing_results_are_only_right_for_a_crate_without_tests() {
        let mut fs = MemoryFiles::default();
        let junit = PathBuf::from("junit.xml");
        let plan = Plan {
            commit: String::new(),
            tree: String::new(),
            mode: vlie_xtask_verify::verify::coverage_plan::Mode::Changed,
            jobs: Vec::new(),
            crates: BTreeMap::from([(
                "a".to_owned(),
                vlie_xtask_verify::verify::coverage_plan::CrateInfo::default(),
            )]),
        };
        let crates = ["a".to_owned()];
        let required = BTreeSet::from(["a".to_owned()]);
        let optional = BTreeSet::new();
        assert_eq!(
            read_unit_times(&fs, &junit, &plan, &crates, &optional).expect("none")["a"],
            (0, 0.0, 0)
        );
        assert!(read_unit_times(&fs, &junit, &plan, &crates, &required).is_err());
        fs.insert(
            junit.clone(),
            b"<testsuites tests=\"0\" time=\"0.1\"></testsuites>".to_vec(),
        );
        assert!(read_unit_times(&fs, &junit, &plan, &crates, &required).is_err());
        assert!(read_unit_times(&fs, &junit, &plan, &crates, &optional).is_ok());
    }

    #[test]
    fn the_results_are_where_the_nextest_configuration_puts_them() {
        let root = workspace_root().expect("the root");
        let path = junit_path(&root, &OsFiles).expect("a path");
        assert_eq!(path, root.join("target/nextest/coverage/junit.xml"));
        let crates = ["vlie-xtask-tests".to_owned()];
        let filter = "package(=vlie-xtask-tests)";
        let listing = nextest_list(&root, &crates);
        let list_args: Vec<_> = listing.get_args().collect();
        assert!(
            list_args
                .windows(2)
                .any(|pair| pair[0] == "-p" && pair[1] == crates[0].as_str())
        );
        assert!(
            !list_args.iter().any(|arg| *arg == "--workspace"
                || *arg == "--filterset"
                || *arg == "--archive-file")
        );
        let mut command = nextest(&root, &crates, filter);
        let arguments: Vec<_> = command.get_args().collect();
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair[0] == "-p" && pair[1] == crates[0].as_str())
        );
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair[0] == "--filterset" && pair[1] == filter)
        );
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "VLIE_TEST_EXACT_BUILD"
                    && value == Some(std::ffi::OsStr::new("1")))
        );
        let path = root.join("target/debug/xtask-test-stub");
        test_program_environment(
            &mut command,
            &BTreeMap::from([("xtask-test-stub".to_owned(), path.clone())]),
        );
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "CARGO_BIN_EXE_xtask-test-stub"
                    && value == Some(path.as_os_str()))
        );
    }

    #[test]
    fn fixture_programs_forbid_building_an_unplanned_executable() {
        let mut command = std::process::Command::new("fixture");
        test_program_environment(&mut command, &BTreeMap::new());
        assert!(command.get_envs().any(|(name, value)| {
            name == "VLIE_TEST_EXACT_BUILD" && value == Some(std::ffi::OsStr::new("1"))
        }));
    }
}

#[test]
fn coverage_environment_preserves_complete_values_and_rejects_bad_entries() {
    use vlie_xtask::ci::coverage::measure::parse_environment;
    let environment = parse_environment(b"A=x=y\0MULTILINE=first\nsecond\0EMPTY=\0").unwrap();
    assert_eq!(environment["A"], "x=y");
    assert_eq!(environment["MULTILINE"], "first\nsecond");
    assert_eq!(environment["EMPTY"], "");
    for input in [
        b"A=x".as_slice(),
        b"unassigned\0",
        b"=x\0",
        b"A=x\0A=y\0",
        b"A=\xff\0",
    ] {
        assert!(parse_environment(input).is_err(), "{input:?}");
    }
}

#[test]
fn raw_profile_guard_requires_a_regular_file_from_the_run() {
    use std::collections::BTreeMap;
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask::ci::coverage::measure::require_raw_profiles;
    let root = Path::new("workspace");
    let mut fs = MemoryFileSystem::default();
    assert!(
        require_raw_profiles(root, &BTreeMap::new(), &fs)
            .unwrap_err()
            .to_string()
            .contains("no profile path")
    );
    let environment = BTreeMap::from([(
        "LLVM_PROFILE_FILE".to_owned(),
        "profiles/%p.profraw".to_owned(),
    )]);
    assert!(require_raw_profiles(root, &environment, &fs).is_err());
    fs.put_directory(root.join("profiles/not-a-file.profraw"));
    fs.put_file(root.join("profiles/old.profdata"), b"prior merge");
    fs.put_file(root.join("profiles/empty.profraw"), b"");
    fs.put_symlink(root.join("profiles/linked.profraw"), "old.profdata");
    assert!(
        require_raw_profiles(root, &environment, &fs)
            .unwrap_err()
            .to_string()
            .contains("no raw profiles")
    );
    fs.put_file("workspace/profiles/new.profraw", b"profile");
    assert!(require_raw_profiles(root, &environment, &fs).is_ok());
}

#[test]
fn damaged_raw_profile_warnings_are_counted_once_across_both_exports() {
    use std::collections::BTreeSet;
    use vlie_xtask::ci::coverage::measure::damaged_warnings;
    let mut seen = BTreeSet::new();
    assert_eq!(damaged_warnings(b"warning: cache/a.profraw: bad header\nother output\nwarning: file.rs: unrelated\nwarning: cache/a.profraw: bad header\n", &mut seen), ["::warning::Damaged coverage profile cache/a.profraw: bad header"]);
    assert_eq!(
        damaged_warnings(
            b"warning: cache/a.profraw: other error\nwarning: cache/b.profraw: truncated\n",
            &mut seen
        ),
        ["::warning::Damaged coverage profile cache/b.profraw: truncated"]
    );
    assert_eq!(seen.len(), 2);
}

#[test]
fn malformed_or_nonfinite_junit_times_never_enter_a_coverage_part() {
    use std::collections::BTreeMap;
    use vlie_xtask::ci::coverage::measure::{times, unit_test_ids, unit_times};
    use vlie_xtask_verify::verify::coverage_plan::{CrateInfo, Mode, Plan};
    let plan = Plan {
        commit: String::new(),
        tree: String::new(),
        mode: Mode::Full,
        jobs: vec![],
        crates: BTreeMap::from([("a".to_owned(), CrateInfo::default())]),
    };
    let crates = ["a".to_owned()];
    for malformed in ["NaN", "inf", "-1", "not-a-number"] {
        assert!(times(&format!("<testsuites tests='1' time='{malformed}'/> ")).is_err());
        let junit = format!(
            "<testsuites tests='1' time='1'><testsuite name='a'><testcase name='t' time='{malformed}'/></testsuite></testsuites>"
        );
        assert!(unit_times(&junit, &plan, &crates).is_err());
    }
    let junit = "<testsuites tests='1' time='1'><testsuite name='other'><testcase name='t' time='1'/></testsuite></testsuites>";
    assert!(
        unit_times(junit, &plan, &["other".to_owned()])
            .unwrap_err()
            .to_string()
            .contains("plan lacks package")
    );
    let duplicate = "<testsuites tests='2' time='1'><testsuite name='a'><testcase name='t' time='1'/><testcase name='t' time='0'/></testsuite></testsuites>";
    assert!(
        unit_test_ids(duplicate)
            .unwrap_err()
            .to_string()
            .contains("ran twice")
    );
    let missing = "<testsuites tests='1' time='1'><testsuite name='a'><testcase time='1'/></testsuite></testsuites>";
    assert!(unit_test_ids(missing).is_err());
    assert!(unit_times("<testsuites tests='1' time='1'><testsuite name='a'><testcase name='t'/></testsuite></testsuites>", &plan, &crates).is_err());
    for head in [
        "<testsuites time='1'/>",
        "<testsuites tests='1'/>",
        "<testsuites tests='-1' time='1'/>",
    ] {
        assert!(times(head).is_err());
    }
}

#[test]
fn junit_path_respects_explicit_store_and_refuses_missing_profile_path() {
    use std::path::Path;
    use vlie_test_mocks::xtask_files::MemoryFiles;
    use vlie_xtask::ci::coverage::measure::junit_path;
    let root = Path::new("workspace");
    let mut fs = MemoryFiles::default();
    assert!(junit_path(root, &fs).is_err());
    let config = root.join(".config/nextest.toml");
    fs.insert(
        config.clone(),
        b"[profile.coverage.junit]\npath='results.xml'".to_vec(),
    );
    assert_eq!(
        junit_path(root, &fs).unwrap(),
        root.join("target/nextest/coverage/results.xml")
    );
    fs.insert(
        config.clone(),
        b"[store]\ndir='reports'\n[profile.coverage.junit]\npath='inner/results.xml'".to_vec(),
    );
    assert_eq!(
        junit_path(root, &fs).unwrap(),
        root.join("reports/coverage/inner/results.xml")
    );
    fs.insert(config.clone(), b"[profile.coverage]".to_vec());
    assert!(
        junit_path(root, &fs)
            .unwrap_err()
            .to_string()
            .contains("writes no results")
    );
    fs.insert(config, b"[invalid".to_vec());
    assert!(junit_path(root, &fs).is_err());
}

fn gold_job(
    suite: vlie_xtask_verify::verify::coverage_plan::Suite,
    shard: usize,
    shards: usize,
) -> vlie_xtask_verify::verify::coverage_plan::Job {
    use vlie_xtask_verify::verify::coverage_plan::{Job, Work};
    Job {
        name: "gold".to_owned(),
        work: Work::Gold {
            suite,
            language: "java".to_owned(),
            shard,
            shards,
        },
        mise: String::new(),
        sync: String::new(),
        tools: Default::default(),
        filter: String::new(),
        partition: String::new(),
        gold_fixtures: Vec::new(),
        edits: String::new(),
    }
}

#[test]
fn gold_fixture_shares_validate_shards_and_exact_planned_identities() {
    use vlie_xtask::ci::coverage::measure::gold_share;
    use vlie_xtask_verify::verify::coverage_plan::Suite;
    let inventory = |suite, language: &str| {
        assert_eq!(suite, Suite::Diagnostics);
        assert_eq!(language, "java");
        Ok(["a", "b", "c", "d", "e"].map(str::to_owned).to_vec())
    };
    assert_eq!(
        gold_share(&gold_job(Suite::Diagnostics, 2, 3), inventory).unwrap(),
        ["b", "e"]
    );
    for (shard, shards) in [(0, 3), (1, 0), (4, 3)] {
        assert!(
            gold_share(
                &gold_job(Suite::Diagnostics, shard, shards),
                |_, _| unreachable!()
            )
            .is_err()
        );
    }
    assert!(gold_share(&gold_job(Suite::Diagnostics, 6, 6), inventory).is_err());
    let mut explicit = gold_job(Suite::Diagnostics, 1, 1);
    explicit.gold_fixtures = vec!["e".to_owned(), "a".to_owned()];
    assert_eq!(gold_share(&explicit, inventory).unwrap(), ["e", "a"]);
    explicit.gold_fixtures.push("a".to_owned());
    assert!(gold_share(&explicit, inventory).is_err());
    explicit.gold_fixtures = vec!["unknown".to_owned()];
    assert!(gold_share(&explicit, inventory).is_err());
}

#[test]
fn command_gold_fixture_shares_require_the_independent_language() {
    use vlie_xtask::ci::coverage::measure::gold_share;
    use vlie_xtask_verify::verify::coverage_plan::{Suite, Work};
    let mut job = gold_job(Suite::Commands, 1, 1);
    assert!(gold_share(&job, |_, _| Ok(vec!["fixture.json".to_owned()])).is_err());
    let Work::Gold { language, .. } = &mut job.work else {
        unreachable!()
    };
    *language = "independent".to_owned();
    assert_eq!(
        gold_share(&job, |suite, language| {
            assert_eq!(suite, Suite::Commands);
            assert_eq!(language, "independent");
            Ok(vec!["fixture.json".to_owned()])
        })
        .unwrap(),
        ["fixture.json"]
    );
}

#[test]
fn layer_coverage_cannot_claim_a_share_the_harness_does_not_execute() {
    use vlie_xtask::ci::coverage::measure::gold_share;
    use vlie_xtask_verify::verify::coverage_plan::Suite;
    let inventory = |_, _: &str| Ok(["a", "b"].map(str::to_owned).to_vec());
    assert_eq!(
        gold_share(&gold_job(Suite::Layers, 1, 1), inventory).unwrap(),
        ["a", "b"]
    );
    assert!(gold_share(&gold_job(Suite::Layers, 1, 2), inventory).is_err());
    let mut explicit = gold_job(Suite::Layers, 1, 1);
    explicit.gold_fixtures.push("a".to_owned());
    assert!(gold_share(&explicit, inventory).is_err());
}

#[test]
fn coverage_matrix_has_stable_unique_artifacts_and_preserves_tool_needs() {
    use serde_json::json;
    use vlie_xtask::ci::coverage::job_matrix;
    use vlie_xtask_verify::verify::coverage_plan::{Job, Mode, Plan, Suite, Work};
    use vlie_xtask_verify::verify::jobs::TestTool;
    let mut unit = Job {
        name: "unit / first".to_owned(),
        work: Work::Unit {
            crates: vec!["a".to_owned()],
        },
        mise: "maven".to_owned(),
        sync: String::new(),
        tools: [TestTool::Maven].into(),
        filter: String::new(),
        partition: String::new(),
        gold_fixtures: Vec::new(),
        edits: String::new(),
    };
    let mut gold = gold_job(Suite::Diagnostics, 1, 1);
    gold.tools.insert(TestTool::Jdk);
    let mut plan = Plan {
        commit: "commit".to_owned(),
        tree: "tree".to_owned(),
        mode: Mode::Full,
        jobs: vec![],
        crates: Default::default(),
    };
    assert!(job_matrix(&plan).is_empty());
    unit.partition = "slice:1/2".to_owned();
    plan.jobs = vec![unit, gold];
    let matrix = job_matrix(&plan);
    assert_eq!(
        matrix[0],
        json!({"name":"unit / first", "part":"coverage-part-0", "mise":"maven", "sync":"", "tools":["maven"], "kind":"unit"})
    );
    assert_eq!(
        matrix[1],
        json!({"name":"gold", "part":"coverage-part-1", "mise":"", "sync":"", "tools":["jdk"], "kind":"gold"})
    );
}

#[test]
fn coverage_plan_rejects_ambiguous_jobs_and_invalid_unit_roots() {
    use std::collections::BTreeMap;
    use vlie_xtask::ci::coverage::measure::validate_plan;
    use vlie_xtask_verify::verify::coverage_plan::{CrateInfo, Mode, Plan, Suite, Work};
    let unit = |name: &str, crates: &[&str]| {
        let mut job = gold_job(Suite::Diagnostics, 1, 1);
        job.name = name.to_owned();
        job.work = Work::Unit {
            crates: crates.iter().map(|name| (*name).to_owned()).collect(),
        };
        job
    };
    let mut plan = Plan {
        commit: "c".to_owned(),
        tree: "t".to_owned(),
        mode: Mode::Full,
        jobs: vec![unit("unit", &["owner"])],
        crates: BTreeMap::from([("owner".to_owned(), CrateInfo::default())]),
    };
    assert!(validate_plan(&plan).is_ok());
    for job in [
        unit("unit", &[]),
        unit("unit", &["owner", "owner"]),
        unit("unit", &["unknown"]),
        unit("", &["owner"]),
    ] {
        plan.jobs = vec![job];
        assert!(validate_plan(&plan).is_err());
    }
    plan.jobs = vec![unit("same", &["owner"]), unit("same", &["owner"])];
    assert!(
        validate_plan(&plan)
            .unwrap_err()
            .to_string()
            .contains("duplicate or empty coverage job name")
    );
}

mod workflow {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;
    use std::process::{Command, Output};

    use serde_json::json;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_test_mocks::xtask_external::{ScriptedCalls, exit_status};
    use vlie_xtask::ci::coverage::{
        measure::{Capture, MeasureIo, Measurement},
        model::Part,
        source::Counted,
    };
    use vlie_xtask_core::filesystem::ReadFileSystem;
    use vlie_xtask_verify::verify::coverage_plan::{CrateInfo, Job, Mode, Plan, Suite, Work};

    struct Step {
        code: u8,
        stdout: Vec<u8>,
        writes: Vec<(&'static str, String)>,
    }

    fn step(stdout: impl AsRef<[u8]>) -> Step {
        Step {
            code: 0,
            stdout: stdout.as_ref().to_vec(),
            writes: Vec::new(),
        }
    }

    struct Script {
        files: MemoryFileSystem,
        calls: ScriptedCalls<(Command, Capture), Step>,
    }

    impl MeasureIo for Script {
        type Files = MemoryFileSystem;
        fn files(&mut self) -> &mut MemoryFileSystem {
            &mut self.files
        }
        fn execute(&mut self, command: Command, capture: Capture) -> anyhow::Result<Output> {
            if command.get_args().any(|arg| arg == "report") {
                assert_eq!(
                    self.files.read_text(Path::new("repo/verdict")).unwrap(),
                    "passed\n"
                );
            }
            let response = self
                .calls
                .call((command, capture))
                .expect("expected command");
            for (file, contents) in response.writes {
                self.files.put_file(file, contents);
            }
            Ok(Output {
                status: exit_status(response.code),
                stdout: response.stdout,
                stderr: Vec::new(),
            })
        }
    }

    fn fixture(work: Work, responses: Vec<Step>) -> (Plan, Script) {
        let mut files = MemoryFileSystem::default();
        files.put_file(
            "repo/Cargo.toml",
            "[package]\nname='root'\n[workspace]\nmembers=[]\n",
        );
        files.put_file(
            "repo/.config/test-jobs.toml",
            "[[group]]\nname='Root'\npackages=['root']\n[[gold]]\nname='Syntax'\ndiagnostics=[1]\n",
        );
        files.put_file(
            "repo/.config/nextest.toml",
            "[profile.coverage.junit]\npath='junit.xml'\n",
        );
        files.put_directory("repo/out");
        files.put_directory("repo/scratch");
        let job = Job {
            name: "Root".to_owned(),
            work,
            mise: String::new(),
            sync: String::new(),
            tools: BTreeSet::new(),
            filter: String::new(),
            partition: String::new(),
            gold_fixtures: Vec::new(),
            edits: String::new(),
        };
        let plan = Plan {
            commit: "commit".to_owned(),
            tree: "tree".to_owned(),
            mode: Mode::Full,
            jobs: vec![job],
            crates: BTreeMap::from([("root".to_owned(), CrateInfo::default())]),
        };
        (
            plan,
            Script {
                files,
                calls: ScriptedCalls::new(responses),
            },
        )
    }

    fn measurement<'a>(plan: &'a Plan, counted: &'a Counted) -> Measurement<'a> {
        Measurement {
            root: Path::new("repo"),
            plan,
            job: &plan.jobs[0],
            counted,
            out: Path::new("repo/out"),
            verdict: Some(Path::new("repo/verdict")),
            scratch: Path::new("repo/scratch"),
        }
    }

    fn exports() -> [Step; 2] {
        let mut json = step("");
        json.writes.push(("repo/scratch/export.json", serde_json::json!({"data":[{"functions":[{"count":1,"filenames":["src/lib.rs"],"regions":[[1,1,1,9,1,0,0,0]]}]}]}).to_string()));
        let mut lcov = step("");
        lcov.writes.push((
            "repo/scratch/export.lcov",
            "SF:src/lib.rs\nDA:1,1\nend_of_record\n".to_owned(),
        ));
        [json, lcov]
    }

    fn parts(script: &Script) -> Vec<Part> {
        script
            .files
            .children(Path::new("repo/out"))
            .unwrap()
            .iter()
            .map(|path| serde_json::from_str(&script.files.read_text(path).unwrap()).unwrap())
            .collect()
    }

    #[test]
    fn unit_measurement_checks_exact_execution_before_publishing_verdict_and_evidence() {
        for (case, expected) in [("contract", true), ("wrong", false)] {
            let listing = json!({"rust-suites":{"root":{"package-name":"root","testcases":{"contract":{"filter-match":{"status":"matches"}}}}}});
            let mut run = step("");
            run.writes.extend([("repo/target/nextest/coverage/junit.xml", format!("<testsuites tests='1' time='1'><testsuite name='root'><testcase name='{case}' time='1'/></testsuite></testsuites>")), ("repo/profiles/actual.profraw", "profile".to_owned())]);
            let mut responses = vec![
                step(b"LLVM_PROFILE_FILE=profiles/%p.profraw\0"),
                step(""),
                step(listing.to_string()),
                run,
            ];
            responses.extend(exports());
            let (plan, mut script) = fixture(
                Work::Unit {
                    crates: vec!["root".to_owned()],
                },
                responses,
            );
            let result = measurement(&plan, &Counted::default()).unit(&mut script);
            assert_eq!(result.is_ok(), expected, "{result:?}");
            assert_eq!(
                script.files.read_text(Path::new("repo/verdict")).is_ok(),
                expected
            );
            assert_eq!(parts(&script).len(), usize::from(expected));
            assert_eq!(script.calls.calls().len(), if expected { 6 } else { 4 });
        }
    }

    #[test]
    fn gold_measurement_separates_test_failure_from_export_failure_and_preserves_fixture_selection()
    {
        for (run_status, export_status) in [(0, 0), (1, 0), (0, 1)] {
            let runner = json!({"reason":"compiler-artifact","package_id":"path+file:///repo#root","target":{"name":"diagnostics","kind":["test"]},"profile":{"test":true},"executable":"runner"});
            let mut run = step("");
            run.code = run_status;
            run.writes
                .push(("repo/profiles/run.profraw", "profile".to_owned()));
            let mut responses = vec![
                step(b"LLVM_PROFILE_FILE=profiles/%p.profraw\0"),
                step(""),
                step(runner.to_string()),
                run,
            ];
            let mut exports = exports();
            exports[0].code = export_status;
            responses.extend(exports);
            let (plan, mut script) = fixture(
                Work::Gold {
                    suite: Suite::Diagnostics,
                    language: "java".to_owned(),
                    shard: 1,
                    shards: 1,
                },
                responses,
            );
            let result = measurement(&plan, &Counted::default())
                .gold(&mut script, &["Example.java".to_owned()]);
            assert_eq!(
                result.is_ok(),
                run_status == 0 && export_status == 0,
                "{result:?}"
            );
            assert_eq!(
                script
                    .files
                    .read_text(Path::new("repo/scratch/fixtures.txt"))
                    .unwrap(),
                "Example.java\n"
            );
            assert_eq!(
                script.files.read_text(Path::new("repo/verdict")).is_ok(),
                run_status == 0
            );
            assert_eq!(parts(&script).len(), usize::from(result.is_ok()));
            let runner = &script.calls.calls()[3].0;
            assert!(runner.get_envs().any(|(key, value)| key == "VLIE_GOLD_ONLY"
                && value == Some(Path::new("repo/scratch/fixtures.txt").as_os_str())));
        }
    }

    #[test]
    fn command_gold_measures_the_instrumented_client_and_engine() {
        let artifact = |name: &str, kind: &str, executable: &str| {
            json!({"reason":"compiler-artifact","package_id":"path+file:///repo#root",
                "target":{"name":name,"kind":[kind]},"profile":{"test":kind == "test"},
                "executable":executable})
            .to_string()
        };
        let mut run = step("");
        run.writes
            .push(("repo/profiles/run.profraw", "profile".to_owned()));
        let mut responses = vec![
            step(b"LLVM_PROFILE_FILE=profiles/%p.profraw\0"),
            step(""),
            step(artifact("commands", "test", "runner")),
            step(artifact("vlie", "bin", "target/debug/vlie")),
            step(artifact("vlied", "bin", "target/debug/vlied")),
            run,
        ];
        responses.extend(exports());
        let (mut plan, mut script) = fixture(
            Work::Gold {
                suite: Suite::Commands,
                language: "independent".to_owned(),
                shard: 1,
                shards: 1,
            },
            responses,
        );
        let fixture = "tests/commands/check/example.json";
        plan.jobs[0].gold_fixtures = vec![fixture.to_owned()];
        script.files.put_file("repo/Cargo.toml", "[package]\nname='vlie'\n[workspace]\nmembers=['crates/vlied','tests/crates/vlie-tests']\n[[bin]]\nname='vlie'\n");
        script.files.put_file(
            "repo/crates/vlied/Cargo.toml",
            "[package]\nname='vlied'\n[[bin]]\nname='vlied'\n",
        );
        script.files.put_file("repo/tests/crates/vlie-tests/Cargo.toml", "[package]\nname='vlie-tests'\n[package.metadata.vlie]\ntest-binaries=['vlie','vlied']\n");
        measurement(&plan, &Counted::default())
            .gold(&mut script, &[fixture.to_owned()])
            .unwrap();
        let calls = script.calls.calls();
        assert!(calls[2].0.get_args().any(|arg| arg == "commands"));
        let runner = &calls[5].0;
        for (name, value) in [
            ("VLIE_TEST_EXACT_BUILD", "1"),
            ("CARGO_BIN_EXE_vlie", "target/debug/vlie"),
            ("CARGO_BIN_EXE_vlied", "target/debug/vlied"),
        ] {
            assert!(
                runner.get_envs().any(
                    |(key, actual)| key == name && actual.is_some_and(|actual| actual == value)
                )
            );
        }
        assert_eq!(
            script
                .files
                .read_text(Path::new("repo/scratch/fixtures.txt"))
                .unwrap(),
            format!("{fixture}\n")
        );
        for (command, _) in &calls[6..] {
            let args: Vec<_> = command.get_args().collect();
            for object in ["runner", "target/debug/vlie", "target/debug/vlied"] {
                assert!(
                    args.windows(2)
                        .any(|pair| pair[0] == "--object" && pair[1] == object)
                );
            }
        }
        assert_eq!(parts(&script).len(), 1);
    }
}
