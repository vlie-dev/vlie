// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests verifying that [`CheckoutUsageStore`] and [`MockUsageStore`]
//! satisfy the [`UsageStore`] transaction port contract.

use std::path::Path;

use vlie_core::{FileId, Language};
use vlie_item_tree::persist::{CheckoutStore, ItemTreeIndex, StoreEntry, erased, stored};
use vlie_lsp_usage_collection::{CheckoutUsageStore, UsageStore};
use vlie_salsa::{Durability, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_store::Store;
use vlie_test_mocks::usages::MockUsageStore;

fn assert_usage_store_contract(store: &dyn UsageStore, root: &Path) {
    let mut db = VlieDatabase::new();
    let id = FileId::new(1);
    let path = root.join("Contract.java");
    apply_vfs_changes(
        &mut db,
        &[VfsChange::create(
            id,
            "class Contract { int v; }\n".into(),
            Language::Java,
            vlie_core::logical_path(&path),
            Durability::LOW,
        )],
    );
    let source = db.lookup_file(id).unwrap();
    let entry = StoreEntry::of(&db, source);
    let indexes = [erased::<ItemTreeIndex>()];

    // Hold, probe (missing), encode, write, then probe (present) and attach.
    store.hold(std::slice::from_ref(&entry));
    let mut batch = store
        .probe_batch(vec![(id, entry.clone())], &indexes)
        .expect("empty store needs encoding");
    let encoded = store.encode_batch(&db, &mut batch, &indexes).unwrap();
    assert_eq!(encoded.files(), [id]);
    assert_eq!(store.write_batch(&batch, &encoded).unwrap(), 1);

    // Probing again finds the entry present so no second write is needed.
    assert!(
        store
            .probe_batch(vec![(id, entry.clone())], &indexes)
            .is_none()
    );

    let presence = store.probe_presence(std::slice::from_ref(&entry), &indexes);
    assert!(presence.needs_attach(&db, source));
    store.attach(&mut db, &[source], &presence);
    assert!(!presence.needs_attach(&db, source));

    // Attached persisted handle deserializes the stored ItemTree.
    let decoded = stored::<ItemTreeIndex>(&db, source).expect("stored ItemTree");
    assert_eq!(decoded.items.len(), 1);

    store.reclaim_if_due();
    store.release_pages();
}

#[test]
fn usage_store_contract_holds_for_checkout_and_mock_substitute() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let raw = Store::shared(&root.join(".store")).unwrap();
    let index = erased::<ItemTreeIndex>();
    raw.use_table_version(index.table(), index.version())
        .unwrap();
    let checkout = CheckoutUsageStore(CheckoutStore::new(raw, &root));
    assert_usage_store_contract(&checkout, &root);

    let virtual_root = Path::new("/virtual/usage-store");
    let mock = MockUsageStore::new(virtual_root);
    assert_usage_store_contract(mock.as_ref(), virtual_root);
    assert_eq!(mock.reclaim_if_due_count(), 1);
    assert_eq!(mock.release_pages_count(), 1);
}

#[test]
fn mock_usage_store_write_batch_is_atomic_on_merge_failure_and_signals_hold_entry() {
    use std::time::Duration;
    use vlie_item_tree::persist::StoredIndex;
    use vlie_lsp_usage_collection::{EncodedBatch, EncodedEntry, ProbedBatch};
    use vlie_store::{StoreError, Table};

    struct AlwaysCorruptMerge;
    impl StoredIndex for AlwaysCorruptMerge {
        fn table(&self) -> Table {
            Table::Usage
        }
        fn version(&self) -> u32 {
            1
        }
        fn content_only(&self) -> bool {
            false
        }
        fn is_current(
            &self,
            _db: &(dyn vlie_salsa::Db + 'static),
            _file: vlie_salsa::SourceFile,
            _checkout: &vlie_store::CheckoutId,
        ) -> bool {
            false
        }
        fn encode(
            &self,
            _db: &(dyn vlie_salsa::Db + 'static),
            _file: vlie_salsa::SourceFile,
        ) -> Result<Vec<u8>, StoreError> {
            Ok(vec![1])
        }
        fn merge(
            &self,
            _existing: Option<&[u8]>,
            _incoming: &[u8],
            _checkout: &vlie_store::CheckoutId,
            _holders: &rustc_hash::FxHashSet<vlie_store::CheckoutId>,
        ) -> Result<Vec<u8>, StoreError> {
            Err(StoreError::Corrupt {
                table: Table::Usage.name(),
            })
        }
        fn retire(
            &self,
        ) -> Option<
            for<'a, 'b> fn(
                &'a [u8],
                &'b rustc_hash::FxHashSet<vlie_store::CheckoutId>,
            ) -> Result<Option<Vec<u8>>, StoreError>,
        > {
            None
        }
    }

    let virtual_root = Path::new("/virtual/atomic-usage-store");
    let mock = MockUsageStore::new(virtual_root);
    let mut db = VlieDatabase::new();
    let id1 = FileId::new(1);
    let id2 = FileId::new(2);
    apply_vfs_changes(
        &mut db,
        &[
            VfsChange::create(
                id1,
                "class First {}\n".into(),
                Language::Java,
                vlie_core::logical_path(&virtual_root.join("First.java")),
                Durability::LOW,
            ),
            VfsChange::create(
                id2,
                "class Second {}\n".into(),
                Language::Java,
                vlie_core::logical_path(&virtual_root.join("Second.java")),
                Durability::LOW,
            ),
        ],
    );
    let e1 = StoreEntry::of(&db, db.lookup_file(id1).unwrap());
    let e2 = StoreEntry::of(&db, db.lookup_file(id2).unwrap());
    let item_index = erased::<ItemTreeIndex>();
    let bad_index: &dyn StoredIndex = &AlwaysCorruptMerge;

    // Entry 1 succeeds while entry 2 fails merge: neither entry 1 nor `held`
    // may be committed.
    let batch = ProbedBatch::Custom {
        files: vec![(id1, e1.clone()), (id2, e2.clone())],
        masks: vec![0, 0],
    };
    let encoded = EncodedBatch::Custom {
        entries: vec![
            EncodedEntry {
                index: item_index,
                file: id1,
                table: item_index.table(),
                entry: e1.clone(),
                bytes: item_index
                    .encode(&db, db.lookup_file(id1).unwrap())
                    .unwrap(),
            },
            EncodedEntry {
                index: bad_index,
                file: id2,
                table: Table::Usage,
                entry: e2.clone(),
                bytes: vec![0xff],
            },
        ],
        held: vec![e1.clone(), e2.clone()],
    };
    assert!(matches!(
        mock.write_batch(&batch, &encoded),
        Err(StoreError::Corrupt { .. })
    ));
    assert!(mock.is_corrupt());
    assert!(
        !mock.is_held(&e1) && !mock.is_held(&e2),
        "failed batch must not commit held references"
    );
    assert!(
        mock.get_raw(item_index.table(), &mock.key(&e1, item_index.table()))
            .is_none(),
        "failed batch must not commit earlier entries in the batch"
    );

    // Clear corrupt flag and verify `MockStoreHold::wait_until_entered` signals
    // once a concurrent writer enters the paused gate.
    mock.set_corrupt(false);
    let hold = mock.hold_writes();
    let writer_mock = std::sync::Arc::clone(&mock);
    let good_e1 = e1.clone();
    let good_bytes = item_index
        .encode(&db, db.lookup_file(id1).unwrap())
        .unwrap();
    let handle = std::thread::spawn(move || {
        let b = ProbedBatch::Custom {
            files: vec![(id1, good_e1.clone())],
            masks: vec![0],
        };
        let enc = EncodedBatch::Custom {
            entries: vec![EncodedEntry {
                index: erased::<ItemTreeIndex>(),
                file: id1,
                table: erased::<ItemTreeIndex>().table(),
                entry: good_e1.clone(),
                bytes: good_bytes,
            }],
            held: vec![good_e1],
        };
        writer_mock.write_batch(&b, &enc).unwrap()
    });
    assert!(
        hold.wait_until_entered(Duration::from_secs(5)),
        "writer must signal hold entry before release"
    );
    assert!(
        mock.get_raw(item_index.table(), &mock.key(&e1, item_index.table()))
            .is_none(),
        "held write must not commit before guard drops"
    );
    drop(hold);
    assert_eq!(handle.join().unwrap(), 1);
    assert!(mock.is_held(&e1));
}
