// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::{Durability, Setter};
use std::sync::Arc;
use vlie_salsa::VlieDatabase;
use vlie_salsa::{Db, VfsChange, apply_vfs_changes};
use vlie_vfs::{ChangeEvent, ChangePipeline, RawFileEvent, SourceRootId, SourceRootRegistry};
use vlie_vfs::{ChangeKind, FileDurability, ValidatedChange};
use vlie_workspace::{ChangeSummary, PendingChanges, apply_validated_changes};

/// REQ-8540: the validated-change adapter synchronizes the input list and
/// texts from one already-validated batch, without starting a change pipeline.
#[test]
fn validated_batch_synchronizes_creation_modification_and_deletion() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let kept_path = root.join("Kept.java");
    let deleted_path = root.join("Deleted.java");
    std::fs::write(&kept_path, "class Kept {}").unwrap();
    std::fs::write(&deleted_path, "class Deleted {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    let layout = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root).layout;
    let kept_id = vfs.lookup(&kept_path).unwrap();
    let deleted_id = vfs.lookup(&deleted_path).unwrap();
    let new_path = root.join("New.java");
    let language = vlie_vfs::FileLanguage::Java;
    let new_id = vfs.intern_file(&new_path, language);
    let updated = "class Kept { int x; }";
    let created = "class New {}";
    for (file, text) in [(kept_id, updated), (new_id, created)] {
        vfs.install(
            file,
            vlie_vfs::DiskRead::Loaded {
                content: Arc::from(text),
                hash: vlie_core::ContentHash::of(text),
                mtime: None,
                undecodable: None,
            },
        );
    }
    vfs.mark_deleted(deleted_id);
    let change = |file, kind, text: &str| ValidatedChange {
        file,
        kind,
        language,
        new_content: Arc::from(text),
        new_hash: vlie_core::ContentHash::of(text),
        path: vlie_core::logical_path(vfs.file_path(file)),
        durability: FileDurability::Medium,
        undecodable: None,
    };
    let changes = vec![
        change(kept_id, ChangeKind::Modified, updated),
        change(deleted_id, ChangeKind::Deleted, ""),
        change(new_id, ChangeKind::Created, created),
    ];
    let summary = apply_validated_changes(&mut db, &mut vfs, &layout, changes);
    assert_eq!(summary.removed, [deleted_id]);
    assert_eq!(summary.modified, [kept_id]);
    assert_eq!(summary.added, [new_id]);
    assert_eq!(
        db.workspace().unwrap().files(&db).as_ref(),
        [kept_id, new_id]
    );
    assert_eq!(
        db.lookup_file(kept_id).unwrap().content(&db).as_ref(),
        updated
    );
    assert_eq!(
        db.lookup_file(new_id).unwrap().content(&db).as_ref(),
        created
    );
    assert!(db.lookup_file(deleted_id).is_none());
}

/// REQ-9895, REQ-8540: a file created after the scan joins where the
/// next scan lists it, and a file the scan excludes, such as build
/// output or a build script, never joins.
#[test]
fn a_created_file_joins_in_scan_order_unless_the_scan_excludes_it() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("Z.java"), "class Z {}").unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    let layout = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root).layout;
    let z = vfs.lookup(&root.join("Z.java")).unwrap();

    let mut registry = SourceRootRegistry::new();
    registry.add(root.clone(), SourceRootId::new(0), FileDurability::Medium);
    let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);
    std::fs::create_dir(root.join("build")).unwrap();
    let created = [
        root.join("A.java"),
        root.join("build").join("Out.java"),
        root.join("build.gradle.kts"),
    ];
    for path in &created {
        std::fs::write(path, "class A {}").unwrap();
        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: path.clone(),
            kind: ChangeKind::Created,
        }));
    }
    let changes = pipeline.drain();
    let summary = apply_validated_changes(&mut db, pipeline.vfs_mut(), &layout, changes);
    let a = pipeline.vfs_mut().lookup(&created[0]).unwrap();
    assert_eq!(summary.added, [a]);
    assert_eq!(db.workspace().unwrap().files(&db).as_ref(), [a, z]);

    // A fresh scan agrees on both the files and their order.
    let mut fresh = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut fresh, &mut vfs, &root);
    let paths: Vec<_> = fresh
        .workspace()
        .unwrap()
        .files(&fresh)
        .iter()
        .map(|&f| vfs.file_path(f).to_path_buf())
        .collect();
    assert_eq!(paths, [root.join("A.java"), root.join("Z.java")]);
}

#[test]
fn pending_changes_writes_only_when_primary_view_or_workspace_differs() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("A.java");
    std::fs::write(&path, "class A {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    let layout = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
    let primary = vfs.lookup(&path).unwrap();
    let view = vfs.add_view(primary);
    let create_view = VfsChange::create(
        view,
        Arc::from("class A {}"),
        vlie_core::Language::Java,
        path.to_string_lossy().as_ref().into(),
        Durability::MEDIUM,
    );
    apply_vfs_changes(&mut db, &[create_view]);

    let make_change = |kind: ChangeKind, text: &str| ValidatedChange {
        file: primary,
        new_content: Arc::from(text),
        new_hash: vlie_core::ContentHash::of(text),
        kind,
        language: vlie_vfs::FileLanguage::Java,
        path: path.to_string_lossy().as_ref().into(),
        durability: FileDurability::Medium,
        undecodable: None,
    };

    // Unchanged primary and view write nothing.
    let same = PendingChanges::prepare(
        &db,
        &vfs,
        vec![make_change(ChangeKind::Modified, "class A {}")],
    );
    assert!(!same.writes(&db));

    // Changing only the secondary view makes the batch write.
    let stale_view = VfsChange::modify(view, Arc::from("class Old {}"), Durability::MEDIUM);
    apply_vfs_changes(&mut db, &[stale_view]);
    let repair_view = PendingChanges::prepare(
        &db,
        &vfs,
        vec![make_change(ChangeKind::Modified, "class A {}")],
    );
    assert!(repair_view.writes(&db));
    repair_view.apply(&mut db, &vfs, &layout);
    assert_eq!(
        db.lookup_file(view).unwrap().content(&db).as_ref(),
        "class A {}"
    );

    // Deleting writes once; a duplicate delete writes nothing.
    let delete = PendingChanges::prepare(&db, &vfs, vec![make_change(ChangeKind::Deleted, "")]);
    assert!(delete.writes(&db));
    delete.apply(&mut db, &vfs, &layout);
    let duplicate_delete =
        PendingChanges::prepare(&db, &vfs, vec![make_change(ChangeKind::Deleted, "")]);
    assert!(!duplicate_delete.writes(&db));
}

/// REQ-8259, REQ-1097: `Vfs::notify_disk_change` -> `submit` -> `drain` ->
/// `apply_validated_changes` removes the deleted file from VFS, Salsa, and
/// `Workspace::files` exactly once, and a repeat notification deduplicates.
#[test]
fn notify_submit_drain_apply_deletes_once_and_deduplicates_repeat() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("Gone.java");
    std::fs::write(&path, "class Gone {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    let layout = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
    let id = vfs.lookup(&path).unwrap();
    let canonical = path.canonicalize().unwrap();

    let mut registry = SourceRootRegistry::new();
    registry.add(
        tmp.path().to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);

    std::fs::remove_file(&canonical).unwrap();
    let first = pipeline
        .vfs_mut()
        .notify_disk_change(&canonical, ChangeKind::Deleted)
        .expect("first delete emits disk event");
    pipeline.submit(first);
    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, ChangeKind::Deleted);
    let summary = apply_validated_changes(&mut db, pipeline.vfs_mut(), &layout, changes);
    assert_eq!(summary.removed, vec![id]);
    assert!(pipeline.vfs().is_deleted(id));
    assert!(db.lookup_file(id).is_none());
    assert!(db.workspace().unwrap().files(&db).is_empty());

    // A second notify -> submit -> drain -> apply is deduplicated.
    if let Some(second) = pipeline
        .vfs_mut()
        .notify_disk_change(&canonical, ChangeKind::Deleted)
    {
        pipeline.submit(second);
    }
    let repeat_changes = pipeline.drain();
    assert!(repeat_changes.is_empty());
    let repeat_summary =
        apply_validated_changes(&mut db, pipeline.vfs_mut(), &layout, repeat_changes);
    assert!(repeat_summary.removed.is_empty());
}

/// REQ-9906: deleting and recreating a shared source restores every
/// compilation view in Salsa and `Workspace::files`.
#[test]
fn deleted_shared_source_recreation_restores_all_views() {
    let tmp = tempfile::TempDir::new().unwrap();
    let shared = tmp.path().join("Shared.java");
    std::fs::write(&shared, "class Shared { int a; }").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    let layout = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
    let primary = vfs.lookup(&shared).unwrap();
    let secondary = vfs.add_view(primary);
    let path = vlie_core::logical_path(vfs.file_path(primary));

    // Seed the secondary view in Salsa and Workspace::files, as bootstrap does
    // for a source root shared across two compilations.
    apply_vfs_changes(
        &mut db,
        &[VfsChange::create(
            secondary,
            vfs.content(secondary),
            vlie_salsa::Language::Java,
            path.clone(),
            Durability::MEDIUM,
        )],
    );
    let ws = db.workspace().unwrap();
    ws.set_files(&mut db).to(Arc::from([primary, secondary]));

    let delete = ValidatedChange {
        file: primary,
        new_content: Arc::from(""),
        new_hash: vlie_core::ContentHash::UNKNOWN,
        kind: ChangeKind::Deleted,
        language: vlie_vfs::FileLanguage::Java,
        path: path.clone(),
        durability: FileDurability::Medium,
        undecodable: None,
    };
    let removed = apply_validated_changes(&mut db, &mut vfs, &layout, vec![delete]);
    assert_eq!(removed.removed, vec![primary, secondary]);
    assert!(db.lookup_file(primary).is_none());
    assert!(db.lookup_file(secondary).is_none());
    assert!(db.workspace().unwrap().files(&db).is_empty());

    let recreate = ValidatedChange {
        file: primary,
        new_content: Arc::from("class Shared { int b; }"),
        new_hash: vlie_core::ContentHash::of("class Shared { int b; }"),
        kind: ChangeKind::Created,
        language: vlie_vfs::FileLanguage::Java,
        path,
        durability: FileDurability::Medium,
        undecodable: None,
    };
    let added = apply_validated_changes(&mut db, &mut vfs, &layout, vec![recreate]);
    assert_eq!(added.added, vec![primary, secondary]);
    assert_eq!(
        db.lookup_file(primary).unwrap().content(&db).as_ref(),
        "class Shared { int b; }"
    );
    assert_eq!(
        db.lookup_file(secondary).unwrap().content(&db).as_ref(),
        "class Shared { int b; }"
    );
    assert_eq!(
        db.workspace().unwrap().files(&db).as_ref(),
        [primary, secondary]
    );
}

#[test]
fn coalesced_create_then_delete_leaves_no_dangling_file_id_and_merge_clears_regrouped() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("Transient.java");
    std::fs::write(&path, "class Transient {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    let layout = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;

    let new_path = tmp.path().join("Gone.java");
    let id = vfs.intern_file(new_path.clone(), vlie_vfs::FileLanguage::Java);
    let logical = vlie_core::logical_path(&new_path);
    let created = ValidatedChange {
        file: id,
        new_content: Arc::from("class Gone {}"),
        new_hash: vlie_core::ContentHash::of("class Gone {}"),
        kind: ChangeKind::Created,
        language: vlie_vfs::FileLanguage::Java,
        path: logical.clone(),
        durability: FileDurability::Medium,
        undecodable: None,
    };
    let deleted = ValidatedChange {
        file: id,
        new_content: Arc::from(""),
        new_hash: vlie_core::ContentHash::UNKNOWN,
        kind: ChangeKind::Deleted,
        language: vlie_vfs::FileLanguage::Java,
        path: logical,
        durability: FileDurability::Medium,
        undecodable: None,
    };
    let summary = apply_validated_changes(&mut db, &mut vfs, &layout, vec![created, deleted]);
    assert!(summary.added.is_empty(), "{summary:?}");
    assert!(db.lookup_file(id).is_none());
    assert!(!db.workspace().unwrap().files(&db).contains(&id));

    // Created followed by Modified in the same batch must stay Created with
    // the latest text so the brand-new file is not dropped.
    let new_path2 = tmp.path().join("src/NewThenEdited.java");
    let id2 = vfs.intern_file(new_path2.clone(), vlie_vfs::FileLanguage::Java);
    let logical2 = vlie_core::logical_path(&new_path2);
    let created2 = ValidatedChange {
        file: id2,
        new_content: Arc::from("class NewThenEdited { int v = 1; }"),
        new_hash: vlie_core::ContentHash::of("class NewThenEdited { int v = 1; }"),
        kind: ChangeKind::Created,
        language: vlie_vfs::FileLanguage::Java,
        path: logical2.clone(),
        durability: FileDurability::Medium,
        undecodable: None,
    };
    let modified2 = ValidatedChange {
        file: id2,
        new_content: Arc::from("class NewThenEdited { int v = 2; }"),
        new_hash: vlie_core::ContentHash::of("class NewThenEdited { int v = 2; }"),
        kind: ChangeKind::Modified,
        language: vlie_vfs::FileLanguage::Java,
        path: logical2,
        durability: FileDurability::Medium,
        undecodable: None,
    };
    let summary2 = apply_validated_changes(&mut db, &mut vfs, &layout, vec![created2, modified2]);
    assert_eq!(summary2.added, vec![id2]);
    assert_eq!(
        db.lookup_file(id2).unwrap().content(&db).as_ref(),
        "class NewThenEdited { int v = 2; }"
    );
    assert!(db.workspace().unwrap().files(&db).contains(&id2));

    let mut first = ChangeSummary {
        regrouped: true,
        ..ChangeSummary::default()
    };
    first.merge(ChangeSummary::default());
    assert!(!first.regrouped);
}

/// Only membership-affecting flags trigger reconciliation or invalidate a
/// consumer of the complete membership list.
#[test]
fn change_summary_distinguishes_reconciliation_and_membership_flags() {
    let file = vlie_salsa::FileId::new(1);
    for (summary, reconcile, membership) in [
        (ChangeSummary::default(), false, false),
        (
            ChangeSummary {
                added: vec![file],
                ..Default::default()
            },
            false,
            true,
        ),
        (
            ChangeSummary {
                modified: vec![file],
                ..Default::default()
            },
            false,
            false,
        ),
        (
            ChangeSummary {
                removed: vec![file],
                ..Default::default()
            },
            true,
            true,
        ),
        (
            ChangeSummary {
                arrived: vec![file],
                ..Default::default()
            },
            true,
            false,
        ),
        (
            ChangeSummary {
                rejected: vec![file],
                ..Default::default()
            },
            false,
            false,
        ),
        (
            ChangeSummary {
                regrouped: true,
                ..Default::default()
            },
            true,
            false,
        ),
        (
            ChangeSummary {
                rearranged: true,
                ..Default::default()
            },
            false,
            true,
        ),
        (
            ChangeSummary {
                unread: vec!["A.java".into()],
                ..Default::default()
            },
            false,
            false,
        ),
    ] {
        assert_eq!(summary.needs_reconcile(), reconcile, "{summary:?}");
        assert_eq!(summary.changed_membership(), membership, "{summary:?}");
    }
}
