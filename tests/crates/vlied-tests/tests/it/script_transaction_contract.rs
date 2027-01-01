// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use vlie_core::FileId;
use vlie_diagnostics::Diagnostic;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_runtime::evaluation::EvalMode;
use vlie_script::TransactionReport;
use vlie_vfs::Vfs;
use vlie_workspace_writes::write::{WriteError, WriteOptions};
use vlied_script_commands::script::transaction::*;
use vlie_core::Language;
use vlie_salsa::TestDb;

#[test]
fn introduced_diagnostics_group_each_finding_once_in_first_seen_order() {
    let _cache = crate::engine_test_cache();
    let diagnostic = Diagnostic::new(
        vlie_diagnostics::DiagnosticKind::UnresolvedName,
        rowan::TextRange::new(0.into(), 1.into()),
    );
    let introduced: Vec<_> = (0..256)
        .rev()
        .chain(0..256)
        .map(|file| (FileId::new(file), diagnostic.clone()))
        .collect();
    INTRODUCED_GROUP_STEPS.with(|steps| steps.set(0));
    let grouped = group_introduced(&introduced);
    assert_eq!(grouped.len(), 256);
    for (index, (file, findings)) in grouped.iter().enumerate() {
        assert_eq!(*file, FileId::new(255 - index as u32));
        assert_eq!(findings.len(), 2);
        assert!(std::ptr::eq(findings[0], &introduced[index].1));
        assert!(std::ptr::eq(findings[1], &introduced[511 - index].1));
    }
    assert_eq!(
        INTRODUCED_GROUP_STEPS.with(std::cell::Cell::get),
        introduced.len()
    );
}

#[test]
fn transaction_conflict_after_snapshot_leaves_all_files_untouched() {
    let _cache = crate::engine_test_cache();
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
    let _cache = crate::engine_test_cache();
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
    let _cache = crate::engine_test_cache();
    let mut prepared = Prepared::test_from_report(TransactionReport {
            status: "dry_run",
            files_changed: 2,
            diff: String::new(),
            error: None,
            diagnostics_delta: None,
        });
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
