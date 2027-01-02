// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_edit_commands` (`check_fix`,
//! `diagnostic_actions`, `editor_session`, `fix`, `refactor`, `transaction`)
//! covering summary/output rendering, glob compilation, format action gating,
//! stdin edit rekeying, target parsing, `FixError` display/source/exit codes,
//! restore/discard, inverted range rejection, `--list`, and transaction diffing.

use std::error::Error as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use rowan::TextRange;
use vlie::cli::OutputFormat;
use vlie_core::{ContentHash, FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_ipc::Endpoint;
use vlie_salsa::{Db as _, SourceFile, VlieDatabase};
use vlie_sync_dispatch::FormatConfigs;
use vlie_vfs::{FileLanguage, Vfs};
use vlied_check::CheckScope;
use vlied_check::check::{CheckReporting, LoadedCheckContext, Measure, run_loaded_check};
use vlied_check::load::{LoadConfigError, load};
use vlied_edit_commands::check_fix::{
    CheckFixError, analyzed_fixpoint_view, compile_globs, render_fix_output, summary_line,
};
use vlied_edit_commands::diagnostic_actions::{diagnostic_code_actions, for_format, for_report};
use vlied_edit_commands::editor_session::unsaved_buffers;
use vlied_edit_commands::fix::{
    FixError, FixRequest, FixTarget, OfferedFix, parse_target, run_discard, run_fix, run_restore,
};
use vlied_edit_commands::refactor::{
    Position, RangeSpec, RefactorError, RefactorRequest, resolve_text_range, run_refactor,
};
use vlied_edit_commands::transaction::{
    ConvertError, render_unified_diff, to_write_batch_with_reader,
};
use vlied_output::STDIN_NAME;

#[test]
fn check_fix_summary_render_output_compile_globs_and_error_conversions() {
    // 1. `summary_line` for dry-run vs applied.
    assert_eq!(
        summary_line(true, 3, 2),
        "Would fix 3 diagnostic(s), 2 remaining."
    );
    assert_eq!(
        summary_line(false, 0, 5),
        "Fixed 0 diagnostic(s), 5 remaining."
    );

    // 2. `compile_globs`: empty, literal separator matching, and invalid glob error.
    let empty_set = compile_globs(&[]).expect("empty globs");
    assert!(!empty_set.is_match("src/A.java"));

    let globs = compile_globs(&["src/*.java".to_owned(), "gen/**/*.kt".to_owned()]).expect("globs");
    assert!(globs.is_match("src/A.java"));
    assert!(
        !globs.is_match("src/sub/A.java"),
        "literal_separator must prevent * matching /"
    );
    assert!(globs.is_match("gen/a/b/C.kt"));

    let bad_glob = compile_globs(&["[unclosed".to_owned()]).unwrap_err();
    assert!(matches!(bad_glob, CheckFixError::InvalidGlob { .. }));
    assert!(bad_glob.to_string().contains("[unclosed"));

    // 3. `CheckFixError` From conversions.
    let dir = tempfile::tempdir().expect("tempdir");
    let bad_toml = dir.path().join("bad.toml");
    std::fs::write(&bad_toml, "[[[broken").unwrap();
    let cfg_err = vlie_sync_dispatch::load(&bad_toml).unwrap_err();
    let cf_cfg: CheckFixError = cfg_err.into();
    assert!(matches!(cf_cfg, CheckFixError::Check(_)));

    let cf_drv: CheckFixError = vlie_analysis::DriverError::Cancelled.into();
    assert!(matches!(cf_drv, CheckFixError::Check(_)));

    let bl_err =
        vlie_workspace::read_baseline(&dir.path().join("missing.json"), dir.path()).unwrap_err();
    let cf_lc: CheckFixError = LoadConfigError::Baseline(bl_err).into();
    assert!(matches!(cf_lc, CheckFixError::Check(_)));

    // 4. `analyzed_fixpoint_view` on missing FileId returns empty default.
    let db = VlieDatabase::new();
    let missing = analyzed_fixpoint_view(&db, FileId::new(99_999));
    assert!(missing.diagnostics.is_empty());
    assert!(!missing.partial);

    // 5. `render_fix_output`: dry-run vs clean empty vs remaining with `--limit`.
    std::fs::write(dir.path().join("Err.java"), "class Err { int x = ; }\n").unwrap();
    let (mut loaded, load_timings) = load(dir.path(), None, Some(1), None, &mut |_| {}).unwrap();
    let mut outcome = run_loaded_check(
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
            load_timings: &load_timings,
            warm: false,
            cancellation: None,
            work_before: &[],
            checks_before: &[],
            fallback_sources: Vec::new(),
            selected: None,
        },
    )
    .expect("run_loaded_check");
    assert!(!outcome.diagnostics.is_empty());

    // (a) dry-run returns the diff payload directly and sets `failed = true`.
    let dry = render_fix_output(
        &mut outcome,
        2,
        "--- a\n+++ b\n".to_owned(),
        true,
        Severity::Error,
        None,
        OutputFormat::Text,
        false,
        Some(dir.path()),
    );
    assert_eq!(dry.payload, "--- a\n+++ b\n");
    assert!(dry.omitted.is_none());
    assert!(dry.failed);

    // (b) non-dry-run with remaining diagnostics applies `--limit 1` and renders output.
    if outcome.diagnostics.len() < 2 {
        let extra = outcome.diagnostics[0].clone();
        outcome.diagnostics.push(extra);
    }
    let rendered = render_fix_output(
        &mut outcome,
        1,
        String::new(),
        false,
        Severity::Error,
        NonZeroUsize::new(1),
        OutputFormat::Text,
        false,
        Some(dir.path()),
    );
    assert!(!rendered.payload.is_empty());
    assert!(rendered.omitted.is_some());
    assert!(rendered.failed);

    // (c) non-dry-run with zero diagnostics, skipped extensions, and text sources returns empty.
    outcome.diagnostics.clear();
    outcome.skipped_extensions.clear();
    outcome.text_sources.clear();
    let clean = render_fix_output(
        &mut outcome,
        0,
        String::new(),
        false,
        Severity::Error,
        None,
        OutputFormat::Text,
        false,
        Some(dir.path()),
    );
    assert!(clean.payload.is_empty());
    assert!(clean.omitted.is_none());
    assert!(!clean.failed);

    // (d) dry-run with zero fixed and zero remaining does not fail.
    let dry_clean = render_fix_output(
        &mut outcome,
        0,
        String::new(),
        true,
        Severity::Error,
        None,
        OutputFormat::Text,
        false,
        Some(dir.path()),
    );
    assert!(!dry_clean.failed);
}

#[test]
fn diagnostic_actions_for_format_and_stdin_rekeying() {
    // 1. `for_format` enables fix computation for formats that surface quickfix hints/actions.
    assert!(for_format(OutputFormat::Text).is_some());
    assert!(for_format(OutputFormat::Json).is_some());
    assert!(for_format(OutputFormat::Agent).is_some());
    assert!(for_format(OutputFormat::Sarif).is_none());
    assert!(for_format(OutputFormat::Compact).is_none());
    assert!(for_format(OutputFormat::Github).is_none());
    assert!(for_format(OutputFormat::Gitlab).is_none());

    // 2. `diagnostic_code_actions` and `for_report` with `<stdin>` path rekey edit URIs to `<stdin>`.
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let stdin_path = PathBuf::from(format!("/ws/{STDIN_NAME}"));
    let source_text = "import java.util.List;\nclass Demo {}\n";
    let id = vfs.intern_file(&stdin_path, FileLanguage::Java);
    let sf = SourceFile::new(
        &db,
        id,
        vlie_salsa::SourceText::from(source_text),
        ContentHash::of(source_text),
        Language::Java,
        vlie_core::logical_path(vfs.file_path(id)),
    );
    db.insert_file(id, sf);
    db.set_workspace(vlie_salsa::Workspace::new(&db, std::sync::Arc::from([id])));
    db.set_classpath(vlie_salsa::ClasspathInput::new(&db, Vec::new().into()));
    db.set_language_versions(vlie_salsa::LanguageVersions::new(
        &db,
        Default::default(),
        Default::default(),
    ));
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    let empty = diagnostic_code_actions(
        &db,
        sf,
        std::iter::empty(),
        &vlie_formatter::FormatOptions::default(),
    );
    assert!(empty.is_empty());

    let import_end = source_text.find('\n').unwrap() as u32;
    let unused_import = Diagnostic::new(
        DiagnosticKind::UnusedImport,
        TextRange::new(0.into(), import_end.into()),
    );
    let formats = FormatConfigs::default();
    let enriched = for_report(&db, sf, &stdin_path, &formats, &[&unused_import]);
    assert_eq!(enriched.len(), 1);
    assert!(
        !enriched[0].is_empty(),
        "UnusedImport must emit at least one quickfix code action"
    );
    let mut verified_edit_count = 0usize;
    for fix in &enriched[0] {
        let changes = fix["edit"]["changes"]
            .as_object()
            .unwrap_or_else(|| panic!("expected edit.changes object in stdin fix: {fix}"));
        let edits = changes
            .get(STDIN_NAME)
            .and_then(|v| v.as_array())
            .unwrap_or_else(|| panic!("stdin fixes must be rekeyed to {STDIN_NAME}: {fix}"));
        assert!(
            !edits.is_empty(),
            "stdin fix edits must be non-empty: {fix}"
        );
        verified_edit_count += edits.len();
    }
    assert!(verified_edit_count > 0);
}

#[test]
fn fix_parse_target_error_display_exit_codes_restore_and_discard() {
    // 1. `parse_target`: empty, 0-based, non-numeric, file-only, position target.
    assert!(parse_target("").is_err());
    assert!(parse_target("A.java:0:1").is_err());
    assert!(parse_target("A.java:1:0").is_err());
    assert!(parse_target("A.java:999999999999:1").is_err());
    assert!(parse_target("A.java:1:999999999999").is_err());

    let file_t = parse_target("src/A.java").expect("file target");
    assert_eq!(file_t, FixTarget::File(PathBuf::from("src/A.java")));
    assert_eq!(file_t.path(), Path::new("src/A.java"));

    let pos_t = parse_target("src/A.java:12:4").expect("pos target");
    assert_eq!(
        pos_t,
        FixTarget::Position {
            path: PathBuf::from("src/A.java"),
            line: 12,
            column: 4,
        }
    );
    assert_eq!(pos_t.path(), Path::new("src/A.java"));

    // 2. `FixError`: Display, source(), and exit_code() across variants.
    let e_not_found = FixError::FileNotFound {
        path: PathBuf::from("Missing.java"),
    };
    assert_eq!(e_not_found.exit_code(), 3);
    assert!(e_not_found.source().is_none());
    assert!(e_not_found.to_string().contains("Missing.java"));

    let e_not_offered_pos = FixError::FixNotOffered {
        path: PathBuf::from("A.java"),
        position: Some((3, 5)),
        requested: "missing-id".to_owned(),
        offered: vec![
            OfferedFix {
                id: "fix-a".to_owned(),
                title: "Fix A".to_owned(),
                position: Some((3, 5)),
            },
            OfferedFix {
                id: "fix-b".to_owned(),
                title: "Fix B".to_owned(),
                position: None,
            },
        ],
    };
    assert_eq!(e_not_offered_pos.exit_code(), 3);
    let pos_msg = e_not_offered_pos.to_string();
    assert!(
        pos_msg.contains("A.java:3:5") && pos_msg.contains("fix-a") && pos_msg.contains("fix-b")
    );

    let e_not_offered_empty = FixError::FixNotOffered {
        path: PathBuf::from("A.java"),
        position: None,
        requested: "missing-id".to_owned(),
        offered: Vec::new(),
    };
    assert!(
        e_not_offered_empty
            .to_string()
            .contains("no file-level fixes offered")
    );

    let e_partial = FixError::PartialAnalysis {
        path: PathBuf::from("A.java"),
    };
    assert_eq!(e_partial.exit_code(), 2);
    assert!(e_partial.source().is_none());

    let e_capped = FixError::CappedAnalysis {
        path: PathBuf::from("A.java"),
    };
    assert_eq!(e_capped.exit_code(), 2);
    assert!(e_capped.source().is_none());

    let e_conv: FixError = ConvertError::MissingFile(FileId::new(1)).into();
    assert_eq!(e_conv.exit_code(), 2);
    assert!(e_conv.source().is_some());

    // 3. `run_restore` and `run_discard` on an unknown run ID fail cleanly with `WriteError`.
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(run_restore(dir.path(), "no-such-run").is_err());
    assert!(run_discard(dir.path(), "no-such-run").is_err());

    // 4. `run_fix`: missing file returns FileNotFound (exit 3); unoffered fix returns FixNotOffered (exit 3).
    let file_a = dir.path().join("Clean.java");
    std::fs::write(&file_a, "class Clean {}\n").unwrap();

    let missing_target = FixTarget::File(dir.path().join("NoSuch.java"));
    let missing_err = run_fix(
        &FixRequest {
            project_dir: dir.path(),
            config_path: None,
            cwd: dir.path(),
            target: &missing_target,
            code_action_id: "organize-imports",
            apply: false,
            allow_dirty: false,
            inject_stop: false,
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(missing_err.exit_code(), 3);
    assert!(matches!(missing_err, FixError::FileNotFound { .. }));

    let clean_target = FixTarget::File(file_a);
    let unoffered_err = run_fix(
        &FixRequest {
            project_dir: dir.path(),
            config_path: None,
            cwd: dir.path(),
            target: &clean_target,
            code_action_id: "nonexistent-fix-id",
            apply: false,
            allow_dirty: false,
            inject_stop: false,
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(unoffered_err.exit_code(), 3);
    assert!(matches!(unoffered_err, FixError::FixNotOffered { .. }));
}

#[test]
fn refactor_inverted_range_list_ambiguous_and_transaction_move_only_diff() {
    // 1. Regression: `resolve_text_range` with `start > end` returns `RefactorError::InvalidRange`
    //    instead of panicking in `rowan::TextRange::new`.
    let inverted = RangeSpec {
        path: PathBuf::from("A.java"),
        start: Position { line: 2, column: 4 },
        end: Some(Position { line: 1, column: 2 }),
    };
    let err = resolve_text_range("abc\ndefg\n", &inverted, "A.java:2:4-1:2")
        .expect_err("inverted range must return InvalidRange without panicking");
    assert!(matches!(err, RefactorError::InvalidRange { .. }), "{err:?}");

    // Out-of-bounds start and end positions also return InvalidRange.
    let oob_start = RangeSpec {
        path: PathBuf::from("A.java"),
        start: Position {
            line: 99,
            column: 1,
        },
        end: None,
    };
    assert!(matches!(
        resolve_text_range("abc\n", &oob_start, "A.java:99:1"),
        Err(RefactorError::InvalidRange { .. })
    ));

    // 2. `run_refactor` with `--list` lists available refactorings cleanly (exit 0),
    //    and calling `run_refactor` with an ambiguous action kind (`refactor.extract`
    //    matching both `extract-local-variable` and `extract-local-variable:all`)
    //    returns exit 3 with guidance commands for the competing providers.
    let dir = tempfile::tempdir().expect("tempdir");
    let src = "class Calc { int f() { return (1 + 2) + (1 + 2); } }\n";
    let java_file = dir.path().join("Calc.java");
    std::fs::write(&java_file, src).unwrap();
    let start = src.find("1 + 2").unwrap() + 1;
    let range = format!("{}:1:{start}-1:{}", java_file.display(), start + 5);
    let listed = run_refactor(
        &RefactorRequest {
            list: true,
            kind: None,
            range: &range,
            apply: false,
            allow_dirty: false,
            options: &[],
            root: Some(dir.path()),
            config_path: None,
            no_sync: true,
        },
        |_| {},
    )
    .expect("list refactorings");
    assert_eq!(listed.exit_code, 0);
    assert!(
        listed.stdout.contains("extract-local-variable"),
        "{}",
        listed.stdout
    );

    let ambiguous = run_refactor(
        &RefactorRequest {
            list: false,
            kind: Some("refactor.extract"),
            range: &range,
            apply: false,
            allow_dirty: false,
            options: &[],
            root: Some(dir.path()),
            config_path: None,
            no_sync: true,
        },
        |_| {},
    )
    .expect("ambiguous refactor returns guidance");
    assert_eq!(ambiguous.exit_code, 3);
    assert!(
        ambiguous.stderr.contains("multiple refactorings match"),
        "{}",
        ambiguous.stderr
    );
    assert!(
        ambiguous.stderr.contains("extract-local-variable"),
        "{}",
        ambiguous.stderr
    );
    assert_eq!(std::fs::read_to_string(&java_file).unwrap(), src);

    // 2b. `check_fix` include/exclude composition skips excluded codes while fixing included ones,
    //     and a pre-cancelled token aborts `check_fix` without modifying disk.
    let fix_dir = tempfile::tempdir().expect("fix dir");
    let fix_file = fix_dir.path().join("CleanMe.java");
    let fix_src = "import java.util.List;\nclass CleanMe { int x = 1; }\n";
    std::fs::write(&fix_file, fix_src).unwrap();
    let mut session = vlied_engine::WorkspaceSession::default();
    let excluded = session
        .check_fix(
            vlied_check::CheckRequest {
                project_dir: fix_dir.path(),
                config_path: None,
                jobs_flag: Some(1),
                scope: vlied_check::CheckScope::WorkingSet,
                min_severity: None,
                reporting: vlied_check::CheckReporting {
                    strict: false,
                    measure: vlied_check::Measure::default(),
                    format: vlie::cli::OutputFormat::Text,
                },
            },
            vlied_edit_commands::check_fix::CheckFixOptions {
                dry_run: true,
                include: &["J*".to_owned()],
                exclude: &["J0040".to_owned(), "J*".to_owned()],
                allow_dirty: true,
            },
            |_| {},
        )
        .expect("check_fix exclude composition");
    assert_eq!(excluded.fixed_count, 0);
    assert!(excluded.diff.is_empty());

    let cancel = std::sync::Arc::new(vlie_salsa::CallCancellation::default());
    cancel.cancel();
    session.set_cancellation(Some(cancel));
    let cancelled = session.check_fix(
        vlied_check::CheckRequest {
            project_dir: fix_dir.path(),
            config_path: None,
            jobs_flag: Some(1),
            scope: vlied_check::CheckScope::WorkingSet,
            min_severity: None,
            reporting: vlied_check::CheckReporting {
                strict: false,
                measure: vlied_check::Measure::default(),
                format: vlie::cli::OutputFormat::Text,
            },
        },
        vlied_edit_commands::check_fix::CheckFixOptions {
            dry_run: false,
            include: &[],
            exclude: &[],
            allow_dirty: true,
        },
        |_| {},
    );
    assert!(cancelled.is_err(), "cancelled check_fix must fail cleanly");
    assert_eq!(std::fs::read_to_string(&fix_file).unwrap(), fix_src);

    // 3. `to_write_batch_with_reader` & `render_unified_diff`: missing file, stale content,
    //    move-only diff, empty create, and empty delete.
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let path_a = dir.path().join("MoveMe.java");
    let path_empty = dir.path().join("Empty.java");
    let text_a = "class MoveMe {}\n";
    let id_a = vfs.intern_file(&path_a, FileLanguage::Java);
    let id_empty = vfs.intern_file(&path_empty, FileLanguage::Java);
    let sf_a = SourceFile::new(
        &db,
        id_a,
        vlie_salsa::SourceText::from(text_a),
        ContentHash::of(text_a),
        Language::Java,
        vlie_core::logical_path(&path_a),
    );
    let sf_empty = SourceFile::new(
        &db,
        id_empty,
        vlie_salsa::SourceText::from(""),
        ContentHash::of(""),
        Language::Java,
        vlie_core::logical_path(&path_empty),
    );
    db.insert_file(id_a, sf_a);
    db.insert_file(id_empty, sf_empty);

    // Missing file error.
    let mut missing_tx = RefactoringTransaction::new("missing");
    missing_tx.deletes.push(FileId::new(88_888));
    assert_eq!(
        to_write_batch_with_reader(&db, &missing_tx, &vfs.disk_reader()).unwrap_err(),
        ConvertError::MissingFile(FileId::new(88_888))
    );
    assert_eq!(
        render_unified_diff(&db, &missing_tx, None).unwrap_err(),
        ConvertError::MissingFile(FileId::new(88_888))
    );

    // Stale content hash error: mutate file in db after computing `stale_tx`.
    let mut stale_tx = RefactoringTransaction::new("stale");
    stale_tx
        .edit(&db, id_a, TextRange::new(0.into(), 5.into()), "final class")
        .unwrap();
    vlie_salsa::apply_vfs_changes(
        &mut db,
        &[vlie_salsa::VfsChange::modify(
            id_a,
            std::sync::Arc::from("class ChangedInDb {}\n"),
            vlie_salsa::Durability::LOW,
        )],
    );
    assert_eq!(
        to_write_batch_with_reader(&db, &stale_tx, &vfs.disk_reader()).unwrap_err(),
        ConvertError::StaleContent(id_a)
    );
    assert_eq!(
        render_unified_diff(&db, &stale_tx, Some(dir.path())).unwrap_err(),
        ConvertError::StaleContent(id_a)
    );

    // Move-only + empty create + empty delete unified diff headers.
    let mut combo_tx = RefactoringTransaction::new("combo");
    combo_tx.moves.push((id_a, "Moved.java".to_owned()));
    combo_tx.creates.push((
        vlie_core::logical_path(&dir.path().join("BrandNew.java")).to_string(),
        String::new(),
    ));
    combo_tx.deletes.push(id_empty);
    let diff = render_unified_diff(&db, &combo_tx, Some(dir.path())).expect("render combo diff");
    assert!(
        diff.contains("rename from MoveMe.java\nrename to Moved.java\n"),
        "{diff}"
    );
    assert!(
        diff.contains("--- /dev/null\n+++ BrandNew.java\n"),
        "{diff}"
    );
    assert!(diff.contains("--- Empty.java\n+++ /dev/null\n"), "{diff}");

    // 4. `unsaved_buffers` against an unserved endpoint returns Ok(empty).
    #[cfg(unix)]
    let run_dir = {
        use std::os::unix::fs::PermissionsExt as _;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(Path::new("/tmp").canonicalize().unwrap())
            .unwrap()
    };
    #[cfg(not(unix))]
    let run_dir = tempfile::tempdir().unwrap();
    let unserved = Endpoint::in_directory(
        "unserved-edit-test",
        &run_dir.path().canonicalize().unwrap(),
    )
    .expect("endpoint");
    assert!(
        unsaved_buffers(&unserved, &[path_a])
            .expect("unserved daemon returns empty")
            .is_empty()
    );
}
