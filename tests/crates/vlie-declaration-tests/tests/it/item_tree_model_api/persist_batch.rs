// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a batch writes, for which files, and what it records of them.

use std::sync::Arc;

use vlie_core::{ContentHash, FileId, Language};
use vlie_item_tree::persist::{
    Batch, CheckoutPort, CheckoutStore, Fresh, ItemTreeIndex, StoreEntry, StoredIndex,
    carry_item_trees, erased, load, persist, present_masks, stored,
};
use vlie_salsa::{SourceFile, TestDb};
use vlie_store::{StoreError, Table};

use super::persist::{Claimed, Claims, Length, Note, Place, bytes, compile, store_at};

fn holds(store: &dyn CheckoutPort, entry: &StoreEntry) -> bool {
    store.holds(&[store.reference(entry)]).unwrap()
}

fn entry(db: &TestDb, file: SourceFile) -> StoreEntry {
    StoreEntry::of(db.db(), file)
}

/// Two files with one text, and one with another.
fn files(db: &mut TestDb) -> [SourceFile; 3] {
    let files = [
        ("p/A.java", "class A {}"),
        ("q/A.java", "class A {}"),
        ("p/B.java", "class B { }"),
    ]
    .map(|(path, text)| db.add_file_at(path, text, Language::Java).0);
    db.seal_workspace();
    files
}

/// Files with one text give a content table one value, and a path table one
/// for each place.
#[test]
fn one_text_is_written_once_for_its_content_and_once_for_each_place() {
    let store = vlie_test_mocks::MemoryCheckout::new(std::path::Path::new("/workspace"));
    let mut db = TestDb::new();
    let files = files(&mut db);
    let ids = files.map(|file| file.file_id(db.db()));
    let indexes = [erased::<Length>(), erased::<Place>()];
    let mut batch = Batch::of(db.db(), &files);
    assert!(batch.probe(&store, &indexes));
    let fresh = batch.encode(db.db(), &store, &indexes).unwrap();
    let written: Vec<FileId> = fresh.iter().map(Fresh::file).collect();
    assert_eq!(written, [ids[0], ids[0], ids[1], ids[2], ids[2]]);
    assert_eq!(batch.write(&store, &fresh).unwrap(), 5);

    assert_eq!(load(db.db_mut(), &store, &files, &indexes), 3);
    for (file, length, place) in [
        (files[0], "10 of p/A.java", "p/A.java@"),
        (files[1], "10 of q/A.java", "q/A.java@"),
        (files[2], "11 of p/B.java", "p/B.java@"),
    ] {
        assert_eq!(
            *stored::<Length>(db.db(), file).unwrap(),
            Note(length.into())
        );
        assert_eq!(*stored::<Place>(db.db(), file).unwrap(), Note(place.into()));
    }
    assert!(!batch.probe(&store, &indexes), "the store lacks nothing");
    assert!(batch.encode(db.db(), &store, &indexes).unwrap().is_empty());
}

/// A probe reads the store for the values of the asked indexes alone.
#[test]
fn a_probe_asks_for_what_the_store_lacks() {
    let store = vlie_test_mocks::MemoryCheckout::new(std::path::Path::new("/workspace"));
    let mut db = TestDb::new();
    let files = files(&mut db);
    persist(db.db(), &store, &files[..2], &[erased::<Length>()]).unwrap();
    let asks = |files: &[SourceFile], indexes: &[&dyn StoredIndex]| {
        Batch::of(db.db(), files).probe(&store, indexes)
    };
    assert!(!asks(&files[..2], &[erased::<Length>()]));
    assert!(asks(&files, &[erased::<Length>()]), "one file's is missing");
    assert!(asks(&files[..1], &[erased::<Length>(), erased::<Place>()]));
    assert!(!asks(&files, &[]));
    assert!(!asks(&[], &[erased::<Length>()]));
    // Only the database tells whether a claimed value is current.
    persist(db.db(), &store, &files, &[erased::<Claims>()]).unwrap();
    assert!(asks(&files, &[erased::<Claims>()]));
}

/// A file that went away or moved to another compilation between the probe
/// and the write gives no value, and the write doesn't say it is held.
#[test]
fn a_batch_leaves_out_what_changed_since_it_was_made() {
    let store = vlie_test_mocks::MemoryCheckout::new(std::path::Path::new("/workspace"));
    let mut db = TestDb::new();
    let [a, _, b] = files(&mut db);
    compile(&mut db, &[(a, "main"), (b, "main")]);
    let indexes = [erased::<Place>()];
    let [entry_a, entry_b] = [a, b].map(|file| entry(&db, file));
    let gone = StoreEntry {
        path: "p/Gone.java".into(),
        ..entry_a.clone()
    };
    let mut batch = Batch::new(vec![
        (a.file_id(db.db()), entry_a.clone()),
        (b.file_id(db.db()), entry_b.clone()),
        (FileId::new(99), gone.clone()),
    ]);
    assert!(batch.probe(&store, &indexes));

    compile(&mut db, &[(a, "main"), (b, "test")]);
    let fresh = batch.encode(db.db(), &store, &indexes).unwrap();
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].file(), a.file_id(db.db()));
    assert_eq!(batch.write(&store, &fresh).unwrap(), 1);
    assert!(holds(&store, &entry_a));
    assert!(!holds(&store, &entry_b), "another compilation");
    assert!(!holds(&store, &gone), "no such file");

    // The file is back where the batch saw it, so the batch stands for it.
    compile(&mut db, &[(a, "main"), (b, "main")]);
    let fresh = batch.encode(db.db(), &store, &indexes).unwrap();
    assert!(fresh.iter().any(|fresh| fresh.file() == b.file_id(db.db())));
    batch.write(&store, &fresh).unwrap();
    assert!(holds(&store, &entry_b));
}

/// Content nobody could read is in no batch.
#[test]
fn unknown_content_is_never_written() {
    let store = vlie_test_mocks::MemoryCheckout::new(std::path::Path::new("/workspace"));
    let mut db = TestDb::new();
    let [a, ..] = files(&mut db);
    let known = entry(&db, a);
    let unknown = StoreEntry {
        content_hash: ContentHash::UNKNOWN,
        ..known.clone()
    };
    let id = a.file_id(db.db());
    let mut batch = Batch::new(vec![(id, unknown.clone())]);
    let indexes = [erased::<Length>()];
    assert!(!batch.probe(&store, &indexes));
    assert!(batch.encode(db.db(), &store, &indexes).unwrap().is_empty());
    assert_eq!(batch.write(&store, &[]).unwrap(), 0);
    assert!(!holds(&store, &unknown));
    let mut batch = Batch::new(vec![(id, unknown), (id, known)]);
    assert!(batch.probe(&store, &indexes));
}

/// A store that lacks no value still learns which files this checkout holds.
#[test]
fn a_write_without_values_records_the_files() {
    let dir = tempfile::tempdir().unwrap();
    let [first, second] = ["first", "second"].map(|name| {
        let root = dir.path().join(name);
        std::fs::create_dir(&root).unwrap();
        store_at(&dir.path().join("store"), &root)
    });
    let mut db = TestDb::new();
    let files = files(&mut db);
    let indexes = [erased::<Length>()];
    assert_eq!(persist(db.db(), &first, &files, &indexes).unwrap(), 2);
    let entry = entry(&db, files[0]);
    assert!(holds(&first, &entry) && !holds(&second, &entry));
    assert_eq!(persist(db.db(), &second, &files, &indexes).unwrap(), 0);
    assert!(holds(&first, &entry) && holds(&second, &entry));
    // Nothing is new, so nothing is written.
    assert_eq!(persist(db.db(), &second, &files, &indexes).unwrap(), 0);
    assert_eq!(persist(db.db(), &second, &[], &indexes).unwrap(), 0);
}

/// The values of a claimed index name each checkout that holds the text, the
/// writing one included, and lose one that took up another text.
#[test]
fn a_claimed_value_names_the_checkouts_that_hold_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let [first, second] = ["first", "second"].map(|name| {
        let root = dir.path().join(name);
        std::fs::create_dir(&root).unwrap();
        store_at(&dir.path().join("store"), &root)
    });
    let [a, b] = [&first, &second].map(|store| store.checkout().id());
    let mut db = TestDb::new();
    let [file, ..] = files(&mut db);
    let index = erased::<Claims>();
    let key = first.key(&entry(&db, file), Table::SubtypeEdges);
    let claims = |db: &TestDb, store: &Arc<CheckoutStore>| {
        assert_eq!(persist(db.db(), store, &[file], &[index]).unwrap(), 1);
        let mut found = None;
        store.get_checked(Table::SubtypeEdges, &key, |bytes| {
            let value = rkyv::from_bytes::<Claimed, rkyv::rancor::Error>(bytes);
            found = Some(value.unwrap().0);
            true
        });
        found.expect("the value is stored")
    };
    assert_eq!(claims(&db, &first), [a]);
    assert_eq!(claims(&db, &second), [a, b]);
    assert_eq!(claims(&db, &first), [b, a]);
    second.hold(&[]);
    assert_eq!(claims(&db, &first), [a]);
}

/// REQ-8634: while a peer holds the write lock the store still serves what it
/// has, and only a value that needs writing is refused. The trees of a
/// rebuild then stay in memory.
#[test]
fn a_store_a_peer_writes_is_read_alone() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    let mut db = TestDb::new();
    let files = files(&mut db);
    let indexes = [erased::<Length>()];
    persist(db.db(), &store, &files, &indexes).unwrap();
    store.hold(&[]);
    let entries = files.map(|file| entry(&db, file));
    let locks = vlie_store::lock::WriteLocks::open(store.path()).unwrap();
    let locked = locks.acquire(std::time::Duration::ZERO).ok().unwrap();

    assert_eq!(persist(db.db(), &store, &files, &indexes).unwrap(), 0);
    store.hold(&entries);
    assert!(!holds(&store, &entries[0]), "nothing was recorded");
    let refused = persist(db.db(), &store, &files, &[erased::<Place>()]);
    assert!(
        matches!(refused, Err(StoreError::ReadOnly { .. })),
        "{refused:?}"
    );
    carry_item_trees(db.db_mut(), Some(&store), &files);
    let handle = files[0].persisted(db.db()).unwrap();
    assert!(!Arc::ptr_eq(&handle.reader, &store.reader()));
    assert!(stored::<ItemTreeIndex>(db.db(), files[0]).is_some());

    drop(locked);
    assert_eq!(persist(db.db(), &store, &files, &indexes).unwrap(), 0);
    assert!(holds(&store, &entries[0]));
}

/// A value that can't be joined stops the write: nothing of the batch is
/// stored, the values of other indexes included.
#[test]
fn a_damaged_stored_value_stops_the_whole_batch() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    let mut db = TestDb::new();
    let [file, ..] = files(&mut db);
    let entry = entry(&db, file);
    let key = store.key(&entry, Table::SubtypeEdges);
    store
        .write(|w| w.put_raw(Table::SubtypeEdges, &key, &[0xFF]))
        .unwrap();
    let indexes = [erased::<Length>(), erased::<Claims>()];
    let result = persist(db.db(), &store, &[file], &indexes);
    assert!(
        matches!(
            result,
            Err(StoreError::Corrupt {
                table: "subtype_edges"
            })
        ),
        "{result:?}"
    );
    let length = store.key(&entry, Table::Trigrams);
    assert!(!store.get_checked(Table::Trigrams, &length, |_| true));
}

/// What an earlier build of the same format stored is read byte for byte.
#[test]
fn a_written_value_is_its_encoding() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    let mut db = TestDb::new();
    let [file, ..] = files(&mut db);
    let indexes = [erased::<Length>(), erased::<ItemTreeIndex>()];
    assert_eq!(persist(db.db(), &store, &[file], &indexes).unwrap(), 2);
    let entry = entry(&db, file);
    let key = store.key(&entry, Table::Trigrams);
    let mut same = false;
    store.get_checked(Table::Trigrams, &key, |stored| {
        same = stored == bytes(&Note("10".into()));
        true
    });
    assert!(same);
    let mask = Table::Trigrams.bit() | Table::ItemTree.bit();
    assert_eq!(present_masks(&store, &[entry], &indexes), [mask]);
}

/// The same atomic transaction contract holds against a real store and the
/// shared in-memory adapter, including aborts after recording references.
#[test]
fn checkout_port_has_the_same_transaction_contract_for_both_adapters() {
    fn contract(store: &dyn CheckoutPort) {
        let entry = StoreEntry {
            path: "src/A.java".into(),
            compilation: None,
            language: Language::Java,
            content_hash: ContentHash::of("class A {}"),
        };
        let reference = store.reference(&entry);
        let key = store.key(&entry, Table::ItemTree);
        let tables = [Table::ItemTree, Table::TypeIndex];
        let keys = [key.clone(), b"absent".to_vec()];
        assert_eq!(store.masks(&keys, &tables), [0, 0]);
        assert!(!store.holds(&[reference]).unwrap());
        let aborted = store.transaction(&mut |writer| {
            writer.reference(store.checkout(), &[reference])?;
            assert!(writer.holders(&reference)?.contains(&store.checkout().id()));
            writer.put_raw(Table::ItemTree, &key, b"aborted")?;
            Err(StoreError::Encoding("abort".into()))
        });
        assert!(matches!(aborted, Err(StoreError::Encoding(_))));
        assert_eq!(store.masks(&keys, &tables), [0, 0]);
        assert!(!store.holds(&[reference]).unwrap());
        store
            .transaction(&mut |writer| {
                writer.reference(store.checkout(), &[reference])?;
                writer.put_raw(Table::ItemTree, &key, b"valid")?;
                writer.update_raw(Table::ItemTree, &key, &mut |stored| {
                    assert_eq!(stored, Some(&b"valid"[..]));
                    Ok(b"updated".to_vec())
                })
            })
            .unwrap();
        assert_eq!(store.masks(&keys, &tables), [Table::ItemTree.bit(), 0]);
        assert!(store.holds(&[reference]).unwrap());
        let reader = store.reader();
        assert!(
            reader.read_bytes(Table::ItemTree.name(), &key, &mut |bytes| bytes
                == b"updated")
        );
        assert!(!reader.read_bytes(Table::ItemTree.name(), b"absent", &mut |_| true));
        assert!(!reader.is_corrupt());
        assert!(!reader.read_bytes(Table::ItemTree.name(), &key, &mut |_| false));
        assert!(reader.is_corrupt());
        assert_eq!(store.masks(&keys, &tables), [0, 0]);
        assert!(matches!(
            store.holds(&[reference]),
            Err(StoreError::Corrupt { .. })
        ));
        assert!(matches!(
            store.transaction(&mut |_| panic!("a corrupt store must not write")),
            Err(StoreError::Corrupt { .. })
        ));
    }
    let memory = vlie_test_mocks::MemoryCheckout::new(std::path::Path::new("/workspace"));
    contract(&memory);
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    contract(&store);
}

#[test]
fn checkout_port_shares_content_and_keeps_each_checkouts_references() {
    fn contract(first: &dyn CheckoutPort, second: &dyn CheckoutPort) {
        let entry = StoreEntry {
            path: "A.java".into(),
            compilation: None,
            language: Language::Java,
            content_hash: ContentHash::of("class A {}"),
        };
        let reference = first.reference(&entry);
        assert_eq!(reference, second.reference(&entry));
        let key = first.key(&entry, Table::ItemTree);
        first
            .transaction(&mut |writer| {
                writer.reference(first.checkout(), &[reference])?;
                writer.put_raw(Table::ItemTree, &key, b"value")
            })
            .unwrap();
        assert!(first.holds(&[reference]).unwrap());
        assert!(!second.holds(&[reference]).unwrap());
        assert_eq!(
            second.masks(&[key], &[Table::ItemTree]),
            [Table::ItemTree.bit()]
        );
        second
            .transaction(&mut |writer| {
                writer.reference(second.checkout(), &[reference])?;
                let holders = writer.holders(&reference)?;
                assert_eq!(holders.len(), 2);
                assert!(holders.contains(&first.checkout().id()));
                assert!(holders.contains(&second.checkout().id()));
                Ok(())
            })
            .unwrap();
        assert!(second.holds(&[reference]).unwrap());
    }
    let first = vlie_test_mocks::MemoryCheckout::new(std::path::Path::new("/first"));
    let second = first.sibling(std::path::Path::new("/second"));
    contract(&first, &second);
    let dir = tempfile::tempdir().unwrap();
    let first = store_at(dir.path(), &dir.path().join("first"));
    let second = store_at(dir.path(), &dir.path().join("second"));
    contract(&first, &second);
}
