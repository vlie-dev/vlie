// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which values a store holds for a file, and the handle the file reads them
//! through.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use vlie_core::{ContentHash, Language};
use vlie_item_tree::persist::{
    CheckoutPort, PerFileIndex, Presence, StoreEntry, StoredIndex, attach, detach, erased, load,
    persist, present_masks, probe, probe_paths, stored,
};
use vlie_salsa::{Db, SourceFile, TestDb};
use vlie_store::Table;
use vlie_test_mocks::{MemoryCheckout, MemoryPersistedReader};

use super::persist::{Claims, Length, Note, Place, attach_reader, compile};

const LENGTH: u16 = Table::Trigrams.bit();
const PLACE: u16 = Table::Usage.bit();

/// An index of a table whose keys name no workspace file.
struct Costs;

impl PerFileIndex for Costs {
    const TABLE: Table = Table::BodyCost;
    const FORMAT_VERSION: u32 = 1;
    type Value = Note;

    fn current(_: &dyn Db, _: SourceFile) -> Arc<Note> {
        Arc::new(Note(String::new()))
    }
}

struct Fixture {
    store: Arc<MemoryCheckout>,
    db: TestDb,
    /// `p/A.java` and `q/A.java` with one text, and `p/B.java`.
    files: [SourceFile; 3],
}

impl Fixture {
    fn new() -> Self {
        let store = Arc::new(MemoryCheckout::new(std::path::Path::new("/workspace")));
        let mut db = TestDb::new();
        let files = [
            ("p/A.java", "class A {}"),
            ("q/A.java", "class A {}"),
            ("p/B.java", "class B { }"),
        ]
        .map(|(path, text)| db.add_file_at(path, text, Language::Java).0);
        db.seal_workspace();
        Self { store, db, files }
    }

    fn persist(&self, files: &[SourceFile], index: &'static dyn StoredIndex) {
        persist(self.db.db(), &self.store, files, &[index]).unwrap();
    }

    fn entries(&self) -> [StoreEntry; 3] {
        self.files.map(|file| StoreEntry::of(self.db.db(), file))
    }

    fn mask(&self, file: usize) -> Option<u16> {
        let handle = self.files[file].persisted(self.db.db());
        handle.map(|handle| handle.tables_mask)
    }
}

/// The masks come in the order of the entries, and each tells every asked
/// table the store holds a value in, whichever way its keys are made.
#[test]
fn a_mask_tells_every_table_with_a_value() {
    let fixture = Fixture::new();
    let [a, a_copy, b] = fixture.entries();
    let store = &fixture.store;
    fixture.persist(&fixture.files[..1], erased::<Length>());
    fixture.persist(&fixture.files[1..], erased::<Place>());
    let both: [&dyn StoredIndex; 2] = [erased::<Length>(), erased::<Place>()];
    let entries = [b, a, a_copy];
    assert_eq!(
        present_masks(store, &entries, &both),
        [PLACE, LENGTH, LENGTH | PLACE]
    );
    assert_eq!(
        present_masks(store, &entries, &[erased::<Length>()]),
        [0, LENGTH, LENGTH]
    );
    assert_eq!(
        present_masks(store, &entries, &[erased::<Claims>(), erased::<Place>()]),
        [PLACE, 0, PLACE]
    );
    assert_eq!(present_masks(store, &entries, &[]), [0; 3]);
    assert!(present_masks(store, &[], &both).is_empty());
}

/// A table with keys of its own holds nothing for a file, even under the key
/// the file would have there.
#[test]
fn a_table_with_its_own_keys_is_not_asked() {
    let fixture = Fixture::new();
    let [a, ..] = fixture.entries();
    let key = fixture.store.key(&a, Table::BodyCost);
    fixture
        .store
        .transaction(&mut |w| w.put_raw(Table::BodyCost, &key, b"1"))
        .unwrap();
    let masks = present_masks(&fixture.store, &[a], &[erased::<Costs>()]);
    assert_eq!(masks, [0]);
}

/// A probe of entries alone, before the files exist, serves those files once
/// they do.
#[test]
fn a_probe_before_the_files_exist_attaches_to_them() {
    let mut fixture = Fixture::new();
    fixture.persist(&fixture.files, erased::<Length>());
    let [a, a_copy, b] = fixture.entries();
    let unknown = StoreEntry {
        content_hash: ContentHash::UNKNOWN,
        ..b
    };
    let indexes = [erased::<Length>()];
    let presence = probe_paths(&fixture.store, &[a, a_copy, unknown], &indexes);
    let (store, files) = (Arc::clone(&fixture.store), fixture.files);
    let attached = attach(fixture.db.db_mut(), &store, &files, &presence);
    assert_eq!(attached, 2);
    assert_eq!(
        [0, 1, 2].map(|file| fixture.mask(file)),
        [Some(LENGTH), Some(LENGTH), None]
    );
    assert_eq!(
        *stored::<Length>(fixture.db.db(), files[1]).unwrap(),
        Note("10 of q/A.java".into())
    );
}

/// What a probe found is for the file as it was, so an edit or a move to
/// another compilation after it gives the file nothing.
#[test]
fn a_probe_serves_the_file_as_it_was() {
    let mut fixture = Fixture::new();
    fixture.persist(&fixture.files, erased::<Place>());
    let (store, files) = (Arc::clone(&fixture.store), fixture.files);
    let presence = probe(fixture.db.db(), &store, &files, &[erased::<Place>()]);
    fixture.db.set_file_text(files[0], "class A { int a; }");
    compile(&mut fixture.db, &[(files[1], "main")]);
    let needs = files.map(|file| presence.needs_attach(fixture.db.db(), file));
    assert_eq!(needs, [false, false, true]);
    assert_eq!(attach(fixture.db.db_mut(), &store, &files, &presence), 1);
    assert_eq!(
        [0, 1, 2].map(|file| fixture.mask(file)),
        [None, None, Some(PLACE)]
    );
}

/// A file needs a handle when the probe found a value its own handle can't
/// give.
#[test]
fn a_file_needs_a_handle_only_for_what_it_cannot_read() {
    let mut fixture = Fixture::new();
    fixture.persist(&fixture.files[..1], erased::<Length>());
    fixture.persist(&fixture.files[..1], erased::<Place>());
    let file = fixture.files[0];
    let store = Arc::clone(&fixture.store);
    let indexes: [&dyn StoredIndex; 2] = [erased::<Length>(), erased::<Place>()];
    let presence = probe(fixture.db.db(), &store, &fixture.files, &indexes);
    let db = &mut fixture.db;
    assert!(presence.needs_attach(db.db(), file), "no handle");
    assert!(
        !presence.needs_attach(db.db(), fixture.files[2]),
        "nothing is stored"
    );
    assert!(!Presence::default().needs_attach(db.db(), file));

    let reader = Arc::new(MemoryPersistedReader::new());
    for (case, mask, needs) in [
        ("one table of two", LENGTH, true),
        ("both tables", LENGTH | PLACE, false),
        ("more tables", u16::MAX, false),
        ("other tables", !(LENGTH | PLACE), true),
    ] {
        attach_reader(db, file, mask, &reader);
        assert_eq!(presence.needs_attach(db.db(), file), needs, "{case}");
    }
    attach_reader(db, file, LENGTH | PLACE, &reader);
    reader.mark_corrupt();
    assert!(presence.needs_attach(db.db(), file), "a damaged store");

    assert_eq!(attach(db.db_mut(), &store, &[file], &presence), 1);
    assert!(!presence.needs_attach(db.db(), file));
    // A handle of an older text gives nothing for this one.
    let text = file.content(db.db()).to_string();
    let handle = file.persisted(db.db());
    db.set_file_text(file, "class Other {}");
    assert!(
        !presence.needs_attach(db.db(), file),
        "nothing probed for it"
    );
    salsa::Setter::to(file.set_persisted(db.db_mut()), handle);
    db.set_file_text(file, &text);
    attach_reader(
        db,
        file,
        LENGTH | PLACE,
        &Arc::new(MemoryPersistedReader::new()),
    );
    assert!(!presence.needs_attach(db.db(), file));
}

/// Another reader's tables are not this store's, so its mask isn't joined.
#[test]
fn a_handle_from_elsewhere_is_replaced() {
    let mut fixture = Fixture::new();
    fixture.persist(&fixture.files, erased::<Length>());
    let (store, files) = (Arc::clone(&fixture.store), fixture.files);
    let elsewhere = Arc::new(MemoryPersistedReader::new());
    attach_reader(&mut fixture.db, files[0], PLACE, &elsewhere);
    let indexes = [erased::<Length>()];
    assert_eq!(load(fixture.db.db_mut(), &store, &files, &indexes), 3);
    assert_eq!(fixture.mask(0), Some(LENGTH));
    let handle = files[0].persisted(fixture.db.db()).unwrap();
    assert!(Arc::ptr_eq(&handle.reader, &store.reader()));
}

/// A call that stopped attaches no further handle and ends as a stopped call
/// does.
#[test]
fn a_stopped_call_attaches_nothing() {
    let mut fixture = Fixture::new();
    fixture.persist(&fixture.files, erased::<Length>());
    let (store, files) = (Arc::clone(&fixture.store), fixture.files);
    let presence = probe(fixture.db.db(), &store, &files, &[erased::<Length>()]);
    let mut attach_with = |stopped: bool| {
        let db = fixture.db.db_mut();
        let run = || attach(db, &store, &files, &presence);
        let flag = Arc::new(AtomicBool::new(stopped));
        std::panic::catch_unwind(AssertUnwindSafe(|| {
            vlie_runtime::cancellation::scoped(flag, run)
        }))
    };
    let stopped = attach_with(true).expect_err("the call stopped");
    assert!(vlie_runtime::cancellation::is_checkpoint(&*stopped));
    assert_eq!(attach_with(false).expect("the call went on"), 3);
}

#[test]
fn a_detached_file_reads_nothing_stored() {
    let mut fixture = Fixture::new();
    fixture.persist(&fixture.files[..2], erased::<Length>());
    let (store, files) = (Arc::clone(&fixture.store), fixture.files);
    let indexes = [erased::<Length>()];
    assert_eq!(load(fixture.db.db_mut(), &store, &files, &indexes), 2);
    detach(fixture.db.db_mut(), &[files[0], files[2]]);
    let found = files.map(|file| stored::<Length>(fixture.db.db(), file).is_some());
    assert_eq!(found, [false, true, false]);
    assert_eq!(load(fixture.db.db_mut(), &store, &files, &indexes), 2);
    assert!(stored::<Length>(fixture.db.db(), files[0]).is_some());
}
