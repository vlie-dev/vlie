// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compiler-backed benchmark workload and result contract tests.

use vlie_test_support as _;

mod api_change {
    use std::path::Path;
    use vlie_bench::bench::api_change::{SCENARIOS, compiler_errors};

    #[test]
    fn a_script_keeps_the_parameters_and_adds_one() {
        assert_eq!(
            SCENARIOS[0].script(),
            "tx.change_signature('org.awaitility.core.ConditionFactory#timeoutMessage', \
             name='describeTimeout', parameters=['#0', 'boolean always = false'])"
        );
        assert_eq!(
            SCENARIOS[1].script(),
            "tx.change_signature('org.zalando.logbook.HttpRequest#withBody', \
             name='withBuffering', parameters=['int limit = 0'])"
        );
        assert_eq!(
            SCENARIOS[2].script(),
            "tx.change_signature('org.jdbi.v3.core.spi.JdbiPlugin#customizeJdbi', \
             name='setUpJdbi')"
        );
    }

    #[test]
    fn a_compiler_error_counts_once_however_often_the_build_prints_it() {
        let log = "[INFO] x\n[ERROR] /w/a/A.java:[3,4] cannot find symbol\n\
                   [ERROR] file:///w/b/B.kt:5:6 Unresolved reference 'c'.\n\
                   [ERROR] /w/a/A.java:[3,4] cannot find symbol\n\
                   [ERROR] Failed to execute goal\n";
        let errors = compiler_errors(log, Path::new("/w"));
        let errors: Vec<&str> = errors.iter().map(String::as_str).collect();
        assert_eq!(
            errors,
            [
                "a/A.java:[3,4] cannot find symbol",
                "b/B.kt:5:6 Unresolved reference 'c'."
            ]
        );
    }
}

mod text_change {
    use vlie_bench::bench::api_change::text::{Added, TextChange, edit, matching_lines};

    const CHANGE: TextChange<'_> = TextChange {
        old_name: "run",
        new_name: "execute",
        added: Some(Added {
            java_parameter: "boolean urgent",
            kotlin_parameter: "urgent: Boolean",
            argument: "false",
        }),
    };

    #[test]
    fn declarations_calls_and_references_change_by_their_shape() {
        for (kotlin, before, after) in [
            (false, "int run() {", "int execute(boolean urgent) {"),
            (
                false,
                "List<A> run(int a) {",
                "List<A> execute(int a, boolean urgent) {",
            ),
            (false, "return run(1);", "return execute(1, false);"),
            (false, "x -> run(x)", "x -> execute(x, false)"),
            (false, "a.run(\")\");", "a.execute(\")\", false);"),
            (false, "{@link A#run(int)}", "{@link A#execute(int)}"),
            (
                false,
                "a.run(b.run(1));",
                "a.execute(b.execute(1, false), false);",
            ),
            (false, "f(A::run);", "f(A::execute);"),
            (
                true,
                "override fun run(a: Int)",
                "override fun execute(a: Int, urgent: Boolean)",
            ),
            (true, "= a.run()", "= a.execute(false)"),
        ] {
            assert_eq!(
                edit(before, kotlin, &CHANGE).as_deref(),
                Some(after),
                "{before}"
            );
        }
    }

    #[test]
    fn a_change_that_keeps_the_parameters_only_renames() {
        let change = TextChange {
            added: None,
            ..CHANGE
        };
        assert_eq!(
            edit("int run() { return a.run(b::run); }", false, &change).as_deref(),
            Some("int execute() { return a.execute(b::execute); }")
        );
    }

    #[test]
    fn another_word_is_no_match() {
        assert_eq!(edit("rerun(); runner(); run2();", false, &CHANGE), None);
        assert_eq!(matching_lines("rerun\na.run()\nrun\n", "run").count(), 2);
    }
}

mod check {
    use vlie_bench::bench::check::{
        CheckArgs, cold_is_valid, parse, phase_rows, run, validate_cold,
    };
    use vlie_bench_harness::record::{Figure, ProjectRecord, Stats, Unit};

    #[test]
    fn cold_comparison_rejects_inversion_and_warm_spread() {
        let warm = Stats { min: 2.0, max: 3.0 };
        for (minimum, valid) in [
            (1.0, false),
            (2.0, false),
            (2.5, false),
            (3.0, false),
            (3.1, true),
        ] {
            assert_eq!(
                cold_is_valid(
                    Stats {
                        min: minimum,
                        max: minimum
                    },
                    warm
                ),
                valid,
                "cold minimum {minimum}"
            );
            let project = |samples| ProjectRecord {
                language: None,
                name: "probe".to_string(),
                invalid_reason: None,
                figures: vec![Figure::new("total", Unit::Seconds, samples)],
            };
            let mut cold = project(vec![minimum]);
            validate_cold(&mut cold, &project(vec![warm.min, warm.max])).unwrap();
            assert_eq!(
                cold.invalid_reason.is_none(),
                valid,
                "cold minimum {minimum}"
            );
            assert_eq!(!cold.figures.is_empty(), valid, "cold minimum {minimum}");
        }
    }

    #[test]
    fn phase_report_omits_invalid_projects_and_projects_without_phase_data() {
        let project = |name: &str, figures| ProjectRecord {
            language: None,
            name: name.to_string(),
            invalid_reason: None,
            figures,
        };
        let mut invalid = project("invalid", Vec::new());
        invalid.invalid_reason = Some("cold condition failed".to_string());
        let valid = project(
            "valid",
            vec![Figure::new("phase:parse", Unit::Seconds, vec![1.0])],
        );
        let without_phases = project(
            "no phases",
            vec![Figure::new("total", Unit::Seconds, vec![2.0])],
        );
        assert_eq!(
            phase_rows(&[invalid, valid, without_phases]),
            vec!["  valid              parse 1.000s (0.0%)"]
        );
    }

    #[test]
    fn parse_reads_a_joined_prefetch() {
        let stderr = "\
    Analyzed 3 file(s), 120 line(s), 0.1 MiB source; 4 classpath jar(s), 9.0 MiB.
    Cold run 1.500s = workspace 0.100s + classpath 0.200s + shared warmup 0.050s + prefetch 0.010s + analysis 1.140s, prefetch joined before analysis. No build-system invocation.
      analysis 1.140s = stub decode 0.140s (12%) + file analysis 1.000s (120 lines/s analyzed).
    ";
        // Above one worker there is no phase record.
        assert!(parse(stderr).unwrap().prefetch_joined);
        let recorded = format!("{stderr}  prefetch joined=true\n");
        assert!(parse(&recorded).unwrap().prefetch_joined);
        for (case, report) in [
            (
                "the Cold run line does not state the join",
                recorded.replace(", prefetch joined before analysis", ""),
            ),
            (
                "the two records disagree",
                recorded.replace("joined=true", "joined=false"),
            ),
            (
                "the record is malformed",
                recorded.replace("joined=true", "joined=yes"),
            ),
            (
                "the size of the source isn't stated",
                stderr.replace("Analyzed 3 file(s)", "Read 3 file(s)"),
            ),
            (
                "no file was analyzed",
                stderr.replace("Analyzed 3 file(s)", "Analyzed 0 file(s)"),
            ),
        ] {
            assert!(parse(&report).is_err(), "{case}");
        }
    }

    #[test]
    fn parse_reads_the_check_report() {
        let stderr = "\
    Analyzed 3 file(s), 120 line(s), 0.1 MiB source; 4 classpath jar(s), 9.0 MiB.
    Cold run 1.500s = workspace 0.100s + classpath 0.200s + shared warmup 0.050s + prefetch 0.010s + analysis 1.140s, prefetch left in the background. No build-system invocation.
      analysis 1.140s = stub decode 0.140s (12%) + file analysis 1.000s (120 lines/s analyzed).
    Phase totals (self time; counted work):
      phase lexing 0.010000s files_lexed=3 tokens_lexed=900
      phase parsing 0.020000s full_parses=3
      prefetch joined=false
    Memos: 4096 bytes in 12 memo(s), inline size and metadata only.
    ";
        let sample = parse(stderr).unwrap();
        assert_eq!(sample.files, 3.0);
        assert_eq!(sample.lines, 120.0);
        assert_eq!(sample.jars, 4.0);
        assert!(!sample.prefetch_joined);
        assert_eq!(sample.total, 1.5);
        assert_eq!(sample.file_analysis, 1.0);
        assert_eq!(sample.stub_decode, 0.14);
        assert_eq!(sample.memos, Some(4096.0));
        assert_eq!(sample.phases.len(), 2);
        assert_eq!(sample.phases[0].name, "lexing");
        assert_eq!(
            sample.phases[0].counts[1],
            ("tokens_lexed".to_string(), 900.0)
        );
    }

    #[test]
    fn run_rejects_zero_runs() {
        let args = CheckArgs {
            project: None,
            runs: 0,
            cold: false,
            jobs: None,
            label: None,
            checks_only: false,
        };
        assert!(run(&args).unwrap_err().to_string().contains("--runs"));
    }
}

mod daemon {
    use vlie_bench::bench::daemon::select_projects;
    use vlie_bench::bench::probe;

    #[test]
    fn daemon_selection_keeps_the_five_required_projects_including_mixed_pmd() {
        let root = tempfile::tempdir().unwrap();
        let corpus = root.path().join("tests/.cache/check-corpus");
        for probe in probe::PROBES {
            std::fs::create_dir_all(corpus.join(probe.name)).unwrap();
        }
        let selected = select_projects(root.path()).unwrap();
        let names: Vec<_> = selected
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["disruptor", "hikaricp", "vavr", "jackson-databind", "pmd"]
        );
        assert_eq!(selected[4].language, Some(probe::ProbeLanguage::Mixed));
        std::fs::remove_dir(corpus.join("pmd")).unwrap();
        assert!(select_projects(root.path()).is_err());
    }
}

mod edit {
    use std::path::Path;
    use std::time::Duration;
    use vlie_bench::bench::edit::{
        EDIT_BUDGET, EditArgs, EditKind, default_label, edit, measure_project, median_with_a_body,
        over_budget, parse_open, representative_file, rerun_figures, run,
    };
    use vlie_bench::bench::probe::{self, Selected};
    use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
    use vlie_runtime::counters::WorkCount;

    const SOURCE: &str = "class A {\n    int f() {\n        return 1;\n    }\n}\n";

    #[test]
    fn kotlin_probe_selects_and_edits_a_block_function() {
        let project = tempfile::tempdir().unwrap();
        let src = project.path().join("src/main/kotlin");
        std::fs::create_dir_all(&src).unwrap();
        let file = src.join("A.kt");
        let source = "fun expression() = 1\nfun `a name`() { return }\n";
        std::fs::write(&file, source).unwrap();
        let chosen = representative_file(project.path()).unwrap().unwrap();
        assert_eq!(chosen, file.canonicalize().unwrap());
        assert_eq!(
            edit(&chosen, source, EditKind::Body).unwrap(),
            "fun expression() = 1\nfun `a name`() { val vlieBenchEdit = 0; return }\n"
        );
        assert!(
            edit(&chosen, source, EditKind::Signature)
                .unwrap()
                .contains("`a nameVlieBench`()")
        );
    }

    /// A source that can't be read fails the choice, and one that isn't UTF-8 has
    /// no body to edit.
    #[test]
    fn an_unreadable_source_fails_the_choice_of_the_file_to_edit() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("A.java");
        std::fs::write(&file, SOURCE).unwrap();
        let binary = dir.path().join("B.java");
        std::fs::write(&binary, [0xff; 64]).unwrap();
        let chosen = |paths: &[&Path]| median_with_a_body(paths.iter().copied());

        assert_eq!(chosen(&[&file, &binary]).unwrap(), Some(file.clone()));
        assert_eq!(chosen(&[&binary]).unwrap(), None);
        let missing = dir.path().join("C.java");
        let error = chosen(&[&file, &missing]).unwrap_err();
        assert!(error.to_string().contains("C.java"), "{error:#}");
    }

    #[test]
    fn kotlin_member_function_edit_and_expression_only_file() {
        let member = "class Box {\n    fun value(): Int {\n        return 1\n    }\n}\n";
        assert_eq!(
            edit(Path::new("Box.kt"), member, EditKind::Body).unwrap(),
            "class Box {\n    fun value(): Int { val vlieBenchEdit = 0;\n        return 1\n    }\n}\n"
        );
        assert!(
            edit(Path::new("Box.kt"), member, EditKind::Signature)
                .unwrap()
                .contains("fun valueVlieBench(): Int")
        );
        assert_eq!(
            edit(
                Path::new("I.kt"),
                "interface I { fun f(): Int }\nfun g() = 1\n",
                EditKind::Body
            ),
            None
        );
    }

    #[test]
    fn representative_file_selects_only_loaded_workspace_files() {
        let project = tempfile::tempdir().unwrap();
        let included = project.path().join("app/src/main/kotlin");
        let build_pkg = included.join("build");
        let build_out = project.path().join("app/build");
        let resources = project.path().join("app/src/test/resources");
        std::fs::create_dir_all(&build_pkg).unwrap();
        std::fs::create_dir_all(&build_out).unwrap();
        std::fs::create_dir_all(&resources).unwrap();

        // Smallest file (in workspace, no block body), median files (on disk in
        // test resources and build output, both outside the loaded workspace),
        // and largest file (in workspace under a real package named `build`).
        std::fs::write(included.join("ExprOnly.kt"), "fun e() = 1\n").unwrap();
        std::fs::write(
            resources.join("Fixture.kt"),
            "fun fixtureMedian() {\n    return\n}\n",
        )
        .unwrap();
        std::fs::write(
            build_out.join("Generated.kt"),
            "fun generatedMedian() {\n    return\n}\n",
        )
        .unwrap();
        let app = build_pkg.join("App.kt");
        let app_source = "package build\nclass App {\n    fun run() {\n        val value = 1 + 2 + 3\n    }\n}\n";
        std::fs::write(&app, app_source).unwrap();

        let model = serde_json::json!({
            "version": 2,
            "build_system": "gradle",
            "modules": [{
                "id": ":app",
                "path": "app",
                "source_roots": [{
                    "path": included.to_string_lossy(),
                    "kind": "source",
                    "language": "kotlin",
                    "generated": false
                }],
                "dependencies": []
            }]
        });
        std::fs::create_dir_all(project.path().join(".vlie")).unwrap();
        std::fs::write(project.path().join(".vlie/project.json"), model.to_string()).unwrap();

        let chosen = representative_file(project.path()).unwrap().unwrap();
        assert_eq!(chosen, app.canonicalize().unwrap());

        // Opening the analysis session afterwards must find the exact discovered
        // file in `session.files()`.
        let session = vlied_check::Session::open(project.path(), None, Some(1), |_| {}).unwrap();
        let loaded: Vec<_> = session.files().iter().map(|&id| session.path(id)).collect();
        assert_eq!(loaded.len(), 2, "{loaded:?}");
        assert!(loaded.contains(&chosen.as_path()), "{loaded:?}");
        assert_eq!(
            edit(&chosen, app_source, EditKind::Body).unwrap(),
            "package build\nclass App {\n    fun run() { val vlieBenchEdit = 0;\n        val value = 1 + 2 + 3\n    }\n}\n"
        );
    }

    /// REQ-7061: fresh-process open runs must finish before `vlied_check::Session::open`
    /// starts classpath prefetch and asynchronous stub-cache writes.
    #[test]
    fn measure_project_runs_open_before_opening_the_edit_session() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src/main/kotlin");
        std::fs::create_dir_all(&src).unwrap();
        let file = src.join("Main.kt");
        std::fs::write(&file, "fun main() {\n    val x = 1\n}\n").unwrap();

        let project = Selected {
            name: "kotlin-probe".to_string(),
            language: Some(probe::ProbeLanguage::Kotlin),
            dir: tmp.path().to_path_buf(),
            question: "test",
            expect_movement: true,
        };

        let phases = std::cell::RefCell::new(Vec::new());
        let (_, record) = measure_project(
            &project,
            |chosen| {
                assert_eq!(chosen, file.canonicalize().unwrap().as_path());
                phases.borrow_mut().push("open");
                Ok(vec![Figure::new("open:total", Unit::Seconds, vec![0.1])])
            },
            |chosen| {
                assert_eq!(*phases.borrow(), vec!["open"]);
                let session =
                    vlied_check::Session::open(&project.dir, None, Some(1), |_| {}).unwrap();
                assert!(
                    session.files().iter().any(|&id| session.path(id) == chosen),
                    "discovered file must be in the loaded session"
                );
                phases.borrow_mut().push("edit");
                Ok(vec![Figure::new("body:file", Unit::Seconds, vec![0.01])])
            },
        )
        .unwrap()
        .unwrap();

        assert_eq!(phases.into_inner(), vec!["open", "edit"]);
        assert_eq!(record.language, Some(probe::ProbeLanguage::Kotlin));
        assert!(record.figure("open:total").is_some());
        assert!(record.figure("body:file").is_some());

        // A project with no block body is skipped before open or edit runs.
        let empty = tempfile::tempdir().unwrap();
        let empty_src = empty.path().join("src/main/kotlin");
        std::fs::create_dir_all(&empty_src).unwrap();
        std::fs::write(empty_src.join("OnlyExpr.kt"), "fun f() = 1\n").unwrap();
        let skipped = Selected {
            name: "empty".to_string(),
            language: Some(probe::ProbeLanguage::Kotlin),
            dir: empty.path().to_path_buf(),
            question: "test",
            expect_movement: true,
        };
        let result = measure_project(
            &skipped,
            |_| panic!("open must not run when no editable file exists"),
            |_| panic!("edit must not run when no editable file exists"),
        )
        .unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn a_body_edit_adds_a_statement_inside_the_first_body() {
        let edited = edit(Path::new("A.java"), SOURCE, EditKind::Body).unwrap();
        assert_eq!(
            edited,
            "class A {\n    int f() { int vlieBenchEdit = 0;\n        return 1;\n    }\n}\n"
        );
    }

    #[test]
    fn a_signature_edit_renames_the_first_method() {
        let edited = edit(Path::new("A.java"), SOURCE, EditKind::Signature).unwrap();
        assert!(edited.contains("int fVlieBench()"), "{edited}");
    }

    #[test]
    fn a_file_without_a_body_has_no_edit() {
        assert_eq!(
            edit(
                Path::new("I.java"),
                "interface I { void f(); }\n",
                EditKind::Body
            ),
            None
        );
    }

    #[test]
    fn a_figure_within_the_budget_passes_and_one_over_fails() {
        assert!(EDIT_BUDGET.admits(0.049));
        assert!(EDIT_BUDGET.admits(0.050));
        assert!(!EDIT_BUDGET.admits(0.051));
    }

    #[test]
    fn check_names_each_project_over_the_budget_or_unmeasured() {
        let project = |name: &str, samples: &[f64]| ProjectRecord {
            language: None,
            invalid_reason: None,
            name: name.to_string(),
            figures: vec![Figure::new("body:file", Unit::Seconds, samples.to_vec())],
        };
        let mut absent = project("absent", &[]);
        absent.figures.clear();
        let record = Record {
            kind: "edit".to_string(),
            label: "t".to_string(),
            gated: true,
            conditions: Conditions::current("debug", None, false),
            projects: vec![
                project("fast", &[0.010]),
                project("slow", &[0.080, 0.090]),
                project("empty", &[]),
                absent,
            ],
        };
        let edited = vec![
            ("fast".to_string(), "A.java".to_string()),
            ("slow".to_string(), "B.java".to_string()),
        ];
        assert_eq!(
            over_budget(&record, &edited),
            [
                "slow (B.java): body:file 80.0 ms, budget 50 ms",
                "empty (?): body:file missing, budget 50 ms",
                "absent (?): body:file missing, budget 50 ms",
            ]
        );
    }

    #[test]
    fn the_default_label_names_the_diagnostic_mode() {
        assert_eq!(default_label("warm", false), "edit-warm");
        assert_eq!(default_label("warm", true), "edit-warm-all-diagnostics");
    }

    #[test]
    fn all_diagnostics_enables_an_off_by_default_kind() {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("A.java"), SOURCE).unwrap();
        let kind = vlie_diagnostics::DiagnosticKind::ALL
            .iter()
            .copied()
            .find(|k| k.configurable() && !k.enabled_by_default() && k.javac_lint().is_none())
            .expect("an off-by-default kind");
        let mut session = vlied_check::Session::open(tmp.path(), None, Some(1), |_| {}).unwrap();
        let file = session.files()[0];
        let on = |session: &vlied_check::Session| {
            vlie_salsa::check_enabled(session.database(), file, kind)
        };
        assert!(!on(&session), "{}", kind.code());
        session.enable_all_diagnostics();
        assert!(on(&session), "{}", kind.code());
    }

    #[test]
    fn parse_open_reads_total_and_analysis() {
        let stderr = "Cold run 2.000s = workspace 0.5s + classpath 0.5s + shared warmup 0.1s + prefetch 0.1s + analysis 0.800s.";
        let (total, analysis) = parse_open(stderr).unwrap();
        assert_eq!(total, Duration::from_secs(2));
        assert_eq!(analysis, Duration::from_millis(800));
    }

    #[test]
    fn session_open_reports_missing_archive_warnings_to_bench_edit() {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("A.java"), SOURCE).unwrap();
        let missing = tmp.path().join("libs/missing-1.0.jar");
        let model = serde_json::json!({
            "version": 2,
            "modules": [{
                "id": ":app",
                "path": ".",
                "source_roots": [{
                    "path": src.to_string_lossy(),
                    "kind": "source",
                    "language": "java",
                    "generated": false
                }],
                "dependencies": [{
                    "id": "g:missing:1.0",
                    "group": "g",
                    "artifact": "missing",
                    "version": "1.0",
                    "path": missing.to_string_lossy(),
                    "scope": "compile"
                }]
            }]
        });
        std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
        std::fs::write(tmp.path().join(".vlie/project.json"), model.to_string()).unwrap();

        let mut warnings = Vec::new();
        let _session = vlied_check::Session::open(tmp.path(), None, Some(1), |warning| {
            warnings.push(format!("warning: {warning}"));
        })
        .unwrap();
        assert_eq!(
            warnings,
            vec![format!("warning: JAR not found: {}", missing.display())]
        );
    }

    #[test]
    fn rerun_figures_separate_file_and_project_scopes() {
        let count = WorkCount {
            phase: vlie_runtime::counters::AnalysisPhase::Inference,
            name: "bodies_inferred",
            value: 3,
        };
        let file = rerun_figures("body", "file", &[count]);
        let project = rerun_figures("body", "project", &[count]);
        assert_eq!(file[0].name, "body:file:rerun:inference:bodies_inferred");
        assert_eq!(
            project[0].name,
            "body:project:rerun:inference:bodies_inferred"
        );
    }

    #[test]
    fn run_rejects_zero_runs() {
        let args = EditArgs {
            project: None,
            runs: 0,
            cold: false,
            jobs: None,
            all_diagnostics: false,
            check: false,
            label: None,
            checks_only: false,
        };
        assert!(run(args).unwrap_err().to_string().contains("--runs"));
    }
}

mod flow {
    use vlie_bench::bench::flow::{
        FlowArgs, PASSES, PERCENTILES, measure, measure_on_analysis_stack,
    };
    use vlie_bench::bench::probe::Selected;
    use vlie_bench_harness::record::Figure;
    use vlie_bench_interactive::lsp::percentile;

    #[test]
    fn percentile_takes_the_nearest_rank() {
        let samples: Vec<f64> = (1..=100).rev().map(f64::from).collect();
        assert_eq!(percentile(&samples, 0.50), 50.0);
        assert_eq!(percentile(&samples, 0.95), 95.0);
        assert_eq!(percentile(&samples, 0.99), 99.0);
        assert_eq!(percentile(&samples, 1.0), 100.0);
        assert_eq!(percentile(&[7.0], 0.5), 7.0);
        assert!(percentile(&[], 0.5).is_nan());
    }

    #[test]
    fn the_budgets_are_the_requirements_numbers() {
        let budgets: Vec<f64> = PASSES.iter().map(|pass| pass.budget * 1000.0).collect();
        assert_eq!(budgets, [1.0, 0.5, 0.5, 0.1]);
    }

    /// A project of one Java and one Kotlin file has a body in each, and every
    /// pass reports every percentile once per run.
    #[test]
    fn measure_times_every_pass_on_a_java_and_a_kotlin_body() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("A.java"),
            "class A { int f(int n) { int x; if (n > 0) { x = 1; } else { x = 2; } return x; } }\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("B.kt"),
            "fun g(n: Int): Int { val x: Int; if (n > 0) { x = 1 } else { x = 2 }; return x }\n",
        )
        .unwrap();
        let project = Selected {
            language: None,
            name: "tiny".to_string(),
            dir: dir.path().to_path_buf(),
            question: "",
            expect_movement: true,
        };
        let args = FlowArgs {
            project: None,
            runs: 2,
            jobs: Some(1),
            label: None,
        };
        let figures = measure(&project, &args).unwrap();
        let bodies = figures.iter().find(|f| f.name == "bodies").unwrap();
        assert_eq!(bodies.samples[0], 3.0, "{bodies:?}");
        for pass in &PASSES {
            for (label, _) in PERCENTILES {
                let figure = figures
                    .iter()
                    .find(|f| f.name == format!("{}:{label}", pass.name))
                    .unwrap();
                assert_eq!(figure.samples.len(), 2);
            }
        }
    }

    fn project_of(files: &[(&str, &str)]) -> (tempfile::TempDir, Selected) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let project = Selected {
            language: None,
            name: "tiny".to_string(),
            dir: dir.path().to_path_buf(),
            question: "",
            expect_movement: true,
        };
        (dir, project)
    }

    fn args() -> FlowArgs {
        FlowArgs {
            project: None,
            runs: 1,
            jobs: Some(1),
            label: None,
        }
    }

    fn body_count(figures: &[Figure]) -> f64 {
        figures.iter().find(|f| f.name == "bodies").unwrap().samples[0]
    }

    /// An abstract method and a field without an initializer have no body, so
    /// they are not timed as one.
    #[test]
    fn a_declaration_with_no_body_is_not_counted() {
        let (_dir, project) = project_of(&[(
            "A.java",
            "abstract class A { int field; abstract int f(); interface I { void g(); } int h() { return 1; } }\n",
        )]);
        let figures = measure_on_analysis_stack(&project, &args()).unwrap();
        // `h` and the default constructor have bodies.
        assert_eq!(body_count(&figures), 2.0);
    }

    /// A body nested to the depth budget lowers on the measuring thread's
    /// stack, which the main thread's would overflow.
    #[test]
    fn a_deeply_nested_body_is_measured() {
        let depth = 1_500;
        let mut text = String::from("class A { void f(int n) {\n");
        text.push_str(&"if (n > 0) {\n".repeat(depth));
        text.push_str(&"}\n".repeat(depth));
        text.push_str("} }\n");
        let (_dir, project) = project_of(&[("A.java", &text)]);
        let figures = measure_on_analysis_stack(&project, &args()).unwrap();
        assert_eq!(body_count(&figures), 2.0);
    }
}

mod format {
    use rowan::{TextRange, TextSize};
    use vlie_bench::bench::format::{
        METHODS, Workload, generated, generated_workload, load, measure, tree,
    };
    use vlie_core::Language;
    use vlie_formatter::{FormatOptions, format_range, format_source};

    /// The default workload is at least 1,000 lines, and the formatter
    /// rewrites every method of it, so a pass that returned its input
    /// unchanged would not be measured as formatting.
    #[test]
    fn the_generated_files_are_a_thousand_lines_that_need_formatting() {
        for language in [Language::Java, Language::Kotlin] {
            let (input, expected) = generated(language);
            assert!(input.lines().count() >= 1_000, "{language:?}");
            assert_eq!(input.matches("a  +  b").count(), METHODS, "{language:?}");
            let printed = format_source(&input, language, &FormatOptions::default()).unwrap();
            assert_eq!(printed.code, expected, "{language:?}");
        }
    }

    /// The range request of each default workload lands on a statement that
    /// needs formatting, so the `range` figure times a request that edits.
    #[test]
    fn the_range_request_of_a_generated_file_produces_an_edit() {
        for language in [Language::Java, Language::Kotlin] {
            let workload = generated_workload("generated", language);
            let target = TextSize::try_from(workload.target).unwrap();
            let root = tree(&workload.text, language);
            let edit = format_range(
                &root,
                &workload.text,
                TextRange::empty(target),
                language,
                &FormatOptions::default(),
            )
            .unwrap()
            .expect("the target statement needs formatting");
            assert!(edit.new_text.contains("a + b"), "{language:?}");
        }
    }

    /// A range request in a script edits the script's statement, which a
    /// source file has none of at its top level.
    #[test]
    fn a_range_request_in_a_script_edits_its_top_level_statement() {
        let text = "println(1  +  2)\n";
        let edit = format_range(
            &tree(text, Language::KotlinScript),
            text,
            TextRange::empty(TextSize::new(11)),
            Language::KotlinScript,
            &FormatOptions::default(),
        )
        .unwrap()
        .expect("the statement needs formatting");
        assert!(edit.new_text.contains("1 + 2"), "{}", edit.new_text);
    }

    #[test]
    fn measure_takes_one_sample_per_run() {
        let workload = Workload {
            name: "tiny".to_string(),
            text: "class A {}\n".to_string(),
            language: Language::Java,
            target: 0,
        };
        let figures = measure(&workload, 3).unwrap();
        assert_eq!(figures[0].samples.len(), 3);
        assert_eq!(figures[1].samples.len(), 3);
        assert_eq!(figures[2].samples, [1.0]);
    }

    #[test]
    fn a_file_is_formatted_in_the_language_its_extension_names() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("build.gradle.kts");
        std::fs::write(&script, "println(1)\n").unwrap();
        assert_eq!(load(&script).unwrap().language, Language::KotlinScript);
        let other = dir.path().join("notes.txt");
        std::fs::write(&other, "").unwrap();
        assert!(load(&other).is_err());
    }

    #[test]
    fn load_places_range_target_on_a_utf8_char_boundary() {
        let dir = tempfile::tempdir().unwrap();
        for (name, source) in [
            ("Utf8.java", "class A {String s=\"ééééééééééééééé\";}\n"),
            ("Utf8.kt", "val s = \"ééééééééééé\"\n"),
        ] {
            let file = dir.path().join(name);
            std::fs::write(&file, source).unwrap();
            let mid = source.len() / 2;
            assert!(
                !source.is_char_boundary(mid),
                "{name}: expected midpoint {mid} inside a multi-byte character"
            );
            let workload = load(&file).unwrap();
            assert!(workload.text.is_char_boundary(workload.target), "{name}");
            assert!(workload.target < mid, "{name}");
            assert!(measure(&workload, 1).is_ok(), "{name}");
        }
    }
}

mod infer {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use parking_lot::Mutex;

    use std::sync::Arc;
    use vlie_bench::bench::infer::{
        BUDGET, InferArgs, PERCENTILES, build_record, collect_bodies, measure_on_analysis_stack,
        render_report, time_bodies,
    };
    use vlie_bench::bench::probe::Selected;
    use vlie_bench_harness::record::{Conditions, Figure, Record};
    use vlie_salsa::VlieDatabase;

    fn project_of(files: &[(&str, &str)]) -> (tempfile::TempDir, Selected) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let project = Selected {
            language: None,
            name: "tiny".to_string(),
            dir: dir.path().to_path_buf(),
            question: "",
            expect_movement: true,
        };
        (dir, project)
    }

    fn args(runs: usize) -> InferArgs {
        InferArgs {
            project: None,
            runs,
            jobs: Some(1),
            label: None,
        }
    }

    fn body_count(figures: &[Figure]) -> f64 {
        figures.iter().find(|f| f.name == "bodies").unwrap().samples[0]
    }

    #[test]
    fn the_budget_is_the_requirements_number() {
        assert_eq!(BUDGET * 1000.0, 1.0);
    }

    /// A project of one Java and one Kotlin file has bodies in both languages,
    /// and every percentile reports one finite sample per run.
    #[test]
    fn measure_times_a_java_and_a_kotlin_body() {
        let (_dir, project) = project_of(&[
            (
                "A.java",
                "class A { int f(int n) { int x = n + 1; return x; } }\n",
            ),
            ("B.kt", "fun g(n: Int): Int { val x = n + 1; return x }\n"),
        ]);
        let figures = measure_on_analysis_stack(&project, &args(2)).unwrap();
        // `A.f`, `A`'s default constructor, and `g` each have a body.
        assert_eq!(body_count(&figures), 3.0);
        for (label, _) in PERCENTILES {
            let figure = figures
                .iter()
                .find(|f| f.name == format!("infer:{label}"))
                .unwrap();
            assert_eq!(figure.samples.len(), 2);
            assert!(figure.samples.iter().all(|s| s.is_finite() && *s >= 0.0));
        }
    }

    /// Abstract methods, interface declarations without bodies, and fields
    /// without initializers are not counted as bodies in Java or Kotlin.
    #[test]
    fn a_declaration_with_no_body_is_not_counted() {
        let (_dir, java_project) = project_of(&[(
            "A.java",
            "abstract class A { int field; abstract int f(); interface I { void g(); } int h() { return 1; } }\n",
        )]);
        let java_figures = measure_on_analysis_stack(&java_project, &args(1)).unwrap();
        // `h` and the default constructor have bodies.
        assert_eq!(body_count(&java_figures), 2.0);

        let (_dir, kt_project) = project_of(&[(
            "B.kt",
            "interface I { fun f(): Int }\nabstract class C { abstract val p: Int; abstract fun g(): Int; fun h(): Int = 1 }\n",
        )]);
        let session = vlied_check::Session::open(&kt_project.dir, None, Some(1), |_| {}).unwrap();
        let db = session.database();
        let bodies = collect_bodies(db, session.files());
        let names: Vec<String> = bodies
            .iter()
            .map(|&(source, func)| {
                let tree = vlie_item_tree::queries::item_tree(db, source);
                func.function_item(db, tree)
                    .map(|f| f.name.to_string())
                    .unwrap_or_else(|| format!("{:?}", func.owner(db)))
            })
            .collect();
        // Only `h` has a body; `I.f`, `C.p`, and `C.g` are excluded.
        assert_eq!(names, vec!["h"]);
        let kt_figures = measure_on_analysis_stack(&kt_project, &args(1)).unwrap();
        assert_eq!(body_count(&kt_figures), 1.0);
    }

    /// Every sampled body executes cold on every run — including a Kotlin
    /// callee whose omitted return type was already read by an earlier caller,
    /// mutually recursive cycles, inferred properties, and Java anonymous
    /// classes — proven per body on the same database via distinct `Arc`
    /// allocations (no global counters).
    #[test]
    fn every_sampled_body_executes_cold_including_linked_callers_and_cycles() {
        let (_dir, project) = project_of(&[
            (
                "CallerCallee.kt",
                concat!(
                    "fun caller() = callee()\n",
                    "fun callee() = 1\n",
                    "fun cycleA() = cycleB()\n",
                    "fun cycleB() = cycleA()\n",
                    "val propA = propB\n",
                    "val propB = 42\n",
                ),
            ),
            (
                "Anon.java",
                "class Anon { Runnable make() { return new Runnable() { public void run() {} }; } }\n",
            ),
        ]);
        let session = vlied_check::Session::open(&project.dir, None, Some(1), |_| {}).unwrap();
        let db = session.database();
        let bodies = collect_bodies(db, session.files());
        assert!(
            bodies.len() >= 8,
            "expected caller, callee, cycleA, cycleB, propA, propB, Anon ctor, make (got {})",
            bodies.len()
        );

        // Keep run 1's `Arc` allocations live across run 2 so the allocator
        // cannot recycle a freed address and create a false pointer match.
        let mut run1_results = Vec::with_capacity(bodies.len());
        let run1: Vec<_> = time_bodies(db, &bodies)
            .map(|sample| {
                let (func, memoized, uncached) = (sample.func, &sample.memoized, &sample.uncached);
                assert!(
                    !Arc::ptr_eq(memoized, uncached),
                    "run 1 returned the memoized InferenceResult for {func:?}"
                );
                run1_results.push((func, Arc::clone(uncached)));
                sample.seconds
            })
            .collect();
        assert_eq!(run1.len(), bodies.len());

        let mut run2_index = 0usize;
        let run2: Vec<_> = time_bodies(db, &bodies)
            .map(|sample| {
                let (func, memoized, uncached) = (sample.func, &sample.memoized, &sample.uncached);
                let (prev_func, prev_result) = &run1_results[run2_index];
                run2_index += 1;
                assert_eq!(func, *prev_func);
                assert!(
                    !Arc::ptr_eq(memoized, uncached),
                    "run 2 returned the memoized InferenceResult for {func:?}"
                );
                assert!(
                    !Arc::ptr_eq(prev_result, uncached),
                    "run 2 reused run 1's InferenceResult for {func:?}"
                );
                sample.seconds
            })
            .collect();
        assert_eq!(run2.len(), bodies.len());
    }

    /// Prerequisite queries — including body-only library types (`ArrayList`,
    /// `HashMap`) and supertype edges past an incomplete hierarchy — execute
    /// strictly outside the timed inference window, proven via per-database
    /// Salsa `WillExecute` events.
    #[test]
    fn prerequisites_stay_outside_the_timed_interval() {
        let (_dir, project) = project_of(&[(
            "Deps.java",
            concat!(
                "class Deps {\n",
                "    Object onlyInBody() { return new java.util.ArrayList<String>(); }\n",
                "}\n",
                "class Sub extends MissingBase implements Runnable {\n",
                "    public void run() { new java.util.HashMap<String, Integer>(); }\n",
                "}\n",
            ),
        )]);
        let session = vlied_check::Session::open(&project.dir, None, Some(1), |_| {}).unwrap();

        let in_timed_window = Arc::new(AtomicBool::new(false));
        let warmup_executes = Arc::new(AtomicUsize::new(0));
        let timed_executes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

        let hook_window = Arc::clone(&in_timed_window);
        let hook_warmup = Arc::clone(&warmup_executes);
        let hook_timed = Arc::clone(&timed_executes);
        let fresh = VlieDatabase::with_event_hook(move |event| {
            if let salsa::EventKind::WillExecute { database_key } = event.kind {
                if hook_window.load(Ordering::SeqCst) {
                    hook_timed.lock().push(format!("{database_key:?}"));
                } else {
                    hook_warmup.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
        let db = session.database().rebuild_into(fresh);
        let bodies = collect_bodies(&db, session.files());
        assert_eq!(bodies.len(), 4);

        for &(source, func) in &bodies {
            let memoized = vlie_inference_bodies::inference(&db, func);
            let _ = vlie_name_resolution::file_import_map(&db, source);
            let _ = vlie_hir_queries::function_body(&db, func);

            in_timed_window.store(true, Ordering::SeqCst);
            let uncached = vlie_inference_bodies::inference_uncached(&db, func);
            in_timed_window.store(false, Ordering::SeqCst);

            assert!(!Arc::ptr_eq(&memoized, &uncached));
        }

        assert!(
            warmup_executes.load(Ordering::SeqCst) > 0,
            "expected prerequisite Salsa queries to execute during untimed warm-up"
        );
        let leaked = timed_executes.lock();
        assert!(
            leaked.is_empty(),
            "prerequisite Salsa queries executed inside the timed interval: {leaked:?}"
        );
    }

    /// A body nested to the depth budget lowers and infers on the measuring
    /// thread's stack, which the main thread's would overflow.
    #[test]
    fn a_deeply_nested_body_is_measured() {
        let depth = 1_500;
        let mut text = String::from("class A { void f(int n) {\n");
        text.push_str(&"if (n > 0) {\n".repeat(depth));
        text.push_str(&"}\n".repeat(depth));
        text.push_str("} }\n");
        let (_dir, project) = project_of(&[("A.java", &text)]);
        let figures = measure_on_analysis_stack(&project, &args(1)).unwrap();
        assert_eq!(body_count(&figures), 2.0);
    }

    /// End-to-end report rendering and saved record round-trip preserve the
    /// four percentile labels, the 1 ms budget, and the `REQ-3920` conditions.
    #[test]
    fn report_and_saved_record_include_percentiles_budget_and_conditions() {
        let (_dir, project) = project_of(&[
            ("A.java", "class A { int f(int n) { return n + 1; } }\n"),
            ("B.kt", "fun g(n: Int): Int = n + 1\n"),
        ]);
        let conditions = Conditions {
            revision: "0123456789ab".into(),
            profile: "dist".into(),
            machine: "linux aarch64, 4 cores".into(),
            runner_class: None,
            cpu_model: Some("test".into()),
            jobs: "1".into(),
            cache: "warm".into(),
            load: Some("1.00, 1.50, 2.00".into()),
        };
        let record = build_record(&[project], &args(2), conditions.clone()).unwrap();
        assert_eq!(record.kind, "infer");
        assert_eq!(record.label, "infer");
        assert_eq!(record.conditions, conditions);

        let root = tempfile::tempdir().unwrap();
        let saved_path = record.save(root.path()).unwrap();
        let reloaded = Record::load(root.path(), saved_path.to_str().unwrap()).unwrap();
        assert_eq!(reloaded, record);

        let text = render_report(&reloaded);
        assert!(text.contains(&conditions.describe()), "{text}");
        assert!(text.contains("tiny (3 bodies)"), "{text}");
        for label in ["p50", "p95", "p99", "max"] {
            assert!(text.contains(label), "missing {label} in:\n{text}");
        }
        assert!(text.contains("< 1000 µs"), "{text}");
        assert!(text.contains("REQ-3901"), "{text}");
    }
}

mod isolated_daemon {
    use std::ffi::OsStr;

    use std::path::Path;
    #[cfg(unix)]
    use std::time::Duration;
    use vlie_bench::bench::isolated_daemon::IsolatedDaemon;

    #[test]
    fn a_daemon_no_command_reached_needs_no_stop() {
        let daemon = IsolatedDaemon::new(Path::new("/nonexistent/vlie")).unwrap();
        daemon.stop().unwrap();
    }

    /// `false` and `yes` stand in for a binary whose `daemon stop` fails and
    /// one where it never returns.
    #[cfg(unix)]
    #[test]
    fn a_daemon_that_does_not_stop_is_an_error_within_the_limit() {
        let failing = IsolatedDaemon::new(Path::new("false")).unwrap();
        let _ = failing.command();
        let error = failing.stop().unwrap_err();
        assert!(error.to_string().contains("failed with"), "{error:#}");

        let hanging = IsolatedDaemon::new(Path::new("yes")).unwrap();
        let _ = hanging.command();
        let error = hanging.stop_within(Duration::from_millis(100)).unwrap_err();
        assert!(error.to_string().contains("didn't stop"), "{error:#}");
    }

    #[test]
    fn a_command_reaches_only_the_benchmark_s_own_daemon() {
        let daemon = IsolatedDaemon::new(Path::new("/nonexistent/vlie")).unwrap();
        let command = daemon.command();
        let envs: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
        for removed in [
            "VLIE_NO_DAEMON",
            "VLIE_DAEMON_ADDRESS",
            "VLIE_DAEMON_ADDR",
            "VLIE_DAEMON_IDLE_SECS",
            "VLIE_DAEMON_LOG_LEVEL",
            "VLIE_DAEMON_MAX_MEMORY_MB",
            "VLIE_DAEMON_PRESSURE_FILE",
            "VLIE_DAEMON_TOKEN",
            "VLIE_DAEMON_TOKEN_FILE",
            "VLIE_PATH_MAP",
        ] {
            assert!(
                envs.contains(&(OsStr::new(removed), None)),
                "expected {removed} to be removed: {envs:?}"
            );
        }
        for (set, value) in [
            ("VLIE_DAEMON_DIR", daemon.directory().as_os_str()),
            ("VLIE_DAEMON_ENABLED", OsStr::new("true")),
            ("VLIE_DAEMON_IDLE_TIMEOUT_SECS", OsStr::new("600")),
        ] {
            assert!(
                envs.contains(&(OsStr::new(set), Some(value))),
                "expected {set} to be {value:?}: {envs:?}"
            );
        }
    }
}

mod keystroke {
    use std::path::Path;
    use vlie_bench::bench::keystroke::{
        LOCALS_PER_METHOD, METHODS, NONE_DECLINED, check_budget, check_reparses, declined_figure,
        language_for_path, measure, reference_inputs, reparse_figure, reparseable_body_lines,
        validate_input_len,
    };
    use vlie_bench_harness::record::{Figure, ProjectRecord, Unit};
    use vlie_parse_queries::{Language, ParseMode};

    #[test]
    fn reparseable_body_lines_select_incremental_body_lines_for_all_indentations() {
        let java = "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n    }\n}\n";
        let java_indices: Vec<usize> = reparseable_body_lines(java, Language::Java, None)
            .into_iter()
            .map(|(idx, _)| idx)
            .collect();
        assert_eq!(java_indices, [3, 2, 4]);

        let tabbed = "class A {\n\tvoid f() {\n\t\tint a = 1;\n\t}\n}\n";
        let tabbed_indices: Vec<usize> = reparseable_body_lines(tabbed, Language::Java, None)
            .into_iter()
            .map(|(idx, _)| idx)
            .collect();
        assert_eq!(tabbed_indices, [2, 3]);

        // Top-level Kotlin function with two-space indentation: the parser
        // boundary rule finds it without an indentation heuristic.
        let kotlin = "fun f(): Int {\n  val a = 1\n  return a\n}\n";
        let kotlin_indices: Vec<usize> = reparseable_body_lines(kotlin, Language::Kotlin, None)
            .into_iter()
            .map(|(idx, _)| idx)
            .collect();
        assert_eq!(kotlin_indices, [2, 1, 3]);
    }

    #[test]
    fn every_keystroke_reparses_a_java_body() {
        let text = "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n    }\n}\n";
        let figures = measure(text, Language::Java, ParseMode::Full, 20).unwrap();
        let declined = figures
            .iter()
            .find(|f| f.name == "full: declined reparses")
            .unwrap();
        assert_eq!(declined.samples, [0.0]);
    }

    #[test]
    fn keystroke_gate_reference_inputs() {
        let lines_per_method = LOCALS_PER_METHOD + 3;
        let midpoint = 5_000 / 2;
        let mut expected_line_indices: Vec<usize> = (1..4_999)
            .filter(|&idx| (idx - 1) % lines_per_method != 0)
            .collect();
        expected_line_indices.sort_by_key(|&idx| (idx.abs_diff(midpoint), idx));
        expected_line_indices.truncate(100);

        for (_, language, text) in reference_inputs() {
            assert_eq!(text.lines().count(), 5_000);
            let body_statements = text
                .lines()
                .filter(|line| line.starts_with("        ") && !line.trim().is_empty())
                .count();
            assert_eq!(body_statements, METHODS * (LOCALS_PER_METHOD + 1));

            let mut line_starts = Vec::with_capacity(5_000);
            let mut offset = 0usize;
            for line in text.split_inclusive('\n') {
                line_starts.push(offset);
                offset += line.len();
            }
            let expected: Vec<(usize, usize)> = expected_line_indices
                .iter()
                .map(|&idx| (idx, line_starts[idx]))
                .collect();
            assert_eq!(reparseable_body_lines(&text, language, Some(100)), expected);

            let return_line = match language {
                Language::Java => "        return local38;\n",
                _ => "        return local38\n",
            };
            assert_eq!(text.matches(return_line).count(), METHODS);
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let figures = measure(&text, language, mode, 20).unwrap();
                assert_eq!(
                    figures
                        .iter()
                        .find(|f| f.name.ends_with("declined reparses"))
                        .unwrap()
                        .samples,
                    [0.0]
                );
                assert_eq!(
                    figures
                        .iter()
                        .find(|f| f.name == reparse_figure(mode))
                        .unwrap()
                        .samples
                        .len(),
                    20
                );
            }
        }
    }

    #[test]
    fn keystroke_gate_checks_minimum_per_file_and_mode() {
        let budget = vlie_bench_interactive::lsp::KEYSTROKE_BUDGET.limit;
        let mut projects = ["Keystroke.java", "Keystroke.kt"].map(|name| ProjectRecord {
            language: None,
            invalid_reason: None,
            name: name.to_string(),
            figures: [ParseMode::Full, ParseMode::Diet]
                .into_iter()
                .flat_map(|mode| {
                    [
                        Figure::new(
                            reparse_figure(mode),
                            Unit::Seconds,
                            vec![budget * 2.0, budget],
                        ),
                        Figure::new(declined_figure(mode), Unit::Count, vec![0.0]),
                    ]
                })
                .collect(),
        });
        assert!(check_budget(&projects).is_ok());
        projects[0].figures[0].samples = vec![budget * 2.0];
        projects[1].figures[2].samples = vec![budget * 3.0];
        assert!(check_reparses(&projects).is_ok());
        let error = check_budget(&projects).unwrap_err().to_string();
        assert_eq!(
            error,
            "Keystroke.java: full: minimum keystroke reparse 10.000 ms exceeds 5.000 ms\n\
             Keystroke.kt: diet: minimum keystroke reparse 15.000 ms exceeds 5.000 ms"
        );
        projects[1].figures[2].samples.clear();
        assert!(check_reparses(&projects).is_ok());
        assert!(
            check_budget(&projects)
                .unwrap_err()
                .to_string()
                .contains("missing")
        );
        assert!(measure("", Language::Java, ParseMode::Full, 0).is_err());
    }

    /// A declined keystroke fails the gate however fast the others are, and
    /// so does a record that doesn't count them.
    #[test]
    fn keystroke_gate_rejects_a_declined_reparse() {
        let source = "class A {\n    void f() {\n        int a = 1;\n    }\n}\n";
        let mut project = ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "A.java".to_string(),
            figures: [ParseMode::Full, ParseMode::Diet]
                .into_iter()
                .flat_map(|mode| measure(source, Language::Java, mode, 2).unwrap())
                .collect(),
        };
        for figure in &mut project.figures {
            let budget = if figure.name.ends_with("minimum keystroke reparse") {
                // The clock isn't under test here.
                figure.samples = vec![0.001];
                Some(vlie_bench_interactive::lsp::KEYSTROKE_BUDGET)
            } else if figure.name.ends_with("declined reparses") {
                Some(NONE_DECLINED)
            } else {
                None
            };
            assert_eq!(figure.budget, budget, "{}", figure.name);
        }
        assert!(check_budget(std::slice::from_ref(&project)).is_ok());

        let declined = project
            .figures
            .iter()
            .position(|figure| figure.name == declined_figure(ParseMode::Diet))
            .unwrap();
        project.figures[declined].samples = vec![3.0];
        assert_eq!(
            check_budget(std::slice::from_ref(&project))
                .unwrap_err()
                .to_string(),
            "A.java: diet: declined reparses 3 exceeds 0"
        );
        project.figures.remove(declined);
        assert!(check_budget(&[project]).is_err());
    }

    #[test]
    fn language_for_path_handles_java_kt_kts_and_rejects_other() {
        assert_eq!(
            language_for_path(Path::new("A.java")).unwrap(),
            Language::Java
        );
        assert_eq!(
            language_for_path(Path::new("A.kt")).unwrap(),
            Language::Kotlin
        );
        assert_eq!(
            language_for_path(Path::new("build.gradle.kts")).unwrap(),
            Language::KotlinScript
        );
        assert!(language_for_path(Path::new("notes.txt")).is_err());
    }

    #[test]
    fn validate_input_len_bounds_before_parsing() {
        assert!(validate_input_len(0).is_ok());
        assert!(validate_input_len(u32::MAX as usize - 1).is_ok());
        assert!(validate_input_len(u32::MAX as usize).is_err());
        assert!(validate_input_len(usize::MAX).is_err());
    }

    #[test]
    fn every_keystroke_reparses_a_kotlin_script() {
        let script = "fun task() {\n        val a = 1\n        val b = a + 2\n}\n";
        let figures = measure(script, Language::KotlinScript, ParseMode::Full, 4).unwrap();
        let declined = figures
            .iter()
            .find(|f| f.name == "full: declined reparses")
            .unwrap();
        assert_eq!(declined.samples, [0.0]);
    }
}

mod lsp_hooks {
    use std::io::{BufReader, Write};

    use rowan::{TextRange, TextSize};
    use serde_json::json;
    use vlie_bench_harness_tests::lsp::{connected, frame, read_frame};
    use vlie_bench_interactive::lsp::{KEYSTROKES, keystrokes_with};
    use vlie_parse_queries::{Language, ParseMode, TextEdit};

    use vlie_bench::bench::lsp_hooks::lsp_hooks;
    use vlie_bench::bench::probe;
    use vlie_bench_harness::facts::schema::Pos;

    /// The keystrokes sent: each space typed is deleted again.
    const TYPED: usize = KEYSTROKES.next_multiple_of(2);

    #[test]
    fn default_probes_match_probe_table() {
        let names: Vec<&str> = probe::PROBES.iter().map(|p| p.name).collect();
        assert_eq!(lsp_hooks().default_probes, names.as_slice());
    }

    #[test]
    fn kotlin_and_java_sites_ignore_long_headers() {
        let dir = tempfile::tempdir().unwrap();
        let java = dir.path().join("A.java");
        let kotlin = dir.path().join("A.kt");
        let header = format!(
            "/* https://example.org/license */\npackage demo\nimport {}\n",
            (0..30)
                .map(|i| format!("segment{i}"))
                .collect::<Vec<_>>()
                .join(".")
        );
        let jv = format!(
            "{}class A {{ void test(String value) {{\n    value.length();\n}} }}\n",
            header
                .replace("package demo\n", "package demo;\n")
                .replace("\n", ";\n")
                .replacen(";\n", "\n", 1)
                .replacen(";;\n", ";\n", 1)
        );
        let kt = format!("{header}fun test(value: String) {{\n    value.length\n}}\n");
        std::fs::write(&java, &jv).unwrap();
        std::fs::write(&kotlin, &kt).unwrap();

        let facts = [
            json!({"k":"block","file":"A.java","kind":"method","range":[3,34,5,1],"head":[3,10]}),
            json!({"k":"select","file":"A.java","pos":[4,10],"kind":"member",
                "receiver":"java.lang.String","receiver_kind":"param","name":"length",
                "name_range":[4,10,4,16],"members":["length"]}),
            json!({"k":"summary","project":"test","jdk":"25","files":1,"errors":0,
                "unresolved":0,"max_unresolved":0}),
        ]
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
        let java_sites = vlie_bench_harness::facts::Facts::parse(dir.path(), &facts)
            .unwrap()
            .soak_member_sites(20);
        let kt_sites = (lsp_hooks().kotlin_sites)(&kotlin, &kt);
        assert_eq!(kt_sites.len(), 1);

        for (file, sites) in [(&java, java_sites), (&kotlin, kt_sites)] {
            let (mut client, mut server) = connected();
            let handle = std::thread::spawn(move || {
                let mut reader = BufReader::new(server.try_clone().unwrap());
                while let Some(message) = read_frame(&mut reader) {
                    if message["method"] == "textDocument/completion" {
                        assert_eq!(
                            message["params"]["position"],
                            json!({"line": 4, "character": 10})
                        );
                        let reply = json!({
                            "jsonrpc": "2.0",
                            "id": message["id"],
                            "result": [{"label": "length"}]
                        });
                        server.write_all(&frame(&reply)).unwrap();
                        break;
                    }
                }
            });
            let target = vlie_bench_interactive::lsp::completion_site(
                &mut client,
                &vlie_bench_interactive::lsp::file_uri(file),
                &sites,
            )
            .unwrap();
            assert_eq!(target.position, Pos(4, 10));
            assert_eq!(target.label, "length");
            drop(client);
            handle.join().unwrap();
        }
    }

    /// REQ-9883: `bench lsp` keystrokes must target a line inside a method or
    /// function body so the server exercises incremental body reparsing even when
    /// the file's midpoint line lies on a declaration, comment, or blank line.
    #[test]
    fn keystrokes_edit_inside_a_body_for_incremental_reparse() {
        let java = concat!(
            "class MidpointOutsideBody {\n",
            "    int first() {\n",
            "        int a = 1;\n",
            "        return a;\n",
            "    }\n",
            "\n",
            "    // Midpoint declaration outside any method body.\n",
            "    private int field = 42;\n",
            "\n",
            "    int second() {\n",
            "        int b = 2;\n",
            "        return b;\n",
            "    }\n",
            "}\n",
        );
        let kotlin = concat!(
            "class MidpointOutsideBody {\n",
            "    fun first(): Int {\n",
            "        val a = 1\n",
            "        return a\n",
            "    }\n",
            "\n",
            "    // Midpoint declaration outside any function body.\n",
            "    fun expr(): Int = 42\n",
            "\n",
            "    fun second(): Int {\n",
            "        val b = 2\n",
            "        return b\n",
            "    }\n",
            "}\n",
        );

        for (uri, language_id, language, text) in [
            (
                "file:///MidpointOutsideBody.java",
                "java",
                Language::Java,
                java,
            ),
            (
                "file:///MidpointOutsideBody.kt",
                "kotlin",
                Language::Kotlin,
                kotlin,
            ),
        ] {
            let (mut client, mut server) = connected();
            let thread = std::thread::spawn(move || {
                let mut reader = BufReader::new(server.try_clone().unwrap());
                let mut changes = Vec::new();
                while let Some(message) = read_frame(&mut reader) {
                    if message["method"] == "textDocument/didChange" {
                        changes.push(message["params"]["contentChanges"][0].clone());
                    } else if message["method"] == "textDocument/foldingRange" {
                        let reply = json!({
                            "jsonrpc": "2.0",
                            "id": message["id"],
                            "result": []
                        });
                        server.write_all(&frame(&reply)).unwrap();
                        if changes.len() == TYPED {
                            break;
                        }
                    }
                }
                changes
            });

            client.open(uri, language_id, text).unwrap();
            let samples =
                keystrokes_with(&mut client, uri, text, lsp_hooks().keystroke_line).unwrap();
            assert_eq!(samples.len(), KEYSTROKES, "{uri}");
            drop(client);
            let changes = thread.join().unwrap();
            assert_eq!(changes.len(), TYPED, "{uri}");

            let line_offset = |src: &str, line: usize, character: usize| -> TextSize {
                let start = if line == 0 {
                    0
                } else {
                    src.match_indices('\n')
                        .nth(line - 1)
                        .map_or(src.len(), |(idx, _)| idx + 1)
                };
                TextSize::try_from(start + character).unwrap()
            };

            for mode in [ParseMode::Full, ParseMode::Diet] {
                let parsed = vlie_parse_queries::parse_text("", text, language, mode);
                let mut green = parsed.green().clone();
                let mut errors = parsed.errors.to_vec();
                let mut tokens =
                    vlie_parse_queries::token_cache::TokenCache::new(language, text.into());
                for (idx, change) in changes.iter().enumerate() {
                    let current = tokens.snapshot().source_arc().clone();
                    let start = line_offset(
                        &current,
                        change["range"]["start"]["line"].as_u64().unwrap() as usize,
                        change["range"]["start"]["character"].as_u64().unwrap() as usize,
                    );
                    let end = line_offset(
                        &current,
                        change["range"]["end"]["line"].as_u64().unwrap() as usize,
                        change["range"]["end"]["character"].as_u64().unwrap() as usize,
                    );
                    let inserted = change["text"].as_str().unwrap();
                    let edit = TextEdit::new(TextRange::new(start, end), inserted);
                    let next: std::sync::Arc<str> =
                        vlie_parse_queries::apply_edits(&current, std::slice::from_ref(&edit))
                            .into();
                    let token_edit = vlie_parse_queries::token_cache::Edit::of(&edit).unwrap();
                    tokens.edit(next, &[token_edit]);
                    let reparsed = vlie_parse_queries::incremental_reparse(
                        &green,
                        &errors,
                        &current,
                        &edit,
                        tokens.snapshot(),
                        mode,
                    );
                    let (new_green, new_errors) = reparsed.unwrap_or_else(|| {
                        panic!(
                            "{uri} ({mode:?}) keystroke {idx} at {:?} declined incremental body reparse",
                            change["range"]
                        )
                    });
                    green = new_green;
                    errors = new_errors;
                }
                // The later requests ask at positions of the text on disk.
                assert_eq!(&**tokens.snapshot().source_arc(), text, "{uri}");
            }
        }
    }

    /// REQ-9883: `keystrokes` warms `textDocument/foldingRange` once before its
    /// first timed `didChange`, targets a body line in Kotlin Script as well as
    /// Java and Kotlin, and falls back to the midpoint when a file has no bodies.
    #[test]
    fn keystrokes_warms_document_and_handles_kotlin_script_and_bodyless_files() {
        let script = concat!(
            "fun first(): Int {\n",
            "    val a = 1\n",
            "    return a\n",
            "}\n",
            "\n",
            "// Script top-level midpoint outside any function body.\n",
            "val topLevel = 42\n",
            "\n",
            "fun second(): Int {\n",
            "    val b = 2\n",
            "    return b\n",
            "}\n",
        );
        let bodyless = concat!(
            "interface Constants {\n",
            "    int A = 1;\n",
            "    int B = 2;\n",
            "    int C = 3;\n",
            "}\n",
        );

        let script_line = (lsp_hooks().keystroke_line)("file:///build.gradle.kts", script);
        assert_ne!(
            script_line,
            script.lines().count() / 2,
            "Kotlin Script keystroke line must move off the top-level midpoint"
        );
        let script_at = rowan::TextSize::try_from(
            script
                .match_indices('\n')
                .nth(script_line - 1)
                .map_or(0, |(idx, _)| idx + 1),
        )
        .unwrap();
        let script_edit =
            vlie_parse_queries::TextEdit::new(rowan::TextRange::empty(script_at), " ");
        let script_after: std::sync::Arc<str> =
            vlie_parse_queries::apply_edits(script, std::slice::from_ref(&script_edit)).into();
        let mut script_tokens = vlie_parse_queries::token_cache::TokenCache::new(
            vlie_parse_queries::Language::KotlinScript,
            script.into(),
        );
        let script_token_edit = vlie_parse_queries::token_cache::Edit::of(&script_edit).unwrap();
        script_tokens.edit(script_after, &[script_token_edit]);
        for mode in [
            vlie_parse_queries::ParseMode::Full,
            vlie_parse_queries::ParseMode::Diet,
        ] {
            let parsed = vlie_parse_queries::parse_text(
                "",
                script,
                vlie_parse_queries::Language::KotlinScript,
                mode,
            );
            assert!(
                vlie_parse_queries::incremental_reparse(
                    parsed.green(),
                    &parsed.errors,
                    script,
                    &script_edit,
                    script_tokens.snapshot(),
                    mode,
                )
                .is_some(),
                "Kotlin Script line {script_line} must reparse incrementally in {mode:?}"
            );
        }
        assert_eq!(
            (lsp_hooks().keystroke_line)("file:///Constants.java", bodyless),
            bodyless.lines().count() / 2
        );

        let (mut client, mut server) = connected();
        let thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            let mut methods = Vec::new();
            let mut changes = 0usize;
            while let Some(message) = read_frame(&mut reader) {
                let Some(method) = message["method"].as_str() else {
                    continue;
                };
                methods.push(method.to_string());
                if method == "textDocument/didChange" {
                    changes += 1;
                } else if method == "textDocument/foldingRange" {
                    let reply = json!({
                        "jsonrpc": "2.0",
                        "id": message["id"],
                        "result": []
                    });
                    server.write_all(&frame(&reply)).unwrap();
                    if changes == TYPED {
                        break;
                    }
                }
            }
            methods
        });

        let uri = "file:///build.gradle.kts";
        client.open(uri, "kotlin", script).unwrap();
        let samples =
            keystrokes_with(&mut client, uri, script, lsp_hooks().keystroke_line).unwrap();
        assert_eq!(samples.len(), KEYSTROKES);
        drop(client);
        let methods = thread.join().unwrap();
        assert_eq!(methods[0], "textDocument/didOpen");
        assert_eq!(
            methods[1], "textDocument/foldingRange",
            "must warm foldingRange before the first didChange: {methods:?}"
        );
        assert_eq!(methods[2], "textDocument/didChange");
        assert_eq!(methods[3], "textDocument/foldingRange");
        assert_eq!(methods.len(), 1 + 1 + 2 * TYPED);
    }
}

mod memory {
    use std::io::{BufReader, Write as _};
    use std::net::Shutdown;

    use vlie_lsp::debug::QueryMemory;

    use anyhow::Result;
    use serde_json::json;
    use std::thread;
    use std::time::Duration;
    use vlie_bench::bench::memory::{
        ANALYSIS_JOBS, BATCH_LIMIT, BATCH_PEAK, CHECKPOINTS, FILES, LSP_LIMIT, RANKED_QUERIES,
        budget, checkpoint_figures, record, render_checkpoint, rss_figure, sample,
    };
    use vlie_bench_harness::record::{Conditions, Record};
    use vlie_bench_harness_tests::lsp::{connected, frame, read_frame};
    use vlie_lsp::debug::{Memory, Metrics};

    #[test]
    fn both_memory_budgets_reject_the_limit_and_missing_readings() {
        let output = &mut String::new();
        for limit in [LSP_LIMIT, BATCH_LIMIT] {
            assert!(budget(output, "reference", limit - 1, limit).unwrap());
            assert!(!budget(output, "reference", limit, limit).unwrap());
            assert!(!budget(output, "reference", limit + 1, limit).unwrap());
            assert!(!budget(output, "reference", 0, limit).unwrap());
        }
    }

    /// Every reading is in the saved record with its limit, one that never
    /// came included, and a breach is a figure over its limit.
    #[test]
    fn the_record_keeps_every_reading_beside_its_limit() {
        let memory = |rss_bytes| Memory {
            rss_bytes,
            peak_rss_bytes: Some(LSP_LIMIT + 1),
            queries: vec![QueryMemory {
                query: "item_tree".to_owned(),
                memos: 2,
                bytes: 70,
            }],
        };
        let mut figures = checkpoint_figures(CHECKPOINTS[0], &memory(LSP_LIMIT - 1));
        figures.extend(checkpoint_figures(CHECKPOINTS[1], &memory(LSP_LIMIT)));
        figures.push(rss_figure(BATCH_PEAK.to_owned(), Some(0), BATCH_LIMIT));
        let conditions = Conditions::current("release", Some(ANALYSIS_JOBS), true);
        let measured = record("test", conditions, figures);

        let root = tempfile::tempdir().unwrap();
        let path = measured.save(root.path()).unwrap();
        let loaded = Record::load(root.path(), path.to_str().unwrap()).unwrap();
        assert_eq!(loaded, measured);
        assert_eq!((loaded.kind.as_str(), loaded.gated), ("memory", true));
        assert_eq!(loaded.conditions.jobs, "2");
        assert_eq!(loaded.conditions.cache, "cold");

        let rows: Vec<_> = loaded.projects[0]
            .figures
            .iter()
            .map(|figure| {
                let limit = figure.budget.map(|budget| {
                    assert!(!budget.inclusive, "{}", figure.name);
                    budget.limit
                });
                (figure.name.as_str(), figure.measured(), limit)
            })
            .collect();
        let (server, batch) = (LSP_LIMIT as f64, BATCH_LIMIT as f64);
        assert_eq!(
            rows,
            [
                (
                    "server RSS after indexing",
                    Some(server - 1.0),
                    Some(server)
                ),
                ("server peak RSS after indexing", Some(server + 1.0), None),
                ("query memos after indexing", Some(70.0), None),
                ("server RSS after 100 edits", Some(server), Some(server)),
                ("server peak RSS after 100 edits", Some(server + 1.0), None),
                ("query memos after 100 edits", Some(70.0), None),
                ("batch peak RSS", None, Some(batch)),
                ("server RSS after closing documents", None, Some(server)),
            ]
        );
        let missed: Vec<_> = loaded.projects[0]
            .figures
            .iter()
            .filter(|figure| !figure.meets_budget())
            .map(|figure| figure.name.as_str())
            .collect();
        assert_eq!(
            missed,
            [
                "server RSS after 100 edits",
                "batch peak RSS",
                "server RSS after closing documents"
            ]
        );
    }

    fn sample_with(
        availability: &str,
        files: usize,
        open_documents: usize,
        memory: Option<Memory>,
        timeout: Duration,
    ) -> Result<Memory> {
        let (mut client, server) = connected();
        let close = server.try_clone().unwrap();
        let metrics = Metrics {
            availability: availability.to_owned(),
            files,
            open_documents,
            semantic_token_documents: 0,
            library_documents: 0,
            working_set: Vec::new(),
            work_counts: Default::default(),
            phase_times_ms: None,
            memory,
        };
        let worker = thread::spawn(move || {
            let mut input = BufReader::new(server);
            while let Some(request) = read_frame(&mut input) {
                assert_eq!(request["method"], "vlie/metrics");
                assert_eq!(request["params"], json!({"memory": true}));
                let response = json!({"jsonrpc": "2.0", "id": request["id"], "result": metrics});
                input.get_mut().write_all(&frame(&response)).unwrap();
                if metrics.memory.is_some() {
                    break;
                }
            }
        });
        let result = sample(&mut client, "After edits", 2, timeout);
        close.shutdown(Shutdown::Both).unwrap();
        worker.join().unwrap();
        result
    }

    #[test]
    fn checkpoint_rejects_each_incorrect_server_state() {
        let memory = Memory {
            rss_bytes: LSP_LIMIT - 1,
            peak_rss_bytes: None,
            queries: Vec::new(),
        };
        for (availability, files, open) in [
            ("Parsed", FILES, 2),
            ("FullSemantic", FILES - 1, 2),
            ("FullSemantic", FILES, 1),
        ] {
            let error = sample_with(
                availability,
                files,
                open,
                Some(memory.clone()),
                Duration::from_secs(2),
            )
            .unwrap_err();
            assert_eq!(
                error.to_string(),
                format!(
                    "After edits: expected {FILES} files and 2 open documents at FullSemantic, \
                     got {files} files and {open} open documents at {availability}"
                )
            );
        }
    }

    #[test]
    fn checkpoint_fails_when_valid_metrics_never_include_memory() {
        let error =
            sample_with("FullSemantic", FILES, 2, None, Duration::from_millis(180)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "After edits: no memory sample from server"
        );
    }

    #[test]
    fn checkpoint_renders_budget_and_attribution_over_all_queries() {
        let memory = Memory {
            rss_bytes: LSP_LIMIT,
            peak_rss_bytes: Some(LSP_LIMIT + 10),
            queries: (0..=RANKED_QUERIES)
                .map(|index| QueryMemory {
                    query: format!("query_{index}"),
                    memos: index + 1,
                    bytes: 7,
                })
                .collect(),
        };
        let sample = sample_with(
            "FullSemantic",
            FILES,
            2,
            Some(memory),
            Duration::from_secs(2),
        )
        .unwrap();
        let (rendered, passed) = render_checkpoint("After edits", &sample).unwrap();
        assert!(!passed);
        assert!(rendered.starts_with("\n### After edits\n\n**FAIL** Server RSS: 2000000000 bytes"));
        assert!(rendered.contains("Server peak through this checkpoint: 2000000010 bytes."));
        assert!(rendered.contains("77 bytes. Unattributed RSS: 1999999923 bytes."));
        assert!(rendered.contains("| Query | Memos | Bytes |\n| --- | ---: | ---: |"));
        assert!(rendered.contains("| `query_9` | 10 | 7 |"));
        assert!(!rendered.contains("`query_10`"));
    }
}

mod parse {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use vlie_bench::bench::parse::{
        BenchMode, BenchStats, Language, ParseArgs, SourceFiles, compute_stats, diet_speedup,
        mode_label, pass_order, run, run_in, run_passes,
    };
    use vlie_bench_harness::record::{Record, Unit};
    use vlie_parse_queries::ParseMode;

    #[test]
    fn language_from_name_parses_correctly() {
        assert!(Language::from_name("kotlin").is_ok());
        assert!(Language::from_name("kt").is_ok());
        assert!(Language::from_name("java").is_ok());
        assert!(Language::from_name("rust").is_err());
    }

    #[test]
    fn language_extensions_match_expected() {
        assert_eq!(Language::Kotlin.extensions(), &["kt", "kts"]);
        assert_eq!(Language::Java.extensions(), &["java"]);
    }

    #[test]
    fn compute_stats_with_single_sample() {
        let mut d = vec![Duration::from_millis(100)];
        let stats = compute_stats(
            &mut d,
            &SourceFiles::from_entries(vec![("a".into(), "x".into())]),
            "test",
        );
        assert_eq!(stats.best, Duration::from_millis(100));
        assert_eq!(stats.median, Duration::from_millis(100));
        assert_eq!(stats.file_count, 1);
    }

    #[test]
    fn compute_stats_with_odd_count() {
        let mut d = vec![
            Duration::from_millis(300),
            Duration::from_millis(100),
            Duration::from_millis(200),
        ];
        let stats = compute_stats(
            &mut d,
            &SourceFiles::from_entries(vec![("a".into(), "x".into()); 3]),
            "test",
        );
        assert_eq!(stats.best, Duration::from_millis(100));
        assert_eq!(stats.median, Duration::from_millis(200));
    }

    #[test]
    fn compute_stats_with_even_count() {
        let mut d = vec![
            Duration::from_millis(400),
            Duration::from_millis(100),
            Duration::from_millis(300),
            Duration::from_millis(200),
        ];
        let stats = compute_stats(
            &mut d,
            &SourceFiles::from_entries(vec![("a".into(), "x".into()); 4]),
            "test",
        );
        assert_eq!(stats.best, Duration::from_millis(100));
        assert_eq!(stats.median, Duration::from_millis(300));
    }

    #[test]
    fn source_files_total_mb_sums_correctly() {
        let sf = SourceFiles::from_entries(vec![("a".into(), "hello".into())]);
        assert!((sf.total_mb() - 4.768e-6).abs() < 1e-8);
    }

    fn stats(median_ms: u64) -> BenchStats {
        BenchStats {
            median: Duration::from_millis(median_ms),
            best: Duration::from_millis(median_ms),
            total_mb: 1.0,
            file_count: 1,
            parser_name: "test".into(),
        }
    }

    #[test]
    fn mode_defaults_to_full_and_expands_to_parse_modes() {
        assert_eq!(BenchMode::default(), BenchMode::Full);
        assert_eq!(BenchMode::Full.parse_modes(), [ParseMode::Full]);
        assert_eq!(BenchMode::Diet.parse_modes(), [ParseMode::Diet]);
        assert_eq!(
            BenchMode::Compare.parse_modes(),
            [ParseMode::Full, ParseMode::Diet]
        );
        assert_eq!(mode_label(ParseMode::Full), "full");
        assert_eq!(mode_label(ParseMode::Diet), "diet");
    }

    #[test]
    fn compare_alternates_which_mode_runs_first() {
        let modes = BenchMode::Compare.parse_modes();
        assert_eq!(pass_order(modes, 0), [ParseMode::Full, ParseMode::Diet]);
        assert_eq!(pass_order(modes, 1), [ParseMode::Diet, ParseMode::Full]);
        assert_eq!(pass_order(modes, 2), [ParseMode::Full, ParseMode::Diet]);
    }

    #[test]
    fn diet_speedup_is_full_over_diet() {
        assert!((diet_speedup(&stats(300), &stats(100)) - 3.0).abs() < 1e-9);
        assert!(diet_speedup(&stats(100), &stats(200)) < 1.0);
    }

    #[test]
    fn run_passes_records_one_duration_per_mode_and_iteration() {
        let sources =
            SourceFiles::from_entries(vec![("A.java".into(), "class A { void f() { } }".into())]);
        let modes = BenchMode::Compare.parse_modes();
        let durations = run_passes(&sources, &Language::Java, modes, 3, "iter");
        assert_eq!(durations.len(), 2);
        assert!(durations.iter().all(|d| d.len() == 3));
    }

    #[test]
    fn run_rejects_zero_iterations() {
        let args = ParseArgs {
            lang: "java".into(),
            dir: Some(PathBuf::from(".")),
            iterations: 0,
            warmup: 0,
            mode: BenchMode::Compare,
            label: None,
        };
        let error = run(args).expect_err("zero iterations");
        assert!(error.to_string().contains("--iterations"));
    }

    #[test]
    fn default_corpus_dir_matches_corpus_download_layout() {
        let root = Path::new("/workspace");
        assert_eq!(
            Language::Kotlin.default_dir(root),
            root.join("tests/.cache/kotlin")
        );
        assert_eq!(
            Language::Java.default_dir(root),
            root.join("tests/.cache/java")
        );
    }

    #[test]
    fn run_in_writes_record_with_mode_iterations_and_conditions() {
        let root = tempfile::tempdir().unwrap();
        let corpus = root.path().join("tests/.cache/kotlin");
        fs::create_dir_all(&corpus).unwrap();
        let source = "class A { fun f(): Int = 1 }\n";
        let script = "println(1)\n";
        fs::write(corpus.join("A.kt"), source).unwrap();
        fs::write(corpus.join("build.gradle.kts"), script).unwrap();

        let args = ParseArgs {
            lang: "kotlin".into(),
            dir: None,
            iterations: 3,
            warmup: 1,
            mode: BenchMode::Compare,
            label: Some("parse-test".into()),
        };
        let saved = run_in(args, root.path()).unwrap();
        assert!(saved.is_file());

        let record = Record::load(root.path(), saved.to_str().unwrap()).unwrap();
        assert_eq!(record.kind, "parse");
        assert_eq!(record.label, "parse-test");
        assert!(!record.conditions.machine.is_empty());
        assert!(!record.conditions.profile.is_empty());
        assert_eq!(record.projects.len(), 1);
        let project = &record.projects[0];
        assert_eq!(project.name, "kotlin (compare)");
        assert_eq!(project.figure("full").unwrap().samples.len(), 3);
        assert_eq!(project.figure("diet").unwrap().samples.len(), 3);
        assert_eq!(project.figure("iterations").unwrap().samples, [3.0]);
        assert_eq!(project.figure("files").unwrap().samples, [2.0]);
        let bytes = project.figure("bytes").unwrap();
        assert_eq!(bytes.unit, Unit::Count);
        assert_eq!(bytes.samples, [(source.len() + script.len()) as f64]);
    }

    #[test]
    fn run_in_fails_when_corpus_directory_is_missing() {
        let root = tempfile::tempdir().unwrap();
        let args = ParseArgs {
            lang: "kotlin".into(),
            dir: None,
            iterations: 1,
            warmup: 0,
            mode: BenchMode::Full,
            label: None,
        };
        let error = run_in(args, root.path()).unwrap_err();
        assert!(error.to_string().contains("does not exist"), "{error}");
    }

    #[test]
    fn diet_speedup_handles_zero_duration() {
        assert_eq!(diet_speedup(&stats(10), &stats(0)), 0.0);
    }
}

mod probe {
    use std::time::Duration;
    use vlie_bench::bench::probe::{
        PROBES, ProbeLanguage, clear_dir, dir_bytes, language_for, parse_peak_rss, parse_secs,
        select,
    };

    #[test]
    fn selection_includes_kotlin_and_mixed_probes_with_languages() {
        let root = tempfile::tempdir().unwrap();
        for probe in PROBES {
            std::fs::create_dir_all(
                root.path()
                    .join("tests/.cache/check-corpus")
                    .join(probe.name),
            )
            .unwrap();
        }
        let selected = select(root.path(), None).unwrap();
        assert_eq!(selected.len(), PROBES.len());
        for (project, probe) in selected.iter().zip(PROBES) {
            assert!(
                vlie_real_project_corpus::projects::all().any(|entry| entry.name == probe.name),
                "{} is missing from the corpus catalog",
                probe.name
            );
            assert_eq!(project.name, probe.name);
            assert_eq!(project.language, language_for(probe.name), "{}", probe.name);
        }
        for (name, language) in [
            ("pmd", ProbeLanguage::Mixed),
            ("hamkrest", ProbeLanguage::Kotlin),
            ("disruptor", ProbeLanguage::Java),
        ] {
            let single = select(root.path(), Some(name)).unwrap();
            assert_eq!(single[0].language, Some(language), "{name}");
        }
    }

    #[test]
    fn cache_removal_handles_missing_and_invalid_directories() {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("stubs");
        assert!(clear_dir(&cache).is_ok());
        std::fs::write(&cache, "not a directory").unwrap();
        assert!(clear_dir(&cache).is_err());
        std::fs::remove_file(&cache).unwrap();
        std::fs::create_dir(&cache).unwrap();
        assert!(clear_dir(&cache).is_ok());
        assert!(!cache.exists());
    }

    /// A cache that can't be read isn't an empty one.
    #[test]
    fn a_directory_s_size_is_its_files_and_an_unreadable_one_fails() {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("stubs");
        assert_eq!(dir_bytes(&cache).unwrap(), 0);
        std::fs::create_dir_all(cache.join("nested")).unwrap();
        std::fs::write(cache.join("a"), "12345").unwrap();
        std::fs::write(cache.join("nested/b"), "678").unwrap();
        assert_eq!(dir_bytes(&cache).unwrap(), 8);
        // Windows reports a path through a file as one that doesn't exist.
        #[cfg(unix)]
        assert!(dir_bytes(&cache.join("a/nested")).is_err());
    }

    #[test]
    fn peak_rss_reads_bsd_bytes_and_gnu_kbytes() {
        assert_eq!(
            parse_peak_rss("  104857600  maximum resident set size\n"),
            Some(104_857_600)
        );
        assert_eq!(
            parse_peak_rss("\tMaximum resident set size (kbytes): 2048\n"),
            Some(2048 * 1024)
        );
        assert_eq!(parse_peak_rss("nothing here"), None);
        assert_eq!(
            parse_peak_rss(&format!(
                "\tMaximum resident set size (kbytes): {}\n",
                u64::MAX
            )),
            None
        );
    }

    #[test]
    fn parse_secs_rejects_overflowing_durations() {
        assert_eq!(parse_secs("1.250s"), Some(Duration::from_millis(1250)));
        assert_eq!(parse_secs(&"9".repeat(400)), None);
        assert_eq!(parse_secs("abc"), None);
    }

    #[test]
    fn clear_dir_ignores_missing_and_removes_existing() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("stubs");
        assert!(clear_dir(&cache).is_ok());
        std::fs::create_dir(&cache).unwrap();
        std::fs::write(cache.join("entry"), "data").unwrap();
        assert!(clear_dir(&cache).is_ok());
        assert!(!cache.exists());

        // A regular file is not a directory, so remove_dir_all returns a
        // non-NotFound IO error that must be propagated.
        let file = tmp.path().join("not-a-dir");
        std::fs::write(&file, "data").unwrap();
        let error = clear_dir(&file).unwrap_err();
        assert!(
            format!("{error:#}").contains("clearing stub cache"),
            "{error:#}"
        );
    }

    #[test]
    fn select_fails_on_missing_input_and_allows_partial_default_probe_set() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(select(tmp.path(), None).is_err());
        assert!(select(tmp.path(), Some("disruptor")).is_err());

        let disruptor = tmp.path().join("tests/.cache/check-corpus/disruptor");
        std::fs::create_dir_all(&disruptor).unwrap();
        let partial = select(tmp.path(), None).unwrap();
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].name, "disruptor");
        assert!(select(tmp.path(), Some("hikaricp")).is_err());
    }
}

mod references {
    use anyhow::Result;
    use vlie_bench::bench::references::{
        INTERRUPTED, budgets, check_budgets, render_summary, with_budgets,
    };
    use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};

    fn check(name: &str, reference: bool, figures: &[Figure]) -> Result<()> {
        check_budgets(&budgets(name, reference), figures)
    }

    #[test]
    fn reference_gate_rejects_missing_interrupted_and_over_budget_answers() {
        for (name, bound) in [("packageOnly", 0.050), ("value", 0.200)] {
            let figures = |time, interruptions| {
                [
                    Figure::new("p95 repeated complete", Unit::Seconds, vec![time]),
                    Figure::new(INTERRUPTED, Unit::Count, vec![interruptions]),
                ]
            };
            assert!(check(name, false, &figures(bound - 0.001, 0.0)).is_ok());
            assert!(check(name, false, &figures(bound, 0.0)).is_err());
            assert!(check(name, false, &figures(bound - 0.001, 1.0)).is_err());
            assert!(check(name, false, &figures(bound, 0.0)[1..]).is_err());
        }
    }

    #[test]
    fn mixed_cold_public_gate_requires_a_complete_answer_under_five_seconds() {
        let mut figures = vec![
            Figure::new("p95 repeated complete", Unit::Seconds, vec![0.010]),
            Figure::new(INTERRUPTED, Unit::Count, vec![0.0]),
        ];
        assert!(check("value", true, &figures).is_err());
        figures.push(Figure::new("first complete", Unit::Seconds, vec![4.999]));
        assert!(check("value", true, &figures).is_ok());
        figures[2].samples[0] = 5.0;
        assert!(check("value", true, &figures).is_err());
    }

    /// The summary names each figure with its limit, a breach and a search
    /// that gave no answer, and the record keeps the same budgets.
    #[test]
    fn the_summary_shows_every_search_with_its_limits() {
        let figures = |p95| {
            vec![
                Figure::new("first complete", Unit::Seconds, vec![1.5]),
                Figure::new("p50 repeated complete", Unit::Seconds, vec![0.008]),
                Figure::new("p95 repeated complete", Unit::Seconds, vec![p95]),
                Figure::new("edited complete", Unit::Seconds, vec![0.03]),
                Figure::new(INTERRUPTED, Unit::Count, vec![0.0]),
            ]
        };
        let project = |name: &str, figures, invalid_reason| ProjectRecord {
            language: None,
            invalid_reason,
            name: name.into(),
            figures,
        };
        let mut record = Record {
            kind: "references".into(),
            label: "test".into(),
            gated: true,
            conditions: Conditions::current("release", None, true),
            projects: vec![
                project(
                    "mixed",
                    with_budgets(figures(0.012), &budgets("value", true)),
                    None,
                ),
                project(
                    "slow",
                    with_budgets(figures(0.05), &budgets("packageOnly", false)),
                    None,
                ),
                project("broken", vec![], Some("no answer".into())),
            ],
        };
        let summary = render_summary(&record, &["broken: no answer".into()]);
        assert_eq!(
            summary,
            format!(
                "## Reference search\n\n{}\n\n\
                 | Project | First answer | Repeated p50 | Repeated p95 | After an edit \
                 | Interrupted | Result |\n\
                 | --- | ---: | ---: | ---: | ---: | ---: | --- |\n\
                 | mixed | 1500.000 ms (limit < 5000.000 ms) | 8.000 ms \
                 | 12.000 ms (limit < 200.000 ms) | 30.000 ms | 0 (limit 0) | PASS |\n\
                 | slow | 1500.000 ms | 8.000 ms | 50.000 ms (limit < 50.000 ms) | 30.000 ms \
                 | 0 (limit 0) | FAIL |\n\
                 | broken | missing | missing | missing | missing | missing | FAIL |\n\n\
                 - broken: no answer\n",
                record.conditions.describe()
            )
        );
        record.gated = false;
        assert!(render_summary(&record, &[]).contains("This run doesn't enforce the limits."));
    }
}

mod workspace {
    use anyhow::{Context, Result};
    use std::path::{Path, PathBuf};
    use vlie_bench::bench::workspace::{WorkspaceBenchArgs, assemble, run, sanitize};

    fn source_files(root: &Path) -> Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
            let entry = entry.with_context(|| format!("listing {}", root.display()))?;
            if entry.file_type().is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|x| x == "java" || x == "kt")
            {
                files.push(entry.into_path());
            }
        }
        Ok(files)
    }

    #[test]
    fn assembly_stops_at_the_requested_file_count() {
        let temp = tempfile::tempdir().unwrap();
        let corpus = temp.path().join("corpus");
        let project = corpus.join("project");
        let model = project.join(".vlie");
        std::fs::create_dir_all(&model).unwrap();
        let sources = project.join("src");
        std::fs::create_dir(&sources).unwrap();
        for (name, source) in [
            ("A.java", "class A {}"),
            ("B.kt", "class B"),
            ("C.java", "class C {}"),
            ("Ignored.java", "class Ignored {}"),
        ] {
            std::fs::write(sources.join(name), source).unwrap();
        }
        let config = serde_json::json!({
            "version": 3,
            "modules": [{
                "id": "main",
                "source_roots": [{
                    "path": "src", "kind": "main", "language": "java", "excludes": ["Ignored.java"]
                }],
                "compilations": [{"name": "main", "source_roots": ["src"], "scopes": []}]
            }]
        });
        std::fs::write(model.join("project.json"), config.to_string()).unwrap();

        let out = temp.path().join("out");
        assert_eq!(assemble(&corpus, &out, 5).unwrap(), 5);
        let assembled = source_files(&out).unwrap();
        assert_eq!(assembled.len(), 5);
        assert!(
            assembled
                .iter()
                .all(|file| file.file_name().is_some_and(|n| n != "Ignored.java"))
        );
        let combined = vlie_sync_dispatch::load_project_config(&out)
            .unwrap()
            .unwrap();
        for module in combined.modules {
            let root = &module.source_roots[0].path;
            assert!(Path::new(root).is_relative());
            assert!(out.join(root).is_dir());
            assert_eq!(module.compilations[0].source_roots, [root.as_str()]);
        }
        let session = vlied_check::Session::open(&out, None, Some(1), |_| {}).unwrap();
        assert_eq!(session.files().len(), 5);
    }

    /// An assembly cut short leaves links to the corpus sources and no model.
    /// Assembling over them again must not write through those links.
    #[test]
    fn assembling_over_a_partial_workspace_keeps_the_corpus_sources() {
        let temp = tempfile::tempdir().unwrap();
        let corpus = temp.path().join("corpus");
        let project = corpus.join("project");
        std::fs::create_dir_all(project.join(".vlie")).unwrap();
        std::fs::create_dir(project.join("src")).unwrap();
        let source = project.join("src/A.java");
        std::fs::write(&source, "class A {}").unwrap();
        let config = serde_json::json!({
            "version": 3,
            "modules": [{
                "id": "main",
                "source_roots": [{"path": "src", "kind": "main", "language": "java"}]
            }]
        });
        std::fs::write(project.join(".vlie/project.json"), config.to_string()).unwrap();
        let out = temp.path().join("out");
        assert_eq!(assemble(&corpus, &out, 1).unwrap(), 1);
        std::fs::remove_file(out.join(".vlie/project.json")).unwrap();

        let error = assemble(&corpus, &out, 1).unwrap_err();

        assert!(error.to_string().contains("out"), "{error:#}");
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "class A {}");
    }

    #[test]
    fn a_module_id_becomes_one_path_segment() {
        assert_eq!(sanitize(":core:api"), "_core_api");
        assert_eq!(sanitize(""), "root");
    }

    #[test]
    fn run_rejects_zero_files_or_zero_runs() {
        let mut args = WorkspaceBenchArgs {
            files: 0,
            out: None,
            runs: 1,
            sample: 1,
            assemble_only: true,
        };
        assert!(run(&args).unwrap_err().to_string().contains("--files"));
        args.files = 1;
        args.runs = 0;
        assert!(run(&args).unwrap_err().to_string().contains("--runs"));
    }

    #[test]
    fn assemble_ignores_absent_source_root_when_present_root_has_files() {
        let temp = tempfile::tempdir().unwrap();
        let corpus = temp.path().join("corpus");
        let project = corpus.join("maven-lib");
        let model = project.join(".vlie");
        let main_src = project.join("src/main/java");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::create_dir_all(&main_src).unwrap();
        std::fs::write(main_src.join("A.java"), "class A {}").unwrap();
        let config = serde_json::json!({
            "version": 3,
            "modules": [{
                "id": "main",
                "source_roots": [
                    {"path": "src/main/java", "kind": "main", "language": "java"},
                    {"path": "src/test/java", "kind": "test", "language": "java"}
                ],
                "compilations": [
                    {"name": "main", "source_roots": ["src/main/java"], "scopes": []},
                    {"name": "test", "source_roots": ["src/test/java"], "scopes": []}
                ]
            }]
        });
        std::fs::write(model.join("project.json"), config.to_string()).unwrap();

        let out = temp.path().join("out");
        assert_eq!(assemble(&corpus, &out, 1).unwrap(), 1);
        assert_eq!(source_files(&out).unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn assemble_propagates_unreadable_source_root_error() {
        use std::os::unix::fs::PermissionsExt as _;

        let temp = tempfile::tempdir().unwrap();
        let corpus = temp.path().join("corpus");
        let project = corpus.join("broken");
        let model = project.join(".vlie");
        let blocked = project.join("src/main/java");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::create_dir_all(&blocked).unwrap();
        std::fs::write(blocked.join("A.java"), "class A {}").unwrap();
        let config = serde_json::json!({
            "version": 3,
            "modules": [{
                "id": "main",
                "source_roots": [{"path": "src/main/java", "kind": "main", "language": "java"}],
                "compilations": [{"name": "main", "source_roots": ["src/main/java"], "scopes": []}]
            }]
        });
        std::fs::write(model.join("project.json"), config.to_string()).unwrap();

        std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let out = temp.path().join("out");
        let result = assemble(&corpus, &out, 1);
        std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o755)).unwrap();

        let error = result.unwrap_err();
        assert!(format!("{error:#}").contains("src/main/java"), "{error:#}");
    }
}
