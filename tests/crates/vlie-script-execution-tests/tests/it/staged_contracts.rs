// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

use parking_lot::Mutex;
use rowan::TextRange;
use vlie_core::FileId;
use vlie_extension_starlark::Stability;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_salsa::{
    AnalysisDraft, CallCancellation, Durability, VfsChange, VlieDatabase, apply_vfs_changes,
};
use vlie_script_execution::{
    Limits,
    edit_set::Primitive,
    run::{Run, Stop},
    snapshot::{
        Analysis, CodeActionMode, OverlayError, Snapshot, StagedChange, StagedInputs,
        StagedSnapshot, StagedTrial, StagedTurns,
    },
};
use vlie_test_mocks::TestDb;
use vlie_workspace::TemporarySource;

use crate::support::{ROOT, workspace};

fn run(db: &TestDb, analysis: Arc<dyn Analysis>, limits: Limits) -> Run {
    Run::new(
        Snapshot {
            db: db.db().clone(),
            root: ROOT.into(),
            analysis,
            scripts: vlie_script_api::packaged_scripts(Vec::new),
        },
        Stability::Experimental,
        limits,
        false,
        None,
        None,
    )
}

fn replace(db: &TestDb, file: u32, text: &str) -> RefactoringTransaction {
    let mut tx = RefactoringTransaction::new("replace class name");
    tx.edit(
        db.db(),
        FileId::new(file),
        TextRange::new(6.into(), 7.into()),
        text,
    )
    .unwrap();
    tx
}

fn stage(run: &Run, tx: RefactoringTransaction) {
    run.record_primitive(Primitive {
        name: "replace".into(),
        transaction: tx,
    });
    run.advance_staged_version();
}

fn file_text(db: &VlieDatabase, file: u32) -> String {
    db.lookup_file(FileId::new(file))
        .unwrap()
        .content(db)
        .to_string()
}

#[derive(Default)]
struct DraftPort {
    built: AtomicUsize,
    failure: Mutex<Option<OverlayError>>,
    retained: Mutex<Vec<(usize, String)>>,
}

impl Analysis for DraftPort {
    fn diagnostics(
        &self,
        _: &VlieDatabase,
        files: &[FileId],
        mode: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>> {
        Some(files.iter().map(|file|serde_json::json!({"id":file.index(),"fixes":mode==CodeActionMode::Include})).collect())
    }

    fn staged_snapshot(
        &self,
        base: &VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<CallCancellation>,
    ) -> Result<StagedSnapshot, OverlayError> {
        self.built.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = self.failure.lock().take() {
            return Err(error);
        }
        let mut draft = AnalysisDraft::from_workspace(base);
        let mut vfs = vlie_vfs::Vfs::new();
        for (index, path) in ["/w/A.java", "/w/B.java"].iter().enumerate() {
            let id = FileId::new(index as u32);
            if let Some(source) = base.lookup_file(id) {
                assert_eq!(vfs.intern_file(path, vlie_vfs::FileLanguage::Java), id);
                vfs.set_overlay(id, source.content(base).clone());
            }
        }
        let mut checked = Vec::new();
        let mut sources = Vec::new();
        for change in changes {
            let StagedChange::Edit {
                path,
                new_path,
                text,
            } = change
            else {
                panic!("this port fixture accepts text edits only");
            };
            assert_eq!(path, new_path);
            let file = match path.to_str().unwrap() {
                "/w/A.java" => FileId::new(0),
                "/w/B.java" => FileId::new(1),
                _ => panic!("unrecognized fixture path"),
            };
            apply_vfs_changes(
                draft.database_mut(),
                &[VfsChange::modify(file, text.clone(), Durability::LOW)],
            );
            assert!(vfs.set_overlay(file, text.clone()));
            checked.push(file);
            sources.push(TemporarySource::Edit {
                file,
                path: vlie_core::logical_path(path),
                text: text.clone(),
            });
        }
        // Install cancellation after changing the isolated inputs, so queries
        // have the same lifetime as the run's active call.
        draft.database_mut().set_call(Some(cancellation));
        Ok(StagedSnapshot {
            db: draft,
            analysis: None,
            checked,
            inputs: Some(StagedInputs {
                vfs: Arc::new(vfs),
                sources,
            }),
        })
    }

    fn retain_staged_trial(&self, trial: StagedTrial) {
        let text = file_text(trial.db.database(), 0);
        self.retained.lock().push((trial.sources.len(), text));
    }
}

#[test]
fn private_draft_is_reused_for_identical_projected_changes_and_merges_unchanged_files() {
    let db = workspace(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    let port = Arc::new(DraftPort::default());
    let run = run(&db, port.clone(), Limits::default());
    stage(&run, replace(&db, 0, "C"));
    assert_eq!(run.read(|db| file_text(db, 0)).unwrap(), "class C {}");
    assert_eq!(port.built.load(Ordering::SeqCst), 1);
    assert_eq!(run.read_base(|db| file_text(db, 0)).unwrap(), "class A {}");
    let first = run.check_staged(None).unwrap();
    assert_eq!(first, vec![serde_json::json!({"id":0,"fixes":true})]);
    stage(&run, replace(&db, 1, "B"));
    let second = run.check_staged(None).unwrap();
    assert_eq!(
        second,
        vec![
            serde_json::json!({"id":0,"fixes":true}),
            serde_json::json!({"id":1,"fixes":true})
        ]
    );
    assert_eq!(
        port.built.load(Ordering::SeqCst),
        1,
        "a no-op edit changes checked files, not projected text"
    );
    assert_eq!(run.read(|db| file_text(db, 0)).unwrap(), "class C {}");
    assert_eq!(run.read_base(|db| file_text(db, 1)).unwrap(), "class B {}");
}

#[test]
fn unchanged_staged_edit_reads_base_and_checks_only_unchanged_target() {
    let db = workspace(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    let port = Arc::new(DraftPort::default());
    let run = run(&db, port.clone(), Limits::default());
    stage(&run, replace(&db, 1, "B"));
    assert_eq!(run.read(|db| file_text(db, 1)).unwrap(), "class B {}");
    assert_eq!(port.built.load(Ordering::SeqCst), 0);
    assert_eq!(
        run.check_staged(None).unwrap(),
        vec![serde_json::json!({"id":1,"fixes":true})]
    );
    assert_eq!(port.built.load(Ordering::SeqCst), 0);
}

#[test]
fn retain_staged_trial_hands_off_only_the_exact_returned_projection_once() {
    let db = workspace(&[("A.java", "class A {}")]);
    let port = Arc::new(DraftPort::default());
    let run = run(&db, port.clone(), Limits::default());
    let returned = replace(&db, 0, "B");
    stage(&run, returned.clone());
    run.retain_staged_trial(&returned);
    assert!(port.retained.lock().is_empty());
    assert_eq!(run.read(|db| file_text(db, 0)).unwrap(), "class B {}");
    run.retain_staged_trial(&replace(&db, 0, "C"));
    assert!(port.retained.lock().is_empty());
    run.retain_staged_trial(&returned);
    assert_eq!(&*port.retained.lock(), &[(1, "class B {}".to_owned())]);
    run.retain_staged_trial(&returned);
    assert_eq!(port.retained.lock().len(), 1);
    assert_eq!(run.read_base(|db| file_text(db, 0)).unwrap(), "class A {}");
}

#[test]
fn failed_private_draft_keeps_base_and_can_be_rebuilt() {
    let db = workspace(&[("A.java", "class A {}")]);
    let port = Arc::new(DraftPort::default());
    let run = run(&db, port.clone(), Limits::default());
    stage(&run, replace(&db, 0, "B"));
    *port.failure.lock() = Some(OverlayError::Failed("draft unavailable".into()));
    let failed = run
        .read::<()>(|_| panic!("failed draft cannot be read"))
        .unwrap_err();
    assert!(failed.to_string().contains("draft unavailable"));
    assert!(!run.is_stopped());
    assert_eq!(run.read_base(|db| file_text(db, 0)).unwrap(), "class A {}");
    assert_eq!(run.read(|db| file_text(db, 0)).unwrap(), "class B {}");
    assert_eq!(port.built.load(Ordering::SeqCst), 2);
}

#[test]
fn staged_draft_cancellation_and_changed_revision_stop_before_reading() {
    let db = workspace(&[("A.java", "class A {}")]);
    for (failure, reason) in [
        (OverlayError::Cancelled, Stop::Cancelled),
        (OverlayError::Changed, Stop::Changed),
    ] {
        let port = Arc::new(DraftPort::default());
        *port.failure.lock() = Some(failure);
        let run = run(&db, port.clone(), Limits::default());
        stage(&run, replace(&db, 0, "B"));
        assert!(
            run.read::<()>(|_| panic!("interrupted draft cannot be read"))
                .is_err()
        );
        assert_eq!(run.stop_reason(), Some(reason));
        assert_eq!(port.built.load(Ordering::SeqCst), 1);
        assert_eq!(file_text(db.db(), 0), "class A {}");
    }
}

#[test]
fn checkpoint_cancellation_inside_a_private_draft_is_not_a_host_panic() {
    let db = workspace(&[("A.java", "class A {}")]);
    let port = Arc::new(DraftPort::default());
    let run = run(&db, port, Limits::default());
    stage(&run, replace(&db, 0, "B"));
    assert!(
        run.read::<()>(|_| {
            CallCancellation::current().expect("an owned call").cancel();
            vlie_runtime::cancellation::checkpoint();
        })
        .is_err()
    );
    assert_eq!(run.stop_reason(), Some(Stop::Cancelled));
    assert_eq!(file_text(db.db(), 0), "class A {}");
}

#[test]
fn unwinding_a_private_draft_read_keeps_the_draft_for_the_next_read() {
    let db = workspace(&[("A.java", "class A {}")]);
    let port = Arc::new(DraftPort::default());
    let run = run(&db, port.clone(), Limits::default());
    stage(&run, replace(&db, 0, "B"));
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run.read::<()>(|_| panic!("other failure"))
    }));
    assert_eq!(
        *failed.unwrap_err().downcast::<&str>().unwrap(),
        "other failure"
    );
    assert!(!run.is_stopped());
    assert_eq!(run.read(|db| file_text(db, 0)).unwrap(), "class B {}");
    assert_eq!(port.built.load(Ordering::SeqCst), 1);
}

struct RejectingPort(Mutex<Vec<StagedChange>>);
impl Analysis for RejectingPort {
    fn diagnostics(
        &self,
        _: &VlieDatabase,
        _: &[FileId],
        _: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>> {
        Some(Vec::new())
    }
    fn staged_snapshot(
        &self,
        _: &VlieDatabase,
        changes: &[StagedChange],
        _: Arc<CallCancellation>,
    ) -> Result<StagedSnapshot, OverlayError> {
        *self.0.lock() = changes.to_vec();
        Err(OverlayError::Invalid("fixture refuses preparation".into()))
    }
}

#[test]
fn projection_prepares_moves_creations_and_deletions_before_calling_the_port() {
    let db = workspace(&[
        ("A.java", "class A {}"),
        ("B.java", "class B {}"),
        ("C.java", "class C {}"),
    ]);
    let port = Arc::new(RejectingPort(Mutex::new(Vec::new())));
    let run = run(&db, port.clone(), Limits::default());
    let mut tx = replace(&db, 0, "R");
    tx.move_file(FileId::new(0), "R.java");
    tx.move_file(FileId::new(2), "T.java");
    tx.deletes.push(FileId::new(1));
    tx.creates
        .push(("/w/Created.kt".into(), "class Created".into()));
    stage(&run, tx);
    assert!(run.read::<()>(|_| panic!("refused projection")).is_err());
    assert_eq!(
        &*port.0.lock(),
        &[
            StagedChange::Edit {
                path: "/w/A.java".into(),
                new_path: "/w/R.java".into(),
                text: Arc::from("class R {}")
            },
            StagedChange::Delete("/w/B.java".into()),
            StagedChange::Edit {
                path: "/w/C.java".into(),
                new_path: "/w/T.java".into(),
                text: Arc::from("class C {}")
            },
            StagedChange::Create {
                path: "/w/Created.kt".into(),
                text: Arc::from("class Created")
            },
        ]
    );
    assert_eq!(run.read_base(|db| file_text(db, 0)).unwrap(), "class A {}");
}

struct EmptyTurn;
impl Analysis for EmptyTurn {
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
impl StagedTurns for EmptyTurn {
    fn read(
        &self,
        base: VlieDatabase,
        _: &[StagedChange],
        _: Arc<CallCancellation>,
        _: &mut Option<StagedSnapshot>,
        _: &mut dyn FnMut(&VlieDatabase, Option<&StagedSnapshot>),
    ) -> Result<VlieDatabase, OverlayError> {
        Ok(base)
    }
}

#[test]
fn turn_that_returns_without_reading_refuses_result_but_restores_base() {
    let db = workspace(&[("A.java", "class A {}")]);
    let run = run(&db, Arc::new(EmptyTurn), Limits::default());
    run.advance_staged_version();
    let error = run
        .read::<()>(|_| panic!("the port never called the reader"))
        .unwrap_err();
    assert!(error.to_string().contains("the write turn read nothing"));
    assert_eq!(run.read_base(|db| file_text(db, 0)).unwrap(), "class A {}");
}

#[test]
fn deadline_reason_differentiates_idle_check_from_single_native_call() {
    let db = workspace(&[]);
    for (deadline, single_call) in [
        (Duration::ZERO, true),
        (Duration::from_secs(u64::MAX), false),
    ] {
        let run = run(
            &db,
            Arc::new(crate::support::MemoryScriptAnalysis::default()),
            Limits {
                deadline,
                ..Limits::default()
            },
        );
        assert!(!run.must_stop());
        run.stop_for_deadline();
        assert_eq!(run.stop_reason(), Some(Stop::Deadline { single_call }));
        run.stop(Stop::Cancelled);
        assert_eq!(run.stop_reason(), Some(Stop::Deadline { single_call }));
    }
}
