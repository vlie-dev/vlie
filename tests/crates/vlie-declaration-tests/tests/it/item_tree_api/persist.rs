// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the per-file index lifecycle against a real store.

use rkyv::Deserialize;
use salsa::Setter;
use std::path::Path;
use std::sync::Arc;
use vlie_core::{ContentHash, FileId};
use vlie_item_tree::persist::*;
use vlie_salsa::{AvailabilityLevel, Db, Language, SourceFile, VlieDatabase};
use vlie_store::{Store, Table};

/// The store at `dir` for a workspace in the same directory.
fn store_in(dir: &Path) -> Arc<CheckoutStore> {
    CheckoutStore::new(Store::shared(dir).unwrap(), dir)
}

fn file(db: &VlieDatabase, id: u32, path: &str, text: &str) -> SourceFile {
    SourceFile::new(
        db,
        FileId::new(id),
        vlie_salsa::SourceText::from(text),
        ContentHash::of(text),
        Language::Java,
        path.into(),
    )
}

type QueryLog = Arc<parking_lot::Mutex<Option<Vec<String>>>>;

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

/// The main worktree of a new repository below `dir` and one linked to it.
fn worktrees(dir: &Path) -> [std::path::PathBuf; 2] {
    let dir = dir.canonicalize().unwrap();
    let (main, linked) = (dir.join("main"), dir.join("linked"));
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let path = linked.to_str().unwrap();
    git(&main, &["worktree", "add", "-q", path, "-b", "other"]);
    [main, linked]
}

/// A database of the Java files `texts` below `root`, each compiled by the
/// module its directory names, which logs the queries it runs.
fn workspace_at(root: &Path, texts: &[(&str, &str)]) -> (VlieDatabase, Vec<SourceFile>, QueryLog) {
    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let mut db = VlieDatabase::with_logs(logs.clone());
    db.set_availability(AvailabilityLevel::FullyParsed);
    let root = root.to_str().unwrap();
    let files: Vec<SourceFile> = (1u32..)
        .zip(texts)
        .map(|(id, (path, text))| file(&db, id, &format!("{root}/{path}"), text))
        .collect();
    let compilation = vlie_salsa::CompilationId {
        module: root.into(),
        name: "main".into(),
    };
    let by_file = files
        .iter()
        .map(|file| (file.file_id(&db), compilation.clone()))
        .collect();
    let compilations = vlie_salsa::FileCompilations::new(&db, by_file, Default::default());
    db.set_file_compilations(compilations);
    (db, files, logs)
}

fn all_present(
    db: &VlieDatabase,
    store: &CheckoutStore,
    files: &[SourceFile],
    indexes: &[&dyn StoredIndex],
) -> bool {
    let entries: Vec<_> = files.iter().map(|&f| StoreEntry::of(db, f)).collect();
    let all = indexes.iter().fold(0, |mask, i| mask | i.table().bit());
    present_masks(store, &entries, indexes)
        .iter()
        .all(|&mask| mask == all)
}

/// A batch probed without a snapshot resolves the file in the database on
/// which it encodes, even when storage reconstruction changes its handle.
#[test]
fn a_batch_resolves_files_after_storage_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let mut db = VlieDatabase::new();
    let id = FileId::new(1);
    // Allocate a different input before the source, so its slot moves when
    // rebuilding (which creates sources before singleton inputs).
    let workspace = vlie_salsa::Workspace::new(&db, Arc::from([id]));
    db.set_workspace_handle(workspace);
    let source = file(&db, 1, "A.java", "class A {}");
    db.insert_file(id, source);
    let mut batch = Batch::of(&db, &[source]);
    let indexes = [erased::<ItemTreeIndex>()];
    assert!(batch.probe(&store, &indexes));

    let rebuilt = db.rebuild_into(VlieDatabase::new());
    let fresh = batch.encode(&rebuilt, &store, &indexes).unwrap();
    assert_eq!(batch.write(&store, &fresh).unwrap(), 1);
    let current = rebuilt.lookup_file(id).unwrap();
    assert!(all_present(&rebuilt, &store, &[current], &indexes));

    // Direct persistence also accepts a source supplied by its caller
    // without an entry in the database's file table.
    let loose = file(&rebuilt, 2, "B.java", "class B {}");
    assert_eq!(persist(&rebuilt, &store, &[loose], &indexes).unwrap(), 1);
    assert!(all_present(&rebuilt, &store, &[loose], &indexes));
}

/// REQ-6223, REQ-9895: a linked worktree opens the store the main one wrote,
/// and its first start reads every unchanged file's item tree and types
/// there, parsing none. An edit there parses the edited file alone, and the
/// main worktree still finds the entries of its own text.
#[test]
fn a_sibling_worktree_starts_warm_and_edits_only_its_own_view() {
    let dir = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let [main, linked] = worktrees(dir.path());
    let indexes = [erased::<ItemTreeIndex>(), erased::<TypeIndexPersist>()];
    let open = |root: &Path| open_workspace_store_in(root, cache.path(), &indexes).unwrap();
    let (first, second) = (open(&main), open(&linked));
    assert!(Arc::ptr_eq(first.shared(), second.shared()));

    let texts = [
        ("p/A.java", "package p; class A { void f() {} }"),
        ("p/B.java", "package p; class B extends A {}"),
        ("q/C.java", "package q; class C {}"),
    ];
    let (cold, files, _) = workspace_at(&main, &texts);
    assert_eq!(persist(&cold, &first, &files, &indexes).unwrap(), 6);

    let start = |texts: &[(&str, &str)]| {
        let (mut db, files, logs) = workspace_at(&linked, texts);
        load(&mut db, &second, &files, &indexes);
        for &file in &files {
            let tree = vlie_item_tree::queries::item_tree(&db, file);
            assert_eq!(tree.file, file.file_id(&db));
        }
        let log = logs.lock().take().unwrap();
        let parsed = log.iter().filter(|q| q.contains("cst(")).count();
        let written = persist(&db, &second, &files, &indexes).unwrap();
        (parsed > 0, written)
    };
    assert_eq!(start(&texts), (false, 0), "no miss in the sibling");

    let mut edited = texts;
    edited[1].1 = "package p; class B {}";
    assert_eq!(start(&edited), (true, 2), "one file's two values");
    second.reclaim(std::time::Duration::ZERO).unwrap();
    assert!(all_present(&cold, &first, &files, &indexes));

    // Once the main worktree makes the same edit, nothing holds the old text.
    let (after, files, _) = workspace_at(&main, &edited);
    assert_eq!(persist(&after, &first, &files, &indexes).unwrap(), 0);
    assert_eq!(first.reclaim(std::time::Duration::ZERO).unwrap(), 2);
    assert!(all_present(&after, &first, &files, &indexes));
}

/// A file that went away gives up its entries at the next start.
#[test]
fn a_start_gives_up_the_files_that_are_gone() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<ItemTreeIndex>()];
    let texts = [("A.java", "class A {}"), ("B.java", "class B {}")];
    let (db, files, _) = workspace_at(dir.path(), &texts);
    persist(&db, &store, &files, &indexes).unwrap();
    store.hold(&[StoreEntry::of(&db, files[0])]);
    assert_eq!(store.reclaim(std::time::Duration::ZERO).unwrap(), 1);
    assert!(all_present(&db, &store, &files[..1], &indexes));
    assert!(!all_present(&db, &store, &files[1..], &indexes));
}

/// JLS 8.1.8: two compact compilation units with one text share a stored
/// tree, and each reads its implicit class under its own file's name, which
/// its sealed member's permitted subclasses are qualified by too.
#[test]
fn a_shared_tree_names_the_implicit_class_after_each_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<ItemTreeIndex>()];
    let text = "void main() {} sealed interface S {} record R() implements S {}";
    let names = ["First.java", "Second.java"];
    let texts = names.map(|name| (name, text));
    let (cold, files, _) = workspace_at(dir.path(), &texts);
    let expected: Vec<_> = files
        .iter()
        .map(|&f| vlie_item_tree::queries::item_tree(&cold, f).items.clone())
        .collect();
    assert_ne!(expected[0], expected[1]);
    assert_eq!(persist(&cold, &store, &files, &indexes).unwrap(), 1);

    let (mut warm, files, logs) = workspace_at(dir.path(), &texts);
    assert_eq!(load(&mut warm, &store, &files, &indexes), 2);
    let read: Vec<_> = files
        .iter()
        .map(|&f| vlie_item_tree::queries::item_tree(&warm, f).items.clone())
        .collect();
    assert_eq!(read, expected);
    assert!(
        !logs
            .lock()
            .take()
            .unwrap()
            .iter()
            .any(|q| q.contains("cst("))
    );
}

/// A module descriptor and a class file with one text parse to different
/// trees, so neither reads the other's.
#[test]
fn a_module_descriptor_shares_no_tree_with_a_class_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<ItemTreeIndex>()];
    let text = "module m { requires java.sql; }";
    let texts = [("module-info.java", text), ("A.java", text)];
    let (cold, files, _) = workspace_at(dir.path(), &texts);
    assert_eq!(persist(&cold, &store, &files[..1], &indexes).unwrap(), 1);
    assert!(all_present(&cold, &store, &files[..1], &indexes));
    assert!(!all_present(&cold, &store, &files[1..], &indexes));
}

/// REQ-9895, REQ-8304: a warm start reads the stored tree for an
/// unchanged file and gets the tree a cold start extracts, with its own
/// file id, and a changed file ignores the stored tree.
#[test]
fn a_stored_tree_serves_unchanged_content_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<ItemTreeIndex>()];
    let text = "package p; class A { void f() {} }";

    let mut cold = VlieDatabase::new();
    cold.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&cold, 1, "p/A.java", text);
    let expected = vlie_item_tree::queries::item_tree(&cold, a).clone();
    assert_eq!(persist(&cold, &store, &[a], &indexes).unwrap(), 1);

    let mut warm = VlieDatabase::new();
    warm.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&warm, 7, "p/A.java", text);
    let presence = probe(&warm, &store, &[a], &indexes);
    assert!(presence.needs_attach(&warm, a));
    assert_eq!(load(&mut warm, &store, &[a], &indexes), 1);
    assert!(!presence.needs_attach(&warm, a));
    let loaded = vlie_item_tree::queries::item_tree(&warm, a).clone();
    assert_eq!(loaded.file, FileId::new(7));
    assert_eq!(loaded.items, expected.items);
    // What was read is already stored, so nothing is written again.
    assert_eq!(persist(&warm, &store, &[a], &indexes).unwrap(), 0);

    let mut changed = VlieDatabase::new();
    changed.set_availability(AvailabilityLevel::FullyParsed);
    let b = file(&changed, 1, "p/A.java", "package p; class B {}");
    assert!(!presence.needs_attach(&changed, b));
    assert_eq!(load(&mut changed, &store, &[b], &indexes), 0);
}

/// ADR-0452 (#935): `load` probes key presence without deserializing
/// stored payloads onto the heap; decoding happens lazily in `stored`
/// only when a query reads that table.
#[test]
fn load_does_not_eagerly_deserialize_persisted_tables() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static DECODES: AtomicUsize = AtomicUsize::new(0);

    #[derive(Clone, Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize)]
    struct Counted(u32);

    impl<D: rkyv::rancor::Fallible + ?Sized> Deserialize<Counted, D> for ArchivedCounted {
        fn deserialize(&self, _: &mut D) -> Result<Counted, D::Error> {
            DECODES.fetch_add(1, Ordering::Relaxed);
            Ok(Counted(self.0.to_native()))
        }
    }

    struct CountingIndex;

    impl PerFileIndex for CountingIndex {
        const TABLE: Table = Table::Trigrams;
        const FORMAT_VERSION: u32 = 1;
        type Value = Counted;

        fn current(_db: &dyn Db, _file: SourceFile) -> Arc<Counted> {
            Arc::new(Counted(42))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<CountingIndex>()];
    let text = "package p; class Lazy {}";

    let cold = VlieDatabase::new();
    let a = file(&cold, 1, "p/Lazy.java", text);
    assert_eq!(persist(&cold, &store, &[a], &indexes).unwrap(), 1);

    DECODES.store(0, Ordering::Relaxed);
    let mut warm = VlieDatabase::new();
    let a = file(&warm, 2, "p/Lazy.java", text);
    assert_eq!(load(&mut warm, &store, &[a], &indexes), 1);
    assert_eq!(
        with_archived::<CountingIndex, _>(&warm, a, |v| v.0.to_native()),
        Some(42)
    );
    assert_eq!(
        DECODES.load(Ordering::Relaxed),
        0,
        "load() must not eagerly deserialize persisted entries"
    );
    assert_eq!(
        stored::<CountingIndex>(&warm, a).as_deref(),
        Some(&Counted(42))
    );
    assert_eq!(DECODES.load(Ordering::Relaxed), 1);
}

/// A rebuild reads the extracted tree without parsing in either mode.
#[test]
fn a_rebuilt_database_reads_the_trees_carried_over() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let text = "package p; class A { void f() {} }";
    for store in [None, Some(&store)] {
        let mut db = VlieDatabase::new();
        db.set_availability(AvailabilityLevel::FullyParsed);
        let a = file(&db, 1, "p/A.java", text);
        db.insert_file(FileId::new(1), a);
        let expected = vlie_item_tree::queries::item_tree(&db, a).clone();
        carry_item_trees(&mut db, store, &[a]);
        assert!(a.persisted(&db).is_some());

        let logs = Arc::new(parking_lot::Mutex::new(None));
        let rebuilt = db.rebuild_into(VlieDatabase::with_logs(logs.clone()));
        *logs.lock() = Some(Vec::new());
        let a = rebuilt.lookup_file(FileId::new(1)).unwrap();
        let tree = vlie_item_tree::queries::item_tree(&rebuilt, a).clone();
        assert_eq!(tree.items, expected.items);
        let executed = logs.lock().take().unwrap();
        assert!(
            !executed
                .iter()
                .any(|e| e.contains("parse") || e.contains("cst")),
            "the rebuilt database read the carried tree (store: {}); ran {executed:#?}",
            store.is_some()
        );
    }
}

/// Even a successfully validated archive can lose the transaction
/// that supplied it when an extent check fails after the callback.
#[cfg(unix)]
#[test]
fn a_failed_read_discards_the_archived_callbacks_result() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<TypeIndexPersist>()];
    let mut db = VlieDatabase::new();
    let source = file(&db, 1, "A.java", "class A {}");
    persist(&db, &store, &[source], &indexes).unwrap();
    assert_eq!(load(&mut db, &store, &[source], &indexes), 1);
    let data = std::fs::OpenOptions::new()
        .write(true)
        .open(store.path().join("data.mdb"))
        .unwrap();
    let count = with_archived::<TypeIndexPersist, _>(&db, source, |types| {
        let count = types.classes.len();
        data.set_len(0).unwrap();
        count
    });
    assert!(store.is_corrupt());
    assert_eq!(count, None);
}

#[test]
fn warm_types_need_no_item_tree_and_persistence_skips_existing_keys() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<TypeIndexPersist>()];
    let text = "package p; class A {} class B {}";
    let cold = VlieDatabase::new();
    let a = file(&cold, 1, "p/A.java", text);
    assert_eq!(persist(&cold, &store, &[a], &indexes).unwrap(), 1);
    assert_eq!(persist(&cold, &store, &[a], &indexes).unwrap(), 0);
    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let mut warm = VlieDatabase::with_logs(logs.clone());
    let a = file(&warm, 4, "p/A.java", text);
    warm.set_availability(AvailabilityLevel::FullyParsed);
    let id = a.file_id(&warm);
    warm.insert_file(id, a);
    let workspace = vlie_salsa::Workspace::new(&warm, Arc::from([id]));
    warm.set_workspace(workspace);
    assert_eq!(load(&mut warm, &store, &[a], &indexes), 1);
    assert!(
        vlie_item_tree::file_types::indexed_file_types(&warm, a)
            .classes
            .iter()
            .any(|name| name.as_str() == "B")
    );
    assert_eq!(
        with_archived::<TypeIndexPersist, _>(&warm, a, |v| v.classes.len()),
        Some(2)
    );
    assert!(
        logs.lock()
            .as_ref()
            .unwrap()
            .iter()
            .all(|l| !l.contains("item_tree("))
    );
}

#[test]
fn persist_writes_multiple_batches_past_chunk_size() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<ItemTreeIndex>()];

    let mut cold = VlieDatabase::new();
    cold.set_availability(AvailabilityLevel::FullyParsed);
    let files: Vec<SourceFile> = (0..550u32)
        .map(|i| {
            file(
                &cold,
                i + 1,
                &format!("p/C{i}.java"),
                &format!("package p; class C{i} {{}}"),
            )
        })
        .collect();
    assert_eq!(persist(&cold, &store, &files, &indexes).unwrap(), 550);

    let mut warm = VlieDatabase::new();
    warm.set_availability(AvailabilityLevel::FullyParsed);
    let warm_files: Vec<SourceFile> = (0..550u32)
        .map(|i| {
            file(
                &warm,
                i + 1000,
                &format!("p/C{i}.java"),
                &format!("package p; class C{i} {{}}"),
            )
        })
        .collect();
    assert_eq!(load(&mut warm, &store, &warm_files, &indexes), 550);
}

/// A Kotlin file that is moved keeps its text, and its types name the facade
/// of the new file, which a cold start gives too.
#[test]
fn a_moved_kotlin_file_reads_no_types_of_its_old_name() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<TypeIndexPersist>()];
    let text = "package p\nfun f() = 1";
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&db, 1, "p/A.kt", text);
    a.set_language(&mut db).to(Language::Kotlin);
    let b = file(&db, 2, "p/B.kt", text);
    b.set_language(&mut db).to(Language::Kotlin);
    // Two files with one text have two values, as each names its facade.
    assert_eq!(persist(&db, &store, &[a, b], &indexes).unwrap(), 2);
    assert_eq!(load(&mut db, &store, &[a, b], &indexes), 2);
    let types = |db: &VlieDatabase, file| stored::<TypeIndexPersist>(db, file).unwrap();
    for file in [a, b] {
        assert_eq!(
            *types(&db, file),
            vlie_item_tree::FileTypes::collect(&db, file)
        );
    }
    assert_ne!(types(&db, a), types(&db, b));

    let moved = types(&db, b);
    a.set_path(&mut db).to("p/B.kt".into());
    assert_eq!(types(&db, a), moved);
    a.set_path(&mut db).to("p/C.kt".into());
    assert!(stored::<TypeIndexPersist>(&db, a).is_none());
}

/// Two projects of one worktree keep their own path entries of equal files,
/// each shared with the same project of a sibling, and a file outside every
/// worktree is one file in all of them.
#[test]
fn a_path_entry_belongs_to_its_place_in_the_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let [main, linked] = worktrees(dir.path());
    let store = Store::shared(&dir.path().join("store")).unwrap();
    let view = |root: &Path| CheckoutStore::new(store.clone(), root);
    let indexes = [erased::<TypeIndexPersist>()];
    let text = "package p; class A {}";
    let at = |path: &Path| {
        let mut db = VlieDatabase::new();
        db.set_availability(AvailabilityLevel::FullyParsed);
        let a = file(&db, 1, &vlie_core::logical_path(path), text);
        (db, a)
    };
    for root in [&main, &linked] {
        for project in ["one", "two"] {
            std::fs::create_dir(root.join(project)).unwrap();
        }
    }
    let outside = dir.path().canonicalize().unwrap().join("shared/A.java");
    let paths = |root: &Path| {
        let place = |project: &str| (root.join(project), root.join(project).join("A.java"));
        [
            place("one"),
            place("two"),
            (root.join("one"), outside.clone()),
        ]
    };
    for (root, written) in [(&main, 1), (&linked, 0)] {
        for (project, path) in paths(root) {
            let (db, a) = at(&path);
            let count = persist(&db, &view(&project), &[a], &indexes).unwrap();
            assert_eq!(count, written, "{path:?}");
        }
    }
}

#[test]
fn attach_unions_tables_mask_for_same_reader_and_hash() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let text = "package p; class A {}";
    let both = [erased::<ItemTreeIndex>(), erased::<TypeIndexPersist>()];

    let mut cold = VlieDatabase::new();
    cold.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&cold, 1, "p/A.java", text);
    assert_eq!(persist(&cold, &store, &[a], &both).unwrap(), 2);

    let mut warm = VlieDatabase::new();
    warm.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&warm, 2, "p/A.java", text);
    assert_eq!(
        load(&mut warm, &store, &[a], &[erased::<TypeIndexPersist>()]),
        1
    );
    let handle = a.persisted(&warm).unwrap();
    assert!(handle.has_table(Table::TypeIndex.bit()));
    assert!(!handle.has_table(Table::ItemTree.bit()));

    assert_eq!(
        load(&mut warm, &store, &[a], &[erased::<ItemTreeIndex>()]),
        1
    );
    let handle = a.persisted(&warm).unwrap();
    assert!(handle.has_table(Table::TypeIndex.bit()));
    assert!(handle.has_table(Table::ItemTree.bit()));
    assert!(stored::<TypeIndexPersist>(&warm, a).is_some());
    assert!(stored::<ItemTreeIndex>(&warm, a).is_some());
}

#[test]
fn carry_item_trees_preserves_existing_table_bits_and_handles_unknown_hash() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let text = "package p; class A {}";

    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    let known = file(&db, 1, "p/A.java", text);
    let unknown = SourceFile::new(
        &db,
        FileId::new(2),
        vlie_salsa::SourceText::from("package p; class Unknown {}"),
        ContentHash::UNKNOWN,
        Language::Java,
        "p/Unknown.java".into(),
    );
    assert_eq!(
        persist(&db, &store, &[known], &[erased::<TypeIndexPersist>()]).unwrap(),
        1
    );
    assert_eq!(
        load(&mut db, &store, &[known], &[erased::<TypeIndexPersist>()]),
        1
    );
    let before = known.persisted(&db).unwrap();
    assert!(before.has_table(Table::TypeIndex.bit()));

    carry_item_trees(&mut db, Some(&store), &[known, unknown]);

    let after = known.persisted(&db).unwrap();
    assert!(Arc::ptr_eq(&before.reader, &after.reader));
    assert!(after.has_table(Table::TypeIndex.bit()));
    assert!(after.has_table(Table::ItemTree.bit()));
    assert!(stored::<TypeIndexPersist>(&db, known).is_some());
    assert!(stored::<ItemTreeIndex>(&db, known).is_some());
    assert!(unknown.persisted(&db).is_none());
}

#[test]
fn carry_item_trees_memory_fallback_preserves_existing_other_tables() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());

    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    let known = file(&db, 1, "p/A.java", "package p; class A {}");
    let sibling = file(&db, 2, "p/B.java", "package p; class B {}");
    assert_eq!(
        persist(
            &db,
            &store,
            &[known, sibling],
            &[erased::<TypeIndexPersist>()],
        )
        .unwrap(),
        2
    );
    assert_eq!(
        load(
            &mut db,
            &store,
            &[known, sibling],
            &[erased::<TypeIndexPersist>()],
        ),
        2
    );
    assert!(
        known
            .persisted(&db)
            .unwrap()
            .has_table(Table::TypeIndex.bit())
    );
    assert!(
        !known
            .persisted(&db)
            .unwrap()
            .has_table(Table::ItemTree.bit())
    );

    carry_item_trees(&mut db, None, &[known, sibling]);

    let known_after = known.persisted(&db).unwrap();
    let sibling_after = sibling.persisted(&db).unwrap();
    assert!(Arc::ptr_eq(&known_after.reader, &sibling_after.reader));
    assert!(known_after.has_table(Table::TypeIndex.bit()));
    assert!(known_after.has_table(Table::ItemTree.bit()));
    assert!(stored::<TypeIndexPersist>(&db, known).is_some());
    assert!(stored::<ItemTreeIndex>(&db, known).is_some());
    assert!(stored::<TypeIndexPersist>(&db, sibling).is_some());
    assert!(stored::<ItemTreeIndex>(&db, sibling).is_some());
}

#[test]
fn worktree_and_config_churn_retires_idle_stores_while_persisted_readers_stay_live() {
    let dir = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir(&root).unwrap();
    let indexes = [erased::<ItemTreeIndex>()];

    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    let src = file(
        &db,
        1,
        &vlie_core::logical_path(&root.join("A.java")),
        "package p; class A {}",
    );
    let first_store = open_workspace_store_for_model_in(&root, cache.path(), 1, &indexes).unwrap();
    let first_weak = Arc::downgrade(first_store.shared());
    assert_eq!(persist(&db, &first_store, &[src], &indexes).unwrap(), 1);
    assert_eq!(load(&mut db, &first_store, &[src], &indexes), 1);

    // Dropping the worktree CheckoutStore leaves the attached Persisted reader
    // lease alive on `db`.
    drop(first_store);
    assert!(
        first_weak.upgrade().is_some(),
        "attached Persisted handle still holds a reader lease"
    );

    // Churn through distinct configuration salts; every idle store retires on drop.
    for model in 2..=12u64 {
        let store =
            open_workspace_store_for_model_in(&root, cache.path(), model, &indexes).unwrap();
        let weak = Arc::downgrade(store.shared());
        assert_eq!(persist(&db, &store, &[src], &indexes).unwrap(), 1);
        drop(store);
        assert!(
            weak.upgrade().is_none(),
            "churned store for model {model} must retire once idle"
        );
    }

    // Concurrent readers on `db` still read their persisted item tree cleanly.
    let tree = stored::<ItemTreeIndex>(&db, src).expect("reader lease serves persisted tree");
    assert!(tree.package.is_some());

    // Detaching persisted handles releases the last reader lease on the first store.
    detach(&mut db, &[src]);
    assert!(first_weak.upgrade().is_none());
}

/// Compiler-supplied enum `values()` and `valueOf(String)` signatures serialize
/// owned `TypeRef::ClassIdentity` references (never ambiguous `String` names),
/// survive warm reload without re-parsing, and re-extract cleanly on edit.
#[test]
fn persisted_enum_item_tree_preserves_compiler_supplied_class_identity_across_warm_reload_and_edit()
{
    use vlie_item_tree::{ClassIdentity, Item, MemberItem, Name, TypeRef};

    let dir = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let [main, linked] = worktrees(dir.path());
    let indexes = [erased::<ItemTreeIndex>(), erased::<TypeIndexPersist>()];
    let open = |root: &Path| open_workspace_store_in(root, cache.path(), &indexes).unwrap();
    let (first, second) = (open(&main), open(&linked));

    let assert_enum_identities = |tree: &vlie_item_tree::ItemTree, enum_name: &str| {
        let enum_class = tree
            .items
            .iter()
            .find_map(|item| match item {
                Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == enum_name) => {
                    Some(c)
                }
                _ => None,
            })
            .expect("enum item present");
        let values = enum_class
            .members
            .iter()
            .find_map(|m| match m {
                MemberItem::Method(method) if method.name.as_str() == "values" => Some(method),
                _ => None,
            })
            .expect("compiler-supplied values()");
        let expected_enum_id = ClassIdentity::Declaring(Name::new(enum_name));
        assert!(
            matches!(
                &values.return_type,
                Some(TypeRef::Array { element, .. })
                    if matches!(
                        element.as_ref(),
                        TypeRef::ClassIdentity { identity, .. } if identity == &expected_enum_id
                    )
            ),
            "values() must return Declaring ClassIdentity array for {enum_name}: {:?}",
            values.return_type
        );
        let value_of = enum_class
            .members
            .iter()
            .find_map(|m| match m {
                MemberItem::Method(method) if method.name.as_str() == "valueOf" => Some(method),
                _ => None,
            })
            .expect("compiler-supplied valueOf(String)");
        assert!(
            matches!(
                &value_of.return_type,
                Some(TypeRef::ClassIdentity { identity, .. }) if identity == &expected_enum_id
            ),
            "valueOf() must return Declaring ClassIdentity for {enum_name}: {:?}",
            value_of.return_type
        );
        let expected_string_id = ClassIdentity::Absolute {
            package: Name::new("java.lang"),
            path: Box::from([Name::new("String")]),
        };
        assert_eq!(value_of.params.len(), 1);
        assert!(
            matches!(
                &value_of.params[0].type_ref,
                TypeRef::ClassIdentity { identity, .. } if identity == &expected_string_id
            ),
            "valueOf(String) parameter must keep absolute java.lang.String ClassIdentity even with shadowed String: {:?}",
            value_of.params[0].type_ref
        );
    };

    let initial = [
        ("p/String.java", "package p; public class String {}"),
        (
            "p/Color.java",
            "package p; public enum Color { RED, GREEN }",
        ),
    ];
    let (cold, cold_files, _) = workspace_at(&main, &initial);
    assert_enum_identities(
        vlie_item_tree::queries::item_tree(&cold, cold_files[1]),
        "Color",
    );
    assert_eq!(persist(&cold, &first, &cold_files, &indexes).unwrap(), 4);

    // Warm reload in a fresh database reads persisted ItemTreeIndex without
    // running CST parsing and preserves the ClassIdentity references verbatim.
    let (mut warm, warm_files, warm_logs) = workspace_at(&linked, &initial);
    load(&mut warm, &second, &warm_files, &indexes);
    let reloaded = vlie_item_tree::queries::item_tree(&warm, warm_files[1]);
    assert_enum_identities(reloaded, "Color");
    let parsed_on_warm = warm_logs
        .lock()
        .take()
        .unwrap()
        .iter()
        .filter(|q| q.contains("cst("))
        .count();
    assert_eq!(
        parsed_on_warm, 0,
        "warm reload must not parse unchanged enum"
    );

    // Editing the enum forces re-extraction and re-persistence with the new
    // declaring ClassIdentity and preserved java.lang.String identity.
    let edited = [
        ("p/String.java", "package p; public class String {}"),
        (
            "p/Color.java",
            "package p; public enum Shade { LIGHT, DARK }",
        ),
    ];
    let (mut after_edit, edit_files, edit_logs) = workspace_at(&linked, &edited);
    load(&mut after_edit, &second, &edit_files, &indexes);
    let reextracted = vlie_item_tree::queries::item_tree(&after_edit, edit_files[1]);
    assert_enum_identities(reextracted, "Shade");
    let parsed_after_edit = edit_logs
        .lock()
        .take()
        .unwrap()
        .iter()
        .filter(|q| q.contains("cst("))
        .count();
    assert!(
        parsed_after_edit > 0,
        "edited enum must re-extract from source"
    );
    assert_eq!(
        persist(&after_edit, &second, &edit_files, &indexes).unwrap(),
        2
    );

    // A second warm reload sees the newly persisted Shade tree without parsing.
    let (mut warm2, warm2_files, warm2_logs) = workspace_at(&main, &edited);
    load(&mut warm2, &first, &warm2_files, &indexes);
    assert_enum_identities(
        vlie_item_tree::queries::item_tree(&warm2, warm2_files[1]),
        "Shade",
    );
    let parsed_on_warm2 = warm2_logs
        .lock()
        .take()
        .unwrap()
        .iter()
        .filter(|q| q.contains("cst("))
        .count();
    assert_eq!(
        parsed_on_warm2, 0,
        "second warm reload must hit persisted Shade tree"
    );
}
