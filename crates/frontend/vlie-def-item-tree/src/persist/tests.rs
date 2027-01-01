// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the per-file index lifecycle against a real store.

use super::*;
use vlie_core::{ContentHash, FileId};
use vlie_salsa::{AvailabilityLevel, CompilationId, FileCompilations, Language, VlieDatabase};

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
            let tree = crate::queries::item_tree(&db, file);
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
        .map(|&f| crate::queries::item_tree(&cold, f).items.clone())
        .collect();
    assert_ne!(expected[0], expected[1]);
    assert_eq!(persist(&cold, &store, &files, &indexes).unwrap(), 1);

    let (mut warm, files, logs) = workspace_at(dir.path(), &texts);
    assert_eq!(load(&mut warm, &store, &files, &indexes), 2);
    let read: Vec<_> = files
        .iter()
        .map(|&f| crate::queries::item_tree(&warm, f).items.clone())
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
    let expected = crate::queries::item_tree(&cold, a).clone();
    assert_eq!(persist(&cold, &store, &[a], &indexes).unwrap(), 1);

    let mut warm = VlieDatabase::new();
    warm.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&warm, 7, "p/A.java", text);
    let presence = probe(&warm, &store, &[a], &indexes);
    assert!(presence.needs_attach(&warm, a));
    assert_eq!(load(&mut warm, &store, &[a], &indexes), 1);
    assert!(!presence.needs_attach(&warm, a));
    let loaded = crate::queries::item_tree(&warm, a).clone();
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
        let expected = crate::queries::item_tree(&db, a).clone();
        carry_item_trees(&mut db, store, &[a]);
        assert!(a.persisted(&db).is_some());

        let logs = Arc::new(parking_lot::Mutex::new(None));
        let rebuilt = db.rebuild_into(VlieDatabase::with_logs(logs.clone()));
        *logs.lock() = Some(Vec::new());
        let a = rebuilt.lookup_file(FileId::new(1)).unwrap();
        let tree = crate::queries::item_tree(&rebuilt, a).clone();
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

/// REQ-8304: two compilation views of one shared source keep their own
/// per-compilation values, which neither overwrites, and a restart reads
/// each view's own value back.
#[test]
fn compilation_views_of_one_source_keep_their_own_values() {
    #[derive(Debug, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
    struct Seen(String);

    struct PerView;

    impl PerFileIndex for PerView {
        const TABLE: Table = Table::Usage;
        const FORMAT_VERSION: u32 = 1;
        type Value = Seen;

        fn current(db: &dyn Db, file: SourceFile) -> Arc<Seen> {
            let name = file_compilation(db, file).map(|c| c.name.to_string());
            Arc::new(Seen(name.unwrap_or_default()))
        }
    }

    let views = |db: &mut VlieDatabase| {
        let text = "package p; class Shared {}";
        let main = file(db, 1, "p/Shared.java", text);
        let test = file(db, 2, "p/Shared.java", text);
        let id = |name: &str| vlie_salsa::CompilationId {
            module: "m".into(),
            name: name.into(),
        };
        let by_file = std::collections::BTreeMap::from([
            (FileId::new(1), id("main")),
            (FileId::new(2), id("test")),
        ]);
        let compilations = vlie_salsa::FileCompilations::new(db, by_file, Default::default());
        db.set_file_compilations(compilations);
        [main, test]
    };
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<PerView>()];
    let mut cold = VlieDatabase::new();
    let files = views(&mut cold);
    assert_eq!(persist(&cold, &store, &files, &indexes).unwrap(), 2);

    let mut warm = VlieDatabase::new();
    let files = views(&mut warm);
    assert_eq!(load(&mut warm, &store, &files, &indexes), 2);
    let seen: Vec<_> = files
        .iter()
        .map(|&f| stored::<PerView>(&warm, f).map(|v| v.0.clone()))
        .collect();
    assert_eq!(seen, [Some("main".to_owned()), Some("test".to_owned())]);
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
        crate::file_types::indexed_file_types(&warm, a)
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

/// A path-keyed index whose value names where its file is and what compiles
/// it, so a value read for another place or compilation shows.
struct Placed;

#[derive(Clone, Debug, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct Place(String);

impl PerFileIndex for Placed {
    const TABLE: Table = Table::Usage;
    const FORMAT_VERSION: u32 = 1;
    const NEEDS_CURRENT_CHECK: bool = true;
    type Value = Place;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<Place> {
        let compilation = file_compilation(db, file);
        Arc::new(Place(format!("{} {compilation:?}", file.path(db))))
    }
}

fn compiled_by(db: &mut VlieDatabase, file: SourceFile, name: &str) {
    let id = CompilationId {
        module: "m".into(),
        name: name.into(),
    };
    let by_file = std::collections::BTreeMap::from([(file.file_id(db), id)]);
    match db.file_compilations() {
        Some(compilations) => {
            compilations.set_by_file(db).to(by_file);
        }
        None => {
            let compilations = FileCompilations::new(db, by_file, Default::default());
            db.set_file_compilations(compilations);
        }
    }
}

/// REQ-8304: a file that changes its compilation or its path after its
/// handle was attached, with its text unchanged, reads nothing stored for
/// what it was, and reads what is stored for what it is now.
#[test]
fn an_attached_handle_follows_the_files_path_and_compilation() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<Placed>()];
    let mut db = VlieDatabase::new();
    let a = file(&db, 1, "p/A.java", "package p; class A {}");
    compiled_by(&mut db, a, "main");
    persist(&db, &store, &[a], &indexes).unwrap();
    assert_eq!(load(&mut db, &store, &[a], &indexes), 1);
    let read = |db: &VlieDatabase| stored::<Placed>(db, a).map(|place| place.0.clone());
    let main = Placed::current(&db, a).0.clone();
    assert_eq!(read(&db), Some(main.clone()));

    compiled_by(&mut db, a, "test");
    assert_eq!(read(&db), None);
    persist(&db, &store, &[a], &indexes).unwrap();
    assert_eq!(read(&db), Some(Placed::current(&db, a).0.clone()));

    compiled_by(&mut db, a, "main");
    a.set_path(&mut db).to("p/B.java".into());
    assert_eq!(read(&db), None);
    a.set_path(&mut db).to("p/A.java".into());
    assert_eq!(read(&db), Some(main));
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
        assert_eq!(*types(&db, file), crate::FileTypes::collect(&db, file));
    }
    assert_ne!(types(&db, a), types(&db, b));

    let moved = types(&db, b);
    a.set_path(&mut db).to("p/B.kt".into());
    assert_eq!(types(&db, a), moved);
    a.set_path(&mut db).to("p/C.kt".into());
    assert!(stored::<TypeIndexPersist>(&db, a).is_none());
}

/// REQ-8628: a stored value that is no valid archive isn't taken for an
/// absent one, which would drop what the siblings read: the write fails and
/// the store is rebuilt.
#[test]
fn a_merge_into_an_invalid_archive_quarantines_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let db = VlieDatabase::new();
    let a = file(&db, 1, "p/A.java", "package p; class A {}");
    let key = store.key(&StoreEntry::of(&db, a), Placed::TABLE);
    store
        .write(|w| w.put_raw(Placed::TABLE, &key, &[2]))
        .unwrap();
    // The index is stale by its own check, so the write joins the value.
    struct Stale;
    impl PerFileIndex for Stale {
        const TABLE: Table = Placed::TABLE;
        const FORMAT_VERSION: u32 = 1;
        const NEEDS_CURRENT_CHECK: bool = true;
        type Value = Place;
        fn current(db: &dyn Db, file: SourceFile) -> Arc<Place> {
            Placed::current(db, file)
        }
        fn is_current(_: &dyn Db, _: SourceFile, _: &CheckoutId) -> bool {
            false
        }
    }
    let written = persist(&db, &store, &[a], &[erased::<Stale>()]);
    assert!(matches!(
        written,
        Err(StoreError::Corrupt { table: "usage" })
    ));
    assert!(store.is_corrupt());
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
fn batch_write_excludes_modified_entries_from_references() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let indexes = [erased::<ItemTreeIndex>()];

    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&db, 1, "A.java", "class A {}");
    let b = file(&db, 2, "B.java", "class B { int oldField; }");
    db.insert_file(FileId::new(1), a);
    db.insert_file(FileId::new(2), b);

    let entry_a = StoreEntry::of(&db, a);
    let old_entry_b = StoreEntry::of(&db, b);
    let mut batch = Batch::of(&db, &[a, b]);
    assert!(batch.probe(&store, &indexes));

    // Edit `b` after probing and before encoding so `encode` skips it.
    let edited = "class B { int newField; }";
    b.set_text(&mut db).to(vlie_salsa::SourceText::from(edited));
    b.set_content_hash(&mut db).to(ContentHash::of(edited));

    let fresh = batch.encode(&db, &store, &indexes).unwrap();
    assert_eq!(fresh.len(), 1);
    assert_eq!(batch.write(&store, &fresh).unwrap(), 1);
    assert!(
        store
            .holds_all(store.checkout(), &[store.reference(&entry_a)])
            .unwrap()
    );
    assert!(
        !store
            .holds_all(store.checkout(), &[store.reference(&old_entry_b)])
            .unwrap()
    );
}

#[test]
fn checkout_below_handles_filesystem_root() {
    let dir = tempfile::tempdir().unwrap();
    let shared = Store::shared(dir.path()).unwrap();
    let root = CheckoutStore::with_worktree(Arc::clone(&shared), "/");
    assert_eq!(root.below("/src/A.java"), "src/A.java");
    assert_eq!(root.below("/A.java"), "A.java");
    assert_eq!(root.below("/"), "");

    let trailing = CheckoutStore::with_worktree(shared, "/repo/");
    assert_eq!(trailing.below("/repo/src/A.java"), "src/A.java");
    assert_eq!(trailing.below("/repo"), "");
    assert_eq!(trailing.below("/repo2/A.java"), "/repo2/A.java");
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
