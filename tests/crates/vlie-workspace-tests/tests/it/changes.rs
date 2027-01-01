// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applying validated disk changes to the workspace: each change classified
//! by membership, and membership kept what a fresh bootstrap gives.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use salsa::Durability;
use vlie_salsa::{Db, Language, VfsChange, VlieDatabase};
use vlie_vfs::{
    ChangeEvent, ChangeKind, ChangePipeline, FileDurability, RawFileEvent, SourceRootId,
    SourceRootRegistry, Vfs,
};
use vlie_workspace::{
    ChangeSummary, Discovery, apply_disk_changes, apply_watch_changes, place_arrivals,
    reconcile_membership,
};

/// A pipeline over `root`'s bootstrapped VFS, with the database it feeds.
fn bootstrapped(root: &Path) -> (VlieDatabase, ChangePipeline) {
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, root);
    let mut registry = SourceRootRegistry::new();
    registry.add(
        root.to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    let (pipeline, _senders) = ChangePipeline::new(vfs, registry);
    (db, pipeline)
}

fn submit(pipeline: &ChangePipeline, path: &Path, kind: ChangeKind) {
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: Vfs::canonical_path(path),
        kind,
    }));
}

fn apply(db: &mut VlieDatabase, pipeline: &mut ChangePipeline, root: &Path) -> ChangeSummary {
    let changes = pipeline.drain();
    apply_watch_changes(db, pipeline.vfs_mut(), &[root.to_path_buf()], changes)
}

/// What a workspace file is, as the queries that scope analysis read it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Facts {
    path: PathBuf,
    module: Option<String>,
    compilation: Option<String>,
    unbuilt: bool,
    incomplete: bool,
    content: String,
}

/// Every workspace file's facts, sorted, so two databases over the same
/// tree compare equal exactly when they place every file alike.
fn facts(db: &VlieDatabase, vfs: &Vfs) -> Vec<Facts> {
    let workspace = db
        .workspace()
        .expect("a bootstrapped database has a workspace");
    let mut out: Vec<Facts> = workspace
        .files(db)
        .iter()
        .map(|&id| Facts {
            path: vfs.file_path(id).to_path_buf(),
            module: db
                .module_assignments()
                .and_then(|a| a.module_of(db, id))
                .map(|m| m.to_string()),
            compilation: db
                .file_compilations()
                .and_then(|c| c.compilation_of(db, id))
                .map(|c| format!("{}:{}", c.module, c.name)),
            unbuilt: db.default_build().is_some_and(|b| !b.builds(db, id)),
            incomplete: db
                .classpath_completeness()
                .is_some_and(|c| c.is_incomplete(db, id)),
            content: db
                .lookup_file(id)
                .expect("every listed file has an input")
                .content(db)
                .to_string(),
        })
        .collect();
    out.sort();
    out
}

fn fresh_facts(root: &Path) -> Vec<Facts> {
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, root);
    facts(&db, &vfs)
}

/// The workspace's files by path, in the order its file list holds them,
/// which decides which of two declarations of one type wins (REQ-8540).
fn listed_paths(db: &VlieDatabase, vfs: &Vfs) -> Vec<PathBuf> {
    db.workspace()
        .expect("a bootstrapped database has a workspace")
        .files(db)
        .iter()
        .map(|&id| vfs.file_path(id).to_path_buf())
        .collect()
}

fn fresh_listed_paths(root: &Path) -> Vec<PathBuf> {
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, root);
    listed_paths(&db, &vfs)
}

/// A synced model whose `:gen` and `:core` modules both compile `shared`,
/// which gives each of `shared`'s files a view, and whose `:app` module
/// compiles `app`.
fn synced_workspace(root: &Path) {
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temporary directory takes a directory");
        }
        std::fs::write(path, text).expect("the temporary directory takes a file");
    };
    write("shared/p/Shared.java", "package p; public class Shared {}");
    write("app/p/App.java", "package p; class App {}");
    let module = |id: &str, dir: &str| {
        format!(
            r#"{{"id": "{id}", "path": ".", "dependencies": [],
                "source_roots": [{{"path": "{dir}", "kind": "source", "language": "java"}}]}}"#
        )
    };
    let model = format!(
        r#"{{"version": 2, "modules": [{}, {}, {}]}}"#,
        module(":gen", "shared"),
        module(":core", "shared"),
        module(":app", "app"),
    );
    write(".vlie/project.json", &model);
}

#[test]
fn applies_creation_modification_and_deletion_and_syncs_workspace() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let kept_path = root.join("Kept.java");
    let deleted_path = root.join("Deleted.java");
    std::fs::write(&kept_path, "class Kept {}").unwrap();
    std::fs::write(&deleted_path, "class Deleted {}").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    let kept_id = pipeline.vfs().lookup(&kept_path).unwrap();
    let deleted_id = pipeline.vfs().lookup(&deleted_path).unwrap();
    // Canonicalize while the files still exist: a watcher reports the canonical
    // path it was watching, but `Path::canonicalize` fails once a file is gone.
    let kept_path = kept_path.canonicalize().unwrap();
    let deleted_path = deleted_path.canonicalize().unwrap();

    std::fs::write(&kept_path, "class Kept { int x; }").unwrap();
    std::fs::remove_file(&deleted_path).unwrap();
    let new_path = root.join("New.java");
    std::fs::write(&new_path, "class New {}").unwrap();
    submit(&pipeline, &kept_path, ChangeKind::Modified);
    submit(&pipeline, &deleted_path, ChangeKind::Deleted);
    submit(&pipeline, &new_path, ChangeKind::Created);

    let summary = apply(&mut db, &mut pipeline, root);

    assert_eq!(summary.removed, vec![deleted_id]);
    assert_eq!(summary.modified, vec![kept_id]);
    assert_eq!(summary.added.len(), 1);
    let new_id = summary.added[0];

    // REQ-8540: the kept file stays ahead of the added one.
    let workspace = db.workspace().unwrap();
    assert_eq!(workspace.files(&db).as_ref(), [kept_id, new_id]);

    let kept_sf = db.lookup_file(kept_id).unwrap();
    assert_eq!(kept_sf.content(&db).as_ref(), "class Kept { int x; }");
    assert!(db.lookup_file(deleted_id).is_none());
    assert_eq!(facts(&db, pipeline.vfs()), fresh_facts(root));
}

/// REQ-8265: a delete, create and write of an indexed file within one batch
/// coalesces to `Created`, and still counts as a modification of a file the
/// workspace held, never as an addition.
#[test]
fn a_replaced_indexed_file_counts_as_modified() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let path = root.join("Dep.java");
    std::fs::write(&path, "class Dep { static int value() { return 1; } }").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    let id = pipeline.vfs().lookup(&path).unwrap();

    std::fs::remove_file(&path).unwrap();
    std::fs::write(
        &path,
        "class Dep { static boolean value() { return true; } }",
    )
    .unwrap();
    submit(&pipeline, &path, ChangeKind::Deleted);
    submit(&pipeline, &path, ChangeKind::Created);
    submit(&pipeline, &path, ChangeKind::Modified);
    let summary = apply(&mut db, &mut pipeline, root);

    assert_eq!(summary.modified, vec![id]);
    assert!(summary.added.is_empty() && summary.removed.is_empty());
    assert_eq!(
        db.lookup_file(id).unwrap().content(&db).as_ref(),
        "class Dep { static boolean value() { return true; } }"
    );
}

/// REQ-8266, REQ-9907: a source created in a synced module, and one created
/// in a shared root, get the module, compilation and views a fresh load
/// gives them, so a working set keeps them.
#[test]
fn a_new_source_is_placed_as_a_fresh_load_places_it() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    synced_workspace(root);
    let (mut db, mut pipeline) = bootstrapped(root);

    let added_app = root.join("app/p/Added.java");
    let added_shared = root.join("shared/p/AddedShared.java");
    std::fs::write(&added_app, "package p; class Added {}").unwrap();
    std::fs::write(&added_shared, "package p; class AddedShared {}").unwrap();
    submit(&pipeline, &added_app, ChangeKind::Created);
    submit(&pipeline, &added_shared, ChangeKind::Created);
    let summary = apply(&mut db, &mut pipeline, root);

    // The shared file has a view for its second module.
    assert_eq!(summary.added.len(), 3, "{summary:?}");
    let app_id = pipeline.vfs().lookup(&added_app).unwrap();
    assert_eq!(
        db.module_assignments()
            .and_then(|a| a.module_of(&db, app_id))
            .as_deref(),
        Some(":app")
    );
    assert_eq!(facts(&db, pipeline.vfs()), fresh_facts(root));
}

/// REQ-9868, REQ-8266: sources placed ahead of their discovery are members
/// at once, under the module of the file beside them, and the discovery
/// then places them as a fresh load does, views included, and retires a
/// byte-identical copy it leaves out.
#[test]
fn an_arrival_placed_ahead_of_its_discovery_ends_as_a_fresh_load_places_it() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    synced_workspace(root);
    let (mut db, mut pipeline) = bootstrapped(root);

    let added = root.join("app/p/Added.java");
    let shared = root.join("shared/p/AddedShared.java");
    let copy = root.join("app/p/AppCopy.java");
    std::fs::write(&added, "package p; class Added {}").unwrap();
    std::fs::write(&shared, "package p; class AddedShared {}").unwrap();
    std::fs::write(&copy, "package p; class App {}").unwrap();
    for path in [&added, &shared, &copy] {
        submit(&pipeline, path, ChangeKind::Created);
    }
    let changes = pipeline.drain();
    let summary = apply_disk_changes(&mut db, pipeline.vfs(), changes);
    assert_eq!(summary.arrived.len(), 3, "{summary:?}");
    let placed = place_arrivals(&mut db, pipeline.vfs_mut(), &summary.arrived);
    assert_eq!(placed, summary.arrived);
    let listed = listed_paths(&db, pipeline.vfs());
    for path in [&added, &shared, &copy] {
        assert!(listed.contains(&Vfs::canonical_path(path)), "{listed:?}");
    }
    let added_id = pipeline.vfs().lookup(&added).unwrap();
    assert_eq!(
        db.module_assignments()
            .and_then(|a| a.module_of(&db, added_id))
            .as_deref(),
        Some(":app")
    );

    let discovery = Discovery::of(&[root.to_path_buf()], &pipeline.vfs().disk_reader());
    let reconciled =
        reconcile_membership(&mut db, pipeline.vfs_mut(), &discovery, &summary.arrived);
    let copy_id = pipeline.vfs().lookup(&copy).unwrap();
    assert_eq!(reconciled.removed, vec![copy_id], "{reconciled:?}");
    assert_eq!(reconciled.rejected, vec![copy_id]);
    assert_eq!(reconciled.added.len(), 1, "the shared file's view");
    assert!(reconciled.arrived.is_empty());
    assert!(db.lookup_file(copy_id).is_none());
    assert_eq!(facts(&db, pipeline.vfs()), fresh_facts(root));
    assert_eq!(listed_paths(&db, pipeline.vfs()), fresh_listed_paths(root));
}

/// REQ-8266: a shared source deleted and then restored gets back every view
/// it had, each in its compilation, as a fresh load gives them.
#[test]
fn a_restored_shared_source_gets_its_views_back() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    synced_workspace(root);
    let (mut db, mut pipeline) = bootstrapped(root);
    let shared = Vfs::canonical_path(&root.join("shared/p/Shared.java"));
    let ids = pipeline
        .vfs()
        .ids_of(pipeline.vfs().lookup(&shared).unwrap());
    assert_eq!(ids.len(), 2, "one view for the second module");
    let before = facts(&db, pipeline.vfs());

    std::fs::remove_file(&shared).unwrap();
    submit(&pipeline, &shared, ChangeKind::Deleted);
    let summary = apply(&mut db, &mut pipeline, root);
    assert_eq!(summary.removed, ids);
    assert!(ids.iter().all(|&id| db.lookup_file(id).is_none()));

    std::fs::write(&shared, "package p; public class Shared { int x; }").unwrap();
    submit(&pipeline, &shared, ChangeKind::Created);
    let summary = apply(&mut db, &mut pipeline, root);
    assert_eq!(summary.added, ids, "the same file and view ids come back");
    for &id in &ids {
        assert_eq!(
            db.lookup_file(id).unwrap().content(&db).as_ref(),
            "package p; public class Shared { int x; }"
        );
    }
    let after = facts(&db, pipeline.vfs());
    assert_eq!(after, fresh_facts(root));
    assert_eq!(after.len(), before.len());
}

/// REQ-9760: a source under a resources directory and a byte-identical copy
/// of an indexed file, which bootstrap leaves out, stay out when they
/// arrive, and the VFS marks them so a scanner pass skips them.
#[test]
fn a_source_bootstrap_would_skip_is_rejected() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("src/main/java/p")).unwrap();
    std::fs::create_dir_all(root.join("src/test/resources")).unwrap();
    std::fs::write(root.join("src/main/java/p/A.java"), "package p; class A {}").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    let before = facts(&db, pipeline.vfs());

    let resource = root.join("src/test/resources/Bad.java");
    std::fs::write(&resource, "class Bad { int x = ; }").unwrap();
    let copy = root.join("src/main/java/p/ACopy.java");
    std::fs::write(&copy, "package p; class A {}").unwrap();
    submit(&pipeline, &resource, ChangeKind::Created);
    submit(&pipeline, &copy, ChangeKind::Created);
    let summary = apply(&mut db, &mut pipeline, root);

    assert!(summary.added.is_empty(), "{summary:?}");
    assert_eq!(summary.rejected.len(), 2);
    for id in &summary.rejected {
        assert!(pipeline.vfs().is_deleted(*id));
        assert!(db.lookup_file(*id).is_none());
    }
    assert_eq!(facts(&db, pipeline.vfs()), before);
    assert_eq!(before, fresh_facts(root));
}

/// REQ-8259: a deletion the VFS reports and the pipeline accepts removes the
/// Salsa file once, and the same report again removes nothing.
#[test]
fn a_reported_deletion_removes_the_salsa_file_exactly_once() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let path = root.join("Gone.java");
    std::fs::write(&path, "class Gone {}").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    let id = pipeline.vfs().lookup(&path).unwrap();
    let path = Vfs::canonical_path(&path);

    std::fs::remove_file(&path).unwrap();
    let event = pipeline
        .vfs()
        .notify_disk_change(&path, ChangeKind::Deleted)
        .unwrap();
    pipeline.submit(event);
    let summary = apply(&mut db, &mut pipeline, root);
    assert_eq!(summary.removed, vec![id]);
    assert!(db.lookup_file(id).is_none());
    assert!(!db.workspace().unwrap().files(&db).contains(&id));

    let again = pipeline
        .vfs()
        .notify_disk_change(&path, ChangeKind::Deleted)
        .unwrap();
    pipeline.submit(again);
    let summary = apply(&mut db, &mut pipeline, root);
    assert!(summary.removed.is_empty());
}

/// REQ-7029, SPC-0150: a byte-identical copy that bootstrap orders ahead of
/// an indexed file displaces it, in either arrival order, so the workspace
/// lists what a fresh bootstrap lists, in its order.
#[test]
fn a_byte_identical_copy_displaces_as_a_fresh_bootstrap_does() {
    for first in ["Z.java", "A.java"] {
        let second = if first == "Z.java" {
            "A.java"
        } else {
            "Z.java"
        };
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let dir = root.join("src/main/java/p");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Main.java"), "package p; class Main {}").unwrap();
        std::fs::write(dir.join(first), "package p; class Same {}").unwrap();
        let (mut db, mut pipeline) = bootstrapped(root);

        let arriving = dir.join(second);
        std::fs::write(&arriving, "package p; class Same {}").unwrap();
        submit(&pipeline, &arriving, ChangeKind::Created);
        let summary = apply(&mut db, &mut pipeline, root);

        assert_eq!(
            listed_paths(&db, pipeline.vfs()),
            fresh_listed_paths(root),
            "{first} indexed, then {second} arrived: {summary:?}"
        );
        assert_eq!(facts(&db, pipeline.vfs()), fresh_facts(root));
        let kept = Vfs::canonical_path(&dir.join("A.java"));
        assert!(
            listed_paths(&db, pipeline.vfs()).contains(&kept),
            "the copy first in discovery order is kept"
        );
    }
}

/// REQ-7029: once the copy that displaced a file is deleted, the displaced
/// file is selected again and comes back, as a fresh bootstrap gives it.
#[test]
fn deleting_the_kept_copy_restores_the_displaced_one() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let dir = root.join("src/main/java/p");
    std::fs::create_dir_all(&dir).unwrap();
    let z = dir.join("Z.java");
    std::fs::write(&z, "package p; class Same {}").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    let z_id = pipeline.vfs().lookup(&z).unwrap();

    let a = dir.join("A.java");
    std::fs::write(&a, "package p; class Same {}").unwrap();
    submit(&pipeline, &a, ChangeKind::Created);
    let summary = apply(&mut db, &mut pipeline, root);
    assert_eq!(summary.removed, vec![z_id]);
    assert!(db.lookup_file(z_id).is_none());

    let a = Vfs::canonical_path(&a);
    std::fs::remove_file(&a).unwrap();
    submit(&pipeline, &a, ChangeKind::Deleted);
    let summary = apply(&mut db, &mut pipeline, root);
    assert_eq!(summary.added, vec![z_id], "{summary:?}");
    assert_eq!(listed_paths(&db, pipeline.vfs()), fresh_listed_paths(root));
    assert_eq!(facts(&db, pipeline.vfs()), fresh_facts(root));
}

/// REQ-8259, REQ-8266: a file with a Salsa input of its own but outside the
/// workspace's file list, as an editor opens one, is placed when it changes
/// on disk, never modified as though it were a member.
#[test]
fn a_salsa_input_outside_the_file_list_is_placed_not_modified() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    synced_workspace(root);
    let (mut db, mut pipeline) = bootstrapped(root);

    let path = root.join("app/p/Opened.java");
    std::fs::write(&path, "package p; class Opened {}").unwrap();
    let file = pipeline
        .vfs_mut()
        .intern_file(path.clone(), vlie_vfs::FileLanguage::Java);
    vlie_salsa::apply_vfs_changes(
        &mut db,
        &[VfsChange::create(
            file,
            Arc::from("package p; class Opened {}"),
            Language::Java,
            vlie_core::logical_path(&path),
            Durability::LOW,
        )],
    );
    pipeline.vfs_mut().load_file(file).unwrap();

    std::fs::write(&path, "package p; class Opened { int x; }").unwrap();
    submit(&pipeline, &path, ChangeKind::Modified);
    let summary = apply(&mut db, &mut pipeline, root);
    assert!(summary.modified.is_empty(), "{summary:?}");
    assert_eq!(summary.added, vec![file]);
    assert_eq!(
        db.module_assignments()
            .and_then(|a| a.module_of(&db, file))
            .as_deref(),
        Some(":app")
    );
    assert_eq!(facts(&db, pipeline.vfs()), fresh_facts(root));
}

/// REQ-8259, REQ-8266: a rename chain in one batch, `B` to `C` and `A` to
/// `B`, leaves `B` with `A`'s text and `C` with `B`'s, each in the
/// workspace once, as a fresh bootstrap gives them.
#[test]
fn a_rename_chain_reaches_both_destinations() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    synced_workspace(root);
    let dir = root.join("shared/p");
    std::fs::write(dir.join("A.java"), "package p; class A {}").unwrap();
    std::fs::write(dir.join("B.java"), "package p; class B {}").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    let a = Vfs::canonical_path(&dir.join("A.java"));
    let b = Vfs::canonical_path(&dir.join("B.java"));
    let c = dir.join("C.java");

    std::fs::rename(&b, &c).unwrap();
    std::fs::rename(&a, &b).unwrap();
    submit(&pipeline, &b, ChangeKind::Deleted);
    submit(&pipeline, &c, ChangeKind::Created);
    submit(&pipeline, &a, ChangeKind::Deleted);
    submit(&pipeline, &b, ChangeKind::Created);
    apply(&mut db, &mut pipeline, root);

    let vfs = pipeline.vfs();
    for (path, text) in [(&b, "package p; class A {}"), (&c, "package p; class B {}")] {
        let file = vfs.lookup(path).unwrap();
        let ids = vfs.ids_of(file);
        assert_eq!(ids.len(), 2, "{} keeps a view", path.display());
        for id in ids {
            assert_eq!(db.lookup_file(id).unwrap().content(&db).as_ref(), text);
        }
    }
    assert_eq!(facts(&db, vfs), fresh_facts(root));
}

/// The source directory of a convention project under `root`, holding
/// `Main.java`.
fn convention_sources(root: &Path) -> PathBuf {
    let dir = root.join("src/main/java/p");
    std::fs::create_dir_all(&dir).expect("the temporary directory takes a directory");
    std::fs::write(dir.join("Main.java"), "package p; class Main {}")
        .expect("the temporary directory takes a file");
    dir
}

/// The id bootstrap gave `path`. A miss reports what bootstrap listed, what a
/// second one lists and what the disk holds, which tell a file the walk or
/// the read dropped from one taken for a copy.
fn indexed(db: &VlieDatabase, vfs: &Vfs, root: &Path, path: &Path) -> vlie_vfs::FileId {
    vfs.lookup(path).unwrap_or_else(|| {
        panic!(
            "bootstrap left {} out\nlisted: {:?}\nlisted again: {:?}\non disk: {:?}",
            path.display(),
            listed_paths(db, vfs),
            fresh_listed_paths(root),
            std::fs::read_to_string(path),
        )
    })
}

/// REQ-7029, REQ-8266: an edit that makes an indexed file a byte-identical
/// copy of an earlier one retires it, and an edit to the kept file that
/// ends the match brings it back, each as a fresh bootstrap of the same
/// disk places the files.
#[test]
fn an_edit_that_forms_or_breaks_a_copy_group_matches_a_fresh_bootstrap() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let dir = convention_sources(root);
    let (a, z) = (dir.join("A.java"), dir.join("Z.java"));
    std::fs::write(&a, "package p; class Same {}").unwrap();
    std::fs::write(&z, "package p; class Other {}").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    let z_id = indexed(&db, pipeline.vfs(), root, &z);

    std::fs::write(&z, "package p; class Same {}").unwrap();
    submit(&pipeline, &z, ChangeKind::Modified);
    let formed = apply(&mut db, &mut pipeline, root);
    assert_eq!(formed.removed, vec![z_id], "{formed:?}");
    assert_eq!(listed_paths(&db, pipeline.vfs()), fresh_listed_paths(root));
    assert_eq!(facts(&db, pipeline.vfs()), fresh_facts(root));

    std::fs::write(&a, "package p; class Changed {}").unwrap();
    submit(&pipeline, &a, ChangeKind::Modified);
    let broken = apply(&mut db, &mut pipeline, root);
    assert_eq!(broken.added, vec![z_id], "{broken:?}");
    assert_eq!(listed_paths(&db, pipeline.vfs()), fresh_listed_paths(root));
    assert_eq!(facts(&db, pipeline.vfs()), fresh_facts(root));
}

/// REQ-7029: a copy bootstrap itself left out comes back when an edit to
/// the kept file ends the match, though no event ever named the copy.
#[test]
fn editing_a_file_bootstrap_kept_restores_the_copy_it_left_out() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let dir = convention_sources(root);
    let (a, z) = (dir.join("A.java"), dir.join("Z.java"));
    std::fs::write(&a, "package p; class Same {}").unwrap();
    std::fs::write(&z, "package p; class Same {}").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    assert!(pipeline.vfs().lookup(&z).is_none(), "bootstrap left Z out");

    std::fs::write(&a, "package p; class Changed {}").unwrap();
    submit(&pipeline, &a, ChangeKind::Modified);
    let summary = apply(&mut db, &mut pipeline, root);
    let z_id = pipeline.vfs().lookup(&z).expect("the copy is indexed");
    assert_eq!(summary.added, vec![z_id], "{summary:?}");
    assert_eq!(listed_paths(&db, pipeline.vfs()), fresh_listed_paths(root));
    assert_eq!(facts(&db, pipeline.vfs()), fresh_facts(root));
}

/// REQ-8266: an indexed file that an editor holds when an earlier
/// byte-identical copy arrives stays a member and waits, and leaves in the
/// reconciliation that follows the editor's close.
#[test]
fn a_displaced_member_an_editor_holds_waits_and_leaves_once_closed() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let dir = convention_sources(root);
    let z = dir.join("Z.java");
    std::fs::write(&z, "package p; class Same {}").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    let z_id = pipeline.vfs().lookup(&z).unwrap();
    pipeline
        .vfs_mut()
        .set_overlay(z_id, "package p; class Same {}");

    let a = dir.join("A.java");
    std::fs::write(&a, "package p; class Same {}").unwrap();
    submit(&pipeline, &a, ChangeKind::Created);
    let summary = apply(&mut db, &mut pipeline, root);
    assert!(db.lookup_file(z_id).is_some(), "an open member stays");
    assert_eq!(summary.arrived, vec![z_id], "{summary:?}");

    assert_eq!(
        pipeline.vfs_mut().remove_overlay(z_id).unwrap(),
        vlie_vfs::OverlayRemoval::Reloaded
    );
    let discovery = Discovery::of(&[root.to_path_buf()], &pipeline.vfs().disk_reader());
    let closed = reconcile_membership(&mut db, pipeline.vfs_mut(), &discovery, &summary.arrived);
    assert_eq!(closed.removed, vec![z_id], "{closed:?}");
    assert_eq!(closed.rejected, vec![z_id], "discovery leaves it out");
    assert!(closed.arrived.is_empty());
    assert_eq!(listed_paths(&db, pipeline.vfs()), fresh_listed_paths(root));
}

/// REQ-8540, REQ-9857: a reconciliation that moves a file placed ahead of
/// its discovery to its place in bootstrap's order says so, though no file
/// joined or left, because the order decides which declaration wins.
#[test]
fn a_reconciliation_that_only_reorders_the_list_reports_it() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let dir = convention_sources(root);
    std::fs::write(dir.join("Z.java"), "package p; class Same { int z; }").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);

    let a = dir.join("A.java");
    std::fs::write(&a, "package p; class Same { int a; }").unwrap();
    submit(&pipeline, &a, ChangeKind::Created);
    let changes = pipeline.drain();
    let summary = apply_disk_changes(&mut db, pipeline.vfs(), changes);
    place_arrivals(&mut db, pipeline.vfs_mut(), &summary.arrived);
    let provisional = listed_paths(&db, pipeline.vfs());
    assert_ne!(provisional, fresh_listed_paths(root), "A waits at the end");

    let discovery = Discovery::of(&[root.to_path_buf()], &pipeline.vfs().disk_reader());
    let reconciled =
        reconcile_membership(&mut db, pipeline.vfs_mut(), &discovery, &summary.arrived);
    assert!(reconciled.added.is_empty() && reconciled.removed.is_empty());
    assert!(reconciled.rearranged, "{reconciled:?}");
    assert!(reconciled.changed_membership());
    assert_eq!(listed_paths(&db, pipeline.vfs()), fresh_listed_paths(root));

    let again = reconcile_membership(&mut db, pipeline.vfs_mut(), &discovery, &[]);
    assert!(!again.rearranged, "a settled workspace changes nothing");
}

/// REQ-8266: a discovery that can't read a directory leaves the members
/// under it in the workspace while an unrelated file arrives, because an
/// unreadable directory is no evidence that its files are gone.
#[cfg(unix)]
#[test]
fn an_unreadable_directory_keeps_its_members() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let dir = convention_sources(root);
    let sibling = root.join("src/main/java/q");
    std::fs::create_dir_all(&sibling).unwrap();
    let kept = sibling.join("Kept.java");
    std::fs::write(&kept, "package q; class Kept {}").unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);
    let kept_id = pipeline.vfs().lookup(&kept).unwrap();

    let readable = std::fs::metadata(&sibling).unwrap().permissions();
    std::fs::set_permissions(&sibling, std::fs::Permissions::from_mode(0o000)).unwrap();
    // A user the permissions don't bind, such as root, reads it anyway.
    let bound = std::fs::read_dir(&sibling).is_err();
    let added = dir.join("Added.java");
    std::fs::write(&added, "package p; class Added {}").unwrap();
    submit(&pipeline, &added, ChangeKind::Created);
    let summary = apply(&mut db, &mut pipeline, root);
    std::fs::set_permissions(&sibling, readable).unwrap();
    if !bound {
        return;
    }

    assert!(
        summary.unread.contains(&Vfs::canonical_path(&sibling)),
        "{summary:?}"
    );
    assert!(summary.removed.is_empty(), "{summary:?}");
    assert!(db.lookup_file(kept_id).is_some());
    let listed = listed_paths(&db, pipeline.vfs());
    assert!(listed.contains(&Vfs::canonical_path(&kept)), "{listed:?}");
    assert!(listed.contains(&Vfs::canonical_path(&added)), "{listed:?}");
    assert_eq!(listed, fresh_listed_paths(root));
}

/// A selected source can disappear after discovery, including when its parent
/// directory is replaced by a file. Neither cold nor retained installation
/// treats its absence as incomplete source contents.
#[test]
fn a_source_that_disappears_after_discovery_is_absent() {
    for replace_parent in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (mut db, mut pipeline) = bootstrapped(&root);
        let parent = root.join("sources");
        std::fs::create_dir(&parent).unwrap();
        let path = parent.join("A.java");
        std::fs::write(&path, "class A {}").unwrap();
        let reader = pipeline.vfs().disk_reader();
        let discovered = vlie_workspace::discover_workspace(&root, &reader);
        let discovery = Discovery::of(std::slice::from_ref(&root), &reader);
        assert_eq!(discovered.file_count(), 1);
        std::fs::remove_file(&path).unwrap();
        if replace_parent {
            std::fs::remove_dir(&parent).unwrap();
            std::fs::write(&parent, "replacement").unwrap();
        }

        let summary = reconcile_membership(&mut db, pipeline.vfs_mut(), &discovery, &[]);
        assert!(summary.unread.is_empty(), "{summary:?}");
        assert!(summary.added.is_empty());
        let mut cold_db = VlieDatabase::new();
        let mut cold_vfs = Vfs::new();
        let report = vlie_workspace::apply_workspace_scan(
            &mut cold_db,
            &mut cold_vfs,
            discovered.read(&reader, || {}),
        );
        assert!(report.files_indexed.is_empty());
        assert!(report.layout.unread_paths().next().is_none());
    }
}

/// REQ-1089: a source over the size limit is interned by neither bootstrap
/// nor a later discovery, and is indexed once it shrinks within the limit.
#[test]
fn a_file_over_the_size_limit_is_never_indexed() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let dir = convention_sources(root);
    let big = dir.join("Big.java");
    let padding = "/* padding */ ".repeat(8);
    std::fs::write(&big, format!("package p; class Big {{}} {padding}")).unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new().with_max_file_size(64);
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, root);
    assert!(vfs.lookup(&big).is_none(), "bootstrap interned it");
    let (mut pipeline, _senders) = ChangePipeline::new(vfs, SourceRootRegistry::new());

    let small = dir.join("Small.java");
    std::fs::write(&small, "package p; class Small {}").unwrap();
    submit(&pipeline, &small, ChangeKind::Created);
    submit(&pipeline, &big, ChangeKind::Modified);
    let summary = apply(&mut db, &mut pipeline, root);
    assert_eq!(summary.added.len(), 1, "{summary:?}");
    assert!(
        pipeline.vfs().lookup(&big).is_none(),
        "a discovery interned it"
    );

    std::fs::write(&big, "package p; class Big {}").unwrap();
    submit(&pipeline, &big, ChangeKind::Modified);
    let summary = apply(&mut db, &mut pipeline, root);
    let big_id = pipeline.vfs().lookup(&big).expect("it fits now");
    assert_eq!(summary.added, vec![big_id], "{summary:?}");
}

/// A project reached through a symlinked directory, as `/var` reaches
/// `/private/var` on macOS, whose model names a class directory through that
/// link, still resolves the class in the edited file.
#[cfg(unix)]
#[test]
fn a_class_directory_stays_on_the_classpath_after_an_edit_through_a_symlink() {
    let tmp = tempfile::TempDir::new().unwrap();
    let real = tmp.path().join("real");
    let link = tmp.path().join("link");
    for dir in ["classes", "src", ".vlie"] {
        std::fs::create_dir_all(real.join(dir)).unwrap();
    }
    std::os::unix::fs::symlink(&real, &link).unwrap();
    // `public class Lib extends java.lang.Object`, with no members.
    let class_file: &[u8] = b"\xca\xfe\xba\xbe\x00\x00\x00\x41\x00\x05\
        \x07\x00\x02\x01\x00\x03Lib\x07\x00\x04\x01\x00\x10java/lang/Object\
        \x00\x21\x00\x01\x00\x03\x00\x00\x00\x00\x00\x00\x00\x00";
    std::fs::write(real.join("classes/Lib.class"), class_file).unwrap();
    let classes = link.join("classes");
    let model = format!(
        r#"{{"version":3,"modules":[{{"id":":app","path":".",
        "source_roots":[{{"path":"src","kind":"source","language":"java"}}],
        "dependencies":[{{"id":"lib","group":"g","artifact":"lib","version":"1",
        "path":"{}"}}]}}]}}"#,
        classes.display()
    );
    std::fs::write(real.join(".vlie/project.json"), model).unwrap();
    let source = link.join("src/Use.java");
    std::fs::write(&source, "class Use { Lib lib; }").unwrap();

    let (mut db, mut pipeline) = bootstrapped(&link);
    let warnings = vlie_workspace::bootstrap_classpath(&mut db, &link);
    assert!(warnings.is_empty(), "{warnings:?}");
    let id = pipeline.vfs().lookup(&source).unwrap();
    // What analyzing `Use.java` reports: nothing while `Lib` resolves.
    let reported = |db: &VlieDatabase| -> Vec<String> {
        vlie_analysis::all_diagnostics(db, db.lookup_file(id).unwrap())
            .iter()
            .map(|d| format!("{} {}", d.code(), d.message()))
            .collect()
    };
    assert_eq!(reported(&db), Vec::<String>::new(), "before the edit");

    std::fs::write(&source, "class Use { Lib lib; int edited; }").unwrap();
    submit(&pipeline, &source, ChangeKind::Modified);
    let summary = apply(&mut db, &mut pipeline, &link);

    assert_eq!(summary.modified, vec![id]);
    assert_eq!(reported(&db), Vec::<String>::new(), "after the edit");
}

/// A source root that holds a file and a symlink to it interns one source
/// file, so no declaration in it is reported as a duplicate.
#[cfg(unix)]
#[test]
fn a_file_and_a_symlink_to_it_in_one_root_are_one_source_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let target = root.join("A.java");
    std::fs::write(&target, "package p; class A {}").unwrap();
    std::os::unix::fs::symlink(&target, root.join("Alias.java")).unwrap();

    let (db, pipeline) = bootstrapped(root);
    let vfs = pipeline.vfs();
    let id = vfs.lookup(&target).expect("the target is interned");
    assert_eq!(vfs.lookup(&root.join("Alias.java")), Some(id));
    assert_eq!(vfs.file_count(), 1);
    let reported: Vec<String> = vlie_analysis::all_diagnostics(&db, db.lookup_file(id).unwrap())
        .iter()
        .map(|d| format!("{} {}", d.code(), d.message()))
        .collect();
    assert_eq!(reported, Vec::<String>::new());
}

#[test]
fn rejected_provisional_arrival_clears_metadata_and_overlay_keeps_low_durability() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("src/main/java/p")).unwrap();
    std::fs::create_dir_all(root.join("src/test/resources")).unwrap();
    std::fs::write(
        root.join("src/main/java/p/Existing.java"),
        "package p; class Existing {}",
    )
    .unwrap();
    let (mut db, mut pipeline) = bootstrapped(root);

    // Provisionally place an arriving file under an excluded resource directory,
    // then reconcile and verify provisional module/compilation metadata is cleared.
    let ignored = root.join("src/test/resources/Ignored.java");
    std::fs::write(&ignored, "package p; class Ignored {}").unwrap();
    submit(&pipeline, &ignored, ChangeKind::Created);
    let changes = pipeline.drain();
    let disk_summary = vlie_workspace::apply_disk_changes(&mut db, pipeline.vfs_mut(), changes);
    assert_eq!(disk_summary.arrived.len(), 1);
    let arrived_ignored = disk_summary.arrived[0];
    let _ = vlie_workspace::place_arrivals(&mut db, pipeline.vfs_mut(), &disk_summary.arrived);
    let discovery = vlie_workspace::Discovery::of(
        std::slice::from_ref(&root.to_path_buf()),
        &pipeline.vfs().disk_reader(),
    );
    let reconciled = vlie_workspace::reconcile_membership(
        &mut db,
        pipeline.vfs_mut(),
        &discovery,
        &disk_summary.arrived,
    );
    assert_eq!(reconciled.rejected, vec![arrived_ignored], "{reconciled:?}");
    assert!(
        db.module_assignments()
            .unwrap()
            .by_file(&db)
            .get(&arrived_ignored)
            .is_none()
    );
    assert!(
        db.file_compilations()
            .unwrap()
            .by_file(&db)
            .get(&arrived_ignored)
            .is_none()
    );

    // Provisionally placed arrival in a shared two-compilation root that gains
    // an editor overlay before `reconcile_membership` runs must still receive
    // its second compilation view holding the overlay text.
    let tmp2 = tempfile::TempDir::new().unwrap();
    let root2 = tmp2.path();
    synced_workspace(root2);
    let shared_dir = root2.join("shared/p");
    std::fs::write(
        shared_dir.join("Existing.java"),
        "package p; class Existing {}",
    )
    .unwrap();
    let (mut db2, mut pipeline2) = bootstrapped(root2);
    let arrived = shared_dir.join("Overlaid.java");
    std::fs::write(&arrived, "package p; class Overlaid {}").unwrap();
    submit(&pipeline2, &arrived, ChangeKind::Created);
    let changes2 = pipeline2.drain();
    let disk2 = vlie_workspace::apply_disk_changes(&mut db2, pipeline2.vfs_mut(), changes2);
    assert_eq!(disk2.arrived.len(), 1);
    let arrived_id = disk2.arrived[0];
    let _ = vlie_workspace::place_arrivals(&mut db2, pipeline2.vfs_mut(), &disk2.arrived);
    pipeline2.vfs_mut().set_overlay(
        arrived_id,
        Arc::from("package p; class Overlaid { int x; }"),
    );
    let discovery2 = vlie_workspace::Discovery::of(
        std::slice::from_ref(&root2.to_path_buf()),
        &pipeline2.vfs().disk_reader(),
    );
    let summary = vlie_workspace::reconcile_membership(
        &mut db2,
        pipeline2.vfs_mut(),
        &discovery2,
        &disk2.arrived,
    );
    let ids = pipeline2.vfs().ids_of(arrived_id);
    assert_eq!(ids.len(), 2, "{summary:?}");
    for id in ids {
        assert!(db2.lookup_file(id).is_some());
    }
}

#[test]
fn temporary_sources_batch_delete_and_create_restores_workspace() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    synced_workspace(root);
    let app_a = root.join("app/p/A.java");
    let app_b = root.join("app/p/B.java");
    std::fs::write(&app_a, "package p; class A {}").unwrap();
    std::fs::write(&app_b, "package p; class B {}").unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let layout = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, root).layout;
    let before = facts(&db, &vfs);
    let before_paths = listed_paths(&db, &vfs);
    let id_a = vfs.lookup(&app_a).unwrap();
    let id_b = vfs.lookup(&app_b).unwrap();

    let extra = root.join("outside_root/Extra.java");
    let edits = [
        vlie_workspace::TemporarySource::Delete(id_a),
        vlie_workspace::TemporarySource::Delete(id_b),
        vlie_workspace::TemporarySource::Create {
            path: vlie_core::logical_path(&extra),
            text: Arc::from("class Extra {}"),
            file: None,
        },
    ];
    let mut draft = vlie_salsa::AnalysisDraft::from_workspace(&db);
    let inside_paths =
        vlie_workspace::with_temporary_sources(&mut draft, &vfs, &layout, &edits, |db, vfs, _| {
            let paths = listed_paths(db, vfs);
            assert!(!paths.contains(&Vfs::canonical_path(&app_a)));
            assert!(!paths.contains(&Vfs::canonical_path(&app_b)));
            assert!(paths.iter().any(|p| p.ends_with("Extra.java")));
            paths
        })
        .unwrap();
    assert!(inside_paths.iter().any(|p| p.ends_with("Extra.java")));
    assert_eq!(listed_paths(&db, &vfs), before_paths);
    assert_eq!(facts(&db, &vfs), before);
    assert_eq!(listed_paths(draft.database(), &vfs), before_paths);
    assert_eq!(facts(draft.database(), &vfs), before);
}
