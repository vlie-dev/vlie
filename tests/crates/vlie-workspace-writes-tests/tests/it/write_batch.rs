// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_core::ContentHash;
use vlie_workspace_writes::write::{
    FileCreate, FileDelete, FileMove, FileReplacement, WriteBatch, WriteOptions, WriteOutcome,
    preflight_batch, write_batch,
};

#[test]
fn batch_touches_both_move_endpoints_and_each_other_operation() {
    let hash = ContentHash::of("old");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new("A.java", hash, "new")],
        creates: vec![FileCreate::new("B.kt", "new")],
        deletes: vec![FileDelete::new("C.java", hash)],
        moves: vec![FileMove::new("D.kt", "E.kt", hash)],
    };
    assert_eq!(
        batch.touched_paths().collect::<Vec<_>>(),
        ["A.java", "B.kt", "C.java", "D.kt", "E.kt"].map(Path::new),
    );
    assert!(!batch.is_empty());
}

#[test]
fn each_operation_independently_makes_a_batch_nonempty() {
    let hash = ContentHash::of("old");
    let batches = [
        WriteBatch {
            replacements: vec![FileReplacement::new("a", hash, "new")],
            ..Default::default()
        },
        WriteBatch {
            creates: vec![FileCreate::new("a", "new")],
            ..Default::default()
        },
        WriteBatch {
            deletes: vec![FileDelete::new("a", hash)],
            ..Default::default()
        },
        WriteBatch {
            moves: vec![FileMove::new("a", "b", hash)],
            ..Default::default()
        },
    ];
    assert!(WriteBatch::default().is_empty());
    for batch in batches {
        assert!(!batch.is_empty());
    }
}

#[test]
fn empty_batch_needs_neither_filesystem_nor_editor_query() {
    let batch = WriteBatch::default();
    let options = WriteOptions::default();
    let root = Path::new("");
    assert!(preflight_batch(root, &batch, &options).is_ok());
    assert_eq!(
        write_batch(root, &batch, &options, |_| panic!(
            "empty batch queried editor"
        ))
        .unwrap(),
        WriteOutcome::default()
    );
}

#[test]
fn preflight_accepts_all_operation_kinds_without_mutating_sources() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let a = root.join("A.java");
    let b = root.join("B.kt");
    let c = root.join("C.java");
    let d = root.join("D.kt");
    let e = root.join("E.kt");
    for path in [&a, &c, &d] {
        std::fs::write(path, "old").unwrap();
    }
    let hash = ContentHash::of("old");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&a, hash, "new")],
        creates: vec![FileCreate::new(&b, "new")],
        deletes: vec![FileDelete::new(&c, hash)],
        moves: vec![FileMove::new(&d, &e, hash)],
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    preflight_batch(root, &batch, &options).unwrap();
    for path in [&a, &c, &d] {
        assert_eq!(std::fs::read_to_string(path).unwrap(), "old");
    }
    assert!(!b.exists());
    assert!(!e.exists());
    assert!(
        vlie_workspace_writes::write::list_unfinished_runs(root)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn preflight_refuses_hash_mismatch_and_existing_target_without_mutation() {
    use vlie_workspace_writes::write::WriteError;
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("A.java");
    std::fs::write(&a, "old").unwrap();
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    let replacement = WriteBatch {
        replacements: vec![FileReplacement::new(&a, ContentHash::of("stale"), "new")],
        ..Default::default()
    };
    assert!(
        matches!(preflight_batch(root.path(), &replacement, &options), Err(WriteError::HashMismatch { path, .. }) if path == a)
    );
    let create = WriteBatch {
        creates: vec![FileCreate::new(&a, "new")],
        ..Default::default()
    };
    assert!(
        matches!(preflight_batch(root.path(), &create, &options), Err(WriteError::TargetExists { path }) if path == a)
    );
    assert_eq!(std::fs::read_to_string(a).unwrap(), "old");
}

#[test]
fn native_and_scripted_storage_satisfy_the_same_write_contract() {
    use vlie_test_mocks::writes::ScriptedFault;
    use vlie_workspace_writes::write::{
        NativeTransactionStorage, TransactionStorage, write_batch_with_storage,
    };

    fn contract(mut storage: impl TransactionStorage) {
        let root = tempfile::tempdir().unwrap();
        let from = root.path().join("A.java");
        let to = root.path().join("B.java");
        std::fs::write(&from, "old").unwrap();
        let batch = WriteBatch {
            replacements: vec![FileReplacement::new(&from, ContentHash::of("old"), "new")],
            moves: vec![FileMove::new(&from, &to, ContentHash::of("old"))],
            ..Default::default()
        };
        let options = WriteOptions {
            allow_dirty: true,
            ..Default::default()
        };
        let outcome = write_batch_with_storage(
            root.path(),
            &batch,
            &options,
            |_| Ok(Vec::new()),
            &mut storage,
        )
        .unwrap();
        assert_eq!(
            outcome,
            WriteOutcome {
                replaced: 1,
                moved: 1,
                ..Default::default()
            }
        );
        assert!(!from.exists());
        assert_eq!(std::fs::read_to_string(to).unwrap(), "new");
        assert!(
            vlie_workspace_writes::write::list_unfinished_runs(root.path())
                .unwrap()
                .is_empty()
        );
    }
    contract(NativeTransactionStorage);
    contract(ScriptedFault::none());
}

#[test]
fn preflight_refuses_unfinished_runs_before_inspecting_sources() {
    use vlie_workspace_writes::write::{WriteError, init_run_dir};
    let root = tempfile::tempdir().unwrap();
    init_run_dir(root.path(), "earlier").unwrap();
    init_run_dir(root.path(), "later").unwrap();
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            root.path().join("missing.java"),
            ContentHash::of("old"),
            "new",
        )],
        ..Default::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..Default::default()
    };
    assert!(
        matches!(preflight_batch(root.path(), &batch, &options), Err(WriteError::UnfinishedRun { runs }) if runs == ["earlier", "later"])
    );
}

#[test]
fn refusal_messages_list_every_path_and_editor_session() {
    use vlie_workspace_writes::write::{UnsavedBuffer, WriteError};
    let dirty = WriteError::DirtyFiles {
        paths: vec!["A.java".into(), "B.kt".into()],
    };
    assert_eq!(
        dirty.to_string(),
        "refusing to write dirty file(s) (A.java, B.kt); commit or pass allow_dirty"
    );
    let unsaved = WriteError::UnsavedBuffers {
        buffers: vec![
            UnsavedBuffer {
                path: "A.java".into(),
                session: "one".into(),
            },
            UnsavedBuffer {
                path: "B.kt".into(),
                session: "two".into(),
            },
        ],
    };
    assert_eq!(
        unsaved.to_string(),
        "refusing to write over unsaved editor changes: A.java is modified in one; B.kt is modified in two; save or close the file in the editor"
    );
}

#[test]
fn windows_alias_run_ids_are_refused_before_journal_creation() {
    use std::io;
    use vlie_workspace_writes::write::{WriteError, discard, init_run_dir, restore};

    for id in [
        ".lock.",
        ".gitignore ",
        ".LOCK. ",
        "run.",
        "run ",
        "run:stream",
    ] {
        let root = tempfile::tempdir().unwrap();
        let journal = root.path().join(".vlie");
        assert_eq!(
            init_run_dir(root.path(), id).unwrap_err().kind(),
            io::ErrorKind::InvalidInput,
            "{id:?}"
        );
        assert!(!journal.exists(), "init {id:?}");
        let restored = restore(root.path(), id);
        assert!(
            matches!(restored, Err(WriteError::Io { source, .. }) if source.kind() == io::ErrorKind::InvalidInput),
            "restore {id:?}"
        );
        assert!(!journal.exists(), "restore {id:?}");
        let discarded = discard(root.path(), id);
        assert!(
            matches!(discarded, Err(WriteError::Io { source, .. }) if source.kind() == io::ErrorKind::InvalidInput),
            "discard {id:?}"
        );
        assert!(!journal.exists(), "discard {id:?}");
    }

    let root = tempfile::tempdir().unwrap();
    for id in [".lock.backup", ".gitignore-copy", "run with space", "run.1"] {
        let run = init_run_dir(root.path(), id).unwrap();
        assert!(run.join("files").is_dir());
        discard(root.path(), id).unwrap();
        assert!(!run.exists());
    }
}
