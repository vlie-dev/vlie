// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for `vlie_workspace_writes::write` (`REQ-0648`, `REQ-0649`,
//! `REQ-0656`, `REQ-0677`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_core::ContentHash;
use vlie_project_model::trust_workspace_in;
use vlie_vfs::{ExclusionSet, SourceEncoding};
use vlie_workspace_writes::write::{
    FileCreate, FileDelete, FileMove, FileReplacement, GitDirtyStatus, TRANSACTIONS_DIR,
    UnsavedBuffer, WriteBatch, WriteError, WriteOptions, WriteOutcome, discard,
    git_dirty_files_with_trust_dir, list_unfinished_runs, restore,
};

/// [`vlie_workspace_writes::write::write_batch`] with no editor holding any file.
fn write_batch(
    root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
) -> Result<WriteOutcome, WriteError> {
    vlie_workspace_writes::write::write_batch(root, batch, options, |_| Ok(Vec::new()))
}

fn write_file(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent directories");
    }
    fs::write(path, text).expect("write test file");
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Vlie Test",
            "-c",
            "user.email=test@vlie.dev",
        ])
        .args(args)
        .output()
        .expect("git must be installed for dirty-check tests");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_trusted_repo() -> (tempfile::TempDir, tempfile::TempDir) {
    let repo = tempfile::tempdir().expect("create repo tempdir");
    let config = tempfile::tempdir().expect("create config tempdir");
    git(repo.path(), &["init"]);
    trust_workspace_in(repo.path(), Some(config.path())).expect("trust workspace");
    (repo, config)
}

#[test]
fn applies_replace_create_move_and_delete_and_cleans_up_run() {
    let (repo, config) = init_trusted_repo();
    let root = repo.path();
    let a = root.join("src/A.java");
    let old_name = root.join("src/Old.kt");
    let doomed = root.join("src/Doomed.java");
    write_file(&a, "class A {}\n");
    write_file(&old_name, "class Old\n");
    write_file(&doomed, "class Doomed {}\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial"]);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&a, fs::Permissions::from_mode(0o755)).unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "chmod"]);
    }

    let created = root.join("src/newpkg/Created.java");
    let moved_to = root.join("src/moved/New.kt");

    let batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(&a, ContentHash::of("class A {}\n"), "class A { int x; }\n"),
            FileReplacement::new(&old_name, ContentHash::of("class Old\n"), "class New\n"),
        ],
        creates: vec![FileCreate::new(&created, "class Created {}\n")],
        moves: vec![FileMove::new(
            &old_name,
            &moved_to,
            ContentHash::of("class Old\n"),
        )],
        deletes: vec![FileDelete::new(
            &doomed,
            ContentHash::of("class Doomed {}\n"),
        )],
    };

    let opts = WriteOptions {
        allow_dirty: false,
        trust_config_dir: Some(config.path().to_path_buf()),
    };
    let outcome = write_batch(root, &batch, &opts).unwrap();
    assert_eq!(outcome.replaced, 2);
    assert_eq!(outcome.created, 1);
    assert_eq!(outcome.moved, 1);
    assert_eq!(outcome.deleted, 1);

    assert_eq!(fs::read_to_string(&a).unwrap(), "class A { int x; }\n");
    assert_eq!(fs::read_to_string(&created).unwrap(), "class Created {}\n");
    assert!(!old_name.exists());
    assert_eq!(fs::read_to_string(&moved_to).unwrap(), "class New\n");
    assert!(!doomed.exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&a).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }

    // `.vlie/transactions/.gitignore` holds `*` and VFS excludes `.vlie/`.
    let gitignore = root.join(TRANSACTIONS_DIR).join(".gitignore");
    assert_eq!(fs::read_to_string(&gitignore).unwrap(), "*\n");
    assert!(list_unfinished_runs(root).unwrap().is_empty());
    assert!(ExclusionSet::new().is_excluded(&root.join(".vlie/transactions/run-1/files/0.bak")));
}

/// REQ-0649: a file whose content on disk does not match `expected_hash`
/// refuses the entire write for replacements, moves, and deletes alike.
#[test]
fn refuses_hash_mismatch_for_replace_move_and_delete() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    let b = root.join("src/B.java");
    write_file(&a, "class A {}");
    write_file(&b, "class B { int editedOnDisk; }");

    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };

    // 1. Stale replacement.
    let rep_batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(&a, ContentHash::of("class A {}"), "class A { int x; }"),
            FileReplacement::new(&b, ContentHash::of("class B {}"), "class B { int y; }"),
        ],
        ..WriteBatch::default()
    };
    let err = write_batch(root, &rep_batch, &opts).unwrap_err();
    assert!(
        matches!(err, WriteError::HashMismatch { ref path, .. } if path == &b),
        "{err}"
    );
    assert_eq!(fs::read_to_string(&a).unwrap(), "class A {}");

    // 2. Stale move-only source.
    let move_batch = WriteBatch {
        moves: vec![FileMove::new(
            &b,
            root.join("src/MovedB.java"),
            ContentHash::of("class B {}"),
        )],
        ..WriteBatch::default()
    };
    let err = write_batch(root, &move_batch, &opts).unwrap_err();
    assert!(
        matches!(err, WriteError::HashMismatch { ref path, .. } if path == &b),
        "{err}"
    );
    assert!(b.exists());
    assert!(!root.join("src/MovedB.java").exists());

    // 3. Stale delete target.
    let del_batch = WriteBatch {
        deletes: vec![FileDelete::new(&b, ContentHash::of("class B {}"))],
        ..WriteBatch::default()
    };
    let err = write_batch(root, &del_batch, &opts).unwrap_err();
    assert!(
        matches!(err, WriteError::HashMismatch { ref path, .. } if path == &b),
        "{err}"
    );
    assert!(b.exists());
}

/// Non-UTF-8 source encodings (ISO-8859-1, UTF-16LE with BOM) hash against
/// decoded text and preserve their disk encoding and BOM on replacement.
#[test]
fn preserves_non_utf8_source_encodings_on_hash_and_write() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // ISO-8859-1 file containing `é` (0xE9).
    let latin1_path = root.join("src/Latin1.java");
    fs::create_dir_all(latin1_path.parent().unwrap()).unwrap();
    let latin1_orig = b"class Latin1 { /* caf\xe9 */ }";
    fs::write(&latin1_path, latin1_orig).unwrap();

    // UTF-16LE file with BOM containing `é`.
    let utf16_path = root.join("src/Utf16.java");
    let utf16_text = "class Utf16 { /* café */ }";
    let mut utf16_bytes = vec![0xFF, 0xFE];
    utf16_bytes.extend(utf16_text.encode_utf16().flat_map(u16::to_le_bytes));
    fs::write(&utf16_path, &utf16_bytes).unwrap();

    let latin1_enc = SourceEncoding::javac(Some("ISO-8859-1"));
    let utf16_enc = SourceEncoding::javac(Some("UTF-16"));

    let batch = WriteBatch {
        replacements: vec![
            FileReplacement {
                path: latin1_path.clone(),
                expected_hash: ContentHash::of("class Latin1 { /* café */ }"),
                new_text: "class Latin1 { /* résumé */ }".into(),
                encoding: latin1_enc,
            },
            FileReplacement {
                path: utf16_path.clone(),
                expected_hash: ContentHash::of(utf16_text),
                new_text: "class Utf16 { /* résumé */ }".into(),
                encoding: utf16_enc,
            },
        ],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    write_batch(root, &batch, &opts).unwrap();

    assert_eq!(
        fs::read(&latin1_path).unwrap(),
        b"class Latin1 { /* r\xe9sum\xe9 */ }"
    );
    let mut expected_utf16 = vec![0xFF, 0xFE];
    expected_utf16.extend(
        "class Utf16 { /* résumé */ }"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    assert_eq!(fs::read(&utf16_path).unwrap(), expected_utf16);
}

/// Refuses occupied move destinations, existing sibling temp files, and
/// incompatible batch operations before mutating anything.
#[test]
fn refuses_occupied_move_destination_temp_collision_and_incompatible_batch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    let occupied = root.join("src/Occupied.java");
    write_file(&a, "class A {}");
    write_file(&occupied, "class Occupied {}");

    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };

    // Occupied move destination.
    let move_batch = WriteBatch {
        moves: vec![FileMove::new(&a, &occupied, ContentHash::of("class A {}"))],
        ..WriteBatch::default()
    };
    let err = write_batch(root, &move_batch, &opts).unwrap_err();
    assert!(
        matches!(err, WriteError::TargetExists { ref path } if path == &occupied),
        "{err}"
    );
    assert_eq!(fs::read_to_string(&occupied).unwrap(), "class Occupied {}");

    // Existing sibling `.vlie-tmp` collision.
    let colliding_tmp = root.join("src/.A.java.vlie-tmp");
    write_file(&colliding_tmp, "preexisting temp");
    let rep_batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &a,
            ContentHash::of("class A {}"),
            "class A { int x; }",
        )],
        ..WriteBatch::default()
    };
    let err = write_batch(root, &rep_batch, &opts).unwrap_err();
    assert!(
        matches!(err, WriteError::TargetExists { ref path } if path == &colliding_tmp),
        "{err}"
    );
    assert_eq!(
        fs::read_to_string(&colliding_tmp).unwrap(),
        "preexisting temp"
    );
    fs::remove_file(&colliding_tmp).unwrap();

    // Incompatible batch: same file both replaced and deleted.
    let bad_batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &a,
            ContentHash::of("class A {}"),
            "class A { int x; }",
        )],
        deletes: vec![FileDelete::new(&a, ContentHash::of("class A {}"))],
        ..WriteBatch::default()
    };
    let err = write_batch(root, &bad_batch, &opts).unwrap_err();
    assert!(matches!(err, WriteError::InvalidBatch { .. }), "{err}");
    assert_eq!(fs::read_to_string(&a).unwrap(), "class A {}");
}

/// REQ-0656: dirty files in a trusted Git repo are refused unless
/// `allow_dirty` is set, and the git dirty query reports them accurately.
#[test]
fn refuses_dirty_file_in_trusted_repo_and_allows_with_flag() {
    let (repo, config) = init_trusted_repo();
    let root = repo.path();
    let clean = root.join("src/Clean.java");
    let dirty = root.join("src/Dirty.java");
    write_file(&clean, "class Clean {}");
    write_file(&dirty, "class Dirty {}");
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial"]);

    write_file(&dirty, "class Dirty { int uncommitted; }");

    let status = git_dirty_files_with_trust_dir(root, Some(config.path())).unwrap();
    let GitDirtyStatus::TrustedRepo {
        dirty: dirty_set, ..
    } = status
    else {
        panic!("expected TrustedRepo, got {status:?}");
    };
    assert!(dirty_set.contains(&dirty.canonicalize().unwrap()));
    assert!(!dirty_set.contains(&clean.canonicalize().unwrap()));

    let batch = WriteBatch {
        replacements: vec![
            FileReplacement::new(
                &clean,
                ContentHash::of("class Clean {}"),
                "class Clean { int a; }",
            ),
            FileReplacement::new(
                &dirty,
                ContentHash::of("class Dirty { int uncommitted; }"),
                "class Dirty { int b; }",
            ),
        ],
        ..WriteBatch::default()
    };

    let strict = WriteOptions {
        allow_dirty: false,
        trust_config_dir: Some(config.path().to_path_buf()),
    };
    let err = write_batch(root, &batch, &strict).unwrap_err();
    assert!(
        matches!(err, WriteError::DirtyFiles { ref paths } if paths == std::slice::from_ref(&dirty)),
        "{err}"
    );
    assert_eq!(fs::read_to_string(&clean).unwrap(), "class Clean {}");

    let relaxed = WriteOptions {
        allow_dirty: true,
        ..strict
    };
    write_batch(root, &batch, &relaxed).unwrap();
    assert_eq!(
        fs::read_to_string(&clean).unwrap(),
        "class Clean { int a; }"
    );
    assert_eq!(
        fs::read_to_string(&dirty).unwrap(),
        "class Dirty { int b; }"
    );
}

/// REQ-0656: in an untrusted Git repo, `git status` is not invoked and the
/// write is refused unless `allow_dirty` is set.
#[test]
fn refuses_untrusted_git_repo_without_running_git() {
    let repo = tempfile::tempdir().unwrap();
    let empty_config = tempfile::tempdir().unwrap();
    git(repo.path(), &["init"]);
    let a = repo.path().join("src/A.java");
    write_file(&a, "class A {}");
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "-m", "initial"]);

    let status = git_dirty_files_with_trust_dir(repo.path(), Some(empty_config.path())).unwrap();
    assert_eq!(status, GitDirtyStatus::Untrusted);

    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &a,
            ContentHash::of("class A {}"),
            "class A { int x; }",
        )],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: false,
        trust_config_dir: Some(empty_config.path().to_path_buf()),
    };
    let err = write_batch(repo.path(), &batch, &opts).unwrap_err();
    assert!(
        matches!(err, WriteError::UntrustedWorkspace { .. }),
        "{err}"
    );
    assert_eq!(fs::read_to_string(&a).unwrap(), "class A {}");
}

/// REQ-0656: in a workspace not under version control, every file counts as
/// uncommitted and is refused unless `allow_dirty` is set.
#[test]
fn refuses_non_vcs_workspace_unless_allow_dirty() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    write_file(&a, "class A {}");

    assert_eq!(
        git_dirty_files_with_trust_dir(root, None).unwrap(),
        GitDirtyStatus::NotVersionControlled
    );

    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &a,
            ContentHash::of("class A {}"),
            "class A { int x; }",
        )],
        ..WriteBatch::default()
    };
    let err = write_batch(root, &batch, &WriteOptions::default()).unwrap_err();
    assert!(
        matches!(err, WriteError::NotVersionControlled { .. }),
        "{err}"
    );
    assert_eq!(fs::read_to_string(&a).unwrap(), "class A {}");
}

/// REQ-0677: creating a file at a path that already exists refuses the whole
/// write without modifying any other file.
#[test]
fn refuses_existing_create_target_without_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let existing = root.join("src/Existing.java");
    let other = root.join("src/Other.java");
    write_file(&existing, "class Existing {}");
    write_file(&other, "class Other {}");

    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &other,
            ContentHash::of("class Other {}"),
            "class Other { int x; }",
        )],
        creates: vec![FileCreate::new(&existing, "class Overwritten {}")],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let err = write_batch(root, &batch, &opts).unwrap_err();
    assert!(
        matches!(err, WriteError::TargetExists { ref path } if path == &existing),
        "{err}"
    );
    assert_eq!(fs::read_to_string(&existing).unwrap(), "class Existing {}");
    assert_eq!(fs::read_to_string(&other).unwrap(), "class Other {}");
}

/// Symlinks are refused before any write, and the error names the link target.
#[cfg(unix)]
#[test]
fn refuses_symlink_and_names_target() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let real = root.join("src/Real.java");
    let link = root.join("src/Link.java");
    write_file(&real, "class Real {}");
    symlink(&real, &link).unwrap();

    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &link,
            ContentHash::of("class Real {}"),
            "class Changed {}",
        )],
        ..WriteBatch::default()
    };
    let opts = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let err = write_batch(root, &batch, &opts).unwrap_err();
    let msg = err.to_string();
    assert!(
        matches!(err, WriteError::Symlink { ref path, ref target } if path == &link && target == &real),
        "{msg}"
    );
    assert!(msg.contains(&real.display().to_string()), "{msg}");
    assert_eq!(fs::read_to_string(&real).unwrap(), "class Real {}");
}

/// An unfinished run under `.vlie/transactions/` refuses writes and names
/// `restore` and `discard`; `discard` clears it so writes proceed.
#[test]
fn refuses_when_unfinished_run_exists_until_discarded() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("src/A.java");
    write_file(&a, "class A {}");

    let run_id = "stale-run-1";
    fs::create_dir_all(root.join(TRANSACTIONS_DIR).join(run_id)).unwrap();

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
    let err = write_batch(root, &batch, &opts).unwrap_err();
    let msg = err.to_string();
    assert!(matches!(err, WriteError::UnfinishedRun { .. }), "{msg}");
    assert!(msg.contains("restore"), "{msg}");
    assert!(msg.contains("discard"), "{msg}");
    assert_eq!(fs::read_to_string(&a).unwrap(), "class A {}");

    discard(root, run_id).unwrap();
    assert!(list_unfinished_runs(root).unwrap().is_empty());

    write_batch(root, &batch, &opts).unwrap();
    assert_eq!(fs::read_to_string(&a).unwrap(), "class A { int x; }");
}

#[test]
fn restore_and_discard_reject_missing_or_traversal_run_ids() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(matches!(
        restore(root, "does-not-exist"),
        Err(WriteError::RunNotFound { .. })
    ));
    assert!(matches!(
        discard(root, "does-not-exist"),
        Err(WriteError::RunNotFound { .. })
    ));
    assert!(matches!(
        restore(root, "../escape"),
        Err(WriteError::Io { .. })
    ));
    assert!(matches!(
        discard(root, "../escape"),
        Err(WriteError::Io { .. })
    ));
    assert!(!PathBuf::from(root).join("escape").exists());
}

#[test]
fn refuses_a_batch_that_touches_a_file_an_editor_has_unsaved() {
    let dir = tempfile::tempdir().expect("a directory");
    let root = dir.path();
    let edited = root.join("Edited.java");
    let deleted = root.join("Deleted.java");
    let moved = root.join("Moved.java");
    for path in [&edited, &deleted, &moved] {
        write_file(path, "old");
    }
    let hash = ContentHash::of("old");
    let created = root.join("Created.java");
    let destination = root.join("Destination.java");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&edited, hash, "new")],
        creates: vec![FileCreate::new(&created, "created")],
        deletes: vec![FileDelete::new(&deleted, hash)],
        moves: vec![FileMove::new(&moved, &destination, hash)],
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };

    let mut asked = Vec::new();
    let refused = vlie_workspace_writes::write::write_batch(root, &batch, &options, |paths| {
        asked = paths.to_vec();
        Ok(vec![UnsavedBuffer {
            path: destination.clone(),
            session: "the editor".to_owned(),
        }])
    })
    .expect_err("an unsaved buffer refuses the batch");

    let touched = [&edited, &created, &deleted, &moved, &destination].map(Clone::clone);
    assert_eq!(asked, touched);
    let message = refused.to_string();
    assert!(
        message.contains("Destination.java is modified in the editor"),
        "{message}"
    );
    for path in [&edited, &deleted, &moved] {
        assert_eq!(fs::read_to_string(path).expect("kept"), "old");
    }
    assert!(!created.exists() && !destination.exists());
    assert!(list_unfinished_runs(root).expect("runs").is_empty());
}

#[test]
fn refuses_a_batch_when_unsaved_buffers_cannot_be_queried() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("A.java");
    write_file(&path, "old");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&path, ContentHash::of("old"), "new")],
        ..WriteBatch::default()
    };
    let options = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };

    let refused = vlie_workspace_writes::write::write_batch(dir.path(), &batch, &options, |_| {
        Err(std::io::Error::other("no answer"))
    })
    .expect_err("an unanswered query refuses the batch");

    assert!(
        matches!(refused, WriteError::UnsavedQuery { .. }),
        "{refused}"
    );
    assert_eq!(fs::read_to_string(&path).expect("kept"), "old");
}

#[cfg(unix)]
#[test]
fn transaction_refuses_an_outside_source_or_recovery_directory() {
    use std::os::unix::fs::symlink;

    let workspace = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("Outside.java");
    write_file(&file, "class Outside {}");
    let operation = FileReplacement::new(
        &file,
        ContentHash::of("class Outside {}"),
        "class Changed {}",
    );
    let options = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let batch = WriteBatch {
        replacements: vec![operation],
        ..WriteBatch::default()
    };
    assert!(write_batch(workspace.path(), &batch, &options).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "class Outside {}");

    let another = tempfile::tempdir().unwrap();
    symlink(outside.path(), another.path().join(".vlie")).unwrap();
    let inside = another.path().join("Inside.kt");
    write_file(&inside, "class Inside");
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &inside,
            ContentHash::of("class Inside"),
            "class Changed",
        )],
        ..WriteBatch::default()
    };
    assert!(write_batch(another.path(), &batch, &options).is_err());
    assert!(!outside.path().join("transactions").exists());
    assert_eq!(fs::read_to_string(&inside).unwrap(), "class Inside");
}

fn read_text(path: &Path) -> String {
    String::from_utf8(vlie_vfs::read_bytes(path).expect("read test file")).expect("utf-8")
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
        write_batch(root, &replace_and_delete, &opts),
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
        write_batch(root, &dup_replace, &opts),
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
    write_batch(root, &replace_and_move, &opts).unwrap();
    assert!(!a.exists());
    assert_eq!(read_text(&dest), "class B {}");
}
