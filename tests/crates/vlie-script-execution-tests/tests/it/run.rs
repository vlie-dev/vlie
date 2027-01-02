// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_core::FileId;
use vlie_salsa::{CallCancellation, VlieDatabase};

use vlie_script_execution::Limits;
use vlie_script_execution::snapshot::{
    Analysis, CodeActionMode, OverlayError, Snapshot, StagedChange, StagedSnapshot,
};
use vlie_script_execution::{
    run::{Run, Stop},
    snapshot::StagedTurns,
};

#[test]
fn shown_path_strips_root_slash_and_draft_errors_preserve_their_cause() {
    let new_run = || {
        Run::new(
            Snapshot {
                db: VlieDatabase::default(),
                root: "/".into(),
                analysis: Arc::new(crate::support::MemoryScriptAnalysis::default()),
                scripts: vlie_script_api::packaged_scripts(Vec::new),
            },
            vlie_extension_starlark::Stability::Experimental,
            Limits::default(),
            false,
            None,
            None,
        )
    };
    let run = new_run();
    assert_eq!(run.shown_path("/src/A.java"), "src/A.java");
    assert_eq!(run.shown_path("relative.java"), "relative.java");
    let _ = run.refuse_overlay(OverlayError::Cancelled);
    assert!(matches!(run.stop_reason(), Some(Stop::Cancelled)));
    let changed = new_run();
    let _ = changed.refuse_overlay(OverlayError::Changed);
    assert!(matches!(changed.stop_reason(), Some(Stop::Changed)));
}

#[test]
fn run_retains_first_stop_reason_and_refuses_reads_after_stop() {
    let run = crate::support::run(&VlieDatabase::default(), Limits::default());
    assert!(!run.must_stop());
    assert_eq!(run.read_base(|_| 11).unwrap(), 11);
    assert!(!run.is_stopped());
    run.stop(Stop::Cancelled);
    run.stop(Stop::Changed);
    assert_eq!(run.stop_reason(), Some(Stop::Cancelled));
    assert!(run.must_stop());
    assert!(
        run.read::<()>(|_| panic!("a stopped run cannot read"))
            .is_err()
    );
}

#[test]
fn base_read_releases_snapshot_on_reentrant_refusal_and_unwind() {
    let run = crate::support::run(&VlieDatabase::default(), Limits::default());
    run.read_base(|_| {
        let error = run
            .read_base::<()>(|_| panic!("nested read must be refused"))
            .unwrap_err();
        assert!(error.to_string().contains("already being read"));
    })
    .unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run.read_base::<()>(|_| panic!("unrelated panic"))
    }));
    assert!(result.is_err());
    assert!(!run.is_stopped());
    assert_eq!(run.read_base(|_| 7).unwrap(), 7);
}

#[test]
fn detached_run_allows_metadata_but_stops_on_workspace_read() {
    let run = Run::new(
        Snapshot {
            db: VlieDatabase::default(),
            root: "".into(),
            analysis: Arc::new(crate::support::MemoryScriptAnalysis::default()),
            scripts: vlie_script_api::packaged_scripts(Vec::new),
        },
        vlie_extension_starlark::Stability::Stable,
        Limits::default(),
        true,
        None,
        None,
    );
    assert_eq!(run.root(), "");
    assert_eq!(run.shown_path("/x/A.java"), "/x/A.java");
    assert!(!run.must_stop());
    assert!(run.read_base::<()>(|_| panic!("detached read")).is_err());
    assert_eq!(run.stop_reason(), Some(Stop::NeedsWorkspace));
}

#[test]
fn run_path_and_argument_owner_state_are_independent() {
    let run = crate::support::run(&VlieDatabase::default(), Limits::default());
    assert_eq!(run.shown_path("/w/A.java"), "A.java");
    assert_eq!(run.shown_path("/workspace/A.java"), "/workspace/A.java");
    assert_eq!(run.shown_path("/w"), "/w");
    assert_eq!(run.root(), "/w");
    assert_eq!(
        run.input_target("src/A.java::p.A").unwrap(),
        "src/A.java::p.A"
    );
    assert_eq!(
        run.input_target("src/A.java:1:2").unwrap(),
        "src/A.java:1:2"
    );
    assert_eq!(run.input_target("p.A").unwrap(), "p.A");
    assert_eq!(run.refused_by(), None);
    run.calling("workspace");
    run.calling("file");
    assert_eq!(run.refused_by(), Some("file"));
    assert_eq!(run.refused_by(), None);
}

#[test]
fn ordinary_overlay_failure_does_not_stop_run_but_cancellation_does() {
    let run = crate::support::run(&VlieDatabase::default(), Limits::default());
    for error in [
        OverlayError::Failed("failed".into()),
        OverlayError::Invalid("invalid".into()),
    ] {
        let message = error.to_string();
        assert!(run.refuse_overlay(error).to_string().contains(&message));
        assert!(!run.is_stopped());
    }
    let error = run.analyze_overlays(&[], None).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("overlay diagnostics are unavailable")
    );
    assert!(!run.is_stopped());
    assert!(run.take_overlay_text_sources().is_empty());
}

#[test]
fn edit_set_projects_versions_and_preserves_returned_transaction() {
    use rowan::TextRange;
    use vlie_ide_edit::transaction::RefactoringTransaction;
    use vlie_runtime::evaluation::{EvalMode, Verify};
    use vlie_script_execution::edit_set::{Primitive, finish};

    let db = crate::support::workspace(&[("A.java", "class A {}")]);
    let run = Run::new(
        Snapshot {
            db: db.db().clone(),
            root: "/w".into(),
            analysis: Arc::new(crate::support::MemoryScriptAnalysis::default()),
            scripts: vlie_script_api::packaged_scripts(Vec::new),
        },
        vlie_extension_starlark::Stability::Stable,
        Limits::default(),
        false,
        None,
        Some((EvalMode::DryRun, Verify::None)),
    );
    assert!(run.is_staging());
    assert_eq!(run.handle_version(), 0);
    let mut tx = RefactoringTransaction::new("rename");
    tx.edit(
        db.db(),
        FileId::new(0),
        TextRange::new(6.into(), 7.into()),
        "B",
    )
    .unwrap();
    run.record_primitive(Primitive {
        name: "rename".into(),
        transaction: tx,
    });
    assert_eq!(run.handle_version(), 0);
    run.advance_staged_version();
    assert_eq!(run.handle_version(), 1);
    run.request_next_pass();
    let (first, next) = finish(&run).unwrap();
    assert!(next);
    assert_eq!(first.file_edits.len(), 1);
    assert_eq!(first.file_edits[0].edits[0].new_text, "B");
    assert_eq!(finish(&run).unwrap().0, first);
    run.postprocess(Vec::new(), false);
    assert_eq!(run.handle_version(), 2);
}

#[test]
fn selected_analysis_checks_only_the_requested_files_and_mode() {
    let db = crate::support::workspace(&[("Z.java", "class Z {}"), ("A.kt", "class A")]);
    let java = serde_json::json!({"file":"Z.java","id":0,"codeActions":[{"id":"java"}]});
    let kotlin = serde_json::json!({"file":"A.kt","id":1,"codeActions":[{"id":"kotlin"}]});
    let analysis = crate::support::MemoryScriptAnalysis::seeded([
        (Some(FileId::new(0)), java.clone()),
        (Some(FileId::new(1)), kotlin),
    ]);
    let run = Run::new(
        Snapshot {
            db: db.db().clone(),
            root: "/w".into(),
            analysis: Arc::new(analysis),
            scripts: vlie_script_api::packaged_scripts(Vec::new),
        },
        vlie_extension_starlark::Stability::Stable,
        Limits::default(),
        false,
        None,
        None,
    );
    assert_eq!(
        run.analyze_selected(CodeActionMode::Omit, |_, checked| {
            assert!(checked.is_none());
            None
        })
        .unwrap(),
        None
    );
    assert_eq!(
        run.analyze_selected(CodeActionMode::Omit, |_, _| Some(vec![FileId::new(1)]))
            .unwrap(),
        Some(vec![
            serde_json::json!({"file":"A.kt","id":1,"codeActions":[]})
        ])
    );
    let only_java = vlie_script_execution::selection::globs(["*.java"]).unwrap();
    assert_eq!(run.check_staged(Some(&only_java)).unwrap(), vec![java]);
}

#[test]
fn host_call_admission_checks_mode_and_stability_before_charging() {
    use starlark::{environment::Module, eval::Evaluator};
    use vlie_extension_starlark::Stability;
    use vlie_runtime::evaluation::{EvalMode, Verify};

    Module::with_temp_heap(|module| {
        let eval = Evaluator::new(&module);
        let run = |stability, mode| {
            Run::new(
                Snapshot {
                    db: VlieDatabase::default(),
                    root: "/w".into(),
                    analysis: Arc::new(crate::support::MemoryScriptAnalysis::default()),
                    scripts: vlie_script_api::packaged_scripts(Vec::new),
                },
                stability,
                Limits::default(),
                false,
                None,
                mode,
            )
        };
        let read = run(Stability::Stable, Some((EvalMode::ReadOnly, Verify::None)));
        assert!(!read.is_staging());
        for call in ["tx.replace", "edits.rename"] {
            let error = read.enter(call, &eval).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(vlie_script_execution::run::READ_ONLY_REFUSAL)
            );
        }
        assert_eq!(read.charged_ticks(), 0);
        let forbidden = read.enter("file.completions", &eval).unwrap_err();
        assert!(forbidden.to_string().contains("script_api"));
        assert_eq!(read.charged_ticks(), 0);
        read.calling("workspace");
        read.enter("workspace.files", &eval).unwrap();
        assert_eq!(read.charged_ticks(), 100);
        assert_eq!(read.refused_by(), None);
        let legacy = run(Stability::Experimental, None);
        assert!(legacy.enter("tx.replace", &eval).is_err());
        legacy.enter("edits.rename", &eval).unwrap();
        assert_eq!(legacy.charged_ticks(), 100);
        let staged = run(
            Stability::Experimental,
            Some((EvalMode::Commit, Verify::None)),
        );
        staged.enter("tx.replace", &eval).unwrap();
        staged.enter("file.completions", &eval).unwrap();
        assert_eq!(staged.charged_ticks(), 200);
    });
}

#[test]
fn staged_reads_charge_projection_once_per_content_revision_and_per_call() {
    use rowan::TextRange;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vlie_ide_edit::transaction::RefactoringTransaction;
    use vlie_script_execution::edit_set::Primitive;

    struct ObserveTurns {
        turns: AtomicUsize,
        changes: parking_lot::Mutex<Vec<Vec<StagedChange>>>,
    }
    impl Analysis for ObserveTurns {
        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            Some(Vec::new())
        }
        fn staged_turns(&self) -> Option<&dyn StagedTurns> {
            Some(self)
        }
    }
    impl StagedTurns for ObserveTurns {
        fn read(
            &self,
            base: VlieDatabase,
            changes: &[StagedChange],
            _: Arc<CallCancellation>,
            _: &mut Option<StagedSnapshot>,
            read: &mut dyn FnMut(&VlieDatabase, Option<&StagedSnapshot>),
        ) -> Result<VlieDatabase, OverlayError> {
            self.turns.fetch_add(1, Ordering::SeqCst);
            self.changes.lock().push(changes.to_vec());
            read(&base, None);
            Ok(base)
        }
    }
    let db = crate::support::workspace(&[("A.java", "class A {}")]);
    let observer = Arc::new(ObserveTurns {
        turns: AtomicUsize::new(0),
        changes: parking_lot::Mutex::new(Vec::new()),
    });
    let run = Run::new(
        Snapshot {
            db: db.db().clone(),
            root: "/w".into(),
            analysis: observer.clone(),
            scripts: vlie_script_api::packaged_scripts(Vec::new),
        },
        vlie_extension_starlark::Stability::Stable,
        Limits::default(),
        false,
        None,
        None,
    );
    assert_eq!(run.read(|_| 1).unwrap(), 1);
    assert_eq!(run.charged_ticks(), 0);
    let mut transaction = RefactoringTransaction::new("rename");
    transaction
        .edit(
            db.db(),
            FileId::new(0),
            TextRange::new(6.into(), 7.into()),
            "B",
        )
        .unwrap();
    transaction.move_file(FileId::new(0), "B.java");
    run.record_primitive(Primitive {
        name: "rename".into(),
        transaction,
    });
    run.advance_staged_version();
    assert_eq!(run.read(|_| 2).unwrap(), 2);
    assert_eq!(run.charged_ticks(), 11_000);
    assert_eq!(run.read(|_| 3).unwrap(), 3);
    assert_eq!(run.charged_ticks(), 12_000);
    let changes = vec![StagedChange::Edit {
        path: "/w/A.java".into(),
        new_path: "/w/B.java".into(),
        text: Arc::from("class B {}"),
    }];
    assert_eq!(
        &*observer.changes.lock(),
        &[changes.clone(), changes.clone()]
    );
    let mut transaction = RefactoringTransaction::new("create");
    transaction
        .creates
        .push(("/w/C.java".to_owned(), "class C {}".to_owned()));
    run.record_primitive(Primitive {
        name: "create".into(),
        transaction,
    });
    run.advance_staged_version();
    assert_eq!(run.read(|_| 4).unwrap(), 4);
    assert_eq!(run.charged_ticks(), 23_000);
    assert_eq!(observer.turns.load(Ordering::SeqCst), 3);
    let mut expected = changes;
    expected.push(StagedChange::Create {
        path: "/w/C.java".into(),
        text: Arc::from("class C {}"),
    });
    assert_eq!(observer.changes.lock()[2], expected);
}

#[test]
fn staged_budget_refusal_happens_before_the_port_is_invoked() {
    let run = crate::support::run(
        &VlieDatabase::default(),
        Limits {
            ticks: 999,
            ..Limits::default()
        },
    );
    run.advance_staged_version();
    assert!(
        run.read::<()>(|_| panic!("the budget was insufficient"))
            .is_err()
    );
    assert_eq!(run.stop_reason(), Some(Stop::Ticks("workspace")));
    assert_eq!(run.charged_ticks(), 1_000);
}

#[test]
fn line_index_cache_uses_content_hash_as_well_as_file_identity() {
    let original = crate::support::workspace(&[("A.java", "class A {}")]);
    let edited = crate::support::workspace(&[("A.java", "// added\nclass A {}")]);
    let run = crate::support::run(original.db(), Limits::default());
    let orig = original.lookup_file(FileId::new(0)).unwrap();
    let new = edited.lookup_file(FileId::new(0)).unwrap();
    let first = run.lines(original.db(), orig);
    let same = run.lines(original.db(), orig);
    assert!(Arc::ptr_eq(&first, &same));
    let changed = run.lines(edited.db(), new);
    assert!(!Arc::ptr_eq(&first, &changed));
    assert_eq!(first.line_col(9), (0, 9));
    assert_eq!(changed.line_col(9), (1, 0));
}

#[test]
fn overlay_reads_record_latest_provenance_and_stop_on_invalid_input() {
    use std::path::PathBuf;
    use vlie_script_execution::snapshot::OverlayDiagnostics;
    struct Overlay;
    impl Analysis for Overlay {
        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            Some(Vec::new())
        }
        fn overlay_diagnostics(
            &self,
            overlays: &[(PathBuf, Arc<str>)],
            paths: Option<&dyn Fn(&str) -> bool>,
            _: Arc<CallCancellation>,
        ) -> Result<OverlayDiagnostics, OverlayError> {
            let mut answer = OverlayDiagnostics::default();
            for (path, text) in overlays {
                let path = path.to_str().unwrap();
                if path == "invalid" {
                    return Err(OverlayError::Invalid("invalid path".into()));
                }
                answer
                    .text_sources
                    .push((path.to_owned(), text.to_string()));
                if paths.is_none_or(|accept| accept(path)) {
                    answer.diagnostics.push(serde_json::json!({"file":path}));
                }
            }
            Ok(answer)
        }
    }
    let run = Run::new(
        Snapshot {
            db: VlieDatabase::default(),
            root: "/w".into(),
            analysis: Arc::new(Overlay),
            scripts: vlie_script_api::packaged_scripts(Vec::new),
        },
        vlie_extension_starlark::Stability::Stable,
        Limits::default(),
        false,
        None,
        None,
    );
    let first = run
        .analyze_overlays(
            &[
                ("A.java".into(), Arc::from("overlay")),
                ("B.kt".into(), Arc::from("overlay")),
            ],
            Some(&|p| p.ends_with(".java")),
        )
        .unwrap();
    assert_eq!(first, vec![serde_json::json!({"file":"A.java"})]);
    let second = run
        .analyze_overlays(&[("A.java".into(), Arc::from("disk"))], None)
        .unwrap();
    assert_eq!(second, first);
    assert_eq!(
        run.take_overlay_text_sources(),
        vec![
            ("A.java".to_owned(), "disk".to_owned()),
            ("B.kt".to_owned(), "overlay".to_owned())
        ]
    );
    assert!(run.take_overlay_text_sources().is_empty());
    assert!(
        run.analyze_overlays(&[("invalid".into(), Arc::from(""))], None)
            .is_err()
    );
    assert_eq!(
        run.stop_reason(),
        Some(Stop::InvalidOverlay("invalid path".into()))
    );
    assert!(run.analyze_overlays(&[], None).is_err());
}

#[test]
fn collect_preview_moves_errors_on_missing_file() {
    let db = VlieDatabase::default();
    let run = crate::support::run(&db, Limits::default());
    let error = run
        .preview_moves(&db, &[(FileId::new(99), "New.java".to_owned())])
        .unwrap_err();
    assert_eq!(
        error,
        vlie_script_execution::run::MissingPreviewFile(FileId::new(99))
    );
    assert_eq!(error.to_string(), "the file is gone");
}

#[test]
fn preview_moves_are_sorted_with_relative_paths_and_preserve_destinations() {
    let db = crate::support::workspace(&[
        ("z/Z.java", "class Z {}"),
        ("a/A.kt", "class A"),
        ("src/B.java", "class B {}"),
    ]);
    let run = crate::support::run(db.db(), Limits::default());
    let moves = [
        (FileId::new(0), "New.java".to_owned()),
        (FileId::new(2), "Renamed.java".to_owned()),
        (FileId::new(1), "New.kt".to_owned()),
    ];
    assert_eq!(
        run.preview_moves(db.db(), &moves).unwrap(),
        [
            ("a/A.kt".to_owned(), "New.kt".to_owned()),
            ("src/B.java".to_owned(), "Renamed.java".to_owned()),
            ("z/Z.java".to_owned(), "New.java".to_owned()),
        ]
    );
    assert!(run.preview_moves(db.db(), &[]).unwrap().is_empty());
    let mixed = [
        (FileId::new(0), "New.java".to_owned()),
        (FileId::new(99), "Absent.java".to_owned()),
    ];
    assert_eq!(
        run.preview_moves(db.db(), &mixed),
        Err(vlie_script_execution::run::MissingPreviewFile(FileId::new(
            99
        )))
    );
}
