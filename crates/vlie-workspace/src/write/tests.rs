// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit and fault-injection tests for [`crate::write`].

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

use vlie_common::ContentHash;

use super::apply::stage_backups_and_manifest;
use super::fs_ops::{
    atomic_move_new, atomic_rename, open_create_new, open_exclusive_temp, sibling_temp_path,
    write_and_sync_temp,
};
use super::manifest::{
    Manifest, ManifestEntry, generate_run_id, init_run_dir, read_manifest,
    write_manifest_and_flush_tree,
};
use super::preflight::preflight_checks;
use super::{
    FaultHook, FileCreate, FileDelete, FileMove, FileReplacement, NoFault, WriteBatch, WriteError,
    WriteOptions, WriteOutcome, discard, list_unfinished_runs, restore, write_batch,
    write_batch_with_hook,
};

/// [`write_batch`] with no editor holding any file.
fn unchecked_write(
    root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
) -> Result<WriteOutcome, WriteError> {
    write_batch(root, batch, options, |_| Ok(Vec::new()))
}

/// [`write_batch_with_hook`] with no editor holding any file.
fn unchecked_write_with_hook<H: FaultHook>(
    root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
    hook: &mut H,
) -> Result<WriteOutcome, WriteError> {
    write_batch_with_hook(root, batch, options, |_| Ok(Vec::new()), hook)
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

struct ScriptedFault {
    fail_after_open_temp: Option<usize>,
    fail_rename_at: Option<usize>,
    fail_after_open_create: Option<usize>,
    fail_delete_at: Option<usize>,
    fail_rollback_on: Option<PathBuf>,
    fail_rollback_temp_remove: bool,
    fail_rollback_flush: bool,
    fail_cleanup_run_dir: bool,
}

impl ScriptedFault {
    fn none() -> Self {
        Self {
            fail_after_open_temp: None,
            fail_rename_at: None,
            fail_after_open_create: None,
            fail_delete_at: None,
            fail_rollback_on: None,
            fail_rollback_temp_remove: false,
            fail_rollback_flush: false,
            fail_cleanup_run_dir: false,
        }
    }
}

impl FaultHook for ScriptedFault {
    fn after_open_temp(&mut self, index: usize, _temp_path: &Path) -> io::Result<()> {
        if self.fail_after_open_temp == Some(index) {
            return Err(io::Error::other("injected failure after opening temp file"));
        }
        Ok(())
    }

    fn before_rename(&mut self, index: usize, _target: &Path) -> io::Result<()> {
        if self.fail_rename_at == Some(index) {
            return Err(io::Error::other("injected failure after first rename"));
        }
        Ok(())
    }

    fn after_open_create(&mut self, index: usize, _target: &Path) -> io::Result<()> {
        if self.fail_after_open_create == Some(index) {
            return Err(io::Error::other("injected failure after opening new file"));
        }
        Ok(())
    }

    fn before_delete(&mut self, index: usize, _target: &Path) -> io::Result<()> {
        if self.fail_delete_at == Some(index) {
            return Err(io::Error::other("injected failure before delete"));
        }
        Ok(())
    }

    fn before_rollback_restore(&mut self, target: &Path) -> io::Result<()> {
        if self.fail_rollback_on.as_deref() == Some(target) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected locked file during rollback",
            ));
        }
        Ok(())
    }

    fn before_rollback_temp_remove(&mut self, _temp_path: &Path) -> io::Result<()> {
        if self.fail_rollback_temp_remove {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected temp cleanup failure",
            ));
        }
        Ok(())
    }

    fn before_rollback_flush(&mut self, _dir: &Path) -> io::Result<()> {
        if self.fail_rollback_flush {
            return Err(io::Error::other("injected rollback dir flush failure"));
        }
        Ok(())
    }

    fn before_cleanup_run_dir(&mut self, _run_dir: &Path) -> io::Result<()> {
        if self.fail_cleanup_run_dir {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected run dir cleanup failure",
            ));
        }
        Ok(())
    }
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
    let mut hook = ScriptedFault {
        fail_rename_at: Some(1),
        ..ScriptedFault::none()
    };
    let err = unchecked_write_with_hook(root, &batch, &opts, &mut hook).unwrap_err();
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
    let mut hook = ScriptedFault {
        fail_after_open_temp: Some(0),
        ..ScriptedFault::none()
    };
    let err = unchecked_write_with_hook(root, &batch, &opts, &mut hook).unwrap_err();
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
    let mut hook = ScriptedFault {
        fail_after_open_create: Some(0),
        ..ScriptedFault::none()
    };
    let err = unchecked_write_with_hook(root, &batch, &opts, &mut hook).unwrap_err();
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
    let mut hook = ScriptedFault {
        fail_delete_at: Some(0),
        ..ScriptedFault::none()
    };
    let err = unchecked_write_with_hook(root, &batch, &opts, &mut hook).unwrap_err();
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
    let mut hook = ScriptedFault {
        fail_rename_at: Some(1),
        fail_rollback_on: Some(a.clone()),
        ..ScriptedFault::none()
    };
    let err = unchecked_write_with_hook(root, &batch, &opts, &mut hook).unwrap_err();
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
    let mut hook = ScriptedFault {
        fail_rename_at: Some(1),
        fail_rollback_temp_remove: true,
        ..ScriptedFault::none()
    };
    let err = unchecked_write_with_hook(root, &batch, &opts, &mut hook).unwrap_err();
    let WriteError::RestoreIncomplete { run_id, .. } = err else {
        panic!("expected RestoreIncomplete, got {err:?}");
    };
    assert_eq!(list_unfinished_runs(root).unwrap(), vec![run_id.clone()]);
    restore(root, &run_id).unwrap();
    assert!(list_unfinished_runs(root).unwrap().is_empty());

    // Post-commit run-dir removal failure leaves edits committed and returns CleanupFailed.
    let mut hook2 = ScriptedFault {
        fail_cleanup_run_dir: true,
        ..ScriptedFault::none()
    };
    let err2 = unchecked_write_with_hook(root, &batch, &opts, &mut hook2).unwrap_err();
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

    let prepared = preflight_checks(
        root,
        &batch,
        &WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    let run_id = generate_run_id();
    let rdir = init_run_dir(root, &run_id).unwrap();
    let _manifest =
        stage_backups_and_manifest(root, &rdir, &run_id, &batch, &prepared, &mut NoFault).unwrap();
    for ((rep, tmp), bytes) in batch
        .replacements
        .iter()
        .zip(prepared.temp_paths.iter())
        .zip(prepared.replacement_bytes.iter())
    {
        let perms = fs::metadata(&rep.path).unwrap().permissions();
        let mut f = open_exclusive_temp(tmp).unwrap();
        write_and_sync_temp(&mut f, bytes, &perms).unwrap();
    }
    atomic_rename(&prepared.temp_paths[0], &a).unwrap();
    atomic_rename(&prepared.temp_paths[1], &b).unwrap();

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
    assert!(!prepared.temp_paths[2].exists());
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

    let prepared = preflight_checks(
        root,
        &batch,
        &WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    let run_id = generate_run_id();
    let rdir = init_run_dir(root, &run_id).unwrap();
    let _manifest =
        stage_backups_and_manifest(root, &rdir, &run_id, &batch, &prepared, &mut NoFault).unwrap();

    // Simulate interruption + external conflicts:
    // 1. Replacement file disappeared.
    fs::remove_file(&missing_rep).unwrap();
    // 2. Move completed, then user recreated `move_from`.
    atomic_rename(&move_from, &move_to).unwrap();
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
    impl FaultHook for TraceHook {
        fn on_backup_synced(&mut self, path: &Path) {
            self.events.push(("backup_sync".into(), path.to_path_buf()));
        }
        fn on_dir_flush(&mut self, dir: &Path) {
            self.events.push(("dir_flush".into(), dir.to_path_buf()));
        }
        fn on_mutation_start(&mut self, path: &Path) {
            self.events.push(("mutation".into(), path.to_path_buf()));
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
    unchecked_write_with_hook(root, &batch, &opts, &mut trace).unwrap();

    let first_mutation = trace
        .events
        .iter()
        .position(|(kind, _)| kind == "mutation")
        .expect("expected mutation events");
    let pre_mutation = &trace.events[..first_mutation];
    assert!(
        pre_mutation.iter().any(|(k, _)| k == "backup_sync"),
        "backup must be synced before mutation: {:?}",
        trace.events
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
        entered: Option<mpsc::Sender<()>>,
        release: Option<mpsc::Receiver<()>>,
    }
    impl FaultHook for PauseInWrite {
        fn before_rename(&mut self, index: usize, _target: &Path) -> io::Result<()> {
            if index == 0 {
                if let Some(tx) = self.entered.take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release.take() {
                    let _ = rx.recv();
                }
            }
            Ok(())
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
            entered: Some(entered_tx),
            release: Some(release_rx),
        };
        unchecked_write_with_hook(&root1, &batch, &opts, &mut hook)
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
    write_manifest_and_flush_tree(dir.path(), &run, &manifest, &mut NoFault).unwrap();
    assert_eq!(read_manifest(&run).unwrap(), manifest);

    let ordinary = run.join("ordinary");
    drop(open_create_new(&ordinary).unwrap());
    let permissions = |path: &Path| fs::metadata(path).unwrap().permissions();
    assert_eq!(
        permissions(&run.join("manifest.json")),
        permissions(&ordinary)
    );
}

#[test]
fn rejects_non_canonical_duplicate_paths_across_batch_operations() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    let a_dot = root.join("src/./A.java");
    let dest = root.join("src/B.java");
    write_file(&a, "class A {}");
    let hash = ContentHash::of("class A {}");
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };

    let replace_and_delete = WriteBatch {
        replacements: vec![FileReplacement::new(&a, hash, "class A { int x; }")],
        deletes: vec![FileDelete::new(&a_dot, hash)],
        ..WriteBatch::default()
    };
    assert!(matches!(
        unchecked_write(root, &replace_and_delete, &opts),
        Err(WriteError::InvalidBatch { .. })
    ));

    let dup_replace = WriteBatch {
        replacements: vec![
            FileReplacement::new(&a, hash, "class A { int x; }"),
            FileReplacement::new(&a_dot, hash, "class A { int y; }"),
        ],
        ..WriteBatch::default()
    };
    assert!(matches!(
        unchecked_write(root, &dup_replace, &opts),
        Err(WriteError::InvalidBatch { .. })
    ));
    assert_eq!(read_text(&a), "class A {}");

    // Replace + move with differently spelled paths for the same file succeeds
    // and shares one canonical backup snapshot.
    let replace_and_move = WriteBatch {
        replacements: vec![FileReplacement::new(&a, hash, "class B {}")],
        moves: vec![FileMove::new(&a_dot, &dest, hash)],
        ..WriteBatch::default()
    };
    unchecked_write(root, &replace_and_move, &opts).unwrap();
    assert!(!a.exists());
    assert_eq!(read_text(&dest), "class B {}");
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
    write_manifest_and_flush_tree(&root, &rdir_escape, &manifest_escape, &mut NoFault).unwrap();
    assert!(matches!(
        restore(&root, &run_escape),
        Err(WriteError::Io { .. })
    ));
    assert_eq!(read_text(&outside), "class Outside {}");
    discard(&root, &run_escape).unwrap();

    // Tampered manifest with traversal in backup name.
    let run_bak = generate_run_id();
    let rdir_bak = init_run_dir(&root, &run_bak).unwrap();
    let manifest_bak = Manifest {
        run_id: run_bak.clone(),
        entries: vec![ManifestEntry::Replace {
            path: inside.clone(),
            original_hash: ContentHash::of("class A {}"),
            written_hash: ContentHash::of("class A { int x; }"),
            backup: "../outside.java".to_string(),
            temp_path: sibling_temp_path(&inside).unwrap(),
            encoding: "utf-8".to_string(),
        }],
    };
    write_manifest_and_flush_tree(&root, &rdir_bak, &manifest_bak, &mut NoFault).unwrap();
    assert!(matches!(
        restore(&root, &run_bak),
        Err(WriteError::Io { .. })
    ));
    discard(&root, &run_bak).unwrap();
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
    write_manifest_and_flush_tree(root, &rdir, &manifest, &mut NoFault).unwrap();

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
    let prepared = preflight_checks(
        root,
        &batch,
        &WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        },
    )
    .unwrap();
    let run2 = generate_run_id();
    let rdir2 = init_run_dir(root, &run2).unwrap();
    let _m =
        stage_backups_and_manifest(root, &rdir2, &run2, &batch, &prepared, &mut NoFault).unwrap();
    // Simulate crash right after Replace finished and before Move executed.
    write_file(&from, "class Replaced {}");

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

    let err = atomic_move_new(&src, &dst).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(read_text(&src), "class Src {}");
    assert_eq!(read_text(&dst), "class Dst {}");
}
