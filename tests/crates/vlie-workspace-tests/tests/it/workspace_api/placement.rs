// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_salsa::Db;
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace::bootstrap::bootstrap_workspace;
use vlie_workspace::{
    TemporarySource, TemporarySourceError, add_text_file, with_temporary_sources,
};

/// A stray file beside the text lies outside the synced build, so the
/// text takes the module of a built file instead, and adding it again
/// lists it once.
#[test]
fn a_text_is_placed_by_the_files_the_build_compiles() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().canonicalize().expect("canonical root");
    let model = serde_json::json!({"version": 2, "modules": [{
        "id": ":app", "path": ".", "dependencies": [],
        "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}]
    }]});
    std::fs::create_dir_all(root.join(".vlie")).expect("directory");
    std::fs::create_dir_all(root.join("src/main/java")).expect("directory");
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).expect("model");
    std::fs::write(root.join("src/main/java/A.java"), "class A {}").expect("source");
    std::fs::write(root.join("Stray.java"), "class Stray {}").expect("source");
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, &root);
    let stray = vfs.lookup(&root.join("Stray.java")).expect("indexed");
    let build = db.default_build().expect("a synced build");
    assert!(!build.builds(&db, stray));

    let mut add = |db: &mut vlie_salsa::VlieDatabase| {
        add_text_file(
            db,
            &mut vfs,
            &root.join("<stdin>"),
            FileLanguage::Java,
            Arc::from("class B {}"),
        )
        .expect("a workspace")
    };
    let text = add(&mut db);
    assert_eq!(add(&mut db), text);

    let modules = db.module_assignments().expect("modules");
    assert_eq!(modules.module_of(&db, text).as_deref(), Some(":app"));
    let build = db.default_build().expect("a synced build");
    assert!(build.builds(&db, text));
    let workspace = db.workspace().expect("a workspace");
    let listed = workspace
        .files(&db)
        .iter()
        .filter(|&&id| id == text)
        .count();
    assert_eq!(listed, 1);
}

/// A proposed source outside every root takes the module a text added for
/// good would take, and the trial leaves no placement behind.
#[test]
fn a_temporary_create_outside_the_roots_is_placed_beside_a_built_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = dir.path().canonicalize().expect("canonical root");
    let root = outside.join("project");
    let model = serde_json::json!({"version": 2, "modules": [{
        "id": ":app", "path": ".", "dependencies": [],
        "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}]
    }]});
    std::fs::create_dir_all(root.join(".vlie")).expect("directory");
    std::fs::create_dir_all(root.join("src/main/java")).expect("directory");
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).expect("model");
    std::fs::write(root.join("src/main/java/A.java"), "class A {}").expect("source");
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    let layout = bootstrap_workspace(&mut db, &mut vfs, &root).layout;
    let create = [TemporarySource::Create {
        path: vlie_core::logical_path(&outside.join("B.java")),
        text: Arc::from("class B {}"),
        file: None,
    }];
    let placed = |db: &vlie_salsa::VlieDatabase| {
        db.module_assignments()
            .expect("modules")
            .by_file(db)
            .clone()
    };
    let before = placed(&db);
    let (module, built) = with_temporary_sources(
        &mut vlie_salsa::AnalysisDraft::from_workspace(&db),
        &vfs,
        &layout,
        &create,
        |db, _, ids| {
            let modules = db.module_assignments().expect("modules");
            let build = db.default_build().expect("a synced build");
            (
                modules
                    .module_of(db, ids[0])
                    .map(|module| module.to_string()),
                build.builds(db, ids[0]),
            )
        },
    )
    .expect("a trial");
    assert_eq!(module.as_deref(), Some(":app"));
    assert!(built);
    assert_eq!(placed(&db), before);
}

/// A later trial gives a created path the id an earlier one gave it.
#[test]
fn a_temporary_create_keeps_the_id_it_is_given() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().canonicalize().expect("canonical root");
    std::fs::write(root.join("A.java"), "class A {}").expect("source");
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    let layout = bootstrap_workspace(&mut db, &mut vfs, &root).layout;
    let mut given = None;
    for _ in 0..2 {
        let create = [TemporarySource::Create {
            path: vlie_core::logical_path(&root.join("B.java")),
            text: Arc::from("class B {}"),
            file: given,
        }];
        let id = with_temporary_sources(
            &mut vlie_salsa::AnalysisDraft::from_workspace(&db),
            &vfs,
            &layout,
            &create,
            |_, _, ids| ids[0],
        )
        .expect("a trial");
        assert_eq!(*given.get_or_insert(id), id);
    }
}

/// Invalid and reserved preferred IDs are rejected by temporary creates, and
/// an unallocated sparse ID allocates a fresh compact ID instead of advancing
/// the VFS allocator.
#[test]
fn a_temporary_create_rejects_invalid_and_reserved_ids_and_bounds_sparse_ids() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().canonicalize().expect("canonical root");
    std::fs::write(root.join("A.java"), "class A {}").expect("source");
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    let layout = bootstrap_workspace(&mut db, &mut vfs, &root).layout;
    let target = vlie_core::logical_path(&root.join("B.java"));

    for bad in [
        vlie_salsa::FileId::INVALID,
        vlie_salsa::FileId::new(vlie_salsa::FileId::RESERVED_BIT),
        vlie_salsa::FileId::new(vlie_salsa::FileId::RESERVED_BIT | 11),
    ] {
        let create = [TemporarySource::Create {
            path: target.clone(),
            text: Arc::from("class B {}"),
            file: Some(bad),
        }];
        let err = with_temporary_sources(
            &mut vlie_salsa::AnalysisDraft::from_workspace(&db),
            &vfs,
            &layout,
            &create,
            |_, _, _| (),
        )
        .expect_err("invalid or reserved file id must be rejected");
        assert!(
            matches!(err, TemporarySourceError::InvalidFileId(id) if id == bad),
            "expected InvalidFileId({bad:?}), got {err:?}"
        );
    }

    // An unreserved sparse ID is never accepted into the allocator; a fresh
    // compact ID is assigned instead.
    let sparse_create = [TemporarySource::Create {
        path: target,
        text: Arc::from("class B {}"),
        file: Some(vlie_salsa::FileId::new(500_000_000)),
    }];
    let allocated = with_temporary_sources(
        &mut vlie_salsa::AnalysisDraft::from_workspace(&db),
        &vfs,
        &layout,
        &sparse_create,
        |_, _, ids| ids[0],
    )
    .expect("sparse unreserved ID falls back to fresh allocation");
    assert!(
        allocated.index() < 16,
        "allocator must not advance to unreserved sparse id, got {allocated}"
    );
}

/// The discovery callback preserves workspace-root order, leaves out copies
/// and pruned resources, and walks afresh on every invocation.
#[test]
fn discover_sources_rewalks_roots_in_order() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let first = root.join("first");
    let second = root.join("second");
    for directory in [first.join("src/main/resources"), second.clone()] {
        std::fs::create_dir_all(directory).unwrap();
    }
    let java = first.join("A.java");
    let duplicate = first.join("B.java");
    let kotlin = second.join("K.kt");
    std::fs::write(&java, "class A {}").unwrap();
    std::fs::write(&duplicate, "class A {}").unwrap();
    std::fs::write(
        first.join("src/main/resources/Fixture.java"),
        "class Fixture {}",
    )
    .unwrap();
    std::fs::write(&kotlin, "class K").unwrap();

    let mut discover =
        vlie_workspace::discover_sources(vec![second, first], Vfs::new().disk_reader());
    assert_eq!(discover(), [kotlin.clone(), java.clone()]);
    std::fs::remove_file(java).unwrap();
    assert_eq!(discover(), [kotlin, duplicate]);
}

/// A reconciliation over a database with no workspace has nothing to place;
/// it must not allocate source inputs even for an admissible disk file.
#[test]
fn reconcile_membership_without_workspace_has_no_effect() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    let path = root.join("A.kt");
    std::fs::write(&path, "class A").unwrap();
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    let file = vfs.intern_file(path, FileLanguage::Kotlin);
    let discovery = vlie_workspace::Discovery::of(&[root], &vfs.disk_reader());
    assert_eq!(
        vlie_workspace::reconcile_membership(&mut db, &mut vfs, &discovery, &[file]),
        vlie_workspace::ChangeSummary::default(),
    );
    assert!(db.workspace().is_none());
    assert!(db.lookup_file(file).is_none());
    assert_eq!(vfs.file_count(), 1);
}

/// A reconciliation accepts newly selected sources and retires absent
/// members directly, even when no events were supplied by a watcher.
#[test]
fn reconcile_membership_adds_and_retires_without_watcher_events() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    let removed = root.join("Old.java");
    let kept = root.join("Keep.kt");
    let new = root.join("Fresh.java");
    std::fs::write(&removed, "class Old {}").unwrap();
    std::fs::write(&kept, "class Keep").unwrap();
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, &root);
    let old_id = vfs.lookup(&removed).unwrap();
    let kept_id = vfs.lookup(&kept).unwrap();
    std::fs::remove_file(&removed).unwrap();
    std::fs::write(&new, "class Fresh {}").unwrap();

    let discovery = vlie_workspace::Discovery::of(&[root], &vfs.disk_reader());
    let summary = vlie_workspace::reconcile_membership(&mut db, &mut vfs, &discovery, &[]);
    let fresh_id = vfs.lookup(&new).unwrap();
    assert_eq!(summary.added, [fresh_id]);
    assert_eq!(summary.removed, [old_id]);
    assert!(summary.changed_membership());
    assert!(db.lookup_file(old_id).is_none());
    assert_eq!(
        db.lookup_file(fresh_id).unwrap().content(&db).as_ref(),
        "class Fresh {}"
    );
    assert_eq!(
        db.workspace().unwrap().files(&db).as_ref(),
        [fresh_id, kept_id]
    );
    assert_eq!(
        vlie_workspace::reconcile_membership(&mut db, &mut vfs, &discovery, &[]),
        vlie_workspace::ChangeSummary::default(),
    );
}

/// The temporary-source API rejects missing membership without invoking
/// analysis, even for an empty batch.
#[test]
fn temporary_sources_require_workspace_membership() {
    let db = vlie_salsa::VlieDatabase::new();
    let mut draft = vlie_salsa::AnalysisDraft::from_workspace(&db);
    let result: Result<(), _> = with_temporary_sources(
        &mut draft,
        &Vfs::new(),
        &vlie_workspace::SourceLayout::default(),
        &[],
        |_, _, _| panic!("a missing workspace cannot be analyzed"),
    );
    assert!(matches!(
        result,
        Err(TemporarySourceError::MissingWorkspace)
    ));
}

/// A failed temporary batch restores an earlier staged edit, both on
/// an absent source and when a creation targets an existing source.
#[test]
fn temporary_source_failures_restore_earlier_staged_edits() {
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    let file = vfs.intern_file("A.java", FileLanguage::Java);
    let path = vlie_core::logical_path(vfs.file_path(file));
    let before: Arc<str> = Arc::from("class A {}");
    vlie_salsa::apply_vfs_changes(
        &mut db,
        &[vlie_salsa::VfsChange::create(
            file,
            Arc::clone(&before),
            vlie_core::Language::Java,
            path.clone(),
            salsa::Durability::MEDIUM,
        )],
    );
    let workspace = vlie_salsa::Workspace::new(&db, Arc::from([file]));
    db.set_workspace(workspace);
    let missing = vfs.intern_file("Missing.kt", FileLanguage::Kotlin);
    let mut draft = vlie_salsa::AnalysisDraft::from_workspace(&db);
    for (failure, occupied) in [
        (TemporarySource::Delete(missing), false),
        (
            TemporarySource::Create {
                path: path.clone(),
                text: Arc::from("class B {}"),
                file: None,
            },
            true,
        ),
    ] {
        let changes = [
            TemporarySource::Edit {
                file,
                path: path.clone(),
                text: Arc::from("class Edited {}"),
            },
            failure,
        ];
        let result: Result<(), _> = with_temporary_sources(
            &mut draft,
            &vfs,
            &vlie_workspace::SourceLayout::default(),
            &changes,
            |_, _, _| panic!("a failed temporary batch cannot be analyzed"),
        );
        if occupied {
            assert!(matches!(
                result,
                Err(TemporarySourceError::OccupiedTarget(_))
            ));
        } else {
            assert!(
                matches!(result, Err(TemporarySourceError::MissingSource(id)) if id == missing)
            );
        }
        assert_eq!(
            draft
                .lookup_file(file)
                .unwrap()
                .content(draft.database())
                .as_ref(),
            before.as_ref()
        );
        assert_eq!(
            draft.workspace().unwrap().files(draft.database()).as_ref(),
            [file]
        );
    }
}

/// A snapshot's validated content identities decide copy membership. A
/// newly observed duplicate is removed only when a fresh discovery sees it.
#[test]
fn discovery_from_snapshot_reuses_the_validated_source_hashes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let first = root.join("A.java");
    let second = root.join("B.java");
    std::fs::write(&first, "class A {}").unwrap();
    std::fs::write(&second, "class B {}").unwrap();
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, &root);
    let first_id = vfs.lookup(&first).unwrap();
    let second_id = vfs.lookup(&second).unwrap();
    let snapshot = vfs.snapshot_for_scanner();
    std::fs::write(&second, "class A {}").unwrap();

    let captured = vlie_workspace::Discovery::from_snapshot(&root, &snapshot);
    let result = vlie_workspace::reconcile_membership(&mut db, &mut vfs, &captured, &[]);
    assert!(result.removed.is_empty());
    assert_eq!(
        db.workspace().unwrap().files(&db).as_ref(),
        [first_id, second_id]
    );
    let fresh = vlie_workspace::Discovery::of(&[root], &vfs.disk_reader());
    let result = vlie_workspace::reconcile_membership(&mut db, &mut vfs, &fresh, &[]);
    assert_eq!(result.removed, [second_id]);
    assert_eq!(db.workspace().unwrap().files(&db).as_ref(), [first_id]);
}

/// A successful staged source revision persists for the draft lifetime,
/// including a newly created source; it cannot change the owning workspace.
#[test]
fn staged_temporary_sources_persist_in_the_draft_only() {
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    let file = vfs.intern_file("A.java", FileLanguage::Java);
    let path = vlie_core::logical_path(vfs.file_path(file));
    let text: Arc<str> = Arc::from("class A {}");
    vlie_salsa::apply_vfs_changes(
        &mut db,
        &[vlie_salsa::VfsChange::create(
            file,
            Arc::clone(&text),
            vlie_core::Language::Java,
            path.clone(),
            salsa::Durability::MEDIUM,
        )],
    );
    let workspace = vlie_salsa::Workspace::new(&db, Arc::from([file]));
    db.set_workspace(workspace);
    let mut draft = vlie_salsa::AnalysisDraft::from_workspace(&db);
    let new_path = vlie_core::logical_path(&std::env::current_dir().unwrap().join("New.kt"));
    let changes = [
        TemporarySource::Edit {
            file,
            path,
            text: Arc::from("class Changed {}"),
        },
        TemporarySource::Create {
            path: new_path,
            text: Arc::from("class New"),
            file: None,
        },
    ];
    let (trial_vfs, new_ids) = vlie_workspace::stage_temporary_sources(
        &mut draft,
        &vfs,
        &vlie_workspace::SourceLayout::default(),
        &changes,
    )
    .unwrap();
    let [created] = new_ids.as_slice() else {
        panic!("expected one new source")
    };
    assert_eq!(trial_vfs.content(*created).as_ref(), "class New");
    assert_eq!(
        draft
            .lookup_file(*created)
            .unwrap()
            .content(draft.database())
            .as_ref(),
        "class New"
    );
    assert_eq!(
        draft
            .lookup_file(file)
            .unwrap()
            .content(draft.database())
            .as_ref(),
        "class Changed {}"
    );
    assert_eq!(
        draft.workspace().unwrap().files(draft.database()).as_ref(),
        [file, *created]
    );
    assert_eq!(
        db.lookup_file(file).unwrap().content(&db).as_ref(),
        text.as_ref()
    );
    assert!(db.lookup_file(*created).is_none());
    assert!(vfs.lookup(trial_vfs.file_path(*created)).is_none());
}
