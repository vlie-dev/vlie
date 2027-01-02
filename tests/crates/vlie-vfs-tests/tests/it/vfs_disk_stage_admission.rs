// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use vlie_test_mocks::vfs::MemoryDiskStageSource;
use vlie_vfs::{
    ChangeKind, FileDurability, FileId, FileLanguage, RawFileEvent, Vfs, validate::DiskStageSource,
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
    let mut source = MemoryDiskStageSource::new(vfs.disk_reader());
    for (path, content) in [
        (&normal, "class Normal {}"),
        (&hidden, "class Hidden"),
        (&excluded, "class Staged {}"),
        (&unrelated, "not source"),
        (&held, "staged"),
    ] {
        source.file(path, Ok(content.as_bytes().to_vec()));
    }
    source.directory(Vfs::canonical_path(&directory));
    let stage = vfs.prepare_disk_stage(&events).read_from(&source);
    for path in [&normal, &excluded, &held] {
        assert_eq!(
            source.read_count(path),
            1,
            "missing staged read for {path:?}"
        );
    }
    for path in [&hidden, &unrelated, &directory] {
        assert_eq!(source.read_count(path), 0, "unadmitted read for {path:?}");
    }
    source.file(&held, Ok(b"later".to_vec()));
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
    let source = MemoryDiskStageSource::new(vfs.disk_reader());
    let stage = plan.read_from(&source);
    assert!(paths.iter().all(|path| source.read_count(path) == 0));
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
    let mut source = MemoryDiskStageSource::new(vfs.disk_reader());
    source.unread_walk(&root, &unread);
    let stage = vfs
        .prepare_disk_stage(&[event(&root, ChangeKind::Created)])
        .read_from(&source);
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

    let mut source = MemoryDiskStageSource::new(vfs.disk_reader());
    source.unread_walk(&root, &unread);
    let stage = vfs
        .prepare_disk_stage(&[
            event(&root, ChangeKind::Created),
            event(&root, ChangeKind::Created),
        ])
        .read_from(&source);
    let result = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
    assert_eq!(result.unread, std::slice::from_ref(&unread));
    assert_eq!(source.walk_count(&root), 1);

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

#[test]
fn a_read_failure_retires_a_file_only_for_confirmed_absence() {
    let root = Vfs::canonical_path(Path::new("vfs-observations"));
    let path = root.join("A.kt");
    for (kind, absent) in [
        (ErrorKind::NotFound, true),
        (ErrorKind::NotADirectory, true),
        (ErrorKind::PermissionDenied, false),
        (ErrorKind::InvalidInput, false),
    ] {
        let mut vfs = Vfs::new();
        let id = vfs.intern_known_canonical(path.clone(), FileLanguage::Kotlin, None);
        let loaded = vfs.disk_reader().decode_bytes(&path, b"class A");
        vfs.install(id, loaded);
        let mut source = MemoryDiskStageSource::new(vfs.disk_reader());
        source.file(&path, Err(kind));
        let stage = vfs
            .prepare_disk_stage(&[event(&path, ChangeKind::Modified)])
            .read_from(&source);
        let result = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
        assert_eq!(vfs.is_deleted(id), absent, "{kind:?}");
        assert_eq!(vfs.lookup_canonical(&path), Some(id), "{kind:?}");
        if absent {
            assert!(result.unread.is_empty(), "{kind:?}");
            assert_eq!(result.changes.len(), 1, "{kind:?}");
            assert_eq!(result.changes[0].kind, ChangeKind::Deleted, "{kind:?}");
            assert_eq!(result.changes[0].new_content.as_ref(), "", "{kind:?}");
        } else {
            assert_eq!(result.unread, std::slice::from_ref(&path), "{kind:?}");
            assert!(result.changes.is_empty(), "{kind:?}");
            assert_eq!(vfs.content(id).as_ref(), "class A", "{kind:?}");
        }
    }
}

#[test]
fn disk_stage_source_mock_and_disk_reader_obey_same_contract() {
    fn contract(source: &impl DiskStageSource, root: &Path) {
        let source_path = root.join("A.kt");
        let large = root.join("Large.java");
        let missing = root.join("Missing.kt");
        assert!(source.is_directory(root));
        assert!(!source.is_directory(&source_path));
        assert!(!source.is_directory(&missing));
        let walk = source.walk_sources(root);
        assert!(walk.complete);
        assert!(walk.unread.is_empty());
        let mut files = walk.files;
        files.sort();
        assert_eq!(files, vec![source_path.clone(), large.clone()]);
        assert!(
            matches!(source.read_source(&source_path).unwrap(), vlie_vfs::DiskRead::Loaded { content, .. } if content.as_ref() == "class A")
        );
        assert_eq!(
            source.read_source(&large).unwrap(),
            vlie_vfs::DiskRead::TooLarge
        );
        assert_eq!(
            source.read_source(&missing).unwrap_err().kind(),
            ErrorKind::NotFound
        );
        assert!(source.read_source(root).is_err());
    }

    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let vfs = Vfs::new().with_max_file_size(8);
    let reader = vfs.disk_reader();
    let mut memory = MemoryDiskStageSource::new(reader.clone());
    for (name, text) in [
        ("A.kt", "class A"),
        ("Large.java", "class Large {}"),
        ("notes.txt", "not source"),
        (".git/X.java", "class X {}"),
    ] {
        let path = java(&root, name, text);
        memory.file(path, Ok(text.as_bytes().to_vec()));
    }
    contract(&memory, &root);
    contract(&reader, &root);
}

#[test]
fn a_source_deleted_between_walk_and_read_is_not_interned() {
    let root = Vfs::canonical_path(Path::new("vfs-observations"));
    let path = root.join("Gone.java");
    let keep = root.join("Keep.kt");
    let mut vfs = Vfs::new();
    let mut source = MemoryDiskStageSource::new(vfs.disk_reader());
    source.file(&path, Err(ErrorKind::NotFound));
    source.file(&keep, Ok(b"class Keep".to_vec()));
    let stage = vfs
        .prepare_disk_stage(&[event(&root, ChangeKind::Created)])
        .read_from(&source);
    let result = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
    assert!(result.unread.is_empty());
    assert_eq!(result.changes.len(), 1);
    assert_eq!(vfs.lookup_canonical(&path), None);
    assert_eq!(vfs.lookup_canonical(&keep), Some(result.changes[0].file));
    assert_eq!(source.read_count(&path), 1);
}

#[test]
fn settled_directories_filter_old_unread_observations_by_component() {
    let root = Vfs::canonical_path(Path::new("vfs-observations"));
    let settled = root.join("src");
    let ignored = settled.join("inner");
    let sibling = root.join("src2");
    let mut vfs = Vfs::new();
    let mut source = MemoryDiskStageSource::new(vfs.disk_reader());
    source.unread_walk(&root, &ignored);
    source.unread_walk(&root, &sibling);
    let mut stage = vfs
        .prepare_disk_stage(&[event(&root, ChangeKind::Created)])
        .read_from(&source);
    stage.leave(&settled);
    let result = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
    assert_eq!(result.unread, [sibling]);
    assert!(result.changes.is_empty());
}

#[test]
fn empty_disk_stage_has_no_reads_or_changes() {
    let mut vfs = Vfs::new();
    let source = MemoryDiskStageSource::new(vfs.disk_reader());
    let stage = vfs.prepare_disk_stage(&[]).read_from(&source);
    let result = vfs.apply_disk_stage(stage, |_| panic!("empty stage requests no durability"));
    assert_eq!(result.deduplicated, 0);
    assert!(result.unread.is_empty());
    assert!(result.changes.is_empty());
}

#[cfg(unix)]
#[test]
fn rescans_ignore_symlinked_source_files_and_direct_broken_links_are_absent() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let external = tempfile::tempdir().unwrap();
    let real = java(external.path(), "Real.java", "class Real {}");
    let link = root.join("Alias.java");
    symlink(&real, &link).unwrap();
    let missing = root.join("Broken.kt");
    symlink(root.join("Missing.kt"), &missing).unwrap();
    let present = java(&root, "Real.kt", "class Real");
    let mut vfs = Vfs::new();
    let result = vfs.validate_disk_events(
        &[
            event(&root, ChangeKind::Created),
            event(&missing, ChangeKind::Created),
            event(&missing, ChangeKind::Modified),
        ],
        |_| FileDurability::Medium,
    );
    assert!(result.unread.is_empty());
    assert_eq!(result.changes.len(), 1);
    assert_eq!(vfs.lookup(&present), Some(result.changes[0].file));
    assert!(vfs.lookup(&link).is_none());
    assert!(vfs.lookup(&missing).is_none());
}

#[test]
fn a_held_created_file_requires_only_one_directory_observation() {
    let mut vfs = Vfs::new();
    let path = Vfs::canonical_path(Path::new("Held.java"));
    let file = vfs.intern_known_canonical(path.clone(), FileLanguage::Java, None);
    let mut source = MemoryDiskStageSource::new(vfs.disk_reader());
    source.file(&path, Ok(b"class Held {}".to_vec()));
    let stage = vfs
        .prepare_disk_stage(&[event(&path, ChangeKind::Created)])
        .read_from(&source);
    assert_eq!(source.directory_queries(&path), 1);
    assert_eq!(source.read_count(&path), 1);
    let result = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
    assert_eq!(result.changes.len(), 1);
    assert_eq!(result.changes[0].file, file);
}
