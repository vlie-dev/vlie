// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Transaction fault injection and recovery.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

use vlie_core::ContentHash;
use vlie_test_mocks::writes::{Fault, Operation, ScriptedFault};

use vlie_workspace_writes::write::sibling_temp_path;
use vlie_workspace_writes::write::{
    FileCreate, FileDelete, FileMove, FileReplacement, NativeTransactionStorage,
    TransactionStorage, WriteBatch, WriteError, WriteOptions, WriteOutcome, commit_batch, discard,
    discard_with_storage, list_unfinished_runs, restore, restore_with_storage, write_batch,
    write_batch_with_storage,
};
use vlie_workspace_writes::write::{
    Manifest, ManifestEntry, generate_run_id, init_run_dir, read_manifest,
    write_manifest_and_flush_tree,
};

/// [`write_batch`] with no editor holding any file.
fn unchecked_write(
    root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
) -> Result<WriteOutcome, WriteError> {
    write_batch(root, batch, options, |_| Ok(Vec::new()))
}

/// [`write_batch_with_storage`] with no editor holding any file.
fn unchecked_write_with_storage<H: TransactionStorage>(
    root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
    hook: &mut H,
) -> Result<WriteOutcome, WriteError> {
    write_batch_with_storage(root, batch, options, |_| Ok(Vec::new()), hook)
}

fn write_file(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent directories");
    }
    fs::write(path, text).expect("write test file");
}

fn read_text(path: &Path) -> String {
    String::from_utf8(vlie_vfs::read_bytes(path).expect("read test file")).expect("utf-8")
}

/// REQ-0648: a failure injected after the first rename rolls back every
/// replaced file and cleans up temporaries and the run directory.
#[test]
fn failure_after_first_rename_rolls_back_all_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    let b = root.join("src/B.java");
    write_file(&a, "class A {}");
    write_file(&b, "class B {}");

    let batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(&a, ContentHash::of("class A {}"), "class A { int x; }"),
            FileReplacement::new(&b, ContentHash::of("class B {}"), "class B { int y; }"),
        ],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let mut hook = ScriptedFault::new([Fault::at(Operation::Rename, &b)]);
    let err = unchecked_write_with_storage(root, &batch, &opts, &mut hook).unwrap_err();
    assert!(matches!(err, WriteError::RolledBack { .. }), "{err}");
    assert_eq!(read_text(&a), "class A {}");
    assert_eq!(read_text(&b), "class B {}");
    assert!(!sibling_temp_path(&a).unwrap().exists());
    assert!(!sibling_temp_path(&b).unwrap().exists());
    assert!(list_unfinished_runs(root).unwrap().is_empty());
}

/// Failure after opening a sibling temp file still tracks and removes it
/// during rollback.
#[test]
fn failure_after_opening_temp_file_cleans_up_partial_temp() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    write_file(&a, "class A {}");

    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &a,
            ContentHash::of("class A {}"),
            "class A { int x; }",
        )],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let mut hook = ScriptedFault::new([Fault::at(
        Operation::WriteFile,
        sibling_temp_path(&a).unwrap(),
    )]);
    let err = unchecked_write_with_storage(root, &batch, &opts, &mut hook).unwrap_err();
    assert!(matches!(err, WriteError::RolledBack { .. }), "{err}");
    assert_eq!(read_text(&a), "class A {}");
    assert!(!sibling_temp_path(&a).unwrap().exists());
    assert!(list_unfinished_runs(root).unwrap().is_empty());
}

/// Failure after opening a `create_new` file still removes the partially
/// created file and its newly created parent directory during rollback.
#[test]
fn failure_after_opening_create_cleans_up_partial_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let created = root.join("src/newpkg/Created.java");
    fs::create_dir_all(root.join("src")).unwrap();

    let batch = WriteBatch {
        creates: vec![FileCreate::new(&created, "class Created {}")],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let mut hook = ScriptedFault::new([Fault::at(Operation::WriteFile, &created)]);
    let err = unchecked_write_with_storage(root, &batch, &opts, &mut hook).unwrap_err();
    assert!(matches!(err, WriteError::RolledBack { .. }), "{err}");
    assert!(!created.exists());
    assert!(!root.join("src/newpkg").exists());
    assert!(list_unfinished_runs(root).unwrap().is_empty());
}

/// REQ-0648: a mixed-operation batch (replace + create + move + delete)
/// failing at the delete step rolls back every prior operation completely.
#[test]
fn mixed_operation_failure_at_delete_rolls_back_everything() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    let moved_src = root.join("src/Old.kt");
    let moved_dst = root.join("src/sub/New.kt");
    let created = root.join("src/gen/Added.java");
    let doomed = root.join("src/Doomed.java");
    write_file(&a, "class A {}");
    write_file(&moved_src, "class Old");
    write_file(&doomed, "class Doomed {}");

    let batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(&a, ContentHash::of("class A {}"), "class A { int x; }"),
            FileReplacement::new(&moved_src, ContentHash::of("class Old"), "class New"),
        ],
        creates: vec![FileCreate::new(&created, "class Added {}")],
        moves: vec![FileMove::new(
            &moved_src,
            &moved_dst,
            ContentHash::of("class Old"),
        )],
        deletes: vec![FileDelete::new(&doomed, ContentHash::of("class Doomed {}"))],
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let mut hook = ScriptedFault::new([Fault::at(Operation::RemoveFile, &doomed)]);
    let err = unchecked_write_with_storage(root, &batch, &opts, &mut hook).unwrap_err();
    assert!(matches!(err, WriteError::RolledBack { .. }), "{err}");
    assert_eq!(read_text(&a), "class A {}");
    assert_eq!(read_text(&moved_src), "class Old");
    assert!(!moved_dst.exists());
    assert!(!created.exists());
    assert!(!root.join("src/sub").exists());
    assert!(!root.join("src/gen").exists());
    assert_eq!(read_text(&doomed), "class Doomed {}");
    assert!(list_unfinished_runs(root).unwrap().is_empty());
}

/// REQ-0648: when rollback hits a locked file, the writer stops, keeps the
/// copies under `.vlie/transactions/<run>/`, and reports the exact restore
/// incomplete message; a subsequent `restore` completes the recovery.
#[test]
fn incomplete_rollback_keeps_copies_and_names_restore_command() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    let b = root.join("src/B.java");
    write_file(&a, "class A {}");
    write_file(&b, "class B {}");

    let batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(&a, ContentHash::of("class A {}"), "class A { int x; }"),
            FileReplacement::new(&b, ContentHash::of("class B {}"), "class B { int y; }"),
        ],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let mut hook = ScriptedFault::new([
        Fault::at(Operation::Rename, &b),
        Fault::at(Operation::Rename, &a).after_matches(1),
    ]);
    let err = unchecked_write_with_storage(root, &batch, &opts, &mut hook).unwrap_err();
    let msg = err.to_string();
    let WriteError::RestoreIncomplete { run_id, path, .. } = err else {
        panic!("expected RestoreIncomplete, got {err:?}");
    };
    assert_eq!(path, a);
    assert_eq!(
        msg,
        format!(
            "restore incomplete: {} still holds the new text; run vlie fix --restore {run_id}",
            a.display()
        )
    );
    assert_eq!(read_text(&a), "class A { int x; }");
    assert_eq!(list_unfinished_runs(root).unwrap(), vec![run_id.clone()]);

    let refused = unchecked_write(root, &batch, &opts).unwrap_err();
    assert!(matches!(refused, WriteError::UnfinishedRun { .. }));
    let refused_msg = refused.to_string();
    assert!(refused_msg.contains("restore"), "{refused_msg}");
    assert!(refused_msg.contains("discard"), "{refused_msg}");

    let restored = restore(root, &run_id).unwrap();
    assert_eq!(restored.restored, vec![a.clone()]);
    assert!(restored.skipped.is_empty());
    assert_eq!(read_text(&a), "class A {}");
    assert!(list_unfinished_runs(root).unwrap().is_empty());
}

/// Rollback temp-removal or flush failures preserve recovery copies as
/// `RestoreIncomplete`, and post-commit run-dir cleanup failure reports
/// `CleanupFailed` without rolling back committed edits.
#[test]
fn cleanup_and_flush_failures_preserve_recovery_state() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    let b = root.join("src/B.java");
    write_file(&a, "class A {}");
    write_file(&b, "class B {}");

    let batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(&a, ContentHash::of("class A {}"), "class A { int x; }"),
            FileReplacement::new(&b, ContentHash::of("class B {}"), "class B { int y; }"),
        ],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };

    // Rollback temp cleanup failure preserves the run directory.
    let mut hook = ScriptedFault::new([
        Fault::at(Operation::Rename, &b),
        Fault::at(Operation::RemoveFile, sibling_temp_path(&b).unwrap()),
    ]);
    let err = unchecked_write_with_storage(root, &batch, &opts, &mut hook).unwrap_err();
    let WriteError::RestoreIncomplete { run_id, .. } = err else {
        panic!("expected RestoreIncomplete, got {err:?}");
    };
    assert_eq!(list_unfinished_runs(root).unwrap(), vec![run_id.clone()]);
    restore(root, &run_id).unwrap();
    assert!(list_unfinished_runs(root).unwrap().is_empty());

    // Post-commit run-dir removal failure leaves edits committed and returns CleanupFailed.
    let mut hook2 = ScriptedFault::new([Fault::under(
        Operation::RemoveDirectoryTree,
        root.join(".vlie/transactions"),
    )]);
    let err2 = unchecked_write_with_storage(root, &batch, &opts, &mut hook2).unwrap_err();
    let WriteError::CleanupFailed {
        run_id: run_id2, ..
    } = err2
    else {
        panic!("expected CleanupFailed, got {err2:?}");
    };
    assert_eq!(read_text(&a), "class A { int x; }");
    assert_eq!(read_text(&b), "class B { int y; }");
    assert_eq!(list_unfinished_runs(root).unwrap(), vec![run_id2.clone()]);
    discard(root, &run_id2).unwrap();
    assert!(list_unfinished_runs(root).unwrap().is_empty());
}

/// A write stopped between two renames leaves a run; `restore` undoes the
/// untouched rename, spares a file edited after the stop (retaining the run
/// until `discard`), and `discard` removes it.
#[test]
fn stopped_write_restore_spares_post_stop_edits_and_discard_removes_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    let b = root.join("src/B.java");
    let c = root.join("src/C.java");
    write_file(&a, "class A {}");
    write_file(&b, "class B {}");
    write_file(&c, "class C {}");

    let batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(&a, ContentHash::of("class A {}"), "class A { int x; }"),
            FileReplacement::new(&b, ContentHash::of("class B {}"), "class B { int y; }"),
            FileReplacement::new(&c, ContentHash::of("class C {}"), "class C { int z; }"),
        ],
        ..WriteBatch::default()
    };

    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let mut storage = ScriptedFault::new([
        Fault::at(Operation::Rename, &c),
        Fault::at(Operation::Rename, &b).after_matches(1),
    ]);
    let Err(WriteError::RestoreIncomplete { run_id, .. }) =
        unchecked_write_with_storage(root, &batch, &options, &mut storage)
    else {
        panic!("expected interrupted transaction");
    };
    assert!(sibling_temp_path(&c).unwrap().exists());

    // User edits `b` after the crash.
    fs::write(&b, "class B { int userEdit; }").unwrap();

    // `restore` puts `a` back, spares `b`, leaves `c` untouched, and retains
    // the run directory because `skipped` is non-empty.
    let outcome = restore(root, &run_id).unwrap();
    assert_eq!(outcome.restored, vec![a.clone()]);
    assert_eq!(outcome.skipped, vec![b.clone()]);
    assert_eq!(read_text(&a), "class A {}");
    assert_eq!(read_text(&b), "class B { int userEdit; }");
    assert_eq!(read_text(&c), "class C {}");
    assert!(!sibling_temp_path(&c).unwrap().exists());
    assert_eq!(list_unfinished_runs(root).unwrap(), vec![run_id.clone()]);

    discard(root, &run_id).unwrap();
    assert!(list_unfinished_runs(root).unwrap().is_empty());
}

/// Recovery explicitly reports missing replacement files, recreated move
/// sources (without overwriting them), and partial/edited created files.
#[test]
fn stopped_write_restore_reports_missing_files_and_move_source_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let missing_rep = root.join("src/Missing.java");
    let move_from = root.join("src/From.kt");
    let move_to = root.join("src/To.kt");
    let partial_create = root.join("src/Partial.java");
    write_file(&missing_rep, "class Missing {}");
    write_file(&move_from, "class From");

    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &missing_rep,
            ContentHash::of("class Missing {}"),
            "class Missing { int x; }",
        )],
        creates: vec![FileCreate::new(&partial_create, "class Partial {}")],
        moves: vec![FileMove::new(
            &move_from,
            &move_to,
            ContentHash::of("class From"),
        )],
        ..WriteBatch::default()
    };

    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let mut storage = ScriptedFault::new([Fault::under(
        Operation::RemoveDirectoryTree,
        root.join(".vlie/transactions"),
    )]);
    let Err(WriteError::CleanupFailed { run_id, .. }) =
        unchecked_write_with_storage(root, &batch, &options, &mut storage)
    else {
        panic!("expected interrupted transaction");
    };

    // Simulate interruption + external conflicts:
    // 1. Replacement file disappeared.
    fs::remove_file(&missing_rep).unwrap();
    // 2. Move completed, then user recreated `move_from`.
    write_file(&move_from, "class UserRecreatedFrom");
    // 3. Partial create left truncated content on disk.
    write_file(&partial_create, "class Part");

    let outcome = restore(root, &run_id).unwrap();
    assert!(outcome.restored.is_empty(), "{outcome:?}");
    assert!(outcome.skipped.contains(&missing_rep), "{outcome:?}");
    assert!(outcome.skipped.contains(&move_from), "{outcome:?}");
    assert!(outcome.skipped.contains(&move_to), "{outcome:?}");
    assert!(outcome.skipped.contains(&partial_create), "{outcome:?}");
    // Recreated move source and partial create must NOT be overwritten/deleted.
    assert_eq!(read_text(&move_from), "class UserRecreatedFrom");
    assert_eq!(read_text(&partial_create), "class Part");
    // Run directory preserved because conflicts remain.
    assert_eq!(list_unfinished_runs(root).unwrap(), vec![run_id.clone()]);
    discard(root, &run_id).unwrap();
}

/// Durability ordering: backups and backup directories are synced/flushed
/// BEFORE any workspace mutation begins, and ancestor directories of newly
/// created directories are flushed on commit.
#[test]
fn durability_flushes_backups_before_mutation_and_ancestor_dirs_on_commit() {
    #[derive(Default)]
    struct TraceHook {
        events: Vec<(String, PathBuf)>,
    }
    impl TransactionStorage for TraceHook {
        fn create_new(&mut self, path: &Path) -> io::Result<fs::File> {
            let file = NativeTransactionStorage.create_new(path)?;
            self.events.push(("create_new".into(), path.to_path_buf()));
            Ok(file)
        }
        fn write_file(
            &mut self,
            path: &Path,
            file: &mut fs::File,
            bytes: &[u8],
            perms: Option<&fs::Permissions>,
        ) -> io::Result<()> {
            NativeTransactionStorage.write_file(path, file, bytes, perms)?;
            self.events.push(("write_sync".into(), path.to_path_buf()));
            Ok(())
        }
        fn flush_directory(&mut self, path: &Path) -> io::Result<()> {
            NativeTransactionStorage.flush_directory(path)?;
            self.events.push(("dir_flush".into(), path.to_path_buf()));
            Ok(())
        }
        fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
            NativeTransactionStorage.rename(from, to)?;
            self.events.push(("rename".into(), to.to_path_buf()));
            Ok(())
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    let created = root.join("src/deep/nested/B.java");
    write_file(&a, "class A {}");

    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &a,
            ContentHash::of("class A {}"),
            "class A { int x; }",
        )],
        creates: vec![FileCreate::new(&created, "class B {}")],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let mut trace = TraceHook::default();
    unchecked_write_with_storage(root, &batch, &opts, &mut trace).unwrap();

    let first_mutation = trace
        .events
        .iter()
        .position(|(kind, path)| kind == "create_new" && path.starts_with(root.join("src")))
        .expect("expected mutation events");
    let pre_mutation = &trace.events[..first_mutation];
    assert!(
        pre_mutation
            .iter()
            .any(|(k, path)| k == "write_sync" && path.extension().is_some_and(|ext| ext == "bak")),
        "backup must be synced before mutation: {:?}",
        trace.events
    );
    assert!(
        pre_mutation
            .iter()
            .any(|(kind, path)| kind == "rename" && path.ends_with("manifest.json"))
    );
    assert!(
        pre_mutation
            .iter()
            .any(|(k, p)| k == "dir_flush" && p == &root.join(".vlie/transactions")),
        "transactions dir must be flushed before mutation: {:?}",
        trace.events
    );
    assert!(
        pre_mutation
            .iter()
            .any(|(k, p)| k == "dir_flush" && p == &root.join(".vlie")),
        ".vlie dir must be flushed before mutation: {:?}",
        trace.events
    );

    let post_mutation = &trace.events[first_mutation..];
    for expected_dir in [
        root.join("src"),
        root.join("src/deep"),
        root.join("src/deep/nested"),
    ] {
        assert!(
            post_mutation
                .iter()
                .any(|(k, p)| k == "dir_flush" && p == &expected_dir),
            "expected directory flush for {}: {:?}",
            expected_dir.display(),
            post_mutation
        );
    }
}

/// Concurrent `write_batch` calls are serialized by the workspace lock so a
/// second writer waits for the first rather than bypassing exclusion.
#[test]
fn concurrent_writers_are_serialized_by_workspace_lock() {
    struct PauseInWrite {
        target: PathBuf,
        entered: Option<mpsc::Sender<()>>,
        release: Option<mpsc::Receiver<()>>,
    }
    impl TransactionStorage for PauseInWrite {
        fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
            if to == self.target {
                if let Some(tx) = self.entered.take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release.take() {
                    let _ = rx.recv();
                }
            }
            NativeTransactionStorage.rename(from, to)
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let a = root.join("src/A.java");
    write_file(&a, "class A {}");

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();

    let root1 = root.clone();
    let a1 = a.clone();
    let handle1 = thread::spawn(move || {
        let batch = WriteBatch {
            replacements: vec![FileReplacement::new(
                &a1,
                ContentHash::of("class A {}"),
                "class A { int first; }",
            )],
            ..WriteBatch::default()
        };
        let opts = WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        };
        let mut hook = PauseInWrite {
            target: a1.clone(),
            entered: Some(entered_tx),
            release: Some(release_rx),
        };
        unchecked_write_with_storage(&root1, &batch, &opts, &mut hook)
    });

    // Wait until writer 1 holds the lock and is mid-write.
    entered_rx.recv().unwrap();

    // Start writer 2 targeting the same stale original hash; it must block on
    // the workspace lock until writer 1 finishes, then see the updated disk
    // hash and fail cleanly with HashMismatch.
    let root2 = root;
    let a2 = a.clone();
    let handle2 = thread::spawn(move || {
        let batch = WriteBatch {
            replacements: vec![FileReplacement::new(
                &a2,
                ContentHash::of("class A {}"),
                "class A { int second; }",
            )],
            ..WriteBatch::default()
        };
        let opts = WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        };
        unchecked_write(&root2, &batch, &opts)
    });

    // Release writer 1.
    release_tx.send(()).unwrap();
    handle1.join().unwrap().unwrap();
    let err2 = handle2.join().unwrap().unwrap_err();
    assert!(matches!(err2, WriteError::HashMismatch { .. }), "{err2}");
    assert_eq!(read_text(&a), "class A { int first; }");
}

/// The manifest is a new file like any other. It takes nothing from its
/// directory, whose attributes Windows refuses on a file.
#[test]
fn the_manifest_has_the_permissions_of_a_new_file() {
    let dir = tempfile::tempdir().unwrap();
    let run_id = generate_run_id();
    let run = init_run_dir(dir.path(), &run_id).unwrap();
    let manifest = Manifest {
        run_id,
        entries: Vec::new(),
    };
    write_manifest_and_flush_tree(dir.path(), &run, &manifest, &mut NativeTransactionStorage)
        .unwrap();
    assert_eq!(read_manifest(&run).unwrap(), manifest);

    let ordinary = run.join("ordinary");
    drop(vlie_runtime::filesystem::create_new(&ordinary).unwrap());
    let permissions = |path: &Path| fs::metadata(path).unwrap().permissions();
    assert_eq!(
        permissions(&run.join("manifest.json")),
        permissions(&ordinary)
    );
}

#[test]
fn restore_rejects_tampered_manifest_escape_and_bad_backup_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    let outside = dir.path().join("outside.java");
    fs::create_dir_all(&root).unwrap();
    write_file(&outside, "class Outside {}");
    let inside = root.join("src/A.java");
    write_file(&inside, "class A {}");

    // Tampered manifest with path escaping workspace root.
    let run_escape = generate_run_id();
    let rdir_escape = init_run_dir(&root, &run_escape).unwrap();
    let manifest_escape = Manifest {
        run_id: run_escape.clone(),
        entries: vec![ManifestEntry::Create {
            path: root.join("../outside.java"),
            written_hash: ContentHash::of("class Outside {}"),
            encoding: "utf-8".to_string(),
        }],
    };
    write_manifest_and_flush_tree(
        &root,
        &rdir_escape,
        &manifest_escape,
        &mut NativeTransactionStorage,
    )
    .unwrap();
    assert!(matches!(
        restore(&root, &run_escape),
        Err(WriteError::Io { .. })
    ));
    assert_eq!(read_text(&outside), "class Outside {}");
    discard(&root, &run_escape).unwrap();

    // Tampered manifest with traversal or an ambiguous Win32 backup name.
    for backup in ["../outside.java", "0.bak.", "0.bak "] {
        let run_bak = generate_run_id();
        let rdir_bak = init_run_dir(&root, &run_bak).unwrap();
        let manifest_bak = Manifest {
            run_id: run_bak.clone(),
            entries: vec![ManifestEntry::Replace {
                path: inside.clone(),
                original_hash: ContentHash::of("class A {}"),
                written_hash: ContentHash::of("class A { int x; }"),
                backup: backup.to_owned(),
                temp_path: sibling_temp_path(&inside).unwrap(),
                encoding: "utf-8".to_string(),
            }],
        };
        write_manifest_and_flush_tree(
            &root,
            &rdir_bak,
            &manifest_bak,
            &mut NativeTransactionStorage,
        )
        .unwrap();
        assert!(matches!(
            restore(&root, &run_bak),
            Err(WriteError::Io { .. })
        ));
        discard(&root, &run_bak).unwrap();
    }
}

#[test]
fn restore_spares_move_conflict_even_when_hashes_match_and_normalizes_manifest_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let from = root.join("src/From.java");
    let to = root.join("src/To.java");
    write_file(&from, "class From {}");
    let hash = ContentHash::of("class From {}");

    // 1. REQ-0648: When both `from` and `to` exist, `restore` treats it as a
    // conflict and deletes neither file even if both hashes match the manifest.
    let run_id = generate_run_id();
    let rdir = init_run_dir(root, &run_id).unwrap();
    let manifest = Manifest {
        run_id: run_id.clone(),
        entries: vec![ManifestEntry::Move {
            from: from.clone(),
            to: to.clone(),
            original_hash: hash,
            written_hash: hash,
            backup: "backup-0".to_string(),
            encoding: "utf-8".to_string(),
        }],
    };
    write_file(&to, "class From {}");
    write_manifest_and_flush_tree(root, &rdir, &manifest, &mut NativeTransactionStorage).unwrap();

    let outcome = restore(root, &run_id).unwrap();
    assert!(outcome.restored.is_empty(), "{outcome:?}");
    assert_eq!(outcome.skipped, vec![from.clone(), to.clone()]);
    assert_eq!(read_text(&from), "class From {}");
    assert_eq!(read_text(&to), "class From {}");
    discard(root, &run_id).unwrap();
    fs::remove_file(&to).unwrap();

    // 2. Replace + Move of one file spelled differently (`src/./From.java`)
    // records canonical paths in the manifest so interrupted recovery before
    // the move matches Replace and Move entries and restores `from` cleanly.
    let from_dot = root.join("src/./From.java");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&from, hash, "class Replaced {}")],
        moves: vec![FileMove::new(&from_dot, &to, hash)],
        ..WriteBatch::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let mut storage = ScriptedFault::new([
        Fault::at(Operation::RenameNoReplace, &to),
        Fault::at(Operation::Rename, &from).after_matches(1),
    ]);
    let Err(WriteError::RestoreIncomplete { run_id: run2, .. }) =
        unchecked_write_with_storage(root, &batch, &options, &mut storage)
    else {
        panic!("expected interrupted transaction");
    };
    assert_eq!(read_text(&from), "class Replaced {}");
    let run_path = root.join(".vlie/transactions").join(&run2);
    let journal = read_manifest(&run_path).unwrap();
    assert!(matches!(&journal.entries[0], ManifestEntry::Replace { path, .. } if path == &from));
    assert!(matches!(&journal.entries[1], ManifestEntry::Move { from: path, .. } if path == &from));

    let outcome2 = restore(root, &run2).unwrap();
    assert!(outcome2.skipped.is_empty(), "{outcome2:?}");
    assert_eq!(read_text(&from), "class From {}");
    assert!(!to.exists());
    assert!(list_unfinished_runs(root).unwrap().is_empty());
}

#[test]
fn atomic_move_new_refuses_existing_destination_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src.java");
    let dst = dir.path().join("dst.java");
    write_file(&src, "class Src {}");
    write_file(&dst, "class Dst {}");

    let err = NativeTransactionStorage
        .rename_no_replace(&src, &dst)
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(read_text(&src), "class Src {}");
    assert_eq!(read_text(&dst), "class Dst {}");
}

#[test]
fn sibling_temp_path_requires_a_file_name_and_preserves_parent() {
    let target = Path::new("src/A.java");
    assert_eq!(
        sibling_temp_path(target).unwrap(),
        Path::new("src/.A.java.vlie-tmp")
    );
    assert_eq!(
        sibling_temp_path(Path::new("")).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}

#[test]
fn run_init_rejects_invalid_ids_before_creating_transaction_files() {
    let root = tempfile::tempdir().unwrap();
    for id in ["", ".", "..", "../escaped", "a/b", "a\\b", "a\0b"] {
        let error = init_run_dir(root.path(), id).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{id:?}");
        assert!(!root.path().join(".vlie").exists(), "{id:?}");
    }
    let run = init_run_dir(root.path(), "valid-run").unwrap();
    assert!(run.join("files").is_dir());
}

#[test]
fn invalid_and_reserved_run_ids_never_create_transaction_state() {
    for id in [
        "",
        ".",
        "..",
        "a/b",
        "a\\b",
        "a\0b",
        ".lock",
        ".gitignore",
        ".LOCK",
    ] {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            init_run_dir(root.path(), id).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        for refused in [restore(root.path(), id).map(drop), discard(root.path(), id)] {
            assert!(
                matches!(refused, Err(WriteError::Io { source, .. }) if source.kind() == io::ErrorKind::InvalidInput),
                "{id:?}"
            );
        }
        assert!(!root.path().join(".vlie").exists(), "{id:?}");
    }
}

#[test]
fn rollback_restores_deleted_file_with_noncanonical_path() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let first = root.join("A.java");
    let second = root.join("B.kt");
    std::fs::create_dir(root.join("sub")).unwrap();
    write_file(&first, "first");
    write_file(&second, "second");
    let alias = root.join("sub/../A.java");
    let batch = WriteBatch {
        deletes: vec![
            FileDelete::new(alias, ContentHash::of("first")),
            FileDelete::new(&second, ContentHash::of("second")),
        ],
        ..Default::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let mut fault = ScriptedFault::new([Fault::at(Operation::RemoveFile, &second)]);
    assert!(matches!(
        unchecked_write_with_storage(root, &batch, &options, &mut fault),
        Err(WriteError::RolledBack { .. })
    ));
    assert_eq!(read_text(&first), "first");
    assert_eq!(read_text(&second), "second");
    assert!(list_unfinished_runs(root).unwrap().is_empty());
}

#[test]
fn rollback_flush_failure_keeps_journal_even_after_source_restored() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("A.java");
    let b = root.path().join("B.kt");
    write_file(&a, "old-a");
    write_file(&b, "old-b");
    let batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(&a, ContentHash::of("old-a"), "new-a"),
            FileReplacement::new(&b, ContentHash::of("old-b"), "new-b"),
        ],
        ..Default::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let mut storage = ScriptedFault::new([
        Fault::at(Operation::Rename, &b),
        Fault::at(Operation::FlushDirectory, root.path()),
    ]);
    let Err(WriteError::RestoreIncomplete { run_id, .. }) =
        unchecked_write_with_storage(root.path(), &batch, &options, &mut storage)
    else {
        panic!("expected unfinished recovery");
    };
    assert_eq!(read_text(&a), "old-a");
    assert_eq!(read_text(&b), "old-b");
    assert_eq!(
        list_unfinished_runs(root.path()).unwrap(),
        std::slice::from_ref(&run_id)
    );
    assert!(restore(root.path(), &run_id).unwrap().skipped.is_empty());
    assert!(list_unfinished_runs(root.path()).unwrap().is_empty());
}

#[test]
fn rollback_cleanup_failure_preserves_journal_after_sources_are_restored() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("A.java");
    let second = root.path().join("B.kt");
    write_file(&first, "old-a");
    write_file(&second, "old-b");
    let batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(&first, ContentHash::of("old-a"), "new-a"),
            FileReplacement::new(&second, ContentHash::of("old-b"), "new-b"),
        ],
        ..Default::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let mut storage = ScriptedFault::new([
        Fault::at(Operation::Rename, &second),
        Fault::under(
            Operation::RemoveDirectoryTree,
            root.path().join(".vlie/transactions"),
        ),
    ]);
    let Err(WriteError::RestoreIncomplete { run_id, path, .. }) =
        unchecked_write_with_storage(root.path(), &batch, &options, &mut storage)
    else {
        panic!("expected retained journal");
    };
    assert_eq!(path, root.path().join(".vlie/transactions").join(&run_id));
    assert_eq!(read_text(&first), "old-a");
    assert_eq!(read_text(&second), "old-b");
    assert_eq!(
        list_unfinished_runs(root.path()).unwrap(),
        std::slice::from_ref(&run_id)
    );
    assert!(restore(root.path(), &run_id).unwrap().skipped.is_empty());
    assert!(list_unfinished_runs(root.path()).unwrap().is_empty());
}

/// The same cleanup operation is used for a failed journal preparation and
/// committed or rolled-back transactions. Source files are still untouched.
#[test]
fn manifest_rename_failure_uses_storage_to_remove_the_journal() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let path = root.join("A.java");
    let transactions = root.join(".vlie/transactions");
    write_file(&path, "old");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&path, ContentHash::of("old"), "new")],
        ..Default::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let mut storage = ScriptedFault::new([Fault::under(Operation::Rename, &transactions)]);
    assert!(matches!(
        unchecked_write_with_storage(root, &batch, &options, &mut storage),
        Err(WriteError::Io { .. })
    ));
    assert_eq!(read_text(&path), "old");
    assert!(list_unfinished_runs(root).unwrap().is_empty());

    let mut storage = ScriptedFault::new([
        Fault::under(Operation::Rename, &transactions),
        Fault::under(Operation::RemoveDirectoryTree, &transactions),
    ]);
    let Err(WriteError::RestoreIncomplete {
        run_id,
        path: retained,
        ..
    }) = unchecked_write_with_storage(root, &batch, &options, &mut storage)
    else {
        panic!("expected retained journal");
    };
    assert_eq!(retained, transactions.join(&run_id));
    assert_eq!(read_text(&path), "old");
    assert!(retained.join("files").is_dir());
    discard(root, &run_id).unwrap();
}

/// A partially constructed run belongs to the writer that exclusively
/// created its directory. An existing run is never overwritten or removed.
#[test]
fn partial_run_initialization_cleans_only_the_new_run() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let transactions = root.join(".vlie/transactions");
    let existing = init_run_dir(root, "existing-run").unwrap();
    write_file(&existing.join("files/sentinel"), "keep");
    assert_eq!(
        init_run_dir(root, "existing-run").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(read_text(&existing.join("files/sentinel")), "keep");
    discard(root, "existing-run").unwrap();

    let source = root.join("A.java");
    write_file(&source, "old");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&source, ContentHash::of("old"), "new")],
        ..Default::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let mut storage = ScriptedFault::new([
        Fault::under(Operation::CreateDirectory, &transactions).after_matches(1)
    ]);
    assert!(matches!(
        unchecked_write_with_storage(root, &batch, &options, &mut storage),
        Err(WriteError::Io { .. })
    ));
    assert_eq!(read_text(&source), "old");
    assert!(list_unfinished_runs(root).unwrap().is_empty());

    let mut storage = ScriptedFault::new([
        Fault::under(Operation::CreateDirectory, &transactions).after_matches(1),
        Fault::under(Operation::RemoveDirectoryTree, &transactions),
    ]);
    let Err(WriteError::RestoreIncomplete { run_id, path, .. }) =
        unchecked_write_with_storage(root, &batch, &options, &mut storage)
    else {
        panic!("expected unfinished run");
    };
    assert_eq!(path, transactions.join(&run_id));
    assert!(!path.join("files").exists());
    assert_eq!(read_text(&source), "old");
    assert_eq!(
        list_unfinished_runs(root).unwrap(),
        std::slice::from_ref(&run_id)
    );
    discard(root, &run_id).unwrap();
}

/// Recovery and discard use the same journal deletion operation, retaining
/// an unresolved journal when removal fails and permitting a later retry.
#[test]
fn restore_and_discard_cleanup_failures_keep_the_journal() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let transactions = root.join(".vlie/transactions");
    let source = root.join("A.java");
    write_file(&source, "old");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&source, ContentHash::of("old"), "new")],
        ..Default::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    for restoring in [true, false] {
        let committed = commit_batch(root, &batch, &options, |_| Ok(Vec::new())).unwrap();
        let Err(WriteError::CleanupFailed { run_id, .. }) =
            committed.interrupt_cleanup(io::Error::other("interrupt"))
        else {
            panic!("expected retained journal");
        };
        let journal = transactions.join(&run_id);
        let mut storage = ScriptedFault::new([Fault::at(Operation::RemoveDirectoryTree, &journal)]);
        let result = if restoring {
            restore_with_storage(root, &run_id, &mut storage).map(drop)
        } else {
            discard_with_storage(root, &run_id, &mut storage)
        };
        assert!(matches!(result, Err(WriteError::Io { path, .. }) if path == journal));
        assert_eq!(read_text(&source), if restoring { "old" } else { "new" });
        assert!(journal.exists());
        if restoring {
            assert!(restore(root, &run_id).unwrap().skipped.is_empty());
        } else {
            discard(root, &run_id).unwrap();
        }
        assert!(list_unfinished_runs(root).unwrap().is_empty());
    }
}

/// A committed transaction holds the workspace lock through cleanup. A
/// deliberately interrupted cleanup leaves the run and committed text.
#[test]
fn committed_boundary_retains_lock_until_finished_or_interrupted() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let source = root.join("A.java");
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    assert!(
        commit_batch(root, &WriteBatch::default(), &options, |_| Ok(Vec::new()))
            .unwrap()
            .interrupt_cleanup(io::Error::other("empty"))
            .is_ok()
    );
    assert!(!root.join(".vlie").exists());
    for interrupted in [false, true] {
        write_file(&source, "old");
        let batch = WriteBatch {
            replacements: vec![FileReplacement::new(&source, ContentHash::of("old"), "new")],
            ..Default::default()
        };
        let committed = commit_batch(root, &batch, &options, |_| Ok(Vec::new())).unwrap();
        let lock = fs::OpenOptions::new()
            .write(true)
            .open(root.join(".vlie/transactions/.lock"))
            .unwrap();
        assert!(matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)));
        assert_eq!(read_text(&source), "new");
        assert_eq!(list_unfinished_runs(root).unwrap().len(), 1);
        if interrupted {
            let Err(WriteError::CleanupFailed { run_id, .. }) =
                committed.interrupt_cleanup(io::Error::other("interrupt"))
            else {
                panic!("expected retained journal");
            };
            assert_eq!(
                list_unfinished_runs(root).unwrap(),
                std::slice::from_ref(&run_id)
            );
            lock.try_lock().unwrap();
            drop(lock);
            restore(root, &run_id).unwrap();
        } else {
            assert_eq!(committed.finish().unwrap().replaced, 1);
            lock.try_lock().unwrap();
            drop(lock);
        }
        assert!(list_unfinished_runs(root).unwrap().is_empty());
    }
}

/// A failed initialization write cannot leave a partial .gitignore that
/// a later writer mistakes for a completed metadata file.
#[test]
fn gitignore_write_failure_cleans_its_owned_file_before_unlocking() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let gitignore = root.join(".vlie/transactions/.gitignore");
    let source = root.join("A.java");
    write_file(&source, "old");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&source, ContentHash::of("old"), "new")],
        ..Default::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let mut storage = ScriptedFault::new([Fault::at(Operation::WriteFile, &gitignore)]);
    assert!(matches!(
        unchecked_write_with_storage(root, &batch, &options, &mut storage),
        Err(WriteError::Io { .. })
    ));
    assert!(!gitignore.exists());
    assert_eq!(read_text(&source), "old");
    assert!(list_unfinished_runs(root).unwrap().is_empty());
    assert_eq!(unchecked_write(root, &batch, &options).unwrap().replaced, 1);
    assert_eq!(fs::read_to_string(&gitignore).unwrap(), "*\n");
}
