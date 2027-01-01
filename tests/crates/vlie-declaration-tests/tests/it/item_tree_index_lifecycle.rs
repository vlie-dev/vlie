// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the per-file index lifecycle against a real store.

use salsa::Setter;
use std::path::Path;
use std::sync::Arc;
use vlie_core::{ContentHash, FileId};
use vlie_item_tree::persist::{
    Batch, CheckoutStore, ItemTreeIndex, PerFileIndex, StoreEntry, erased, file_compilation, load,
    persist, relative_path_below, stored,
};
use vlie_salsa::{AvailabilityLevel, CompilationId, FileCompilations, Language, VlieDatabase};
use vlie_salsa::{Db, SourceFile};
use vlie_store::{CheckoutId, Store, StoreError, Table};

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
    assert_eq!(relative_path_below("/", "/src/A.java"), "src/A.java");
    assert_eq!(relative_path_below("/", "/A.java"), "A.java");
    assert_eq!(relative_path_below("/", "/"), "");
    assert_eq!(
        relative_path_below("/repo/", "/repo/src/A.java"),
        "src/A.java"
    );
    assert_eq!(relative_path_below("/repo/", "/repo"), "");
    assert_eq!(
        relative_path_below("/repo/", "/repo2/A.java"),
        "/repo2/A.java"
    );
}
