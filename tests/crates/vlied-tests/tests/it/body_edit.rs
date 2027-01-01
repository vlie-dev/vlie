// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A one-statement body edit in a warm `Session` must recompute only work that
//! depends on the edited body, both when refreshing the edited file alone and
//! when bringing the rest of the project current (`REQ-7112`, `REQ-3913`).

use std::sync::Arc;

use vlie_runtime::counters::{WorkCount, delta};
use vlied_check::Session;

/// Isolate process-global work counters when tests run in one process under
/// `cargo test`; under `cargo nextest`, each test already owns its process.
fn in_isolated_process(name: &str) -> bool {
    if std::env::var_os("NEXTEST_RUN_ID").is_some()
        || std::env::var_os("VLIE_BODY_EDIT_TEST").is_some()
    {
        return true;
    }
    let status =
        std::process::Command::new(std::env::current_exe().expect("current test executable path"))
            .arg("--exact")
            .arg(format!("body_edit::{name}"))
            .env("VLIE_BODY_EDIT_TEST", "1")
            .status()
            .expect("isolated test subprocess ran");
    assert!(status.success());
    false
}

fn count_of(work: &[WorkCount], name: &str) -> u64 {
    work.iter().find(|c| c.name == name).map_or(0, |c| c.value)
}

fn format_work(work: &[WorkCount]) -> String {
    work.iter()
        .filter(|c| c.value > 0)
        .map(|c| format!("{}:{}={}", c.phase.name(), c.name, c.value))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Write `file_count` Java interfaces in package `app`, where `I0` has one
/// default method `f()` and every other interface `I1..I{file_count}` calls
/// `I0.f()` and declares `extra_methods` additional default methods.
fn write_project(file_count: usize, extra_methods: usize) -> (tempfile::TempDir, String, String) {
    let tmp = tempfile::TempDir::new().expect("create temp workspace");
    let src = tmp.path().join("src/main/java/app");
    std::fs::create_dir_all(&src).expect("create source directory");
    let edited_before =
        "package app;\npublic interface I0 {\n    default int f() {\n        return 1;\n    }\n}\n"
            .to_owned();
    let edited_after =
        "package app;\npublic interface I0 {\n    default int f() { int vlieBenchEdit = 0;\n        return 1;\n    }\n}\n"
            .to_owned();
    std::fs::write(src.join("I0.java"), &edited_before).expect("write I0.java");
    for i in 1..file_count {
        let mut source = format!(
            "package app;\npublic interface I{i} {{\n    default int use(I0 o) {{ return o.f() + {i}; }}\n"
        );
        for m in 0..extra_methods {
            use std::fmt::Write as _;
            writeln!(source, "    default int m{m}() {{ return {m}; }}")
                .expect("format extra method");
        }
        source.push_str("}\n");
        std::fs::write(src.join(format!("I{i}.java")), source).expect("write generated interface");
    }
    (tmp, edited_before, edited_after)
}

/// Open a `Session` on `dir`, warm every file's diagnostics, and return the
/// session, the edited file's ID (`I0.java`), and every indexed file ID.
fn open_warm_session(
    dir: &std::path::Path,
    all_diagnostics: bool,
) -> (Session, vlie_core::FileId, Vec<vlie_core::FileId>) {
    let mut session = Session::open(dir, None, Some(1), |_| {}).expect("open session");
    if all_diagnostics {
        session.enable_all_diagnostics();
    }
    let all = session.files().to_vec();
    let edited = all
        .iter()
        .copied()
        .find(|&id| session.path(id).ends_with("I0.java"))
        .expect("I0.java is indexed");
    session.diagnostics(&all).expect("warm session diagnostics");
    (session, edited, all)
}

/// Requesting only the edited file's diagnostics after a one-statement body
/// edit must not re-parse, re-lower, or re-infer other files in a workspace
/// larger than the parse and class-file LRU caps (`REQ-7112`).
#[test]
fn single_file_diagnostics_skips_untouched_files() {
    if !in_isolated_process("single_file_diagnostics_skips_untouched_files") {
        return;
    }
    // 135 files > full_cst LRU (64) and > class_files_completed / body LRU (128).
    let (tmp, before, after) = write_project(135, 0);
    let (mut session, edited, all) = open_warm_session(tmp.path(), false);

    // Run 1 transitions the edited file from disk (MEDIUM) to editor (LOW)
    // durability; run 2 exercises the steady-state LOW-durability edit path.
    for run in 1..=2 {
        let start = vlie_analysis::counters::work_counts();
        session.set_text(edited, Arc::from(after.as_str()));
        let diagnostics = session.diagnostics(&[edited]).unwrap();
        let work = delta(&start, &vlie_analysis::counters::work_counts());

        let errors: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.severity == vlie_diagnostics::Severity::Error)
            .map(|d| d.diagnostic.code())
            .collect();
        assert!(
            errors.is_empty(),
            "run {run}: body edit introduced unexpected error diagnostics: {errors:?}"
        );
        assert_eq!(
            count_of(&work, "full_parses"),
            1,
            "run {run}: single-file diagnostics re-parsed untouched files: [{}]",
            format_work(&work),
        );
        assert!(
            count_of(&work, "bodies_lowered") <= 1,
            "run {run}: single-file diagnostics re-lowered untouched bodies: [{}]",
            format_work(&work),
        );
        assert!(
            count_of(&work, "bodies_inferred") <= 1,
            "run {run}: single-file diagnostics re-inferred untouched bodies: [{}]",
            format_work(&work),
        );
        assert!(
            count_of(&work, "flow_bodies") <= 1,
            "run {run}: single-file diagnostics re-ran flow on untouched bodies: [{}]",
            format_work(&work),
        );
        assert!(
            count_of(&work, "semantic_files") <= 1,
            "run {run}: single-file diagnostics re-ran semantic checks on untouched files: [{}]",
            format_work(&work),
        );

        session.set_text(edited, Arc::from(before.as_str()));
        session.diagnostics(&all).unwrap();
    }
}

/// Bringing the whole project current after a one-statement body edit must not
/// re-lower, re-infer, re-flow, or re-check untouched bodies when the workspace
/// has more bodies than the per-body LRU cap, even when every file fits within
/// file-level LRU caps.
#[test]
fn project_refresh_skips_untouched_bodies() {
    if !in_isolated_process("project_refresh_skips_untouched_bodies") {
        return;
    }
    // 10 files (< 64) with 1 + 9 * 18 = 163 bodies (> 128).
    let (tmp, before, after) = write_project(10, 17);
    let (mut session, edited, all) = open_warm_session(tmp.path(), true);

    for run in 1..=2 {
        session.set_text(edited, Arc::from(after.as_str()));
        session.diagnostics(&[edited]).unwrap();

        let start = vlie_analysis::counters::work_counts();
        session.diagnostics(&all).unwrap();
        let work = delta(&start, &vlie_analysis::counters::work_counts());

        for counter in [
            "full_parses",
            "bodies_lowered",
            "bodies_inferred",
            "flow_bodies",
            "semantic_files",
            "hir_check_bodies",
            "syntax_check_files",
        ] {
            assert_eq!(
                count_of(&work, counter),
                0,
                "run {run}: project refresh re-ran {counter} on untouched bodies: [{}]",
                format_work(&work),
            );
        }

        session.set_text(edited, Arc::from(before.as_str()));
        session.diagnostics(&all).unwrap();
    }
}

/// Bringing the whole project current after a one-statement body edit must not
/// re-parse, re-infer, re-flow, or re-check untouched files when the workspace
/// has more files than the file-level LRU caps.
#[test]
fn project_refresh_skips_untouched_files() {
    if !in_isolated_process("project_refresh_skips_untouched_files") {
        return;
    }
    // 135 files (> 128) and 135 bodies (> 128).
    let (tmp, before, after) = write_project(135, 0);
    let (mut session, edited, all) = open_warm_session(tmp.path(), false);

    for run in 1..=2 {
        session.set_text(edited, Arc::from(after.as_str()));
        session.diagnostics(&[edited]).unwrap();

        let start = vlie_analysis::counters::work_counts();
        session.diagnostics(&all).unwrap();
        let work = delta(&start, &vlie_analysis::counters::work_counts());

        for counter in [
            "full_parses",
            "bodies_lowered",
            "bodies_inferred",
            "flow_bodies",
            "semantic_files",
            "hir_check_bodies",
            "syntax_check_files",
        ] {
            assert_eq!(
                count_of(&work, counter),
                0,
                "run {run}: project refresh re-ran {counter} on untouched files: [{}]",
                format_work(&work),
            );
        }

        session.set_text(edited, Arc::from(before.as_str()));
        session.diagnostics(&all).unwrap();
    }
}

/// A Kotlin block-body edit (with an explicit return type) must not re-parse,
/// re-infer, or re-flow untouched Kotlin callers in other files.
#[test]
fn kotlin_block_body_edit_skips_untouched_files() {
    if !in_isolated_process("kotlin_block_body_edit_skips_untouched_files") {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src/main/kotlin/app");
    std::fs::create_dir_all(&src).unwrap();
    let before = "package app\nfun target(): Int {\n    return 1\n}\n";
    let after = "package app\nfun target(): Int {\n    val edit = 0\n    return 1 + edit\n}\n";
    std::fs::write(src.join("Target.kt"), before).unwrap();
    for i in 1..10 {
        let mut caller = format!("package app\nfun use{i}(): Int {{ return target() + {i} }}\n");
        for m in 0..17 {
            use std::fmt::Write as _;
            writeln!(caller, "fun extra{i}_{m}(): Int {{ return {m} }}").unwrap();
        }
        std::fs::write(src.join(format!("Caller{i}.kt")), caller).unwrap();
    }

    let mut session = Session::open(tmp.path(), None, Some(1), |_| {}).unwrap();
    let all = session.files().to_vec();
    let edited = all
        .iter()
        .copied()
        .find(|&id| session.path(id).ends_with("Target.kt"))
        .expect("Target.kt is indexed");
    session.diagnostics(&all).unwrap();

    for run in 1..=2 {
        let start = vlie_analysis::counters::work_counts();
        session.set_text(edited, Arc::from(after));
        session.diagnostics(&[edited]).unwrap();
        let file_work = delta(&start, &vlie_analysis::counters::work_counts());
        assert_eq!(
            count_of(&file_work, "full_parses"),
            1,
            "run {run}: Kotlin single-file refresh re-parsed untouched files: [{}]",
            format_work(&file_work),
        );
        assert!(
            count_of(&file_work, "bodies_inferred") <= 1,
            "run {run}: Kotlin single-file refresh re-inferred untouched bodies: [{}]",
            format_work(&file_work),
        );

        let proj_start = vlie_analysis::counters::work_counts();
        session.diagnostics(&all).unwrap();
        let proj_work = delta(&proj_start, &vlie_analysis::counters::work_counts());
        for counter in [
            "full_parses",
            "bodies_lowered",
            "bodies_inferred",
            "flow_bodies",
            "semantic_files",
        ] {
            assert_eq!(
                count_of(&proj_work, counter),
                0,
                "run {run}: Kotlin project refresh re-ran {counter} on untouched files: [{}]",
                format_work(&proj_work),
            );
        }

        session.set_text(edited, Arc::from(before));
        session.diagnostics(&all).unwrap();
    }
}

/// Edits that change a Kotlin expression body's inferred return type or a
/// Kotlin `contract { ... }` block inside a function body must invalidate
/// cached diagnostics for callers in other files.
#[test]
fn kotlin_expression_body_and_contract_edits_refresh_callers() {
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src/main/kotlin/app");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("Lib.kt"),
        "package app\n\
         import kotlin.contracts.*\n\
         fun answer() = 1\n\
         fun requireNonNull(x: Any?) {\n\
             contract { returns() implies (x != null) }\n\
             if (x == null) throw IllegalArgumentException()\n\
         }\n",
    )
    .unwrap();
    std::fs::write(
        src.join("Caller.kt"),
        "package app\n\
         fun useAnswer(): Int {\n\
             val n: Int = answer()\n\
             return n\n\
         }\n\
         fun useContract(s: String?): Int {\n\
             requireNonNull(s)\n\
             return s.length\n\
         }\n",
    )
    .unwrap();

    let mut session = Session::open(tmp.path(), None, Some(1), |_| {}).unwrap();
    let all = session.files().to_vec();
    let lib = all
        .iter()
        .copied()
        .find(|&id| session.path(id).ends_with("Lib.kt"))
        .expect("Lib.kt is indexed");
    let caller_kinds = |session: &Session| -> Vec<vlie_diagnostics::DiagnosticKind> {
        session
            .diagnostics(&all)
            .unwrap()
            .into_iter()
            .filter(|d| d.path.ends_with("Caller.kt"))
            .map(|d| d.diagnostic.kind)
            .collect()
    };

    assert!(
        caller_kinds(&session).is_empty(),
        "initial callers are clean: {:?}",
        caller_kinds(&session),
    );

    // Changing the expression body changes the inferred return type.
    session.set_text(
        lib,
        Arc::from(
            "package app\n\
             import kotlin.contracts.*\n\
             fun answer() = \"one\"\n\
             fun requireNonNull(x: Any?) {\n\
                 contract { returns() implies (x != null) }\n\
                 if (x == null) throw IllegalArgumentException()\n\
             }\n",
        ),
    );
    assert!(
        caller_kinds(&session).contains(&vlie_diagnostics::DiagnosticKind::KTypeMismatch),
        "expression-body edit must refresh Caller.kt: {:?}",
        caller_kinds(&session),
    );

    // Restoring `answer()` and removing the non-null contract inside the block
    // body must invalidate `Caller.kt` so `s.length` reports `KUnsafeCall`.
    session.set_text(
        lib,
        Arc::from(
            "package app\n\
             import kotlin.contracts.*\n\
             fun answer() = 1\n\
             fun requireNonNull(x: Any?) {\n\
                 if (x == null) throw IllegalArgumentException()\n\
             }\n",
        ),
    );
    let kinds = caller_kinds(&session);
    assert!(
        !kinds.contains(&vlie_diagnostics::DiagnosticKind::KTypeMismatch),
        "restoring answer() must clear KTypeMismatch: {kinds:?}",
    );
    assert!(
        kinds.contains(&vlie_diagnostics::DiagnosticKind::KUnsafeCall),
        "removing contract inside block body must refresh Caller.kt: {kinds:?}",
    );
}

/// A Java body edit that shifts a declaration referenced by another file's
/// related location must update that related range, and a Java signature edit
/// must refresh callers in other files.
#[test]
fn java_signature_edit_and_shifted_related_location_refresh_dependents() {
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src/main/java/app");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
    std::fs::write(
        tmp.path().join(".vlie/project.json"),
        serde_json::json!({
            "version": 2,
            "modules": [{
                "id": ":app",
                "path": ".",
                "source_roots": [{
                    "path": "src/main/java",
                    "kind": "source",
                    "language": "java"
                }],
                "dependencies": []
            }]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        src.join("Base.java"),
        "package app;\n\
         public class Base {\n\
             public void before() { int a = 1; }\n\
             public void run() {}\n\
         }\n",
    )
    .unwrap();
    std::fs::write(
        src.join("Sub.java"),
        "package app;\n\
         class Sub extends Base {\n\
             void run() {}\n\
         }\n",
    )
    .unwrap();
    std::fs::write(
        src.join("Caller.java"),
        "package app;\n\
         class Caller {\n\
             void call(Base b) { b.run(); }\n\
         }\n",
    )
    .unwrap();

    let mut session = Session::open(tmp.path(), None, Some(1), |_| {}).unwrap();
    let all = session.files().to_vec();
    let base = all
        .iter()
        .copied()
        .find(|&id| session.path(id).ends_with("Base.java"))
        .expect("Base.java is indexed");

    let initial = session.diagnostics(&all).unwrap();
    let related_range = |diags: &[vlied_output::FileDiagnostic]| {
        diags
            .iter()
            .find(|d| {
                d.path.ends_with("Sub.java")
                    && d.diagnostic.kind == vlie_diagnostics::DiagnosticKind::OverrideWeakerAccess
            })
            .expect("Sub.java reports OverrideWeakerAccess")
            .related[0]
            .range
    };
    let before_range = related_range(&initial);

    // Body-only edit in `before()` shifts `run()`'s byte offset in Base.java.
    session.set_text(
        base,
        Arc::from(
            "package app;\n\
             public class Base {\n\
                 public void before() {\n\
                     int a = 1;\n\
                     int shifted = a + 2;\n\
                 }\n\
                 public void run() {}\n\
             }\n",
        ),
    );
    let after_body = session.diagnostics(&all).unwrap();
    let after_range = related_range(&after_body);
    assert!(
        after_range.start() > before_range.start(),
        "shifted related range must update: before={before_range:?} after={after_range:?}",
    );

    // Signature edit renaming `run()` must refresh Caller.java.
    session.set_text(
        base,
        Arc::from(
            "package app;\n\
             public class Base {\n\
                 public void before() { int a = 1; }\n\
                 public void start() {}\n\
             }\n",
        ),
    );
    let after_sig = session.diagnostics(&all).unwrap();
    assert!(
        after_sig.iter().any(|d| {
            d.path.ends_with("Caller.java")
                && d.diagnostic.kind == vlie_diagnostics::DiagnosticKind::UnresolvedMethod
        }),
        "renaming Base.run must report UnresolvedMethod in Caller.java",
    );
}

/// `J06010` (`SourceFileWithoutClass`) is deduplicated across a compilation so
/// only the first referencing file reports it. A body edit in an earlier file
/// that drops the reference, re-introduces it, or parse-caps the earlier file
/// must refresh the later file in both directions without touching unrelated
/// files.
#[test]
fn java_source_path_miss_transfers_in_both_directions_and_on_parse_cap() {
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src");
    let sp = tmp.path().join("sp/p");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&sp).unwrap();
    std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
    std::fs::write(
        tmp.path().join(".vlie/project.json"),
        serde_json::json!({
            "version": 2,
            "modules": [{
                "id": ":app",
                "path": ".",
                "source_roots": [{"path": "src", "kind": "source", "language": "java"}],
                "dependencies": [],
                "compiler": {"java_compiler_args": ["-sourcepath", "sp"]}
            }]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(sp.join("A.java"), "package q; public class A {}\n").unwrap();
    std::fs::write(
        src.join("First.java"),
        "class First { void f() { p.A a = null; } }\n",
    )
    .unwrap();
    std::fs::write(
        src.join("Second.java"),
        "class Second { void g() { p.A a = null; } }\n",
    )
    .unwrap();
    std::fs::write(src.join("Other.java"), "class Other { void h() {} }\n").unwrap();

    let mut session = Session::open(tmp.path(), None, Some(1), |_| {}).unwrap();
    let all = session.files().to_vec();
    let first = all
        .iter()
        .copied()
        .find(|&id| session.path(id).ends_with("First.java"))
        .expect("First.java is indexed");
    let has_j06010 = |diags: &[vlied_output::FileDiagnostic], name: &str| {
        diags.iter().any(|d| {
            d.path.ends_with(name)
                && d.diagnostic.kind == vlie_diagnostics::DiagnosticKind::SourceFileWithoutClass
        })
    };

    let summary = |diags: &[vlied_output::FileDiagnostic]| -> Vec<(String, &'static str)> {
        diags
            .iter()
            .map(|d| (d.path.display().to_string(), d.diagnostic.code()))
            .collect()
    };

    // Initial: First reports J06010; Second has J06010 deduplicated out.
    let initial = session.diagnostics(&all).unwrap();
    assert!(
        has_j06010(&initial, "First.java"),
        "{:?}",
        summary(&initial)
    );
    assert!(
        !has_j06010(&initial, "Second.java"),
        "{:?}",
        summary(&initial)
    );

    // Direction 1: body edit removes p.A from First -> Second must now report J06010.
    session.set_text(
        first,
        Arc::from("class First { void f() { int x = 1; } }\n"),
    );
    let dropped = session.diagnostics(&all).unwrap();
    assert!(
        !has_j06010(&dropped, "First.java"),
        "{:?}",
        summary(&dropped)
    );
    assert!(
        has_j06010(&dropped, "Second.java"),
        "{:?}",
        summary(&dropped)
    );

    // Direction 2: body edit re-adds p.A in First -> J06010 moves back to First.
    session.set_text(
        first,
        Arc::from("class First { void f() { p.A a = null; } }\n"),
    );
    let restored = session.diagnostics(&all).unwrap();
    assert!(
        has_j06010(&restored, "First.java"),
        "{:?}",
        summary(&restored)
    );
    assert!(
        !has_j06010(&restored, "Second.java"),
        "{:?}",
        summary(&restored)
    );

    // Parse-cap direction: 101 syntax errors inside First's body cap First so
    // Second must take over J06010.
    let capped_first = format!(
        "class First {{ void f() {{ p.A a = null; {} }} }}\n",
        "int x = ; ".repeat(101)
    );
    session.set_text(first, Arc::from(capped_first));
    let capped = session.diagnostics(&all).unwrap();
    assert!(!has_j06010(&capped, "First.java"), "{:?}", summary(&capped));
    assert!(has_j06010(&capped, "Second.java"), "{:?}", summary(&capped));
}
