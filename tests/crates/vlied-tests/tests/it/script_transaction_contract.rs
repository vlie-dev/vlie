// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use vlie_core::FileId;
use vlie_core::Language;
use vlie_diagnostics::Diagnostic;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_runtime::evaluation::EvalMode;
use vlie_test_mocks::TestDb;
use vlie_vfs::Vfs;
use vlie_workspace_writes::write::{WriteError, WriteOptions};
use vlied_script_commands::script::transaction::*;

#[test]
fn introduced_diagnostics_group_each_finding_once_in_first_seen_order() {
    let diagnostic = Diagnostic::new(
        vlie_diagnostics::DiagnosticKind::UnresolvedName,
        rowan::TextRange::new(0.into(), 1.into()),
    );
    let introduced: Vec<_> = (0..256)
        .rev()
        .chain(0..256)
        .map(|file| (FileId::new(file), diagnostic.clone()))
        .collect();
    let grouped = group_introduced(&introduced);
    assert_eq!(grouped.len(), 256);
    for (index, (file, findings)) in grouped.iter().enumerate() {
        assert_eq!(*file, FileId::new(255 - index as u32));
        assert_eq!(findings.len(), 2);
        assert!(std::ptr::eq(findings[0], &introduced[index].1));
        assert!(std::ptr::eq(findings[1], &introduced[511 - index].1));
    }
}

#[test]
fn transaction_conflict_after_snapshot_leaves_all_files_untouched() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let a = root.join("A.java");
    let b = root.join("B.kt");
    std::fs::write(&a, "class A {}\n").unwrap();
    std::fs::write(&b, "class B\n").unwrap();
    let mut db = TestDb::new();
    let (_, java) = db.add_file_at(a.to_str().unwrap(), "class A {}\n", Language::Java);
    let (_, kotlin) = db.add_file_at(b.to_str().unwrap(), "class B\n", Language::Kotlin);
    db.seal_workspace();
    let mut tx = RefactoringTransaction::new("rename");
    tx.edit(
        db.db(),
        java,
        rowan::TextRange::new(6.into(), 7.into()),
        "C",
    )
    .unwrap();
    tx.edit(
        db.db(),
        kotlin,
        rowan::TextRange::new(6.into(), 7.into()),
        "D",
    )
    .unwrap();
    let tx = tx.validate(db.db()).unwrap();
    let mut prepared = Prepared::new(db.db(), &Vfs::new(), &root, &tx).unwrap();
    std::fs::write(&b, "class B { val x = 1 }\n").unwrap();
    let options = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let result =
        vlie_workspace_writes::write::write_batch(&root, prepared.batch(), &options, |_| {
            Ok(Vec::new())
        });
    prepared.record_write(result);
    assert_eq!(prepared.report().status, "conflict");
    assert_eq!(std::fs::read_to_string(a).unwrap(), "class A {}\n");
    assert_eq!(
        std::fs::read_to_string(b).unwrap(),
        "class B { val x = 1 }\n"
    );
}

#[test]
fn a_destination_that_appears_after_the_snapshot_is_a_conflict() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let a = root.join("A.java");
    std::fs::write(&a, "class A {}\n").unwrap();
    let mut db = TestDb::new();
    let (_, java) = db.add_file_at(a.to_str().unwrap(), "class A {}\n", Language::Java);
    db.seal_workspace();
    let mut tx = RefactoringTransaction::new("rename");
    tx.move_file(java, "B.java");
    let tx = tx.validate(db.db()).unwrap();
    std::fs::write(root.join("B.java"), "class B {}\n").unwrap();
    let prepared = Prepared::new(db.db(), &Vfs::new(), &root, &tx).unwrap();
    let report = prepared.finish(&root, EvalMode::Commit, true, &AtomicBool::new(false));
    assert_eq!(report.status, "conflict");
    assert!(report.error.unwrap().contains("B.java"));
    assert_eq!(std::fs::read_to_string(a).unwrap(), "class A {}\n");
    let target = std::fs::read_to_string(root.join("B.java")).unwrap();
    assert_eq!(target, "class B {}\n");
}

#[test]
fn transaction_reports_successful_rollback_distinctly() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let a = root.join("A.java");
    std::fs::write(&a, "class A {}\n").unwrap();
    let mut db = TestDb::new();
    let (_, java) = db.add_file_at(a.to_str().unwrap(), "class A {}\n", Language::Java);
    db.seal_workspace();
    let mut tx = RefactoringTransaction::new("rename");
    tx.edit(
        db.db(),
        java,
        rowan::TextRange::new(6.into(), 7.into()),
        "C",
    )
    .unwrap();
    let tx = tx.validate(db.db()).unwrap();
    let mut prepared = Prepared::new(db.db(), &Vfs::new(), &root, &tx).unwrap();
    prepared.record_write(Err(WriteError::RolledBack {
        source: Box::new(WriteError::Io {
            path: PathBuf::from("B.kt"),
            source: std::io::Error::other("injected write failure"),
        }),
    }));
    assert_eq!(prepared.report().status, "rolled_back");
    assert!(
        prepared
            .report()
            .error
            .as_ref()
            .unwrap()
            .contains("injected write failure")
    );
}

#[test]
fn editor_transaction_handles_resource_refusal_multi_owner_rollback_and_dry_run() {
    use vlied_tests::editor::Editor;

    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let a = root.join("A.java");
    let b = root.join("B.kt");
    std::fs::write(&a, "class A {}\n").unwrap();
    std::fs::write(&b, "class B\n").unwrap();

    // 1. Dry-run leaves disk untouched and reports dry_run status.
    let mut db = TestDb::new();
    let (_, java) = db.add_file_at(a.to_str().unwrap(), "class A {}\n", Language::Java);
    let (_, kotlin) = db.add_file_at(b.to_str().unwrap(), "class B\n", Language::Kotlin);
    db.seal_workspace();
    let mut tx = RefactoringTransaction::new("dry-run-edit");
    tx.edit(
        db.db(),
        java,
        rowan::TextRange::new(6.into(), 7.into()),
        "A2",
    )
    .unwrap();
    tx.edit(
        db.db(),
        kotlin,
        rowan::TextRange::new(6.into(), 7.into()),
        "B2",
    )
    .unwrap();
    let tx = tx.validate(db.db()).unwrap();
    let prepared = Prepared::new(db.db(), &Vfs::new(), &root, &tx).unwrap();
    let dry = prepared.finish(&root, EvalMode::DryRun, true, &AtomicBool::new(false));
    assert_eq!(dry.status, "dry_run");
    assert_eq!(dry.files_changed, 2);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "class A {}\n");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "class B\n");

    // 2. Resource operation (move) on a file held open by an editor is refused
    //    through the real editor-attached script commit boundary.
    vlie_sync_dispatch::trust_workspace(&root).unwrap();
    let mut editor = Editor::open(&[&root]);
    editor.edit(&a, "class A { int dirty = 1; }\n");
    editor.has_applied(&root, &a, "class A { int dirty = 1; }\n");
    let open = editor.endpoint.attached_actor().unwrap().open_buffers();
    let move_script = vlie_script::Script::text(
        "move-open",
        "tx.rename_file('A.java', 'MovedA.java', update_references = False)",
    )
    .with_evaluation(EvalMode::Commit, vlie_runtime::evaluation::Verify::None)
    .with_allow_dirty(true);
    let run = vlied_engine::workspace_session::run_script_with_editor(
        &editor.endpoint,
        &root,
        vlie_lsp_protocol::text_source::TextSource::Overlay,
        vlied_script_commands::script::ScriptCall {
            script: &move_script,
            arguments: vlie_script::Arguments::Text(&[]),
            ticks: None,
            attached: vlie_script::Attached::Nothing,
            cancelled: &AtomicBool::new(false),
        },
        &mut |_| {},
        &mut |_| {},
    )
    .unwrap();
    let result = run.output.result.expect("script completes with refused tx");
    let refused = result
        .transaction_report
        .expect("commit evaluation produces a transaction report");
    assert_eq!(refused.status, "refused", "{refused:?}");
    assert!(
        refused
            .error
            .as_deref()
            .is_some_and(|msg| msg.contains("resource operation") || msg.contains("open")),
        "{refused:?}"
    );
    assert!(!root.join("MovedA.java").exists());

    // 3. Multi-owner rollback: when two distinct editor owners hold open buffers
    //    and one owner has a concurrent version/text conflict while the other
    //    matches the applied edit, `inverse_edits` reverts only the clean owner.
    let base_buf = open.into_iter().find(|buf| buf.path == a).unwrap();
    let mut owner1 = base_buf.clone();
    owner1.owner = 10;
    owner1.path = a.clone();
    owner1.version = 1;
    let mut owner2 = base_buf;
    owner2.owner = 20;
    owner2.path = b.clone();
    owner2.version = 1;

    let applied = [
        (owner1.clone(), "applied-1".to_owned()),
        (owner2.clone(), "applied-2".to_owned()),
    ];
    let mut pub1 = owner1.clone();
    pub1.version = 2;
    pub1.text = "applied-1".into();
    let mut pub2 = owner2;
    pub2.version = 3;
    pub2.text = "user-edited-concurrently".into();

    let inverse = inverse_edits(&applied.iter().collect::<Vec<_>>(), &[pub1, pub2]);
    assert_eq!(inverse.len(), 1);
    assert_eq!(inverse[0].0.owner, 10);
    assert_eq!(inverse[0].0.path, a);
    assert_eq!(inverse[0].1, owner1.text.as_ref());

    // 4. `record_write` maps RestoreIncomplete cleanly to `restore_incomplete`.
    let mut prepared_inc = Prepared::new(db.db(), &Vfs::new(), &root, &tx).unwrap();
    prepared_inc.record_write(Err(WriteError::RestoreIncomplete {
        path: PathBuf::from("B.kt"),
        run_id: "run-42".to_owned(),
        source: std::io::Error::other("restore failed"),
    }));
    assert_eq!(prepared_inc.report().status, "restore_incomplete");
}
