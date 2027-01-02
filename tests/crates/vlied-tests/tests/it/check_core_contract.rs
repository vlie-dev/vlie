// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_check::{check, cst_dump, diagnostics,
//! session, strict}` covering metrics, working sets, CST dumping, diagnostic
//! reporting helpers, session caching/dedup, and strict validation.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::json;
use vlie::cli::OutputFormat;
use vlie_core::{FileId, Language};
use vlie_salsa::CallCancellation;
use vlie_test_mocks::TestDb;
use vlie_vfs::FileLanguage;
use vlied_check::check::{
    CheckError, CheckReporting, CheckTimings, LoadedCheckContext, Measure, SourceStats,
    check_snapshot, checks_since, computes_fixes, ensure_complete_sources, in_working_set,
    in_working_set_with, run_loaded_check, working_set_for_check, working_set_of,
};
use vlied_check::cst_dump::{DumpCstError, dump_cst};
use vlied_check::diagnostics::{
    Reporter, compilation_reports_with_class_files, incomplete_physical_files, name_stdin_edits,
};
use vlied_check::load::load;
use vlied_check::scope::{CheckScope, Surroundings, TextInput};
use vlied_check::session::Session;
use vlied_check::strict::{validate_files_until, validate_files_with};
use vlied_output::STDIN_NAME;

#[test]
fn computes_fixes_matches_format_contract() {
    for enabled in [OutputFormat::Text, OutputFormat::Json, OutputFormat::Agent] {
        assert!(computes_fixes(enabled), "format={enabled:?}");
    }
    for disabled in [
        OutputFormat::Compact,
        OutputFormat::Sarif,
        OutputFormat::Github,
        OutputFormat::Gitlab,
    ] {
        assert!(!computes_fixes(disabled), "format={disabled:?}");
    }
}

#[test]
fn working_set_and_metrics_cover_boundaries_and_fallback_models() {
    let dir = tempfile::tempdir().expect("tempdir");

    // 1. Missing `.vlie/project.json` yields unrestricted working set.
    let no_model = working_set_of(dir.path());
    assert!(no_model.is_unrestricted());

    // 2. Malformed `.vlie/project.json` falls back cleanly to unrestricted.
    std::fs::create_dir_all(dir.path().join(".vlie")).expect("create .vlie");
    std::fs::write(dir.path().join(".vlie/project.json"), "{invalid json").expect("write");
    let bad_model = working_set_of(dir.path());
    assert!(bad_model.is_unrestricted());

    // 3. Valid model with explicit `working_set` filters modules.
    let model = json!({
        "version": 2,
        "working_set": [":app"],
        "modules": [
            {"id": ":app", "path": ".", "source_roots": [{"path": "app", "kind": "source", "language": "java"}], "dependencies": []},
            {"id": ":lib", "path": ".", "source_roots": [{"path": "lib", "kind": "source", "language": "java"}], "dependencies": []}
        ]
    });
    std::fs::write(dir.path().join(".vlie/project.json"), model.to_string()).expect("write");
    std::fs::create_dir_all(dir.path().join("app")).expect("create app");
    std::fs::create_dir_all(dir.path().join("lib")).expect("create lib");
    std::fs::write(dir.path().join("app/A.java"), "class A {}\n").expect("write A");
    std::fs::write(dir.path().join("lib/B.java"), "class B {}\n").expect("write B");

    let ws = working_set_of(dir.path());
    assert!(!ws.is_unrestricted());
    assert!(ws.includes_module(Some(":app")));
    assert!(!ws.includes_module(Some(":lib")));

    let (loaded, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load");
    assert_eq!(loaded.files_indexed.len(), 2);

    let filtered = in_working_set(&loaded.db, dir.path(), &loaded.files_indexed);
    assert_eq!(filtered.len(), 1);
    assert!(loaded.vfs.file_path(filtered[0]).ends_with("A.java"));

    // Unrestricted fast path keeps every file, even with no module assignments in a bare TestDb.
    let mut bare = TestDb::new();
    let (_, id0) = bare.add_java("class Bare {}");
    bare.seal_workspace();
    assert_eq!(in_working_set_with(bare.db(), &no_model, &[id0]), vec![id0]);
    assert_eq!(in_working_set_with(bare.db(), &ws, &[id0]), vec![id0]);

    // `working_set_for_check` preserves app file under default config.
    let cfg = vlied_check::installed_diagnostics_config(&loaded.db);
    let for_check =
        working_set_for_check(&loaded.db, &loaded.project_root, &loaded.files_indexed, cfg);
    assert_eq!(for_check, filtered);

    // `check_snapshot` and `checks_since` delta math & saturating_sub safety.
    let snap = check_snapshot();
    assert!(checks_since(&snap).iter().all(|&(_, n)| n > 0));
    let inflated: Vec<u64> = snap.iter().map(|&v| v.saturating_add(1_000_000)).collect();
    assert!(checks_since(&inflated).is_empty());

    // `CheckTimings::file_analysis` handles `jobs == 0`, `jobs == 1`, and `jobs > 1`.
    let serial = CheckTimings {
        warm: false,
        workspace_bootstrap: Duration::from_millis(5),
        classpath_bootstrap: Duration::from_millis(10),
        analysis: Duration::from_millis(50),
        classpath_prefetch: Duration::from_millis(2),
        classpath_prefetch_joined: false,
        jobs: 0,
        shared_warmup: Duration::from_millis(3),
        stub_decode: Duration::from_millis(15),
    };
    assert_eq!(serial.file_analysis(), Duration::from_millis(35));
    assert_eq!(serial.total(), Duration::from_millis(70));

    let parallel = CheckTimings { jobs: 4, ..serial };
    assert_eq!(parallel.file_analysis(), Duration::from_millis(50));

    // `SourceStats::lines_per_second` returns 0.0 on zero elapsed duration.
    let stats = SourceStats {
        files: 1,
        bytes: 100,
        lines: 10,
        jars: 0,
        jar_bytes: 0,
    };
    assert_eq!(stats.lines_per_second(Duration::ZERO), 0.0);
    assert!((stats.lines_per_second(Duration::from_secs(2)) - 5.0).abs() < 1e-6);
}

#[test]
fn cst_dump_accepts_bom_only_and_rejects_unsupported_and_extensionless_paths() {
    let dir = tempfile::tempdir().expect("tempdir");

    // BOM-only Java file has no content bytes after BOM -> succeeds with empty tree.
    let bom_file = dir.path().join("BomOnly.java");
    std::fs::write(&bom_file, b"\xEF\xBB\xBF").expect("write BOM");
    let mut out = Vec::new();
    dump_cst(&bom_file, &mut out).expect("BOM-only file should dump cleanly");
    let text = String::from_utf8(out).expect("utf8");
    assert!(!text.is_empty());

    // Extensionless path and non-Java/Kotlin files return UnsupportedLanguage.
    for name in ["Makefile", "notes.rs", "data.xml"] {
        let path = dir.path().join(name);
        std::fs::write(&path, "content").expect("write");
        let err = dump_cst(&path, &mut Vec::new()).expect_err("must reject");
        assert!(
            matches!(err, DumpCstError::UnsupportedLanguage(_)),
            "{name}: {err}"
        );
        assert!(!err.to_string().is_empty());
    }

    // Missing file returns Read error with non-empty Display.
    let missing_err =
        dump_cst(&dir.path().join("NoSuch.java"), &mut Vec::new()).expect_err("missing");
    assert!(matches!(missing_err, DumpCstError::Read { .. }));
    assert!(!missing_err.to_string().is_empty());

    // Non-UTF-8 bytes in a `.java` file return Undecodable error.
    let bad_utf8 = dir.path().join("Invalid.java");
    std::fs::write(&bad_utf8, [0xFF, 0xFE, 0xFD]).expect("write invalid utf8");
    let undec_err = dump_cst(&bad_utf8, &mut Vec::new()).expect_err("undecodable");
    assert!(matches!(undec_err, DumpCstError::Undecodable(_)));
    assert!(!undec_err.to_string().is_empty());
}

#[test]
fn diagnostics_helpers_cover_stdin_rekeying_incomplete_files_and_compilation_fallbacks() {
    // `name_stdin_edits` safely ignores fixes without matching edit/changes/document keys
    // and rekeys matching entries to `<stdin>`.
    let mut fixes = vec![
        json!({ "id": "no-edit" }),
        json!({ "id": "no-changes", "edit": {} }),
        json!({ "id": "non-object-changes", "edit": { "changes": [] } }),
        json!({ "id": "other-doc", "edit": { "changes": { "Other.java": [] } } }),
        json!({ "id": "match", "edit": { "changes": { "file:///stdin.java": [{ "text": "x" }] } } }),
    ];
    name_stdin_edits(&mut fixes, "file:///stdin.java");
    assert!(fixes[3]["edit"]["changes"].get("Other.java").is_some());
    assert!(
        fixes[4]["edit"]["changes"]
            .get("file:///stdin.java")
            .is_none()
    );
    assert!(fixes[4]["edit"]["changes"].get(STDIN_NAME).is_some());

    // `incomplete_physical_files` flags both partial and capped unit reports.
    let mut db = TestDb::new();
    let (sf_ok, id_ok) = db.add_java("class Ok {}");
    let (sf_partial, id_partial) = db.add_java("class Partial {}");
    let (sf_capped, id_capped) = db.add_java("class Capped {}");
    db.seal_workspace();

    let vfs = vlie_vfs::Vfs::new();
    let mk_report = |unit, partial, capped| vlie_analysis::UnitReport {
        unit,
        diagnostics: Vec::new().into(),
        partial,
        capped,
        elapsed: Duration::ZERO,
    };
    let reports = vec![
        mk_report(sf_ok, false, false),
        mk_report(sf_partial, true, false),
        mk_report(sf_capped, false, true),
    ];
    let incomplete = incomplete_physical_files(db.db(), &vfs, &reports);
    assert!(!incomplete.contains(&id_ok));
    assert!(incomplete.contains(&id_partial));
    assert!(incomplete.contains(&id_capped));

    // `Reporter::collect_reports` with `actions: None` and empty reports succeeds cleanly.
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("Clean.java"), "class Clean {}\n").expect("write");
    let (loaded, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load");
    let formats = vlie_sync_dispatch::FormatConfigs::default();
    let reporter = Reporter {
        actions: None,
        db: &loaded.db,
        vfs: &loaded.vfs,
        project_root: &loaded.project_root,
        config: vlied_check::installed_diagnostics_config(&loaded.db),
        formats: &formats,
    };
    let (found, completed) = reporter.collect_reports(&[]);
    assert!(found.is_empty());
    assert!(completed.into_diagnostics(&loaded.db).is_empty());

    // `compilation_reports_with_class_files` handles empty reports cleanly (at most
    // workspace-level diagnostics like missing-model/JDK, never per-file diagnostics).
    let ws = vlie_workspace::WorkingSet::unrestricted();
    let rendered = compilation_reports_with_class_files(
        &loaded.db,
        &loaded.project_root,
        std::iter::empty::<(FileId, &vlied_output::FileDiagnostic)>(),
        Vec::new(),
        None,
        &ws,
    );
    assert!(
        rendered.iter().all(|d| !d.path.ends_with(".java")),
        "no per-file diagnostics expected from empty reports"
    );
}

#[test]
fn session_cache_deduplicates_files_and_handles_availability_and_edits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file_path = dir.path().join("Demo.java");
    std::fs::write(&file_path, "class Demo { int x = ; }\n").expect("write");

    let (loaded, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load");
    let mut session = Session::from_loaded(loaded);
    assert_eq!(session.jobs(), 1);
    assert_eq!(session.files().len(), 1);
    let file_id = session.files()[0];
    let _reader = session.disk_reader();
    let _usage = session.memo_usage();

    let (lang, text) = session.source(file_id).expect("valid file source");
    assert_eq!(lang, Language::Java);
    assert!(text.contains("int x = ;"));
    assert!(session.source(FileId::new(99_999)).is_none());

    // Regression: passing duplicate FileIds must not duplicate returned diagnostics.
    let dup_diags = session
        .diagnostics(&[file_id, file_id, FileId::new(99_999)])
        .expect("diagnostics with duplicates");
    let single_diags = session.diagnostics(&[file_id]).expect("single diagnostics");
    assert_eq!(dup_diags.len(), single_diags.len());
    assert!(
        single_diags.iter().any(|d| d.path.ends_with("Demo.java")),
        "syntax error in Demo.java must be reported"
    );

    // `set_text` with unknown FileId or identical text is a safe no-op.
    session.set_text(FileId::new(99_999), Arc::from("class Ignored {}"));
    session.set_text(file_id, text);
    assert_eq!(
        session.diagnostics(&[file_id]).unwrap().len(),
        single_diags.len()
    );

    // `set_text` fixing the syntax error clears file-level diagnostics on next query.
    session.set_text(file_id, Arc::from("class Demo { int x = 1; }\n"));
    let fixed_diags = session.diagnostics(&[file_id]).expect("after fix");
    assert!(
        fixed_diags.len() < single_diags.len()
            && !fixed_diags.iter().any(|d| d.path.ends_with("Demo.java")),
        "syntax error diagnostic on Demo.java must clear after fix"
    );

    // `enable_all_diagnostics` invalidates cached findings cleanly and `into_loaded` recovers `Loaded`.
    session.set_text(
        file_id,
        Arc::from("import java.util.List;\nclass Demo {}\n"),
    );
    session.enable_all_diagnostics();
    let _after_enable = session.diagnostics(&[file_id]).expect("after enable");
    let recovered = session.into_loaded();
    assert_eq!(recovered.files_indexed.len(), 1);
}

#[test]
fn strict_validation_respects_interrupt_and_covers_kotlin_and_missing_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("Sample.kt"),
        concat!(
            "class Sample {\n",
            "    val x: Int = 1 + 2\n",
            "    init { val y = x }\n",
            "    fun work(): Int = x\n",
            "}\n",
        ),
    )
    .expect("write Sample.kt");
    std::fs::write(
        dir.path().join("Clean.java"),
        "class Clean { int f() { return 1; } }\n",
    )
    .expect("write Clean.java");

    let (loaded, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load");
    let mut ids = vec![FileId::new(99_999)];
    ids.extend_from_slice(&loaded.files_indexed);

    // Passing a missing FileId is skipped cleanly; valid Kotlin + Java files pass.
    let finished =
        validate_files_until(&loaded.db, &loaded.vfs, &loaded.project_root, &ids, &|| {
            false
        })
        .expect("valid files pass strict check");
    assert!(finished);

    // Pre-set interrupt stops validation immediately and returns `Ok(false)`.
    let interrupted = AtomicBool::new(true);
    let stopped = validate_files_until(
        &loaded.db,
        &loaded.vfs,
        &loaded.project_root,
        &loaded.files_indexed,
        &|| interrupted.load(Ordering::Relaxed),
    )
    .expect("interrupted returns Ok(false)");
    assert!(!stopped);

    // Custom body validator returning a problem triggers `CheckError::Structural`.
    let custom_err = validate_files_with(
        &loaded.db,
        &loaded.vfs,
        &loaded.project_root,
        &loaded.files_indexed,
        &|| false,
        |_| vec!["synthetic structural issue".to_owned()],
    )
    .expect_err("synthetic violation must fail");
    assert!(
        matches!(custom_err, CheckError::Structural(ref s) if s.contains("synthetic structural issue"))
    );
}

#[test]
fn run_loaded_check_covers_selected_override_text_scope_memos_and_cancellation() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("A.java"), "class A { int x = nope; }\n").expect("write A");
    std::fs::write(dir.path().join("B.java"), "class B { int y = 1; }\n").expect("write B");

    let (mut loaded, timings) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load");
    let b_id = loaded
        .files_indexed
        .iter()
        .copied()
        .find(|&id| loaded.vfs.file_path(id).ends_with("B.java"))
        .expect("B.java");

    // 1. Explicit `selected: Some(vec![b_id])` analyzes only B.java, plus `measure.memos = true`.
    let outcome = run_loaded_check(
        &mut loaded,
        LoadedCheckContext {
            actions: None,
            project_dir: dir.path(),
            config_path: None,
            scope: CheckScope::WorkingSet,
            reporting: CheckReporting {
                strict: true,
                measure: Measure { memos: true },
                format: OutputFormat::Text,
            },
            load_timings: &timings,
            warm: false,
            cancellation: None,
            work_before: &[],
            checks_before: &[],
            fallback_sources: Vec::new(),
            selected: Some(vec![b_id]),
        },
    )
    .expect("run with selected B.java");
    assert!(
        outcome
            .diagnostics
            .iter()
            .all(|d| !d.path.ends_with("A.java") && !d.diagnostic.message().contains("nope")),
        "selected B.java must not report A.java's unresolved symbol"
    );
    assert!(outcome.memos.is_some());

    // 2. `CheckScope::Text` analyzes in-memory text without touching files on disk.
    let (mut text_loaded, text_timings) =
        load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load");
    let text_input = TextInput {
        path: PathBuf::from(STDIN_NAME),
        language: FileLanguage::Java,
        content: Arc::from("class Stdin { int a = missingVar; }\n"),
        surroundings: Surroundings::Alone,
    };
    let text_outcome = run_loaded_check(
        &mut text_loaded,
        LoadedCheckContext {
            actions: None,
            project_dir: dir.path(),
            config_path: None,
            scope: CheckScope::Text(&text_input),
            reporting: CheckReporting {
                strict: false,
                measure: Measure::default(),
                format: OutputFormat::Text,
            },
            load_timings: &text_timings,
            warm: false,
            cancellation: None,
            work_before: &[],
            checks_before: &[],
            fallback_sources: Vec::new(),
            selected: None,
        },
    )
    .expect("text scope check");
    assert!(!text_outcome.diagnostics.is_empty());
    assert!(text_outcome.memos.is_none());

    // 3. Pre-cancelled `CallCancellation` returns DriverError::Cancelled.
    let cancel = Arc::new(CallCancellation::default());
    cancel.cancel();
    let cancelled_err = run_loaded_check(
        &mut loaded,
        LoadedCheckContext {
            actions: None,
            project_dir: dir.path(),
            config_path: None,
            scope: CheckScope::WorkingSet,
            reporting: CheckReporting {
                strict: false,
                measure: Measure::default(),
                format: OutputFormat::Text,
            },
            load_timings: &timings,
            warm: true,
            cancellation: Some(&cancel),
            work_before: &[],
            checks_before: &[],
            fallback_sources: Vec::new(),
            selected: Some(vec![b_id]),
        },
    );
    assert!(matches!(
        cancelled_err,
        Err(CheckError::Analysis(vlie_analysis::DriverError::Cancelled))
    ));

    // 4. `ensure_complete_sources` succeeds on a clean layout.
    ensure_complete_sources(&loaded.layout).expect("complete layout");
}
