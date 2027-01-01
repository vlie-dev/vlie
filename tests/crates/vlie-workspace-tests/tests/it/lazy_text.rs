// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for on-demand source text loading behind a known
//! `ContentHash` (`REQ-8304`, `REQ-1160`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use salsa::Durability;
use vlie_analysis::{DriverError, Jobs, Schedule, diagnostics_for};
use vlie_core::{ContentHash, FileId, Language};
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{
    AvailabilityLevel, Db as _, LazyText, TextLoad, TextLoader, VfsChange, VlieDatabase, Workspace,
    apply_vfs_changes,
};
use vlie_vfs::{
    ChangeEvent, ChangeKind, ChangePipeline, FileDurability, FileLanguage, LazyTextError,
    RawFileEvent, SourceEncoding, SourceRootId, SourceRootRegistry, Vfs,
};
use vlie_workspace::{
    Discovery, SourceLayout, TemporarySource, apply_disk_changes, bootstrap_workspace,
    intern_lazy_into_db, place_arrivals, reconcile_membership, with_temporary_sources,
};

fn write_bytes(root: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create test fixture parent directory");
    }
    std::fs::write(&path, bytes).expect("write test fixture file");
    Vfs::canonical_path(&path)
}

fn pipeline_for(root: &Path, vfs: Vfs) -> (ChangePipeline, vlie_vfs::PipelineSenders) {
    let mut registry = SourceRootRegistry::new();
    registry.add(
        root.to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    ChangePipeline::new(vfs, registry)
}

/// Build a fresh lazy database mirroring `eager_db` / `eager_vfs` with only
/// `(path, language, content_hash)` — zero source text loaded.
fn build_lazy_mirror(
    root: &Path,
    ascii_dir: &Path,
    eager_db: &VlieDatabase,
    eager_vfs: &Vfs,
    eager_ids: &[FileId],
) -> (VlieDatabase, ChangePipeline, Vec<FileId>) {
    let mut lazy_vfs = Vfs::new();
    lazy_vfs.set_source_encodings([(
        ascii_dir.to_path_buf(),
        SourceEncoding::javac(Some("US-ASCII")),
    )]);
    let (mut pipeline, senders) = pipeline_for(root, lazy_vfs);
    let mut lazy_db = VlieDatabase::new();
    let mut lazy_ids = Vec::with_capacity(eager_ids.len());
    for &eager_id in eager_ids {
        let path = eager_vfs.file_path(eager_id).to_path_buf();
        let lang = eager_vfs.language(eager_id);
        let hash = eager_db
            .lookup_file(eager_id)
            .expect("eager workspace file must exist in db")
            .content_hash(eager_db);
        let lazy_id = pipeline
            .vfs_mut()
            .intern_lazy(&path, lang, hash, None)
            .expect("eager file hash must be known");
        intern_lazy_into_db(
            &mut lazy_db,
            pipeline.vfs_mut(),
            lazy_id,
            hash,
            senders.disk.clone(),
        )
        .expect("lazy mirror registration must succeed");
        lazy_ids.push(lazy_id);
    }
    let ws = Workspace::new(&lazy_db, Arc::from(lazy_ids.as_slice()));
    lazy_db.set_workspace(ws);
    lazy_db.set_availability(AvailabilityLevel::FullSemantic);
    (lazy_db, pipeline, lazy_ids)
}

/// REQ-8304, REQ-1160: a database whose files have known hashes and no loaded
/// text skips reading files when persisted indexes satisfy queries, and once
/// full analysis runs produces full `ItemTree`s, `UnitReport`s, and diagnostics
/// identical to an eager database across both serial and parallel execution,
/// Java, Kotlin, and non-UTF-8 encodings (including undecodable bytes).
#[test]
fn lazy_database_matches_eager_analysis_and_skips_reads_on_persisted_hits() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let ascii_dir = root.join("ascii");

    let java_lib = write_bytes(
        &root,
        "src/Lib.java",
        b"package demo;\npublic class Lib { public static int value() { return 1; } }\n",
    );
    let java_use = write_bytes(
        &root,
        "src/Use.java",
        b"package demo;\npublic class Use { int bad() { return true; } int ok() { return Lib.value(); } }\n",
    );
    let java_ascii = write_bytes(
        &root,
        "ascii/Encoded.java",
        b"package demo;\npublic class Encoded { /* \xFF */ int x = 1; }\n",
    );
    let kotlin_use = write_bytes(
        &root,
        "src/Client.kt",
        b"package demo\nclass Alpha\nclass Beta\nfun bad(b: Beta) { val a: Alpha = b }\nfun ok() = Lib.value()\n",
    );

    // 1. Eager baseline database (with US-ASCII encoding on `ascii/`).
    let mut eager_db = VlieDatabase::new();
    let mut eager_vfs = Vfs::new();
    eager_vfs.set_source_encodings([(ascii_dir.clone(), SourceEncoding::javac(Some("US-ASCII")))]);
    bootstrap_workspace(&mut eager_db, &mut eager_vfs, &root);
    eager_db.set_availability(AvailabilityLevel::FullSemantic);
    let eager_ids = eager_db.workspace().unwrap().files(&eager_db).clone();
    let eager_units: Vec<_> = eager_ids
        .iter()
        .map(|&id| eager_db.lookup_file(id).unwrap())
        .collect();
    let eager_reports =
        diagnostics_for(&eager_db, &eager_units, &Schedule::Given, Jobs::Serial).unwrap();

    // Persist ItemTrees from the eager database into a workspace LMDB store.
    let store_dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(store_dir.path()).unwrap(),
        &root,
    );
    let indexes = [vlie_item_tree::persist::erased::<
        vlie_item_tree::persist::ItemTreeIndex,
    >()];
    assert_eq!(
        vlie_item_tree::persist::persist(&eager_db, &store, &eager_units, &indexes).unwrap(),
        eager_units.len()
    );

    // 2. Verify full parity on two fresh lazy databases: Serial and parallel (`Jobs::pool(2)`).
    for jobs in [Jobs::Serial, Jobs::pool(2)] {
        let (mut lazy_db, _pipeline, lazy_ids) =
            build_lazy_mirror(&root, &ascii_dir, &eager_db, &eager_vfs, &eager_ids);
        let lazy_units: Vec<_> = lazy_ids
            .iter()
            .map(|&id| lazy_db.lookup_file(id).unwrap())
            .collect();

        // Verify no file text is loaded at creation.
        for &unit in &lazy_units {
            assert!(!unit.is_loaded(&lazy_db), "must start unloaded");
        }

        // REQ-1160: attach persisted ItemTree store and query `item_tree` for every
        // file; all hits are served by content hash without loading any source text.
        assert_eq!(
            vlie_item_tree::persist::load(&mut lazy_db, &store, &lazy_units, &indexes),
            lazy_units.len()
        );
        for (&eager, &lazy) in eager_units.iter().zip(&lazy_units) {
            assert_eq!(
                vlie_item_tree::queries::item_tree(&lazy_db, lazy),
                vlie_item_tree::queries::item_tree(&eager_db, eager)
            );
            assert!(
                !lazy.is_loaded(&lazy_db),
                "persisted item_tree hit must not read source text from disk"
            );
        }

        // REQ-8304: full analysis matches the eager database identically across
        // diagnostics, partial/capped flags, undecodable bytes, and loaded text.
        let lazy_reports = diagnostics_for(&lazy_db, &lazy_units, &Schedule::Given, jobs).unwrap();
        assert_eq!(lazy_reports.len(), eager_reports.len());
        for ((eager, lazy), path) in eager_reports.iter().zip(&lazy_reports).zip([
            &java_lib,
            &java_use,
            &java_ascii,
            &kotlin_use,
        ]) {
            assert_eq!(
                lazy.diagnostics,
                eager.diagnostics,
                "diagnostics diverged for {} under {jobs:?}",
                path.display()
            );
            assert_eq!(lazy.partial, eager.partial);
            assert_eq!(lazy.capped, eager.capped);
        }
        for (&eager, &lazy) in eager_units.iter().zip(&lazy_units) {
            assert!(lazy.is_loaded(&lazy_db), "full analysis loaded text");
            assert_eq!(lazy.content(&lazy_db), eager.content(&eager_db));
            assert_eq!(lazy.undecodable(&lazy_db), eager.undecodable(&eager_db));
            assert_eq!(lazy.content_hash(&lazy_db), eager.content_hash(&eager_db));
        }
        assert!(
            lazy_reports
                .iter()
                .flat_map(|r| r.diagnostics.iter())
                .any(|d| d.kind == DiagnosticKind::IllegalCharForEncoding),
            "US-ASCII undecodable byte must emit J00033 through lazy load"
        );
        assert!(
            lazy_reports
                .iter()
                .flat_map(|r| r.diagnostics.iter())
                .any(|d| d.kind == DiagnosticKind::TypeMismatch),
            "Java type mismatch must be reported"
        );
        assert!(
            lazy_reports
                .iter()
                .flat_map(|r| r.diagnostics.iter())
                .any(|d| d.kind == DiagnosticKind::KTypeMismatch),
            "Kotlin type mismatch must be reported"
        );
    }
}

/// Changing a lazy file on disk between creation and first load detects the
/// hash mismatch, routes the change through `ChangePipeline`, prevents any
/// query from seeing mismatched text, and lets subsequent queries analyze the
/// new text.
#[test]
fn hash_mismatch_between_creation_and_first_load_routes_through_pipeline() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let path_a = write_bytes(&root, "A.java", b"class A { int x = 1; }");
    let path_b = write_bytes(&root, "B.java", b"class B { A a; }");

    let old_hash_a = ContentHash::of("class A { int x = 1; }");
    let hash_b = ContentHash::of("class B { A a; }");

    let mut vfs = Vfs::new();
    let id_a = vfs
        .intern_lazy(&path_a, FileLanguage::Java, old_hash_a, None)
        .unwrap();
    let id_b = vfs
        .intern_lazy(&path_b, FileLanguage::Java, hash_b, None)
        .unwrap();

    let (mut pipeline, senders) = pipeline_for(&root, vfs);

    let mut db = VlieDatabase::new();
    intern_lazy_into_db(
        &mut db,
        pipeline.vfs_mut(),
        id_a,
        old_hash_a,
        senders.disk.clone(),
    )
    .unwrap();
    intern_lazy_into_db(&mut db, pipeline.vfs_mut(), id_b, hash_b, senders.disk).unwrap();
    let ws = Workspace::new(&db, Arc::from([id_a, id_b]));
    db.set_workspace(ws);
    db.set_availability(AvailabilityLevel::FullSemantic);

    let sf_a = db.lookup_file(id_a).unwrap();
    let sf_b = db.lookup_file(id_b).unwrap();

    // Edit A.java on disk before first load.
    let updated_a = "class A { int x = true; }";
    std::fs::write(&path_a, updated_a).unwrap();

    // First analysis (parallel) detects the mismatch and cancels cleanly —
    // never returning mismatched text or a spurious panic diagnostic.
    let first = diagnostics_for(&db, &[sf_a, sf_b], &Schedule::Given, Jobs::pool(2));
    assert_eq!(first.err(), Some(DriverError::Cancelled));
    assert!(db.has_stale_load());
    assert!(!sf_a.is_loaded(&db));

    // The mismatch event is waiting in the VFS change pipeline; drain and apply it.
    let validated = pipeline.drain();
    assert_eq!(validated.len(), 1);
    assert_eq!(validated[0].file, id_a);
    assert_eq!(validated[0].new_content.as_ref(), updated_a);

    let summary = apply_disk_changes(&mut db, pipeline.vfs(), validated);
    assert_eq!(summary.modified, vec![id_a]);
    assert!(!db.has_stale_load());
    assert_eq!(sf_a.content(&db).as_ref(), updated_a);
    assert_eq!(sf_a.content_hash(&db), ContentHash::of(updated_a));

    // Subsequent queries succeed and see the new text (reporting J08001).
    let second = diagnostics_for(&db, &[sf_a, sf_b], &Schedule::Given, Jobs::Serial).unwrap();
    assert!(
        second[0]
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::TypeMismatch),
        "new text must report TypeMismatch: {:?}",
        second[0].diagnostics
    );
    assert!(second[1].diagnostics.is_empty());
}

/// Same-hash encoding-only edits on a lazy file (both clearing invalid bytes to
/// valid UTF-8 U+FFFD and changing one invalid byte to another) propagate
/// updated `undecodable` metadata and `J00033` diagnostics across every
/// compilation view through `ChangePipeline` + `apply_disk_changes`.
#[test]
fn same_hash_encoding_edits_on_lazy_file_update_and_clear_j00033() {
    // 1. Invalid byte 0xFF -> valid UTF-8 U+FFFD (identical decoded text and hash):
    //    must clear J00033 on both primary and secondary compilation views.
    {
        let tmp = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(tmp.path());
        let path = write_bytes(&root, "Encoded.java", b"class Encoded { /* \xFF */ }");
        let shared_hash = ContentHash::of("class Encoded { /* \u{FFFD} */ }");

        let mut vfs = Vfs::new();
        let primary = vfs
            .intern_lazy(&path, FileLanguage::Java, shared_hash, None)
            .unwrap();
        let view = vfs.add_view(primary);
        let (mut pipeline, senders) = pipeline_for(&root, vfs);

        let mut db = VlieDatabase::new();
        intern_lazy_into_db(
            &mut db,
            pipeline.vfs_mut(),
            primary,
            shared_hash,
            senders.disk,
        )
        .unwrap();
        let ws = Workspace::new(&db, Arc::from([primary, view]));
        db.set_workspace(ws);
        db.set_availability(AvailabilityLevel::FullSemantic);

        let sf_primary = db.lookup_file(primary).unwrap();
        let sf_view = db.lookup_file(view).unwrap();

        // First lazy load emits J00033 for 0xFF on both views.
        let before =
            diagnostics_for(&db, &[sf_primary, sf_view], &Schedule::Given, Jobs::Serial).unwrap();
        for report in &before {
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|d| d.kind == DiagnosticKind::IllegalCharForEncoding
                        && d.message().contains("FF")),
                "initial lazy load must report J00033 for FF: {:?}",
                report.diagnostics
            );
        }

        // Replace 0xFF on disk with valid UTF-8 U+FFFD (same decoded string & hash).
        std::fs::write(&path, "class Encoded { /* \u{FFFD} */ }".as_bytes()).unwrap();
        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: path.clone(),
            kind: ChangeKind::Modified,
        }));
        let validated = pipeline.drain();
        assert_eq!(validated.len(), 1);
        assert!(validated[0].undecodable.is_none());

        let summary = apply_disk_changes(&mut db, pipeline.vfs(), validated);
        assert_eq!(summary.modified, vec![primary, view]);

        let after =
            diagnostics_for(&db, &[sf_primary, sf_view], &Schedule::Given, Jobs::Serial).unwrap();
        for report in &after {
            assert!(
                !report
                    .diagnostics
                    .iter()
                    .any(|d| d.kind == DiagnosticKind::IllegalCharForEncoding),
                "clearing invalid byte to valid U+FFFD must clear J00033: {:?}",
                report.diagnostics
            );
        }
    }

    // 2. Invalid byte 0xFF -> different invalid byte 0xFE (identical decoded text and hash):
    //    must refresh J00033 from FF to FE across both compilation views.
    {
        let tmp = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(tmp.path());
        let path = write_bytes(&root, "Encoded.java", b"class Encoded { /* \xFF */ }");
        let shared_hash = ContentHash::of("class Encoded { /* \u{FFFD} */ }");

        let mut vfs = Vfs::new();
        let primary = vfs
            .intern_lazy(&path, FileLanguage::Java, shared_hash, None)
            .unwrap();
        let view = vfs.add_view(primary);
        let (mut pipeline, senders) = pipeline_for(&root, vfs);

        let mut db = VlieDatabase::new();
        intern_lazy_into_db(
            &mut db,
            pipeline.vfs_mut(),
            primary,
            shared_hash,
            senders.disk,
        )
        .unwrap();
        let ws = Workspace::new(&db, Arc::from([primary, view]));
        db.set_workspace(ws);
        db.set_availability(AvailabilityLevel::FullSemantic);

        let sf_primary = db.lookup_file(primary).unwrap();
        let sf_view = db.lookup_file(view).unwrap();
        let before =
            diagnostics_for(&db, &[sf_primary, sf_view], &Schedule::Given, Jobs::Serial).unwrap();
        assert!(before[0].diagnostics.iter().any(|d| d.kind
            == DiagnosticKind::IllegalCharForEncoding
            && d.message().contains("FF")));

        std::fs::write(&path, b"class Encoded { /* \xFE */ }").unwrap();
        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: path.clone(),
            kind: ChangeKind::Modified,
        }));
        let validated = pipeline.drain();
        assert_eq!(validated.len(), 1);
        assert!(validated[0].undecodable.is_some());

        let summary = apply_disk_changes(&mut db, pipeline.vfs(), validated);
        assert_eq!(summary.modified, vec![primary, view]);

        let after =
            diagnostics_for(&db, &[sf_primary, sf_view], &Schedule::Given, Jobs::Serial).unwrap();
        for report in &after {
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|d| d.kind == DiagnosticKind::IllegalCharForEncoding
                        && d.message().contains("FE")),
                "changing 0xFF to 0xFE must update J00033 to FE: {:?}",
                report.diagnostics
            );
        }
    }
}

/// Deleting a lazy file or growing it past the VFS size limit before first
/// load reports the change through the pipeline and maps onto the existing
/// deleted / too-large states.
#[test]
fn missing_and_too_large_lazy_files_map_onto_pipeline_deleted_and_too_large_states() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let gone = write_bytes(&root, "Gone.java", b"class Gone {}");
    let big = write_bytes(&root, "Big.java", b"class Big {}");
    let gone_hash = ContentHash::of("class Gone {}");
    let big_hash = ContentHash::of("class Big {}");

    let mut vfs = Vfs::new().with_max_file_size(24);
    let gone_id = vfs
        .intern_lazy(&gone, FileLanguage::Java, gone_hash, None)
        .unwrap();
    let big_id = vfs
        .intern_lazy(&big, FileLanguage::Java, big_hash, None)
        .unwrap();

    let (mut pipeline, senders) = pipeline_for(&root, vfs);

    let mut db = VlieDatabase::new();
    intern_lazy_into_db(
        &mut db,
        pipeline.vfs_mut(),
        gone_id,
        gone_hash,
        senders.disk.clone(),
    )
    .unwrap();
    intern_lazy_into_db(&mut db, pipeline.vfs_mut(), big_id, big_hash, senders.disk).unwrap();
    let ws = Workspace::new(&db, Arc::from([gone_id, big_id]));
    db.set_workspace(ws);
    db.set_availability(AvailabilityLevel::FullSemantic);

    let gone_sf = db.lookup_file(gone_id).unwrap();
    let big_sf = db.lookup_file(big_id).unwrap();

    std::fs::remove_file(&gone).unwrap();
    std::fs::write(&big, "class Big { /* exceeds twenty-four byte limit */ }").unwrap();

    for sf in [gone_sf, big_sf] {
        let caught = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            let _ = sf.content(&db);
        }));
        assert!(matches!(caught, Err(salsa::Cancelled::Local)));
        assert!(!sf.is_loaded(&db));
    }

    let validated = pipeline.drain();
    let summary = apply_disk_changes(&mut db, pipeline.vfs(), validated);
    assert_eq!(summary.removed.len(), 2);
    assert!(summary.removed.contains(&gone_id));
    assert!(summary.removed.contains(&big_id));
    assert!(pipeline.vfs().is_deleted(gone_id));
    assert!(pipeline.vfs().is_deleted(big_id));
    assert!(db.lookup_file(gone_id).is_none());
    assert!(db.lookup_file(big_id).is_none());
    assert!(db.workspace().unwrap().files(&db).is_empty());
}

/// Sibling coverage: secondary compilation views of one physical file share a
/// single lazy text slot when the disk matches and both update together when
/// the file changes before first load.
#[test]
fn multi_compilation_views_share_lazy_slot_and_update_together_on_mismatch() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let matching_path = write_bytes(&root, "Shared.java", b"class Shared {}");
    let stale_path = write_bytes(&root, "Stale.java", b"class Stale { int a = 1; }");
    let matching_hash = ContentHash::of("class Shared {}");
    let stale_hash = ContentHash::of("class Stale { int a = 1; }");

    let mut vfs = Vfs::new();
    let matching_primary = vfs
        .intern_lazy(&matching_path, FileLanguage::Java, matching_hash, None)
        .unwrap();
    let matching_view = vfs.add_view(matching_primary);
    let stale_primary = vfs
        .intern_lazy(&stale_path, FileLanguage::Java, stale_hash, None)
        .unwrap();
    let stale_view = vfs.add_view(stale_primary);

    let (mut pipeline, senders) = pipeline_for(&root, vfs);

    let mut db = VlieDatabase::new();
    intern_lazy_into_db(
        &mut db,
        pipeline.vfs_mut(),
        matching_primary,
        matching_hash,
        senders.disk.clone(),
    )
    .unwrap();
    intern_lazy_into_db(
        &mut db,
        pipeline.vfs_mut(),
        stale_primary,
        stale_hash,
        senders.disk,
    )
    .unwrap();
    let ws = Workspace::new(
        &db,
        Arc::from([matching_primary, matching_view, stale_primary, stale_view]),
    );
    db.set_workspace(ws);

    // Loading the primary view populates the shared slot for the secondary view too.
    let m_primary_sf = db.lookup_file(matching_primary).unwrap();
    let m_view_sf = db.lookup_file(matching_view).unwrap();
    assert!(!m_primary_sf.is_loaded(&db) && !m_view_sf.is_loaded(&db));
    assert_eq!(m_primary_sf.content(&db).as_ref(), "class Shared {}");
    assert!(m_view_sf.is_loaded(&db));
    assert_eq!(m_view_sf.content(&db).as_ref(), "class Shared {}");

    // Modifying the file before first load of either view updates both views via the pipeline.
    let updated = "class Stale { int a = 2; }";
    std::fs::write(&stale_path, updated).unwrap();
    let s_view_sf = db.lookup_file(stale_view).unwrap();
    let caught = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        let _ = s_view_sf.content(&db);
    }));
    assert!(matches!(caught, Err(salsa::Cancelled::Local)));

    let validated = pipeline.drain();
    let summary = apply_disk_changes(&mut db, pipeline.vfs(), validated);
    assert_eq!(summary.modified, vec![stale_primary, stale_view]);
    for id in [stale_primary, stale_view] {
        let sf = db.lookup_file(id).unwrap();
        assert_eq!(sf.content(&db).as_ref(), updated);
        assert_eq!(sf.content_hash(&db), ContentHash::of(updated));
    }
}

/// Replacing a lazy file with a directory (unreadable regular-file error)
/// cancels the query, classifies the path as `unread` without deleting it, and
/// recovers cleanly once a readable regular file is restored.
#[test]
fn unreadable_lazy_file_cancels_without_deleting_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let path = write_bytes(&root, "Unreadable.java", b"class Unreadable {}");
    let hash = ContentHash::of("class Unreadable {}");

    let mut vfs = Vfs::new();
    let id = vfs
        .intern_lazy(&path, FileLanguage::Java, hash, None)
        .unwrap();

    let (mut pipeline, senders) = pipeline_for(&root, vfs);

    let mut db = VlieDatabase::new();
    intern_lazy_into_db(&mut db, pipeline.vfs_mut(), id, hash, senders.disk).unwrap();
    let ws = Workspace::new(&db, Arc::from([id]));
    db.set_workspace(ws);

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    let sf = db.lookup_file(id).unwrap();
    let caught = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        let _ = sf.content(&db);
    }));
    assert!(matches!(caught, Err(salsa::Cancelled::Local)));

    // Explicitly verify the validation path classifies the directory replacement as `unread`.
    let validation = pipeline.vfs_mut().validate_disk_events(
        &[RawFileEvent {
            path: path.clone(),
            kind: ChangeKind::Modified,
        }],
        |_| FileDurability::Medium,
    );
    assert!(
        validation.changes.is_empty(),
        "unreadable directory replacement must not emit Delete"
    );
    assert_eq!(validation.unread, vec![path.clone()]);

    let validated = pipeline.drain();
    assert!(validated.is_empty(), "unreadable file must not emit Delete");
    assert!(!pipeline.vfs().is_deleted(id));
    assert!(db.lookup_file(id).is_some());
    assert_eq!(db.file_durability(id), Some(Durability::MEDIUM));

    // Restoring a readable file recovers cleanly via the pipeline.
    let restored = "class Unreadable { int recovered = 1; }";
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, restored).unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: path.clone(),
        kind: ChangeKind::Modified,
    }));
    let validated = pipeline.drain();
    let summary = apply_disk_changes(&mut db, pipeline.vfs(), validated);
    assert_eq!(summary.modified, vec![id]);
    assert_eq!(sf.content(&db).as_ref(), restored);
}

/// `place_arrivals` skips lazy entries whose VFS text is not loaded yet so it
/// never installs empty `""` into Salsa, and `reconcile_membership` loads real
/// text from disk when admitting a known-hash lazy nonmember.
#[test]
fn lazy_nonmember_loads_real_text_on_reconcile_and_place_arrivals_skips_unloaded() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let _existing = write_bytes(&root, "src/Existing.java", b"class Existing {}");

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, &root);

    // Write a new file and intern it lazily in the VFS without loading its text.
    let arrived_text = "class Arrived { int v = 42; }";
    let arrived_path = write_bytes(&root, "src/Arrived.java", arrived_text.as_bytes());
    let arrived_hash = ContentHash::of(arrived_text);
    let arrived_id = vfs
        .intern_lazy(&arrived_path, FileLanguage::Java, arrived_hash, None)
        .unwrap();
    assert!(!vfs.has_loaded_text(arrived_id));

    // `place_arrivals` must not install an empty text input for an unloaded lazy entry.
    let placed = place_arrivals(&mut db, &mut vfs, &[arrived_id]);
    assert!(placed.is_empty());
    assert!(db.lookup_file(arrived_id).is_none());

    // `reconcile_membership` reads real text from disk when admitting the lazy nonmember.
    let discovery = Discovery::of(std::slice::from_ref(&root), &vfs.disk_reader());
    let summary = reconcile_membership(&mut db, &mut vfs, &discovery, &[arrived_id]);
    assert!(summary.added.contains(&arrived_id));
    let sf = db.lookup_file(arrived_id).unwrap();
    assert_eq!(sf.content(&db).as_ref(), arrived_text);
    assert_eq!(sf.content_hash(&db), arrived_hash);
}

/// `intern_lazy_into_db` rejects invalid registrations (missing file, unknown
/// hash, disconnected pipeline even with an active overlay), installs overlay
/// text eagerly across all compilation views when an overlay is active, and
/// routes replacement registrations through `apply_vfs_changes`.
#[test]
fn intern_lazy_into_db_handles_active_overlays_and_rejects_invalid_registration() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let path = write_bytes(&root, "Overlay.java", b"class Overlay { int disk = 1; }");
    let disk_hash = ContentHash::of("class Overlay { int disk = 1; }");

    let mut vfs = Vfs::new();
    let primary = vfs
        .intern_lazy(&path, FileLanguage::Java, disk_hash, None)
        .unwrap();
    let view = vfs.add_view(primary);
    let (mut pipeline, senders) = pipeline_for(&root, vfs);
    let mut db = VlieDatabase::new();

    // Missing file and unknown hash are rejected explicitly.
    assert_eq!(
        intern_lazy_into_db(
            &mut db,
            pipeline.vfs_mut(),
            FileId::new(999),
            disk_hash,
            senders.disk.clone(),
        ),
        Err(LazyTextError::MissingFile)
    );
    assert_eq!(
        intern_lazy_into_db(
            &mut db,
            pipeline.vfs_mut(),
            primary,
            ContentHash::UNKNOWN,
            senders.disk.clone(),
        ),
        Err(LazyTextError::UnknownHash)
    );

    // Disconnected pipeline is rejected even when an overlay is active.
    let (dead_pipeline, dead_senders) = pipeline_for(&root, Vfs::new());
    drop(dead_pipeline);
    let overlay_text: Arc<str> = Arc::from("class Overlay { int editor = 2; }");
    pipeline
        .vfs_mut()
        .set_overlay(primary, overlay_text.clone());
    assert_eq!(
        intern_lazy_into_db(
            &mut db,
            pipeline.vfs_mut(),
            primary,
            disk_hash,
            dead_senders.disk,
        ),
        Err(LazyTextError::DisconnectedPipeline)
    );

    // With a live sender and active overlay, primary and secondary views get
    // eager overlay text at LOW durability.
    intern_lazy_into_db(
        &mut db,
        pipeline.vfs_mut(),
        primary,
        disk_hash,
        senders.disk.clone(),
    )
    .unwrap();
    for id in [primary, view] {
        let sf = db.lookup_file(id).unwrap();
        assert!(sf.is_loaded(&db));
        assert_eq!(sf.content(&db).as_ref(), overlay_text.as_ref());
        assert_eq!(db.file_durability(id), Some(Durability::LOW));
    }

    // Clearing the overlay and re-registering lazily replaces both views via
    // `apply_vfs_changes` at MEDIUM durability without reading disk.
    pipeline.vfs_mut().remove_overlay(primary).unwrap();
    intern_lazy_into_db(
        &mut db,
        pipeline.vfs_mut(),
        primary,
        disk_hash,
        senders.disk,
    )
    .unwrap();
    for id in [primary, view] {
        let sf = db.lookup_file(id).unwrap();
        assert!(!sf.is_loaded(&db));
        assert_eq!(db.file_durability(id), Some(Durability::MEDIUM));
    }
}

/// Temporary source revisions save and restore lazy `SourceFile` entries
/// without forcing a disk read.
#[test]
fn temporary_sources_preserve_lazy_file_without_loading_from_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let path_a = write_bytes(&root, "A.java", b"class A { int a = 1; }");
    let path_b = write_bytes(&root, "B.java", b"class B { int b = 2; }");
    let hash_a = ContentHash::of("class A { int a = 1; }");
    let hash_b = ContentHash::of("class B { int b = 2; }");

    let mut vfs = Vfs::new();
    let id_a = vfs
        .intern_lazy(&path_a, FileLanguage::Java, hash_a, None)
        .unwrap();
    let id_b = vfs
        .intern_lazy(&path_b, FileLanguage::Java, hash_b, None)
        .unwrap();
    let (mut pipeline, senders) = pipeline_for(&root, vfs);

    let mut db = VlieDatabase::new();
    intern_lazy_into_db(
        &mut db,
        pipeline.vfs_mut(),
        id_a,
        hash_a,
        senders.disk.clone(),
    )
    .unwrap();
    intern_lazy_into_db(&mut db, pipeline.vfs_mut(), id_b, hash_b, senders.disk).unwrap();
    let ws = Workspace::new(&db, Arc::from([id_a, id_b]));
    db.set_workspace(ws);

    let sf_a = db.lookup_file(id_a).unwrap();
    let sf_b = db.lookup_file(id_b).unwrap();
    assert!(!sf_a.is_loaded(&db) && !sf_b.is_loaded(&db));

    let trial_text: Arc<str> = Arc::from("class A { int trial = 99; }");
    let layout = SourceLayout::default();
    let mut draft = vlie_salsa::AnalysisDraft::from_workspace(&db);
    with_temporary_sources(
        &mut draft,
        pipeline.vfs(),
        &layout,
        &[
            TemporarySource::Edit {
                file: id_a,
                path: vlie_core::logical_path(&path_a),
                text: trial_text.clone(),
            },
            TemporarySource::Delete(id_b),
        ],
        |trial_db, _, _| {
            assert_eq!(
                trial_db
                    .lookup_file(id_a)
                    .unwrap()
                    .content(trial_db)
                    .as_ref(),
                trial_text.as_ref()
            );
            assert!(trial_db.lookup_file(id_b).is_none());
        },
    )
    .unwrap();

    // After restoring, both files are still unloaded lazy entries (zero disk reads).
    assert!(!sf_a.is_loaded(&db));
    assert!(!sf_b.is_loaded(&db));
    assert_eq!(sf_a.content_hash(&db), hash_a);
    assert_eq!(sf_b.content_hash(&db), hash_b);
    let restored = draft.database();
    let restored_a = restored.lookup_file(id_a).unwrap();
    let restored_b = restored.lookup_file(id_b).unwrap();
    assert!(!restored_a.is_loaded(restored) && !restored_b.is_loaded(restored));
    assert_eq!(restored_a.content_hash(restored), hash_a);
    assert_eq!(restored_b.content_hash(restored), hash_b);
}

/// Deterministic concurrent `PropagatedPanic` during a stale lazy load:
/// Worker 1 blocks inside the lazy loader of a tracked query, Worker 2 blocks
/// inside Salsa on that exact query through `diagnostics_for`, Worker 1 then
/// returns `HashMismatch` (`mark_stale_load` + `Cancelled::Local`), and
/// Worker 2 receives `Cancelled::PropagatedPanic` and returns
/// `Err(DriverError::Cancelled)` — never `partial == true` or `J90001`.
#[test]
fn concurrent_propagated_panic_during_stale_lazy_load_cancels_cleanly() {
    #[derive(Debug)]
    struct BlockingMismatchLoader {
        entered: Arc<AtomicBool>,
        release: Arc<AtomicBool>,
        calls: Arc<AtomicUsize>,
    }

    impl TextLoader for BlockingMismatchLoader {
        fn load(&self, _expected_hash: ContentHash) -> TextLoad {
            self.calls.fetch_add(1, Ordering::AcqRel);
            self.entered.store(true, Ordering::Release);
            while !self.release.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            TextLoad::HashMismatch {
                actual: ContentHash::of("class A { int changed = 2; }"),
            }
        }
    }

    #[derive(Debug)]
    struct TriggerLoader {
        passed: Arc<AtomicBool>,
    }

    impl TextLoader for TriggerLoader {
        fn load(&self, _expected_hash: ContentHash) -> TextLoad {
            self.passed.store(true, Ordering::Release);
            TextLoad::Loaded {
                content: Arc::from("class Trigger {}"),
                undecodable: None,
            }
        }
    }

    let entered = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let trigger_passed = Arc::new(AtomicBool::new(false));

    let trigger_id = FileId::new(1);
    let target_id = FileId::new(2);
    let trigger_hash = ContentHash::of("class Trigger {}");
    let target_hash = ContentHash::of("class A { int x = 1; }");

    let trigger_lazy = LazyText::try_new(
        trigger_hash,
        Arc::new(TriggerLoader {
            passed: Arc::clone(&trigger_passed),
        }),
    )
    .unwrap();
    let target_lazy = LazyText::try_new(
        target_hash,
        Arc::new(BlockingMismatchLoader {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
            calls: Arc::clone(&calls),
        }),
    )
    .unwrap();

    let mut db = VlieDatabase::new();
    apply_vfs_changes(
        &mut db,
        &[
            VfsChange::create_lazy(
                trigger_id,
                trigger_lazy,
                Language::Java,
                "/Trigger.java".into(),
                Durability::MEDIUM,
            ),
            VfsChange::create_lazy(
                target_id,
                target_lazy,
                Language::Java,
                "/A.java".into(),
                Durability::MEDIUM,
            ),
        ],
    );
    let ws = Workspace::new(&db, Arc::from([trigger_id, target_id]));
    db.set_workspace(ws);
    db.set_availability(AvailabilityLevel::FullSemantic);

    let sf_trigger = db.lookup_file(trigger_id).unwrap();
    let sf_target = db.lookup_file(target_id).unwrap();

    let db1 = db.clone();
    let db2 = db.clone();
    let (worker1_result, driver_result) = std::thread::scope(|scope| {
        // Thread 1 enters `item_tree(sf_target)` and blocks inside `BlockingMismatchLoader`.
        let t1 = scope.spawn(move || {
            salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                let _ = vlie_item_tree::queries::item_tree(&db1, sf_target);
            }))
        });
        while !entered.load(Ordering::Acquire) {
            std::thread::yield_now();
        }

        // Thread 2 runs `diagnostics_for` on `[sf_trigger, sf_target]`: once
        // `sf_trigger` loads, Thread 2 moves immediately to `sf_target` and
        // blocks inside Salsa waiting on Thread 1's active `item_tree` query.
        let t2 = scope.spawn(move || {
            diagnostics_for(
                &db2,
                &[sf_trigger, sf_target],
                &Schedule::Given,
                Jobs::Serial,
            )
        });
        while !trigger_passed.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        // Give Thread 2 a brief window to finish `sf_trigger` and block on
        // Thread 1's active query for `sf_target` so Salsa delivers
        // `Cancelled::PropagatedPanic` when Thread 1 unwinds.
        std::thread::sleep(Duration::from_millis(50));
        release.store(true, Ordering::Release);

        (t1.join().unwrap(), t2.join().unwrap())
    });

    assert!(matches!(worker1_result, Err(salsa::Cancelled::Local)));
    assert_eq!(
        driver_result.err(),
        Some(DriverError::Cancelled),
        "PropagatedPanic from stale lazy load must cancel cleanly without J90001"
    );
    assert!(db.has_stale_load());
    assert_eq!(
        calls.load(Ordering::Acquire),
        1,
        "Thread 2 must have waited on Thread 1's query and received PropagatedPanic"
    );
}

/// Temporary source revisions preserve persisted reader leases on return and
/// unwind and leave no lease behind once the database drops.
#[test]
fn temporary_sources_preserve_and_release_persisted_reader_leases() {
    let tmp = tempfile::tempdir().unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let path_a = write_bytes(&root, "src/A.java", b"class A { int a = 1; }");
    let path_b = write_bytes(&root, "src/B.java", b"class B { int b = 2; }");

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, &root);
    let files: Vec<_> = report
        .files_indexed
        .iter()
        .filter_map(|&id| db.lookup_file(id))
        .collect();
    let indexes = [vlie_item_tree::persist::erased::<
        vlie_item_tree::persist::ItemTreeIndex,
    >()];
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(store_dir.path()).unwrap(),
        &root,
    );
    let weak = Arc::downgrade(store.shared());
    assert_eq!(
        vlie_item_tree::persist::persist(&db, &store, &files, &indexes).unwrap(),
        2
    );
    assert_eq!(
        vlie_item_tree::persist::load(&mut db, &store, &files, &indexes),
        2
    );
    drop(store);
    assert!(
        weak.upgrade().is_some(),
        "attached Persisted handles keep the store open"
    );

    let id_a = vfs.lookup(&path_a).unwrap();
    let id_b = vfs.lookup(&path_b).unwrap();
    let created_path = vlie_core::logical_path(&root.join("src/Temp.java"));

    // Normal return: edit, delete, and create restore original persisted handles.
    let mut draft = vlie_salsa::AnalysisDraft::from_workspace(&db);
    with_temporary_sources(
        &mut draft,
        &vfs,
        &report.layout,
        &[
            TemporarySource::Edit {
                file: id_a,
                path: vlie_core::logical_path(&path_a),
                text: Arc::from("class A { int trial = 10; }"),
            },
            TemporarySource::Delete(id_b),
            TemporarySource::Create {
                path: created_path,
                text: Arc::from("class Temp {}"),
                file: None,
            },
        ],
        |trial_db, _, created| {
            assert_eq!(created.len(), 1);
            assert!(trial_db.lookup_file(id_b).is_none());
        },
    )
    .unwrap();
    assert!(db.lookup_file(id_a).unwrap().persisted(&db).is_some());
    assert!(db.lookup_file(id_b).unwrap().persisted(&db).is_some());

    assert!(
        draft
            .database()
            .lookup_file(id_a)
            .unwrap()
            .persisted(draft.database())
            .is_some()
    );
    assert!(
        draft
            .database()
            .lookup_file(id_b)
            .unwrap()
            .persisted(draft.database())
            .is_some()
    );

    // Unwind inside analyze still restores persisted handles without leaking leases.
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = with_temporary_sources(
            &mut draft,
            &vfs,
            &report.layout,
            &[TemporarySource::Delete(id_a)],
            |_, _, _| panic!("abort temporary trial"),
        );
    }));
    assert!(unwound.is_err());
    assert!(db.lookup_file(id_a).unwrap().persisted(&db).is_some());
    assert!(weak.upgrade().is_some());

    assert!(
        draft
            .database()
            .lookup_file(id_a)
            .unwrap()
            .persisted(draft.database())
            .is_some()
    );
    drop(draft);

    // Dropping the database drops the last persisted reader leases and retires the store.
    drop(db);
    assert!(
        weak.upgrade().is_none(),
        "dropping the database must retire the workspace store"
    );
}
