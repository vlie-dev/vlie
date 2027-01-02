// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use vlie_bench::bench::edit::{
    EDIT_BUDGET, EditArgs, EditKind, configure_open, default_label, edit, measure_project,
    median_with_a_body, missing_binary, open_run_figures, over_budget, parse_open, render_report,
    representative_file, rerun_figures, run,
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
    let chosen = |sources: &[(u64, &str)]| {
        let sources = sources
            .iter()
            .map(|&(size, name)| (size, PathBuf::from(name)))
            .collect();
        median_with_a_body(sources, |path| match path.to_str() {
            Some("Binary.java") => Err(std::io::ErrorKind::InvalidData.into()),
            Some("Gone.java") => Err(std::io::ErrorKind::NotFound.into()),
            _ => Ok(SOURCE.to_string()),
        })
    };
    assert_eq!(
        chosen(&[(1, "A.java"), (2, "Binary.java")]).unwrap(),
        Some(PathBuf::from("A.java"))
    );
    assert_eq!(chosen(&[(1, "Binary.java")]).unwrap(), None);
    assert_eq!(chosen(&[]).unwrap(), None);
    let error = chosen(&[(1, "A.java"), (2, "Gone.java")]).unwrap_err();
    assert!(error.to_string().contains("Gone.java"), "{error:#}");
}

/// The file nearest the median size is chosen, the smaller of two neighbors
/// first, and ties are broken by path.
#[test]
fn the_choice_walks_outward_from_the_median_size() {
    let chosen = |sources: &[(u64, &str)], without_body: &[&str]| {
        let sources = sources
            .iter()
            .map(|&(size, name)| (size, PathBuf::from(name)))
            .collect();
        median_with_a_body(sources, |path| {
            Ok(if without_body.contains(&path.to_str().unwrap()) {
                "interface I {}".to_string()
            } else {
                SOURCE.to_string()
            })
        })
        .unwrap()
        .map(|path| path.display().to_string())
    };
    let five = [
        (50, "e.java"),
        (10, "a.java"),
        (30, "c.java"),
        (20, "b.java"),
        (40, "d.java"),
    ];
    for (without, expected) in [
        (vec![], Some("c.java")),
        (vec!["c.java"], Some("b.java")),
        (vec!["c.java", "b.java"], Some("d.java")),
        (vec!["c.java", "b.java", "d.java"], Some("a.java")),
        (vec!["c.java", "b.java", "d.java", "a.java"], Some("e.java")),
        (vec!["a.java", "b.java", "c.java", "d.java", "e.java"], None),
    ] {
        assert_eq!(
            chosen(&five, &without).as_deref(),
            expected,
            "without {without:?}"
        );
    }
    assert_eq!(
        chosen(&[(1, "b.java"), (1, "a.java"), (1, "c.java")], &[]).as_deref(),
        Some("b.java")
    );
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
    let app_source =
        "package build\nclass App {\n    fun run() {\n        val value = 1 + 2 + 3\n    }\n}\n";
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
            let session = vlied_check::Session::open(&project.dir, None, Some(1), |_| {}).unwrap();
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
    let on =
        |session: &vlied_check::Session| vlie_salsa::check_enabled(session.database(), file, kind);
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

#[test]
fn an_open_line_needs_both_the_total_and_the_analysis_time() {
    for stderr in [
        "",
        "Warm run 2.000s + analysis 1.000s",
        "Cold run soon = analysis 1.000s, + analysis 1.000s",
        "Cold run 2.000s = workspace 0.5s",
        "Cold run 2.000s = workspace 0.5s + analysis soon",
    ] {
        assert_eq!(parse_open(stderr), None, "{stderr:?}");
    }
}

#[test]
fn the_fixed_time_of_an_open_is_what_analysis_leaves_and_never_negative() {
    let ms = Duration::from_millis;
    let figures = open_run_figures(&[(ms(1000), ms(250)), (ms(500), ms(750))]);
    let found: Vec<(&str, Vec<f64>)> = figures
        .iter()
        .map(|f| (f.name.as_str(), f.samples.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("open:total", vec![1.0, 0.5]),
            ("open:fixed", vec![0.75, 0.0]),
            ("open:analysis", vec![0.25, 0.75]),
        ]
    );
}

#[test]
fn the_open_command_checks_one_file_without_a_daemon() {
    for (jobs, arguments) in [
        (
            None,
            vec!["check", "--file", "/p/A.java", "--project", "/p"],
        ),
        (
            Some(2),
            vec![
                "check",
                "--file",
                "/p/A.java",
                "--project",
                "/p",
                "--jobs",
                "2",
            ],
        ),
    ] {
        let mut command = Command::new("vlie");
        configure_open(&mut command, Path::new("/p/A.java"), Path::new("/p"), jobs);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            arguments,
            "{jobs:?}"
        );
        let variables: Vec<_> = command.get_envs().collect();
        assert_eq!(variables, [("VLIE_NO_DAEMON".as_ref(), Some("1".as_ref()))]);
    }
}

#[test]
fn a_missing_binary_names_the_cargo_profile_that_builds_it() {
    for (profile, cargo) in [("debug", "dev"), ("dist", "dist"), ("release", "release")] {
        let message = missing_binary(Path::new("/w/vlie"), profile);
        assert!(
            message.contains(&format!("--profile {cargo} -p vlie")),
            "{message}"
        );
        assert!(
            message.starts_with("no vlie binary at /w/vlie"),
            "{message}"
        );
    }
}

#[test]
fn a_run_counts_the_rerun_work_of_each_phase_and_marks_the_budget() {
    let seconds = |name: &str, value| Figure::new(name, Unit::Seconds, vec![value]);
    let rerun = |name: &str, value| Figure::new(name, Unit::Count, vec![value]);
    let project = |name: &str, figures| ProjectRecord {
        language: None,
        invalid_reason: None,
        name: name.to_string(),
        figures,
    };
    let record = Record {
        kind: "edit".into(),
        label: "t".into(),
        gated: false,
        conditions: Conditions::current("debug", None, false),
        projects: vec![
            project(
                "fast",
                vec![
                    seconds("open:total", 1.0),
                    seconds("body:file", 0.050),
                    rerun("body:file:rerun:parse:files", 1.0),
                    rerun("body:file:rerun:parse:nodes", 7.0),
                    rerun("body:file:rerun:inference:bodies", 2.0),
                    rerun("body:file:rerun:inference:skipped", 0.0),
                    rerun("body:file:rerun:nophase", 3.0),
                ],
            ),
            project("slow", vec![seconds("body:file", 0.060)]),
            project("unmeasured", Vec::new()),
        ],
    };
    let out = render_report(&record, true);
    assert!(out.contains("diagnostics: every one enabled\n"), "{out}");
    assert!(
        out.lines()
            .any(|line| line.split_whitespace().take(2).eq(["fast", "1.0000s"])),
        "{out}"
    );
    assert!(
        out.contains("  fast               50.0 ms, within\n"),
        "{out}"
    );
    assert!(
        out.contains("  slow               60.0 ms, OVER\n"),
        "{out}"
    );
    assert!(out.contains("  unmeasured         missing\n"), "{out}");
    assert!(
        out.contains("body:file         parse: files=1 nodes=7; inference: bodies=2\n"),
        "{out}"
    );
    assert!(!out.contains("skipped"), "{out}");
    assert!(render_report(&record, false).contains("as the project configures them"),);
}
