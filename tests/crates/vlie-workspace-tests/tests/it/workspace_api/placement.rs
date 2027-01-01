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
