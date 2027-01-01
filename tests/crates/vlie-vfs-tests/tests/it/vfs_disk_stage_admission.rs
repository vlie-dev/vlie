// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::{FxHashMap, FxHashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vlie_vfs::{
    ChangeKind, FileDurability, FileId, FileLanguage, RawFileEvent, Vfs,
    validate::{DiskStage, Staged, Walk},
};

fn java(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    Vfs::canonical_path(&path)
}

fn event(path: &Path, kind: ChangeKind) -> RawFileEvent {
    RawFileEvent {
        path: path.to_path_buf(),
        kind,
    }
}

#[test]
fn staging_reads_only_admitted_or_held_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let normal = java(root, "Normal.java", "class Normal {}");
    let hidden = java(root, ".git/Hidden.kt", "class Hidden");
    let excluded = java(root, ".git/Held.java", "class Held {}");
    let unrelated = java(root, "notes.txt", "not source");
    let held = java(root, "held.txt", "previous");
    let directory = root.join("directory");
    std::fs::create_dir(&directory).unwrap();
    let mut vfs = Vfs::new();
    let held_id = vfs.intern_file(&held, FileLanguage::Unknown);
    let excluded_id = vfs.intern_file(&excluded, FileLanguage::Java);
    vfs.load_file(held_id).unwrap();
    vfs.load_file(excluded_id).unwrap();
    std::fs::write(&held, "staged").unwrap();
    std::fs::write(&excluded, "class Staged {}").unwrap();
    let events: Vec<_> = [&normal, &hidden, &excluded, &unrelated, &held, &directory]
        .into_iter()
        .map(|path| event(path, ChangeKind::Modified))
        .collect();
    let stage = vfs.prepare_disk_stage(&events).read();
    assert_eq!(stage.reads().len(), 3);
    for path in [&normal, &excluded, &held] {
        assert!(
            stage.reads().contains_key(path),
            "missing staged read for {path:?}"
        );
    }
    for path in [&hidden, &unrelated] {
        assert!(
            !stage.reads().contains_key(path),
            "unadmitted read for {path:?}"
        );
    }
    std::fs::write(&held, "later").unwrap();
    let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
    assert!(validation.unread.is_empty());
    assert_eq!(validation.changes.len(), 3);
    assert_eq!(vfs.content(held_id).as_ref(), "staged");
    assert_eq!(vfs.content(excluded_id).as_ref(), "class Staged {}");
    assert!(vfs.lookup(&hidden).is_none());
    assert!(vfs.lookup(&unrelated).is_none());
}

#[test]
fn rescan_applies_captured_file_admission_without_rechecking_path_type() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut vfs = Vfs::new();

    // A file named like a built-in excluded directory (`target`) is
    // admitted as a file; once replaced by a directory, `admits_path`
    // queries the filesystem and excludes it, whereas `admits_file_path`
    // retains the captured file classification without rechecking type.
    let target_name = root.join("target");
    std::fs::write(&target_name, "not a directory").unwrap();
    assert!(vfs.disk_reader().admits_file_path(&target_name));
    std::fs::remove_file(&target_name).unwrap();
    std::fs::create_dir(&target_name).unwrap();
    assert!(vfs.disk_reader().admits_file_path(&target_name));
    assert!(!vfs.disk_reader().admits_path(&target_name));

    let path = java(root, "Gone.java", "class Gone {}");
    let file = loaded(&mut vfs, &path);
    assert!(vfs.disk_reader().admits_file_path(&path));
    std::fs::remove_file(&path).unwrap();
    let stage = vfs
        .prepare_disk_stage(&[event(root, ChangeKind::Created)])
        .read();
    // A later type change cannot determine which absent file paths this
    // earlier source-only walk had admitted.
    std::fs::create_dir(&path).unwrap();
    let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
    assert!(validation.unread.is_empty());
    assert_eq!(validation.changes.len(), 1);
    assert_eq!(validation.changes[0].file, file);
    assert_eq!(validation.changes[0].kind, ChangeKind::Deleted);
}

#[test]
fn staging_leaves_unadmitted_paths_interned_after_planning() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = [
        java(tmp.path(), ".git/Hidden.kt", "class Hidden"),
        java(tmp.path(), "notes.txt", "old"),
    ];
    let mut vfs = Vfs::new();
    let events: Vec<_> = paths
        .iter()
        .map(|path| event(path, ChangeKind::Modified))
        .collect();
    let plan = vfs.prepare_disk_stage(&events);
    let stage = plan.read();
    assert!(stage.reads().is_empty());
    let files: Vec<_> = paths
        .iter()
        .map(|path| {
            let file = vfs.intern_file(path, FileLanguage::from_path(path));
            std::fs::write(path, "new").unwrap();
            vfs.load_file(file).unwrap();
            file
        })
        .collect();
    let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
    assert!(validation.unread.is_empty());
    assert!(validation.changes.is_empty());
    for file in files {
        assert_eq!(vfs.content(file).as_ref(), "new", "late file {file:?}");
    }
}

fn loaded(vfs: &mut Vfs, path: &Path) -> FileId {
    let file = vfs.intern_file(path, FileLanguage::Java);
    vfs.load_file(file).unwrap();
    file
}

#[test]
fn an_incomplete_directory_stage_reports_unread_paths_without_deleting_members() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let file = java(&root, "unread/A.java", "class A {}");
    let unread = root.join("unread");
    let mut vfs = Vfs::new();
    let id = loaded(&mut vfs, &file);
    let stage = DiskStage::from_observations(
        vfs.disk_reader(),
        vec![Staged::Rescan {
            dir: root,
            walk: Arc::new(Walk {
                files: Vec::new(),
                complete: false,
                unread: vec![unread.clone()],
            }),
        }],
        FxHashMap::default(),
        FxHashSet::default(),
    );
    let result = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
    assert_eq!(result.unread, [unread]);
    assert!(result.changes.is_empty());
    assert!(!vfs.is_deleted(id));
}

/// A `Created` event targeting a pruned excluded directory (`.git`,
/// `target/classes`, `node_modules`) returns immediately without walking
/// top-level entries or reporting unread errors.
#[test]
fn created_pruned_excluded_directory_is_not_walked_or_reported_unread() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let git_file = java(&root, ".git/Hidden.java", "class Hidden {}");
    let classes_file = java(&root, "target/classes/Out.java", "class Out {}");
    let git_dir = root.join(".git");
    let classes_dir = root.join("target/classes");

    #[cfg(unix)]
    let restore_perms = {
        use std::os::unix::fs::PermissionsExt;
        let locked = git_dir.join("locked");
        std::fs::create_dir(&locked).unwrap();
        let orig = locked.metadata().unwrap().permissions();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        (locked, orig)
    };

    let mut vfs = Vfs::new();
    let events = [
        event(&git_dir, ChangeKind::Created),
        event(&classes_dir, ChangeKind::Created),
    ];
    let stage = vfs.prepare_disk_stage(&events).read();
    assert!(stage.reads().is_empty());
    let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);

    #[cfg(unix)]
    {
        std::fs::set_permissions(&restore_perms.0, restore_perms.1).unwrap();
    }

    assert!(validation.changes.is_empty());
    assert!(validation.unread.is_empty());
    assert!(vfs.lookup(&git_file).is_none());
    assert!(vfs.lookup(&classes_file).is_none());
}

/// Duplicate `Created` events for the same directory in one batch share
/// one walk and report each unread path at most once.
#[test]
fn duplicate_created_dir_events_deduplicate_unread() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let file = java(&root, "unread/A.java", "class A {}");
    let unread = root.join("unread");
    let mut vfs = Vfs::new();
    let _id = loaded(&mut vfs, &file);

    let shared_walk = Arc::new(Walk {
        files: Vec::new(),
        complete: false,
        unread: vec![unread.clone()],
    });
    let stage = DiskStage::from_observations(
        vfs.disk_reader(),
        vec![
            Staged::Rescan {
                dir: root.clone(),
                walk: Arc::clone(&shared_walk),
            },
            Staged::Rescan {
                dir: root,
                walk: shared_walk,
            },
        ],
        FxHashMap::default(),
        FxHashSet::default(),
    );
    let result = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
    assert_eq!(result.unread, std::slice::from_ref(&unread));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let scan_root = Vfs::canonical_path(tmp.path());
        let orig = unread.metadata().unwrap().permissions();
        std::fs::set_permissions(&unread, std::fs::Permissions::from_mode(0o000)).unwrap();
        let denied = std::fs::read_dir(&unread).is_err();
        let events = [
            event(&scan_root, ChangeKind::Created),
            event(&scan_root, ChangeKind::Created),
        ];
        let res = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
        std::fs::set_permissions(&unread, orig).unwrap();
        if denied {
            assert_eq!(res.unread, std::slice::from_ref(&unread));
        }
    }
}
