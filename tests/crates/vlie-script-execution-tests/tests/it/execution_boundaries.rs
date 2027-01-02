// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_core::{ContentHash, FileId};
use vlie_extension_starlark::Stability;
use vlie_ide_edit::transaction::{FileEdit, RefactoringTransaction, TextEdit, apply};
use vlie_runtime::evaluation::{EvalMode, Verify};
use vlie_salsa::{
    AnalysisDraft, CallCancellation, Durability, VfsChange, VlieDatabase, apply_vfs_changes,
};
use vlie_script_execution::{
    Limits,
    edit_set::Primitive,
    merge::{MergeMode, merge},
    run::{Run, Stop},
    snapshot::{
        Analysis, CodeActionMode, OverlayDiagnostics, OverlayError, Snapshot, StagedChange,
        StagedSnapshot, StagedTurns,
    },
};
use vlie_test_mocks::TestDb;

use crate::support::{MemoryScriptAnalysis, ROOT, workspace};

fn run(db: &TestDb, analysis: Arc<dyn Analysis>, verify: Verify) -> Run {
    Run::new(
        Snapshot {
            db: db.db().clone(),
            root: ROOT.into(),
            analysis,
            scripts: vlie_script_api::packaged_scripts(Vec::new),
        },
        Stability::Experimental,
        Limits::default(),
        false,
        None,
        Some((EvalMode::DryRun, verify)),
    )
}

fn primitive(name: &str, transaction: RefactoringTransaction) -> Primitive {
    Primitive {
        name: name.to_owned(),
        transaction,
    }
}

fn replace(db: &TestDb, file: u32, range: TextRange, text: &str) -> RefactoringTransaction {
    let mut tx = RefactoringTransaction::new("replace");
    tx.edit(db.db(), FileId::new(file), range, text).unwrap();
    tx
}

fn merge_plain(
    run: &Run,
    db: &TestDb,
    primitives: Vec<Primitive>,
    mode: MergeMode,
) -> Result<RefactoringTransaction, String> {
    merge(
        run,
        db.db(),
        primitives,
        &FxHashSet::default(),
        &FxHashSet::default(),
        mode,
    )
}

#[test]
fn syntax_validation_distinguishes_preview_final_and_disabled_verification() {
    let original = "class A {}";
    let db = workspace(&[("A.java", original)]);
    let strict = run(
        &db,
        Arc::new(MemoryScriptAnalysis::default()),
        Verify::ParseOk,
    );
    let relaxed = run(&db, Arc::new(MemoryScriptAnalysis::default()), Verify::None);
    let bad = replace(&db, 0, TextRange::new(9.into(), 10.into()), "");
    let preview = merge_plain(
        &strict,
        &db,
        vec![primitive("delete brace", bad.clone())],
        MergeMode::Preview,
    )
    .unwrap();
    assert_eq!(apply(original, &preview.file_edits[0].edits), "class A {");
    let error = merge_plain(
        &strict,
        &db,
        vec![primitive("delete brace", bad.clone())],
        MergeMode::Final,
    )
    .unwrap_err();
    assert_eq!(error, "the edit would leave a file that doesn't parse");
    let admitted = merge_plain(
        &relaxed,
        &db,
        vec![primitive("delete brace", bad)],
        MergeMode::Final,
    )
    .unwrap();
    assert_eq!(admitted.file_edits, preview.file_edits);
    let good = replace(&db, 0, TextRange::new(6.into(), 7.into()), "B");
    assert!(
        merge_plain(
            &strict,
            &db,
            vec![primitive("rename", good)],
            MergeMode::Final
        )
        .is_ok()
    );
}

#[test]
fn transaction_merge_refuses_competing_resource_operations_and_missing_files() {
    let db = workspace(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    let run = run(&db, Arc::new(MemoryScriptAnalysis::default()), Verify::None);
    let merge = |primitives| merge_plain(&run, &db, primitives, MergeMode::Preview);
    let moved = |file: u32, name: &str| {
        let mut tx = RefactoringTransaction::new("move");
        tx.move_file(FileId::new(file), name);
        tx
    };
    let first = primitive("first", moved(0, "C.java"));
    let second = primitive("second", moved(0, "D.java"));
    assert_eq!(
        merge(vec![first.clone(), second]).unwrap_err(),
        "edits overlap: first and second both change A.java:1"
    );
    assert_eq!(
        merge(vec![first, primitive("other", moved(1, "B.kt"))]).unwrap_err(),
        "invalid edit target B.kt"
    );
    assert_eq!(
        merge(vec![primitive("collision", moved(0, "B.java"))]).unwrap_err(),
        "invalid edit target /w/B.java"
    );
    let mut deletion = RefactoringTransaction::new("delete");
    deletion.deletes.push(FileId::new(0));
    let edit = replace(&db, 0, TextRange::new(6.into(), 7.into()), "C");
    assert_eq!(
        merge(vec![
            primitive("delete", deletion.clone()),
            primitive("edit", edit)
        ])
        .unwrap_err(),
        "invalid edit target conflicting file deletion"
    );
    assert!(merge(vec![primitive("delete", deletion)]).is_ok());
    let created = |path: &str| {
        let mut tx = RefactoringTransaction::new("create");
        tx.creates.push((path.to_owned(), "class C {}".to_owned()));
        tx
    };
    assert_eq!(
        merge(vec![
            primitive("create", created("/w/C.java")),
            primitive("again", created("/w/C.java"))
        ])
        .unwrap_err(),
        "invalid edit target /w/C.java"
    );
    assert!(
        merge(vec![
            primitive("create", created("/w/C.java")),
            primitive("elsewhere", created("/w/D.java"))
        ])
        .is_ok()
    );
    let mut absent = RefactoringTransaction::new("absent");
    absent.file_edits = vec![FileEdit {
        file: FileId::new(99),
        content_hash: ContentHash::of("class Missing {}"),
        edits: vec![TextEdit {
            range: TextRange::empty(0.into()),
            new_text: "// note\n".into(),
        }],
    }]
    .into();
    assert_eq!(
        merge(vec![primitive("missing", absent)]).unwrap_err(),
        "the file is gone"
    );
}

#[test]
fn preview_refuses_edit_ranges_that_split_utf8_or_pass_the_snapshot_end() {
    let db = workspace(&[("A.java", "class Å {}")]);
    let run = run(&db, Arc::new(MemoryScriptAnalysis::default()), Verify::None);
    for range in [TextRange::empty(7.into()), TextRange::empty(99.into())] {
        let invalid = replace(&db, 0, range, "x");
        assert_eq!(
            merge_plain(
                &run,
                &db,
                vec![primitive("invalid", invalid)],
                MergeMode::Preview
            )
            .unwrap_err(),
            "a file changed since the edit was computed"
        );
    }
    let valid = replace(&db, 0, TextRange::new(6.into(), 8.into()), "A");
    assert!(
        merge_plain(
            &run,
            &db,
            vec![primitive("valid", valid)],
            MergeMode::Preview
        )
        .is_ok()
    );
}

#[test]
fn postprocessing_preserves_crlf_and_charges_only_changed_final_text() {
    let original = "package p;\r\n\r\nimport java.util.Set;\r\nimport java.util.List;\r\n\r\nclass A {\r\n    void f() {}\r\n}\r\n";
    let db = workspace(&[("A.java", original)]);
    let run = run(&db, Arc::new(MemoryScriptAnalysis::default()), Verify::None);
    let selected = FxHashSet::from_iter([FileId::new(0)]);
    let preview = merge(
        &run,
        db.db(),
        Vec::new(),
        &selected,
        &selected,
        MergeMode::Preview,
    )
    .unwrap();
    assert_eq!(run.charged_ticks(), 0);
    assert_eq!(preview.file_edits[0].edits.len(), 1);
    let changed = apply(original, &preview.file_edits[0].edits);
    assert_ne!(changed, original);
    assert!(
        changed.find("import java.util.List;").unwrap()
            < changed.find("import java.util.Set;").unwrap()
    );
    assert!(!changed.replace("\r\n", "").contains('\n'));
    let final_tx = merge(
        &run,
        db.db(),
        Vec::new(),
        &selected,
        &selected,
        MergeMode::Final,
    )
    .unwrap();
    assert_eq!(final_tx.file_edits, preview.file_edits);
    assert_eq!(run.charged_ticks(), 1 + changed.len() as u64);
    let db = workspace(&[("A.java", &changed)]);
    let unchanged = crate::support::run(db.db(), Limits::default());
    let tx = merge(
        &unchanged,
        db.db(),
        Vec::new(),
        &selected,
        &selected,
        MergeMode::Final,
    )
    .unwrap();
    assert!(tx.file_edits.is_empty());
    assert_eq!(unchanged.charged_ticks(), 0);
    let missing = FxHashSet::from_iter([FileId::new(99)]);
    assert_eq!(
        merge(
            &unchanged,
            db.db(),
            Vec::new(),
            &missing,
            &FxHashSet::default(),
            MergeMode::Preview
        )
        .unwrap_err(),
        "the file is gone"
    );
}

#[test]
fn disjoint_import_edits_consolidate_but_straddling_ranges_stay_as_written() {
    let original =
        "package p;\r\n\r\nimport java.util.Set;\r\nimport java.util.List;\r\n\r\nclass A {}\r\n";
    let db = workspace(&[("A.java", original)]);
    let run = run(&db, Arc::new(MemoryScriptAnalysis::default()), Verify::None);
    let word = |old: &str, new: &str| {
        let offset = original.find(old).unwrap();
        let range = TextRange::new((offset as u32).into(), ((offset + old.len()) as u32).into());
        replace(&db, 0, range, new)
    };
    let tx = merge_plain(
        &run,
        &db,
        vec![
            primitive("first", word("Set", "Map")),
            primitive("second", word("List", "ArrayList")),
        ],
        MergeMode::Preview,
    )
    .unwrap();
    assert_eq!(tx.file_edits[0].edits.len(), 1);
    let changed = apply(original, &tx.file_edits[0].edits);
    assert!(
        changed.contains("import java.util.ArrayList;\r\nimport java.util.Map;\r\n"),
        "{changed:?}"
    );
    assert!(changed.ends_with("class A {}\r\n"));
    let end = original.find("Set").unwrap();
    let range = TextRange::new(0.into(), (end as u32).into());
    let straddle = replace(&db, 0, range, "// note\n");
    let tx = merge_plain(
        &run,
        &db,
        vec![primitive("straddle", straddle)],
        MergeMode::Preview,
    )
    .unwrap();
    assert_eq!(tx.file_edits[0].edits[0].range, range);
}

struct Turn {
    refusal: Option<OverlayError>,
}
impl Analysis for Turn {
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
impl StagedTurns for Turn {
    fn read(
        &self,
        base: VlieDatabase,
        _: &[StagedChange],
        _: Arc<CallCancellation>,
        _: &mut Option<StagedSnapshot>,
        read: &mut dyn FnMut(&VlieDatabase, Option<&StagedSnapshot>),
    ) -> Result<VlieDatabase, OverlayError> {
        if let Some(error) = &self.refusal {
            return Err(error.clone());
        }
        read(&base, None);
        Ok(base)
    }
}

#[test]
fn turn_refusals_preserve_cancellation_or_revision_change_and_query_does_not_run() {
    let db = workspace(&[("A.java", "class A {}")]);
    for (error, stop) in [
        (OverlayError::Cancelled, Some(Stop::Cancelled)),
        (OverlayError::Changed, Some(Stop::Changed)),
        (OverlayError::Failed("turn unavailable".into()), None),
    ] {
        let run = run(
            &db,
            Arc::new(Turn {
                refusal: Some(error),
            }),
            Verify::None,
        );
        run.advance_staged_version();
        let raised = run
            .read::<()>(|_| panic!("a refused turn cannot run the query"))
            .unwrap_err();
        if let Some(reason) = stop {
            assert_eq!(run.stop_reason(), Some(reason));
        } else {
            assert!(raised.to_string().contains("turn unavailable"));
        }
        assert_eq!(
            db.lookup_file(FileId::new(0))
                .unwrap()
                .content(&*db)
                .as_ref(),
            "class A {}"
        );
    }
}

#[test]
fn turn_checkpoint_cancellation_does_not_escape_into_the_evaluator() {
    let db = workspace(&[("A.java", "class A {}")]);
    let run = run(&db, Arc::new(Turn { refusal: None }), Verify::None);
    run.advance_staged_version();
    assert_eq!(run.read(|_| 37).unwrap(), 37);
    assert!(
        run.read::<()>(|_| {
            CallCancellation::current()
                .expect("turn owns a call")
                .cancel();
            vlie_runtime::cancellation::checkpoint();
        })
        .is_err()
    );
    assert_eq!(run.stop_reason(), Some(Stop::Cancelled));
    assert_eq!(
        db.lookup_file(FileId::new(0))
            .unwrap()
            .content(&*db)
            .as_ref(),
        "class A {}"
    );
}

struct OverlayPort {
    staged: bool,
}
impl OverlayPort {
    fn marker(&self) -> serde_json::Value {
        serde_json::json!({"staged":self.staged})
    }
}
impl Analysis for OverlayPort {
    fn diagnostics(
        &self,
        _: &VlieDatabase,
        _: &[FileId],
        _: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>> {
        Some(vec![self.marker()])
    }
    fn overlay_diagnostics(
        &self,
        _: &[(PathBuf, Arc<str>)],
        _: Option<&dyn Fn(&str) -> bool>,
        _: Arc<CallCancellation>,
    ) -> Result<OverlayDiagnostics, OverlayError> {
        Ok(OverlayDiagnostics {
            diagnostics: vec![self.marker()],
            text_sources: Vec::new(),
        })
    }
    fn staged_overlay_diagnostics(
        &self,
        db: &VlieDatabase,
        _: &[(PathBuf, Arc<str>)],
        _: Option<&dyn Fn(&str) -> bool>,
        _: Arc<CallCancellation>,
    ) -> Result<OverlayDiagnostics, OverlayError> {
        assert!(self.staged);
        assert_eq!(
            db.lookup_file(FileId::new(0)).unwrap().content(db).as_ref(),
            "class B {}"
        );
        Ok(OverlayDiagnostics {
            diagnostics: vec![self.marker()],
            text_sources: vec![("A.java".into(), "overlay".into())],
        })
    }
    fn staged_snapshot(
        &self,
        base: &VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<CallCancellation>,
    ) -> Result<StagedSnapshot, OverlayError> {
        assert!(!self.staged);
        let [StagedChange::Edit { text, .. }] = changes else {
            panic!("expected one text edit");
        };
        let mut draft = AnalysisDraft::from_workspace(base);
        apply_vfs_changes(
            draft.database_mut(),
            &[VfsChange::modify(
                FileId::new(0),
                text.clone(),
                Durability::LOW,
            )],
        );
        draft.database_mut().set_call(Some(cancellation));
        Ok(StagedSnapshot {
            db: draft,
            analysis: Some(Arc::new(OverlayPort { staged: true })),
            checked: vec![FileId::new(0)],
            inputs: None,
        })
    }
}

#[test]
fn diagnostic_and_overlay_reads_use_the_analysis_bound_to_the_active_draft() {
    let db = workspace(&[("A.java", "class A {}")]);
    let run = run(&db, Arc::new(OverlayPort { staged: false }), Verify::None);
    assert_eq!(
        run.check_staged(None).unwrap(),
        vec![serde_json::json!({"staged":false})]
    );
    assert_eq!(
        run.analyze_overlays(&[], None).unwrap(),
        vec![serde_json::json!({"staged":false})]
    );
    let tx = replace(&db, 0, TextRange::new(6.into(), 7.into()), "B");
    run.record_primitive(primitive("rename", tx));
    run.advance_staged_version();
    assert_eq!(
        run.check_staged(None).unwrap(),
        vec![serde_json::json!({"staged":true})]
    );
    assert_eq!(
        run.analyze_overlays(&[], None).unwrap(),
        vec![serde_json::json!({"staged":true})]
    );
    assert_eq!(
        run.take_overlay_text_sources(),
        vec![("A.java".to_owned(), "overlay".to_owned())]
    );
    assert_eq!(
        run.read_base(|db| db
            .lookup_file(FileId::new(0))
            .unwrap()
            .content(db)
            .to_string())
            .unwrap(),
        "class A {}"
    );
}

mod stale_revision;
