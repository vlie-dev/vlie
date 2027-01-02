// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_vfs::{ChangeKind, ContentHash, FileDurability, FileId, FileLanguage, RawFileEvent, Vfs};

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

fn validate(vfs: &mut Vfs, events: impl AsRef<[RawFileEvent]>) -> Vec<(PathBuf, ChangeKind)> {
    vfs.validate_disk_events(events.as_ref(), |_| FileDurability::Medium)
        .changes
        .into_iter()
        .map(|c| (vfs.file_path(c.file).to_path_buf(), c.kind))
        .collect()
}

fn loaded(vfs: &mut Vfs, path: &Path) -> FileId {
    let file = vfs.intern_file(path, FileLanguage::Java);
    vfs.load_file(file).unwrap();
    file
}

#[test]
fn rescan_does_not_infer_deletion_of_unadmitted_held_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let excluded = java(root, ".git/Held.java", "class Held {}");
    let unrelated = java(root, "held.txt", "previous");
    let missing = java(root, "Gone.kt", "class Gone");
    let present = java(root, "Keep.java", "class Keep {}");
    let mut vfs = Vfs::new();
    let excluded_id = loaded(&mut vfs, &excluded);
    let unrelated_id = vfs.intern_file(&unrelated, FileLanguage::Unknown);
    vfs.load_file(unrelated_id).unwrap();
    let missing_id = vfs.intern_file(&missing, FileLanguage::Kotlin);
    vfs.load_file(missing_id).unwrap();
    let present_id = loaded(&mut vfs, &present);
    std::fs::remove_file(&missing).unwrap();
    std::fs::write(&present, "class Keep { int n; }").unwrap();
    let changes = vfs
        .validate_disk_events(&[event(root, ChangeKind::Created)], |_| {
            FileDurability::Medium
        })
        .changes;
    assert_eq!(changes.len(), 2);
    assert!(
        changes
            .iter()
            .any(|change| change.file == missing_id && change.kind == ChangeKind::Deleted)
    );
    assert!(
        changes
            .iter()
            .any(|change| change.file == present_id && change.kind == ChangeKind::Modified)
    );
    assert_eq!(vfs.content(present_id).as_ref(), "class Keep { int n; }");
    assert!(!vfs.is_deleted(excluded_id));
    assert!(!vfs.is_deleted(unrelated_id));
    // An explicit deletion of the containing directory still applies to
    // every held file, including those outside source discovery.
    std::fs::remove_dir_all(root).unwrap();
    let deleted = vfs
        .validate_disk_events(&[event(root, ChangeKind::Deleted)], |_| {
            FileDurability::Medium
        })
        .changes;
    assert_eq!(deleted.len(), 3);
    assert!(vfs.is_deleted(excluded_id));
    assert!(vfs.is_deleted(unrelated_id));
    assert!(vfs.is_deleted(present_id));
}

#[cfg(unix)]
#[test]
fn validation_reports_unreadable_source_and_recovers_without_deletion() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let path = java(tmp.path(), "A.java", "class A {}");
    let mut vfs = Vfs::new();
    let id = loaded(&mut vfs, &path);
    std::fs::write(&path, "class A { int n; }").unwrap();
    let permissions = path.metadata().unwrap().permissions();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o0)).unwrap();
    let denied = std::fs::read(&path).is_err();
    let events = [event(&path, ChangeKind::Modified)];
    let result = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
    std::fs::set_permissions(&path, permissions).unwrap();
    if denied {
        assert_eq!(result.unread, vec![path.clone()]);
        assert!(result.changes.is_empty());
        assert!(!vfs.is_deleted(id));
        assert_eq!(&*vfs.content(id), "class A {}");
    }
    let recovered = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
    assert!(recovered.unread.is_empty());
    assert_eq!(vfs.lookup(&path), Some(id));
    assert_eq!(&*vfs.content(id), "class A { int n; }");
    if denied {
        assert_eq!(recovered.changes.len(), 1);
    }
    std::fs::remove_file(&path).unwrap();
    let gone = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
    assert!(gone.unread.is_empty());
    assert_eq!(gone.changes[0].kind, ChangeKind::Deleted);
}

#[cfg(unix)]
#[test]
fn validation_reports_unreadable_directory_and_recovers_without_deletion() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let file = java(&root, "src/A.java", "class A {}");
    let dir = root.join("src");
    let mut vfs = Vfs::new();
    let id = loaded(&mut vfs, &file);
    std::fs::write(&file, "class A { int n; }").unwrap();
    let permissions = dir.metadata().unwrap().permissions();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o0)).unwrap();
    let denied = std::fs::read_dir(&dir).is_err();
    let events = [event(&root, ChangeKind::Created)];
    let result = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
    std::fs::set_permissions(&dir, permissions).unwrap();
    if denied {
        assert_eq!(result.unread, [dir]);
        assert!(result.changes.is_empty());
        assert!(!vfs.is_deleted(id));
        assert_eq!(&*vfs.content(id), "class A {}");
    }
    let recovered = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
    assert!(recovered.unread.is_empty());
    assert_eq!(&*vfs.content(id), "class A { int n; }");
}

/// SPC-0140: a rescan of a directory brings every file under it into
/// line with the disk, deletions included, and an overlay keeps its
/// file out of it.
#[test]
fn a_rescan_reports_new_changed_and_missing_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let kept = java(root, "src/Kept.java", "class Kept {}");
    let edited = java(root, "src/Edited.java", "class Edited {}");
    let gone = java(root, "src/Gone.java", "class Gone {}");
    let open = java(root, "src/Open.java", "class Open {}");
    let mut vfs = Vfs::new();
    for path in [&kept, &edited, &gone, &open] {
        loaded(&mut vfs, path);
    }
    let open_id = vfs.lookup(&open).unwrap();
    vfs.set_overlay(open_id, "class Open { int x; }");
    std::fs::write(&edited, "class Edited { int y; }").unwrap();
    std::fs::remove_file(&gone).unwrap();
    std::fs::remove_file(&open).unwrap();
    let added = java(root, "src/Added.java", "class Added {}");

    let mut changes = validate(&mut vfs, vec![event(root, ChangeKind::Created)]);
    changes.sort_by(|a, b| a.0.cmp(&b.0));
    let mut expected = vec![
        (added, ChangeKind::Created),
        (edited, ChangeKind::Modified),
        (gone, ChangeKind::Deleted),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(changes, expected);
    assert!(!vfs.is_deleted(open_id));
}

/// REQ-1085, REQ-8255: a stage reads the disk without the VFS, and the
/// overlay an editor set between the read and its application keeps the
/// file out of the changes, while the rest of the stage applies.
#[test]
fn an_overlay_set_after_the_stage_was_read_keeps_its_file() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let opened = java(root, "Opened.java", "class Opened {}");
    let saved = java(root, "Saved.java", "class Saved {}");
    let mut vfs = Vfs::new();
    let opened_id = loaded(&mut vfs, &opened);
    loaded(&mut vfs, &saved);
    std::fs::write(&opened, "class Opened { int disk; }").unwrap();
    std::fs::write(&saved, "class Saved { int disk; }").unwrap();

    let stage = vfs
        .prepare_disk_stage(&[event(root, ChangeKind::Created)])
        .read();
    vfs.set_overlay(opened_id, "class Opened { int editor; }");
    let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);

    let changed: Vec<&Path> = validation
        .changes
        .iter()
        .map(|c| vfs.file_path(c.file))
        .collect();
    assert_eq!(changed, [saved.as_path()]);
    assert_eq!(&*vfs.content(opened_id), "class Opened { int editor; }");
}

/// A stage leaves a file a later event settled while the stage waited,
/// so its older read never replaces the newer text, nor deletes a file
/// created since its walk.
#[test]
fn a_stage_leaves_what_a_later_event_settled() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let edited = java(root, "src/Edited.java", "class Edited {}");
    let other = java(root, "Other.java", "class Other {}");
    let mut vfs = Vfs::new();
    let edited_id = loaded(&mut vfs, &edited);
    loaded(&mut vfs, &other);
    std::fs::write(&edited, "class Edited { int staged; }").unwrap();
    std::fs::write(&other, "class Other { int staged; }").unwrap();
    let mut stage = vfs
        .prepare_disk_stage(&[event(root, ChangeKind::Created)])
        .read();

    std::fs::write(&edited, "class Edited { int later; }").unwrap();
    let created = java(root, "src/Created.java", "class Created {}");
    let later = validate(
        &mut vfs,
        vec![
            event(&edited, ChangeKind::Modified),
            event(&created, ChangeKind::Created),
        ],
    );
    assert_eq!(later.len(), 2);
    stage.leave(&root.join("src"));
    stage.leave(&root.join("src"));
    let staged = vfs
        .apply_disk_stage(stage, |_| FileDurability::Medium)
        .changes;

    let changed: Vec<&Path> = staged.iter().map(|c| vfs.file_path(c.file)).collect();
    assert_eq!(changed, [other.as_path()]);
    assert_eq!(&*vfs.content(edited_id), "class Edited { int later; }");
    assert!(!vfs.is_deleted(vfs.lookup(&created).unwrap()));
}

/// REQ-1089, REQ-1090: a rescan never interns a file under an excluded
/// directory, and a created file there is dropped before interning.
#[test]
fn an_excluded_path_is_never_interned() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let hidden = java(root, ".git/Hidden.java", "class Hidden {}");
    let built = java(root, "build/classes/Built.java", "class Built {}");
    let source = java(root, "src/A.java", "class A {}");
    let mut vfs = Vfs::new();

    let changes = validate(
        &mut vfs,
        vec![
            event(root, ChangeKind::Created),
            event(&hidden, ChangeKind::Created),
            event(&built, ChangeKind::Modified),
        ],
    );
    assert_eq!(changes, vec![(source, ChangeKind::Created)]);
    assert!(vfs.lookup(&hidden).is_none());
    assert!(vfs.lookup(&built).is_none());
}

/// REQ-1089: a file under a built-in excluded directory is never interned,
/// by a direct event or by a rescan of its parent directory.
#[test]
fn a_file_in_a_builtin_excluded_dir_is_never_interned() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let excluded = java(root, "node_modules/pkg/Draft.java", "class Draft {}");
    let compiled = java(root, "target/classes/Out.java", "class Out {}");
    let source = java(root, "src/A.java", "class A {}");
    let mut vfs = Vfs::new();

    let changes = validate(
        &mut vfs,
        vec![
            event(&excluded, ChangeKind::Created),
            event(&compiled, ChangeKind::Created),
            event(root, ChangeKind::Created),
        ],
    );
    assert_eq!(changes, vec![(source, ChangeKind::Created)]);
    assert!(vfs.lookup(&excluded).is_none());
    assert!(vfs.lookup(&compiled).is_none());
}

/// REQ-1089: a source over the size limit gets no id, whether a direct
/// event or a rescan of its directory reports it.
#[test]
fn a_file_over_the_size_limit_is_never_interned() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let big = java(root, "Big.java", "class Big { /* past the limit */ }");
    let small = java(root, "S.java", "class S {}");
    let mut vfs = Vfs::new().with_max_file_size(16);

    let direct = validate(
        &mut vfs,
        vec![
            event(&big, ChangeKind::Created),
            event(&big, ChangeKind::Modified),
        ],
    );
    assert_eq!(direct, vec![]);
    assert!(vfs.lookup(&big).is_none(), "a direct event interned it");

    let rescanned = validate(&mut vfs, vec![event(root, ChangeKind::Created)]);
    assert_eq!(rescanned, vec![(small, ChangeKind::Created)]);
    assert!(vfs.lookup(&big).is_none(), "a rescan interned it");
}

/// REQ-1089, REQ-1094: a held file that grows past the size limit
/// leaves once, as a deletion, reports nothing while it stays over the
/// limit, and comes back under its id when it shrinks.
#[test]
fn a_held_file_that_outgrows_the_limit_leaves_until_it_shrinks() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = java(root, "G.java", "class G {}");
    let mut vfs = Vfs::new().with_max_file_size(16);
    let file = loaded(&mut vfs, &path);

    std::fs::write(&path, "class G { /* past the limit */ }").unwrap();
    let grown = validate(&mut vfs, vec![event(&path, ChangeKind::Modified)]);
    assert_eq!(grown, vec![(path.clone(), ChangeKind::Deleted)]);
    assert!(vfs.is_deleted(file));
    assert_eq!(vfs.all_files().count(), 0);

    let again = validate(
        &mut vfs,
        vec![
            event(&path, ChangeKind::Modified),
            event(root, ChangeKind::Created),
        ],
    );
    assert_eq!(again, vec![], "a file still over the limit is a touch");

    std::fs::write(&path, "class G{int x;}").unwrap();
    let shrunk = vfs.validate_disk_events(&[event(&path, ChangeKind::Modified)], |_| {
        FileDurability::Medium
    });
    assert_eq!(shrunk.changes.len(), 1);
    assert_eq!(shrunk.changes[0].file, file);
    assert_eq!(shrunk.changes[0].kind, ChangeKind::Created);
    assert_eq!(&*shrunk.changes[0].new_content, "class G{int x;}");
}

/// A trusted root's files arrive even where an exclusion covers them,
/// as bootstrap indexes a synced build's generated sources.
#[test]
fn a_trusted_root_admits_an_excluded_path() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let generated = java(root, "out/gen/G.java", "class G {}");
    let mut vfs = Vfs::new();
    vfs.set_trusted_roots([root.join("out/gen")]);
    let changes = validate(&mut vfs, vec![event(root, ChangeKind::Created)]);
    assert_eq!(changes, vec![(generated, ChangeKind::Created)]);
}

/// REQ-8259, REQ-8266: a rename chain in one report, `B` to `C` and `A`
/// to `B`, validates each destination once, with `B`'s new text.
#[test]
fn a_rename_chain_validates_each_path_once() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let a = java(root, "A.java", "class A {}");
    let b = java(root, "B.java", "class B {}");
    let mut vfs = Vfs::new();
    let a_id = loaded(&mut vfs, &a);
    let b_id = loaded(&mut vfs, &b);
    std::fs::rename(&b, root.join("C.java")).unwrap();
    std::fs::rename(&a, &b).unwrap();
    let c = Vfs::canonical_path(&root.join("C.java"));

    let validation = vfs.validate_disk_events(
        &[
            event(&b, ChangeKind::Deleted),
            event(&c, ChangeKind::Created),
            event(&a, ChangeKind::Deleted),
            event(&b, ChangeKind::Created),
        ],
        |_| FileDurability::Medium,
    );
    let changes: Vec<(FileId, ChangeKind, String)> = validation
        .changes
        .iter()
        .map(|c| (c.file, c.kind, c.new_content.to_string()))
        .collect();
    assert_eq!(changes.len(), 3, "{changes:?}");
    assert!(changes.contains(&(b_id, ChangeKind::Modified, "class A {}".into())));
    assert!(changes.contains(&(a_id, ChangeKind::Deleted, String::new())));
    let c_id = vfs.lookup(&c).unwrap();
    assert!(changes.contains(&(c_id, ChangeKind::Created, "class B {}".into())));
}

/// A lazy entry lacks an authoritative decoded `undecodable` record in the
/// VFS, so its first disk validation forwards both directions of a
/// same-hash encoding-only edit (clearing or altering invalid bytes).
#[test]
fn lazy_entry_forwards_first_authoritative_read_for_same_hash_encoding_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let text = "class E { /* \u{FFFD} */ }";
    let hash = ContentHash::of(text);

    // Direction 1: invalid byte 0xFF replaced by valid UTF-8 U+FFFD
    // (same text hash, undecodable cleared from Some -> None).
    let clear_path = Vfs::canonical_path(&root.join("Clear.java"));
    std::fs::write(&clear_path, text.as_bytes()).unwrap();
    let mut vfs = Vfs::new();
    let clear_id = vfs
        .intern_lazy(&clear_path, FileLanguage::Java, hash, None)
        .unwrap();
    let cleared = vfs.validate_disk_events(&[event(&clear_path, ChangeKind::Modified)], |_| {
        FileDurability::Medium
    });
    assert_eq!(cleared.changes.len(), 1);
    assert_eq!(cleared.changes[0].file, clear_id);
    assert_eq!(cleared.changes[0].new_hash, hash);
    assert!(cleared.changes[0].undecodable.is_none());
    // Once loaded, a repeat unchanged read deduplicates normally.
    let repeat = vfs.validate_disk_events(&[event(&clear_path, ChangeKind::Modified)], |_| {
        FileDurability::Medium
    });
    assert!(repeat.changes.is_empty());

    // Direction 2: invalid byte 0xFF replaced by invalid byte 0xFE
    // (same text hash, undecodable changes to 0xFE).
    let alter_path = Vfs::canonical_path(&root.join("Alter.java"));
    std::fs::write(&alter_path, b"class E { /* \xFE */ }").unwrap();
    let alter_id = vfs
        .intern_lazy(&alter_path, FileLanguage::Java, hash, None)
        .unwrap();
    let altered = vfs.validate_disk_events(&[event(&alter_path, ChangeKind::Modified)], |_| {
        FileDurability::Medium
    });
    assert_eq!(altered.changes.len(), 1);
    assert_eq!(altered.changes[0].file, alter_id);
    assert_eq!(altered.changes[0].new_hash, hash);
    assert_eq!(
        altered.changes[0].undecodable.as_ref().unwrap().sequences[0]
            .bytes
            .as_ref(),
        &[0xFE]
    );
}

/// Replacing a held source file with a directory routes its `Modified`
/// event into `DiskValidation::unread` without deleting it, and a later
/// readable file at the same path recovers cleanly.
#[test]
fn held_file_replaced_by_directory_is_classified_unread_and_recovers() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = java(root, "Replaced.java", "class Replaced {}");
    let mut vfs = Vfs::new();
    let id = loaded(&mut vfs, &path);

    // Ordinary unheld directories are still ignored on `Modified`.
    let dir_only = vfs.validate_disk_events(&[event(root, ChangeKind::Modified)], |_| {
        FileDurability::Medium
    });
    assert!(dir_only.changes.is_empty() && dir_only.unread.is_empty());

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let unread = vfs.validate_disk_events(&[event(&path, ChangeKind::Modified)], |_| {
        FileDurability::Medium
    });
    assert!(unread.changes.is_empty());
    assert_eq!(unread.unread, std::slice::from_ref(&path));
    assert!(!vfs.is_deleted(id));

    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, "class Replaced { int ok; }").unwrap();
    let recovered = vfs.validate_disk_events(&[event(&path, ChangeKind::Modified)], |_| {
        FileDurability::Medium
    });
    assert!(recovered.unread.is_empty());
    assert_eq!(recovered.changes.len(), 1);
    assert_eq!(recovered.changes[0].file, id);
    assert_eq!(
        recovered.changes[0].new_content.as_ref(),
        "class Replaced { int ok; }"
    );
}

/// Replacing a held source file with a directory routes its `Created`
/// event into `DiskValidation::unread` without deleting it, matching
/// `Modified` and SPC-0140.
#[test]
fn created_directory_replacing_held_file_reports_unread() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = java(root, "Replaced.java", "class Replaced {}");
    let mut vfs = Vfs::new();
    let id = loaded(&mut vfs, &path);

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let unread = vfs.validate_disk_events(&[event(&path, ChangeKind::Created)], |_| {
        FileDurability::Medium
    });
    assert!(unread.changes.is_empty());
    assert_eq!(unread.unread, std::slice::from_ref(&path));
    assert!(!vfs.is_deleted(id));

    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, "class Replaced { int ok; }").unwrap();
    let recovered = vfs.validate_disk_events(&[event(&path, ChangeKind::Created)], |_| {
        FileDurability::Medium
    });
    assert!(recovered.unread.is_empty());
    assert_eq!(recovered.changes.len(), 1);
    assert_eq!(recovered.changes[0].file, id);
    assert_eq!(
        recovered.changes[0].new_content.as_ref(),
        "class Replaced { int ok; }"
    );
}

#[test]
fn absent_new_source_never_acquires_an_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("Missing.kt");
    let present = java(tmp.path(), "Present.java", "class Present {}");
    let mut vfs = Vfs::new();
    let result = vfs.validate_disk_events(
        &[
            event(&missing, ChangeKind::Created),
            event(&present, ChangeKind::Created),
        ],
        |_| FileDurability::High,
    );
    assert!(result.unread.is_empty());
    assert_eq!(result.deduplicated, 1);
    assert_eq!(result.changes.len(), 1);
    assert_eq!(result.changes[0].kind, ChangeKind::Created);
    assert_eq!(result.changes[0].durability, FileDurability::High);
    assert_eq!(vfs.lookup(&missing), None);
    assert_eq!(vfs.lookup(&present), Some(result.changes[0].file));
}
