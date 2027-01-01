// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of one store in one process.

use super::*;
use crate::open::INITIAL_MAP_SIZE;
use std::sync::Arc;

fn store() -> (tempfile::TempDir, Arc<Store>) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::shared(dir.path()).unwrap();
    (dir, store)
}

#[test]
fn sequential_reads_on_different_threads_reuse_one_reader_slot() {
    let (_dir, store) = store();
    store
        .write(|w| w.put(Table::ItemTree, b"key", &42u32))
        .unwrap();
    let read = || assert_eq!(store.get::<u32>(Table::ItemTree, b"key"), Some(42));
    read();
    // The first thread stays alive throughout the second read. LMDB
    // reports the high-water mark, so even a short-lived second slot
    // would still be visible after the worker finishes.
    std::thread::scope(|scope| {
        scope.spawn(read);
    });
    assert_eq!(store.env().info().number_of_readers, 1);
}

#[test]
fn review_map_growth_fails_when_capacity_cannot_double() {
    assert_eq!(doubled_map_size(1024).unwrap(), 2048);
    assert!(matches!(
        doubled_map_size(usize::MAX),
        Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapFull)))
    ));
}

#[test]
fn review_deserialization_failure_after_bytecheck_quarantines_store() {
    #[derive(rkyv::Archive, rkyv::Serialize)]
    struct Invalid(u8);

    impl<D: rkyv::rancor::Fallible + ?Sized> Deserialize<Invalid, D> for ArchivedInvalid
    where
        D::Error: rkyv::rancor::Source,
    {
        fn deserialize(&self, _: &mut D) -> Result<Invalid, D::Error> {
            rkyv::rancor::fail!(std::io::Error::other("invalid semantic value"));
        }
    }

    let (_dir, store) = store();
    store
        .write(|w| w.put(Table::DeclIndex, b"invalid", &Invalid(7)))
        .unwrap();
    assert!(store.get::<Invalid>(Table::DeclIndex, b"invalid").is_none());
    assert!(store.is_corrupt());
}

#[test]
fn review_prefix_retention_keeps_adjacent_matching_keys_and_other_versions() {
    let (_dir, store) = store();
    store.use_table_version(Table::Stubs, u32::MAX).unwrap();
    store
        .write(|w| {
            for key in 0u8..20 {
                w.put(Table::Stubs, &[0xff, key], &key)?;
            }
            w.put(Table::Stubs, &[0xfe, 0xff], &21u8)
        })
        .unwrap();
    store.use_table_version(Table::Stubs, 1).unwrap();
    store
        .write(|w| w.put(Table::Stubs, &[0xff, 1], &99u8))
        .unwrap();
    store.use_table_version(Table::Stubs, u32::MAX).unwrap();
    store
        .write(|w| w.retain(Table::Stubs, |key| key[1].is_multiple_of(3)))
        .unwrap();
    for key in 0u8..20 {
        assert_eq!(
            store.get::<u8>(Table::Stubs, &[0xff, key]),
            key.is_multiple_of(3).then_some(key)
        );
    }
    assert_eq!(store.get::<u8>(Table::Stubs, &[0xfe, 0xff]), Some(21));
    store
        .write(|w| w.delete_prefix(Table::Stubs, &[0xff]))
        .unwrap();
    for key in 0u8..20 {
        assert_eq!(store.get::<u8>(Table::Stubs, &[0xff, key]), None);
    }
    assert_eq!(store.get::<u8>(Table::Stubs, &[0xfe, 0xff]), Some(21));
    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, &[0xff, 1]), Some(99));
}

/// A slow operation on one canonical directory must leave other directories
/// available for opens and inspection.
#[test]
fn review_store_open_is_independent_of_another_directory() {
    let first = tempfile::tempdir().unwrap();
    let path = format_path(first.path());
    std::fs::create_dir_all(&path).unwrap();
    let _opening = registry::enter_busy_for_test(path.canonicalize().unwrap());
    let second = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        let store = Store::shared(second.path()).unwrap();
        tx.send(store.path().is_dir()).unwrap();
    });
    assert!(rx.recv_timeout(Duration::from_secs(30)).unwrap());
    thread.join().unwrap();
}

/// A malformed version marker may never be used as a table-wide prefix.
#[test]
fn review_malformed_version_record_quarantines_store_before_pruning() {
    let (_dir, store) = store();
    for version in 1..=4 {
        store.use_table_version(Table::Stubs, version).unwrap();
        store
            .write(|w| w.put(Table::Stubs, b"entry", &version))
            .unwrap();
    }
    let prefix = format!("{META_USED}{}:", Table::Stubs.name());
    store
        .write(|w| {
            store
                .meta()
                .put(w.txn, prefix.as_bytes(), &0u64.to_le_bytes())?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store.use_table_version(Table::Stubs, 5),
        Err(StoreError::Corrupt { .. })
    ));
    assert!(store.is_corrupt());
}

/// A malformed timestamp is corruption even when its version suffix is valid.
#[test]
fn malformed_version_timestamp_quarantines_store_before_pruning() {
    for value in [vec![], vec![0; 7], vec![0; 9]] {
        let (_dir, store) = store();
        for version in 1..=4u32 {
            store.use_table_version(Table::Stubs, version).unwrap();
            store
                .write(|w| w.put(Table::Stubs, b"entry", &version))
                .unwrap();
        }
        let prefix = format!("{META_USED}{}:", Table::Stubs.name());
        let key = [prefix.as_bytes(), &1u32.to_be_bytes()].concat();
        store
            .write(|w| {
                store.meta().put(w.txn, &key, &value)?;
                Ok(())
            })
            .unwrap();
        assert!(
            matches!(
                store.use_table_version(Table::Stubs, 5),
                Err(StoreError::Corrupt { table: "meta" })
            ),
            "timestamp length {}",
            value.len()
        );
        assert!(store.is_corrupt(), "timestamp length {}", value.len());
    }
}

/// Live inspection must report malformed metadata as corruption, without
/// publishing partial table counts or version timestamps.
#[test]
fn inspect_reports_malformed_version_metadata_as_corrupt() {
    for (suffix, value) in [
        (vec![], 0u64.to_le_bytes().to_vec()),
        (1u32.to_be_bytes().to_vec(), vec![0; 7]),
    ] {
        let (dir, store) = store();
        store.use_table_version(Table::Stubs, 1).unwrap();
        store
            .write(|w| w.put(Table::Stubs, b"entry", &1u32))
            .unwrap();
        let prefix = format!("{META_USED}{}:", Table::Stubs.name());
        let key = [prefix.as_bytes(), &suffix].concat();
        store
            .write(|w| {
                store.meta().put(w.txn, &key, &value)?;
                Ok(())
            })
            .unwrap();
        let status = inspect(dir.path()).unwrap();
        assert!(
            status.corrupt,
            "suffix length {}, timestamp length {}",
            suffix.len(),
            value.len()
        );
        assert!(
            status.tables.is_empty(),
            "suffix length {}, timestamp length {}",
            suffix.len(),
            value.len()
        );
        assert!(
            status.writer_version.is_none() && status.last_compaction.is_none(),
            "suffix length {}, timestamp length {}",
            suffix.len(),
            value.len()
        );
        assert!(
            store.is_corrupt(),
            "suffix length {}, timestamp length {}",
            suffix.len(),
            value.len()
        );
    }
}

#[test]
fn invalid_archive_with_valid_checksum_quarantines_store() {
    let (_dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"bad", &[2]))
        .unwrap();
    assert_eq!(store.get::<bool>(Table::Stubs, b"bad"), None);
    assert!(store.is_corrupt());
}

#[test]
fn archived_lookup_reads_a_field_without_deserializing_the_record() {
    #[derive(rkyv::Archive, rkyv::Serialize)]
    struct Record {
        name: String,
        count: u64,
    }
    let (_dir, store) = store();
    let record = Record {
        name: "a long name stored out of line".into(),
        count: 8,
    };
    for key in [b"k".as_slice(), b"kk", b"key", b"keys"] {
        store
            .write(|w| w.put(Table::DeclIndex, key, &record))
            .unwrap();
        let count = store.access::<Record, _>(Table::DeclIndex, key, |v| {
            assert_eq!(v.name.as_str(), record.name);
            v.count.to_native()
        });
        assert_eq!(count, Some(8));
    }
}

/// REQ-8634 limits the wait for a peer instance. A thread of this
/// process waits for another without a limit, and never turns the store
/// read-only.
#[test]
fn a_thread_waits_for_another_thread_past_the_peer_bound() {
    let (_dir, store) = store();
    let holder = {
        let store = store.clone();
        std::thread::spawn(move || {
            store
                .write(|_| {
                    std::thread::sleep(WRITE_LOCK_TIMEOUT + Duration::from_millis(300));
                    Ok(())
                })
                .unwrap();
        })
    };
    std::thread::sleep(Duration::from_millis(100));
    store
        .write(|w| w.put(Table::ItemTree, b"k", &1_u32))
        .unwrap();
    assert!(!store.is_read_only());
    holder.join().unwrap();
}

/// The cost table is a table of its own: its raw values come back under
/// the version declared for it, and no other table sees them.
#[test]
fn body_costs_round_trip_in_their_own_table_and_version() {
    let (_dir, store) = store();
    store.use_table_version(Table::BodyCost, 3).unwrap();
    store
        .write(|w| w.put_raw(Table::BodyCost, b"body", &42u64.to_le_bytes()))
        .unwrap();

    let read = |table| store.get_with(table, b"body", |bytes| bytes.to_vec());
    assert_eq!(read(Table::BodyCost), Some(42u64.to_le_bytes().to_vec()));
    assert_eq!(read(Table::Usage), None);
    assert_eq!(Table::from_name("body_cost"), Some(Table::BodyCost));

    let each = store.get_each_with(Table::BodyCost, &[&b"body"[..], b"absent"], <[u8]>::len);
    assert_eq!(each, [Some(8), None], "one transaction answers every key");

    store.use_table_version(Table::BodyCost, 4).unwrap();
    assert_eq!(read(Table::BodyCost), None, "another version is invisible");
}

#[test]
fn a_value_round_trips_through_one_write() {
    let (_dir, store) = store();
    let key = content_key(&[7; 16], 1);
    store
        .write(|w| w.put(Table::ItemTree, &key, &vec![1u32, 2, 3]))
        .unwrap();

    assert_eq!(
        store.get::<Vec<u32>>(Table::ItemTree, &key),
        Some(vec![1, 2, 3])
    );
    assert_eq!(store.get::<Vec<u32>>(Table::Stubs, &key), None);
}

#[test]
fn the_same_directory_opens_one_store() {
    let (dir, store) = store();
    let again = Store::shared(dir.path()).unwrap();
    assert!(Arc::ptr_eq(&store, &again));
}

#[test]
fn delete_prefix_removes_every_entry_of_one_archive() {
    let (_dir, store) = store();
    let first = archive_key(&[1; 16], "a/A");
    let second = archive_key(&[1; 16], "a/B");
    let other = archive_key(&[2; 16], "a/A");
    store
        .write(|w| {
            w.put(Table::Stubs, &first, &1u8)?;
            w.put(Table::Stubs, &second, &2u8)?;
            w.put(Table::Stubs, &other, &3u8)
        })
        .unwrap();
    store
        .write(|w| w.delete_prefix(Table::Stubs, &[1; 16]))
        .unwrap();

    assert_eq!(store.get::<u8>(Table::Stubs, &first), None);
    assert_eq!(store.get::<u8>(Table::Stubs, &second), None);
    assert_eq!(store.get::<u8>(Table::Stubs, &other), Some(3));
}

/// REQ-8628: a value that fails its checksum is a miss and marks the
/// store corrupt, and every later read in the process misses.
#[test]
fn a_value_failing_its_checksum_marks_the_store_corrupt() {
    let (_dir, store) = store();
    store
        .write(|w| {
            w.put(Table::Stubs, b"good", &5u8)?;
            w.put_unframed_for_test(Table::Stubs, b"bad", b"0123456789")
        })
        .unwrap();

    assert_eq!(store.get::<u8>(Table::Stubs, b"good"), Some(5));
    assert_eq!(store.get::<u8>(Table::Stubs, b"bad"), None);
    assert!(store.is_corrupt());
    assert_eq!(store.get::<u8>(Table::Stubs, b"good"), None);
}

/// REQ-1162: two versions of one table keep their own entries under the
/// same key, and declaring one doesn't clear the other.
#[test]
fn versions_of_a_table_keep_their_own_entries() {
    let (_dir, store) = store();
    store.use_table_version(Table::Stubs, 1).unwrap();
    store
        .write(|w| {
            w.put(Table::Stubs, b"k", &1u8)?;
            w.put(Table::ItemTree, b"k", &2u8)
        })
        .unwrap();

    store.use_table_version(Table::Stubs, 2).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), None);
    store.write(|w| w.put(Table::Stubs, b"k", &3u8)).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), Some(3));

    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), Some(1));
    assert_eq!(store.get::<u8>(Table::ItemTree, b"k"), Some(2));
}

/// ADR-9996: a store keeps the four versions of a table declared most
/// recently and removes the entries of the older ones.
#[test]
fn a_table_keeps_its_four_latest_versions() {
    let (_dir, store) = store();
    for version in 1..=5u32 {
        store.use_table_version(Table::Stubs, version).unwrap();
        store
            .write(|w| w.put(Table::Stubs, b"k", &(version as u8)))
            .unwrap();
    }
    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), None);
    store.use_table_version(Table::Stubs, 5).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), Some(5));
}

#[test]
fn compaction_prunes_obsolete_versions_without_discarding_current_entries() {
    let (_dir, store) = store();
    // Simulate records left by declarations that could not run maintenance.
    for version in 1..=5u32 {
        store.versions[Table::Stubs.index()].store(version, Ordering::Relaxed);
        let mut used = format!("{META_USED}{}:", Table::Stubs.name()).into_bytes();
        used.extend_from_slice(&version.to_be_bytes());
        store
            .write(|writer| {
                store
                    .meta()
                    .put(writer.txn, &used, &u64::from(version).to_le_bytes())?;
                writer.put(Table::Stubs, b"k", &version)
            })
            .unwrap();
    }
    store.compact().unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, b"k"), Some(5));
    store.versions[Table::Stubs.index()].store(1, Ordering::Relaxed);
    assert_eq!(store.get::<u32>(Table::Stubs, b"k"), None);
    store.versions[Table::Stubs.index()].store(2, Ordering::Relaxed);
    assert_eq!(store.get::<u32>(Table::Stubs, b"k"), Some(2));
}

/// `clear` and `retain` reach this process's version alone.
#[test]
fn clearing_one_version_leaves_the_others() {
    let (_dir, store) = store();
    store.use_table_version(Table::Stubs, 1).unwrap();
    store.write(|w| w.put(Table::Stubs, b"a", &1u8)).unwrap();
    store.use_table_version(Table::Stubs, 2).unwrap();
    store
        .write(|w| {
            w.put(Table::Stubs, b"a", &2u8)?;
            w.put(Table::Stubs, b"b", &2u8)
        })
        .unwrap();
    store
        .write(|w| w.retain(Table::Stubs, |key| key == b"b"))
        .unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"a"), None);
    assert_eq!(store.get::<u8>(Table::Stubs, b"b"), Some(2));
    store.write(|w| w.clear(Table::Stubs)).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"b"), None);

    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"a"), Some(1));
}

#[test]
fn releasing_idle_pages_keeps_the_committed_value_readable() {
    let (_dir, store) = store();
    store.write(|w| w.put(Table::Stubs, b"key", &9u32)).unwrap();
    store.release_pages();
    assert_eq!(store.get::<u32>(Table::Stubs, b"key"), Some(9));
}

#[test]
fn a_write_larger_than_the_map_grows_it() {
    let (_dir, store) = store();
    let chunk = vec![0xA5u8; 512 * 1024];
    for i in 0u32..8 {
        store
            .write(|w| w.put_raw(Table::Stubs, &i.to_le_bytes(), &chunk))
            .unwrap();
    }
    assert!(store.env().info().map_size > INITIAL_MAP_SIZE);
    assert_eq!(
        store.get_with(Table::Stubs, &7u32.to_le_bytes(), |b| b.len()),
        Some(chunk.len())
    );
}

/// REQ-8628: an update that finds an invalid value reports it and marks the
/// store corrupt, and writes nothing over it.
#[test]
fn an_update_of_a_corrupt_value_quarantines_the_store() {
    let (_dir, store) = store();
    store
        .write(|w| w.put_unframed_for_test(Table::Usage, b"bad", b"0123456789"))
        .unwrap();
    let updated = store.write(|w| {
        w.update_raw(Table::Usage, b"bad", |_| {
            panic!("a corrupt value reached the caller")
        })
    });
    assert!(matches!(
        updated,
        Err(StoreError::Corrupt { table: "usage" })
    ));
    assert!(store.is_corrupt());
    assert!(store.path().join("corrupt").exists());
}

/// An update whose caller fails keeps the stored value, and one that finds a
/// value replaces it with what the caller makes of it.
#[test]
fn a_failed_update_keeps_the_stored_value() {
    let (_dir, store) = store();
    let append = |fail: bool| {
        store.write(|w| {
            w.update_raw(Table::Usage, b"k", |stored| {
                if fail {
                    return Err(StoreError::Encoding("no value".into()));
                }
                Ok([stored.unwrap_or_default(), b"+"].concat())
            })
        })
    };
    let stored = || store.get_with(Table::Usage, b"k", <[u8]>::to_vec);
    append(false).unwrap();
    assert!(matches!(append(true), Err(StoreError::Encoding(_))));
    assert_eq!(stored(), Some(b"+".to_vec()));
    assert!(!store.is_corrupt());
    append(false).unwrap();
    assert_eq!(stored(), Some(b"++".to_vec()));
}

#[test]
fn maintenance_missing_creates_nothing() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("missing");
    assert!(inspect(&dir).unwrap().missing);
    assert!(compact(&dir).unwrap().missing);
    assert!(!dir.exists());
}

#[test]
fn maintenance_reports_held_writer_and_corruption() {
    let (dir, store) = store();
    let locked = store.write_lock.acquire(Duration::ZERO).ok().unwrap();
    for result in [
        inspect(dir.path()).map(|_| ()),
        compact(dir.path()).map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(StoreError::ReadOnly { holder }) if holder == std::process::id().to_string())
        );
    }
    drop(locked);
    store.mark_corrupt("test");
    assert!(inspect(dir.path()).unwrap().corrupt);
    drop(store);
    assert!(matches!(
        compact(dir.path()),
        Err(StoreError::Corrupt { .. })
    ));
    assert!(inspect(dir.path()).unwrap().corrupt);
}

#[test]
fn maintenance_compacts_and_preserves_retained_versions() {
    let (dir, store) = store();
    store.use_table_version(Table::Stubs, 1).unwrap();
    store
        .write(|w| w.put(Table::Stubs, b"old", &42u32))
        .unwrap();
    store.use_table_version(Table::Stubs, 2).unwrap();
    store
        .write(|w| {
            for key in 0u32..256 {
                w.put_raw(Table::Stubs, &key.to_be_bytes(), &[7; 4096])?;
            }
            Ok(())
        })
        .unwrap();
    store
        .write(|w| {
            for key in 1u32..256 {
                w.delete(Table::Stubs, &key.to_be_bytes())?;
            }
            Ok(())
        })
        .unwrap();
    let before = std::fs::read(store.path().join("data.mdb")).unwrap();
    let status = inspect(dir.path()).unwrap();
    assert_eq!(
        std::fs::read(store.path().join("data.mdb")).unwrap(),
        before
    );
    assert!(status.last_compaction.is_none());
    assert!(status.size > 0 && status.file_count > 0);
    assert_eq!(
        status.writer_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(status.tables["stubs"].entries, 2);
    assert_eq!(status.tables["stubs"].versions[&1].entries, 1);
    assert_eq!(status.tables["stubs"].versions[&2].entries, 1);
    assert!(status.tables["stubs"].versions[&2].last_used.is_some());
    assert!(matches!(
        compact(dir.path()),
        Err(StoreError::ReadOnly { .. })
    ));
    let old_mapping = Arc::downgrade(&store);
    drop(store);
    let report = compact(dir.path()).unwrap();
    assert!(old_mapping.upgrade().is_none());
    assert!(report.size_after < report.size_before);
    let status = inspect(dir.path()).unwrap();
    assert!(status.last_compaction.is_some());
    assert_eq!(status.tables["stubs"].entries, 2);
    assert_eq!(status.tables["stubs"].versions[&1].entries, 1);
    assert_eq!(status.tables["stubs"].versions[&2].entries, 1);
    let store = Store::shared(dir.path()).unwrap();
    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, b"old"), Some(42));
    store.use_table_version(Table::Stubs, 2).unwrap();
    assert_eq!(
        store.get_with(Table::Stubs, &0u32.to_be_bytes(), |v| v.to_vec()),
        Some(vec![7; 4096])
    );
}

#[test]
fn maintenance_clear_respects_live_mapping_and_removes_all_versions() {
    let (dir, store) = store();
    store.use_table_version(Table::Stubs, 1).unwrap();
    store.write(|w| w.put(Table::Stubs, b"key", &1u32)).unwrap();
    let old_mapping = Arc::downgrade(&store);
    assert!(matches!(
        clear(dir.path()),
        Err(StoreError::ReadOnly { .. })
    ));
    assert!(Arc::ptr_eq(&store, &old_mapping.upgrade().unwrap()));
    drop(store);
    clear(dir.path()).unwrap();
    assert!(old_mapping.upgrade().is_none());
    assert!(inspect(dir.path()).unwrap().missing);
    let store = Store::shared(dir.path()).unwrap();
    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, b"key"), None);
}

#[test]
fn maintenance_respects_a_peer_recovery_lease() {
    let (dir, store) = store();
    let lease = std::fs::File::open(store.path().join("recovery.lock")).unwrap();
    lease.try_lock_shared().unwrap();
    let before = std::fs::read(store.path().join("data.mdb")).unwrap();
    drop(store);
    assert!(matches!(
        compact(dir.path()),
        Err(StoreError::ReadOnly { .. })
    ));
    assert!(matches!(
        clear(dir.path()),
        Err(StoreError::ReadOnly { .. })
    ));
    assert_eq!(
        std::fs::read(
            dir.path()
                .join(format!("format-{STORE_FORMAT_VERSION}"))
                .join("data.mdb")
        )
        .unwrap(),
        before
    );
    lease.unlock().unwrap();
    assert!(!compact(dir.path()).unwrap().missing);
}

#[test]
fn maintenance_handles_header_corrupt_and_empty_data_files() {
    for (bytes, marked) in [
        (b"invalid header".as_slice(), true),
        (b"".as_slice(), false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = format_path(root.path());
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("data.mdb"), bytes).unwrap();
        std::fs::File::create(path.join("recovery.lock")).unwrap();
        if marked {
            std::fs::write(path.join("corrupt"), b"1").unwrap();
        } else {
            std::fs::File::create(path.join("writer.lock")).unwrap();
        }
        assert!(inspect(root.path()).unwrap().corrupt);
        assert!(matches!(
            compact(root.path()),
            Err(StoreError::Corrupt { .. })
        ));
        assert_eq!(std::fs::read(path.join("data.mdb")).unwrap(), bytes);
        clear(root.path()).unwrap();
        assert!(inspect(root.path()).unwrap().missing);
        assert!(!path.join("corrupt").exists());
    }
}

#[cfg(unix)]
#[test]
fn maintenance_quarantines_truncated_live_mapping() {
    let (dir, store) = store();
    std::fs::OpenOptions::new()
        .write(true)
        .open(store.path().join("data.mdb"))
        .unwrap()
        .set_len(1)
        .unwrap();
    assert!(inspect(dir.path()).unwrap().corrupt);
    assert!(store.is_corrupt());
    assert!(store.path().join("corrupt").exists());
    drop(store);
    clear(dir.path()).unwrap();
}

#[cfg(unix)]
#[test]
fn maintenance_skips_symlinks_in_file_totals() {
    let (dir, store) = store();
    let before = inspect(dir.path()).unwrap();
    std::os::unix::fs::symlink(store.path().join("data.mdb"), store.path().join("alias")).unwrap();
    let after = inspect(dir.path()).unwrap();
    assert_eq!(
        (after.size, after.file_count),
        (before.size, before.file_count)
    );
}

#[test]
fn corrupted_persisted_file_id_quarantines_and_recovers_on_reopen() {
    #[derive(
        Copy, Clone, Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize,
    )]
    struct StoredIdRecord {
        #[rkyv(with = crate::rkyv_with::Coordinate)]
        file: vlie_common::FileId,
    }

    for bad_raw in [vlie_common::FileId::RESERVED_BIT, u32::MAX] {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let format_dir = store.path().to_path_buf();
        store.use_table_version(Table::ItemTree, 1).unwrap();
        // Plant a checksum-valid payload whose archived FileId carries a
        // reserved/invalid value.
        store
            .write(|w| w.put_raw(Table::ItemTree, b"bad", &bad_raw.to_le_bytes()))
            .unwrap();

        assert_eq!(store.get::<StoredIdRecord>(Table::ItemTree, b"bad"), None);
        assert!(store.is_corrupt(), "bad id {bad_raw:#x} must quarantine");
        assert!(format_dir.join("corrupt").exists());
        drop(store);
        assert!(Store::live_reader(dir.path()).is_none());

        // Reopening runs the existing corruption recovery path (clearing the
        // corrupt marker and rebuilding the environment).
        let recovered = Store::shared(dir.path()).unwrap();
        assert!(!recovered.is_corrupt());
        assert!(!recovered.path().join("corrupt").exists());
        recovered.use_table_version(Table::ItemTree, 1).unwrap();
        assert_eq!(
            recovered.get::<StoredIdRecord>(Table::ItemTree, b"bad"),
            None
        );

        let valid = StoredIdRecord {
            file: vlie_common::FileId::new(7),
        };
        recovered
            .write(|w| w.put(Table::ItemTree, b"good", &valid))
            .unwrap();
        assert_eq!(
            recovered.get::<StoredIdRecord>(Table::ItemTree, b"good"),
            Some(valid)
        );
    }
}

#[test]
fn worktree_and_configuration_churn_keeps_open_environments_bounded_by_live_leases() {
    let cache = tempfile::tempdir().unwrap();
    let worktrees = tempfile::tempdir().unwrap();
    let group = cache.path().join(format!("{:064x}", 0x1234_5678u64));
    let mut retired = Vec::new();

    // Keep one anchor worktree open while churning 16 distinct worktrees and
    // configuration salts.
    let anchor_root = worktrees.path().join("anchor");
    std::fs::create_dir(&anchor_root).unwrap();
    let anchor_checkout = Checkout::new(&anchor_root);
    let anchor_dir = group.join(format!("{:016x}", 0u64));
    let anchor_lease = Store::open_worktree(&anchor_dir, &anchor_checkout).unwrap();
    assert_eq!(anchor_lease.store().lease_counts().worktrees, 1);

    for step in 1..=16u64 {
        let wt_root = worktrees.path().join(format!("wt-{step}"));
        std::fs::create_dir(&wt_root).unwrap();
        let checkout = Checkout::new(&wt_root);
        let salted = group.join(format!("{step:016x}"));
        let lease = Store::open_worktree(&salted, &checkout).unwrap();
        lease
            .store()
            .write(|w| w.put(Table::ItemTree, &step.to_be_bytes(), &step))
            .unwrap();
        let weak = Arc::downgrade(lease.store());
        assert!(Store::live_reader(&anchor_dir).is_some());
        assert!(Store::live_reader(&salted).is_some());
        drop(lease);
        assert!(
            weak.upgrade().is_none(),
            "idle environment for step {step} must retire once its lease drops"
        );
        assert!(Store::live_reader(&salted).is_none());
        retired.push(weak);
    }

    assert!(retired.iter().all(|weak| weak.upgrade().is_none()));
    // Re-opening anchor prunes the older salted directories in the same process
    // because retired handles released their OS recovery leases.
    for salt in 100..=104u64 {
        let salted = group.join(format!("{salt:016x}"));
        let lease = Store::open_worktree(&salted, &anchor_checkout).unwrap();
        drop(lease);
        assert!(Store::live_reader(&salted).is_none());
    }
    assert!(
        !group.join(format!("{:016x}", 100u64)).exists(),
        "retired salted store should be pruned once its recovery lease is released"
    );
    let anchor_weak = Arc::downgrade(anchor_lease.store());
    drop(anchor_lease);
    assert!(anchor_weak.upgrade().is_none());
    assert!(Store::live_reader(&anchor_dir).is_none());
}

#[test]
fn concurrent_live_readers_and_other_format_versions_survive_idle_handle_retirement() {
    let base = tempfile::tempdir().unwrap();
    let active_dir = base.path().join("active");

    // Open a real live LMDB environment in an alternate store format directory
    // beside the current format to verify different format versions coexist.
    let other_format = active_dir.join("format-999");
    std::fs::create_dir_all(&other_format).unwrap();
    let other_env = {
        let mut opts = heed::EnvOpenOptions::new();
        opts.map_size(1 << 20).max_dbs(2);
        // SAFETY: isolated test directory with no concurrent recovery.
        unsafe { opts.open(&other_format).unwrap() }
    };
    let wtxn = other_env.write_txn().unwrap();
    let heed::CommitOrAbort::Commit(other_db) = other_env
        .create_databases_and_commit(wtxn, |opener, txn| {
            let db = opener
                .database_options()
                .types::<heed::types::Bytes, heed::types::Bytes>()
                .name("other")
                .create(txn)?;
            db.put(txn, b"ver", b"format-999-live")?;
            Ok::<_, heed::Error>(heed::CommitOrAbort::<_, ()>::Commit(db))
        })
        .unwrap()
    else {
        unreachable!()
    };

    let session = Store::open_lease(&active_dir, LeaseKind::Session).unwrap();
    session
        .store()
        .write(|w| w.put(Table::ItemTree, b"live", &42u32))
        .unwrap();
    let reader_a = session.reader();
    let reader_b = Store::live_reader(&active_dir).expect("live store yields a reader lease");
    assert_eq!(session.store().lease_counts().sessions, 1);
    assert_eq!(session.store().lease_counts().readers, 2);

    let active_weak = Arc::downgrade(session.store());
    // Dropping the session lease leaves concurrent readers valid.
    drop(session);
    assert!(active_weak.upgrade().is_some());

    struct StopGuard<'a>(&'a AtomicBool);
    impl Drop for StopGuard<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _stop_on_exit = StopGuard(&stop);
        let r1 = scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                assert_eq!(
                    reader_a.store().get::<u32>(Table::ItemTree, b"live"),
                    Some(42)
                );
            }
        });
        let r2 = scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                assert_eq!(
                    reader_b.store().get::<u32>(Table::ItemTree, b"live"),
                    Some(42)
                );
            }
        });
        let r_other = scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                let rtxn = other_env.read_txn().unwrap();
                assert_eq!(
                    other_db.get(&rtxn, b"ver").unwrap(),
                    Some(&b"format-999-live"[..])
                );
            }
        });

        for i in 0..12u32 {
            let idle_dir = base.path().join(format!("idle-{i}"));
            let idle = Store::open_lease(&idle_dir, LeaseKind::Session).unwrap();
            idle.store()
                .write(|w| w.put(Table::ItemTree, b"k", &i))
                .unwrap();
            let weak = Arc::downgrade(idle.store());
            drop(idle);
            assert!(weak.upgrade().is_none());
            assert!(Store::live_reader(&idle_dir).is_none());
        }
        assert!(Store::live_reader(&active_dir).is_some());
        stop.store(true, Ordering::Release);
        r1.join().unwrap();
        r2.join().unwrap();
        r_other.join().unwrap();
    });

    let rtxn = other_env.read_txn().unwrap();
    assert_eq!(
        other_db.get(&rtxn, b"ver").unwrap(),
        Some(&b"format-999-live"[..])
    );
    drop(rtxn);
    drop(other_env);

    drop(reader_a);
    assert!(active_weak.upgrade().is_some());
    drop(reader_b);
    assert!(active_weak.upgrade().is_none());
    assert!(Store::live_reader(&active_dir).is_none());
}

#[test]
fn concurrent_last_drop_reopen_and_inspect_never_deadlock_or_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let initial = Store::open_lease(path, LeaseKind::Session).unwrap();
    initial
        .store()
        .write(|w| w.put(Table::ItemTree, b"seed", &7u32))
        .unwrap();
    drop(initial);

    for round in 0..24u32 {
        let lease = Store::open_lease(path, LeaseKind::Session).unwrap();
        let barrier = std::sync::Barrier::new(3);
        std::thread::scope(|scope| {
            let opener = scope.spawn(|| {
                barrier.wait();
                let reopened = Store::open_lease(path, LeaseKind::Session).unwrap();
                assert_eq!(
                    reopened.store().get::<u32>(Table::ItemTree, b"seed"),
                    Some(7)
                );
                reopened
                    .store()
                    .write(|w| w.put(Table::ItemTree, b"round", &round))
                    .unwrap();
                reopened
            });
            let inspector = scope.spawn(|| {
                barrier.wait();
                match inspect(path) {
                    Ok(status) => {
                        assert!(!status.missing);
                        assert!(!status.corrupt);
                    }
                    // Concurrent opener write legitimately holds `writer.lock`.
                    Err(StoreError::ReadOnly { .. }) => {}
                    Err(other) => {
                        panic!("unexpected inspect error during concurrent reopen: {other}")
                    }
                }
            });
            barrier.wait();
            // Race the last drop against concurrent reopen and inspect.
            drop(lease);
            let reopened = opener.join().unwrap();
            inspector.join().unwrap();
            assert_eq!(
                reopened.store().get::<u32>(Table::ItemTree, b"round"),
                Some(round)
            );
            drop(reopened);
        });
        assert!(Store::live_reader(path).is_none());
    }
}

#[test]
fn failed_open_and_failed_write_leave_no_lease_behind() {
    let base = tempfile::tempdir().unwrap();

    // 1. Failed open due to exclusive recovery lock held by another holder.
    let locked_dir = base.path().join("locked");
    let locked_format = format_path(&locked_dir);
    std::fs::create_dir_all(&locked_format).unwrap();
    let exclusive = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(locked_format.join("recovery.lock"))
        .unwrap();
    exclusive.try_lock().unwrap();
    assert!(Store::open_lease(&locked_dir, LeaseKind::Session).is_err());
    assert!(Store::live_reader(&locked_dir).is_none());
    drop(exclusive);

    // 2. Failed open due to corrupt LMDB header leaves no lease or registry entry.
    let corrupt_dir = base.path().join("corrupt");
    let corrupt_format = format_path(&corrupt_dir);
    std::fs::create_dir_all(&corrupt_format).unwrap();
    std::fs::write(corrupt_format.join("data.mdb"), b"not an lmdb header").unwrap();
    assert!(Store::open_lease(&corrupt_dir, LeaseKind::Session).is_err());
    assert!(Store::live_reader(&corrupt_dir).is_none());
    // The next open recovers cleanly.
    let recovered = Store::open_lease(&corrupt_dir, LeaseKind::Session).unwrap();
    let recovered_weak = Arc::downgrade(recovered.store());
    assert!(Store::live_reader(&corrupt_dir).is_some());
    drop(recovered);
    assert!(recovered_weak.upgrade().is_none());
    assert!(Store::live_reader(&corrupt_dir).is_none());

    // 3. Failed write, failed publisher commit, and foreign publisher lease
    //    leave no lease behind.
    let writable_dir = base.path().join("writable");
    let lease = Store::open_lease(&writable_dir, LeaseKind::Session).unwrap();
    let publisher = lease.publisher().unwrap();
    assert_eq!(lease.store().lease_counts().publishers, 1);
    let failed: Result<(), StoreError> =
        publisher.publish(|_| Err(StoreError::Encoding("injected write failure".into())));
    assert!(matches!(failed, Err(StoreError::Encoding(_))));
    assert_eq!(lease.store().lease_counts().publishers, 0);

    let other_dir = base.path().join("other");
    let other_lease = Store::open_lease(&other_dir, LeaseKind::Session).unwrap();
    let foreign_pub = other_lease.publisher().unwrap();
    assert_eq!(other_lease.store().lease_counts().publishers, 1);
    let mismatch = lease
        .store()
        .publish_with_leases(vec![foreign_pub], |_| Ok(()));
    assert!(matches!(mismatch, Err(StoreError::Encoding(_))));
    assert_eq!(
        other_lease.store().lease_counts().publishers,
        0,
        "rejected foreign publisher lease must still be dropped cleanly"
    );
    drop(other_lease);

    let weak = Arc::downgrade(lease.store());
    drop(lease);
    assert!(weak.upgrade().is_none());
    assert!(Store::live_reader(&writable_dir).is_none());
}

#[test]
fn delayed_publisher_keeps_retired_content_rejected_and_marker_prunes_once_lease_ends() {
    let (_dir, store) = store();
    let loc = [1u8; 16];
    let (h1, h2, h3, h4, h5) = ([10u8; 16], [20u8; 16], [30u8; 16], [40u8; 16], [50u8; 16]);
    let stub_key = |h: &[u8; 16]| archive_key(h, "p/A.class");

    // Register h1 and publish its stub.
    store.write(|w| w.update_archives(&[(loc, h1)])).unwrap();
    store
        .publisher_lease()
        .unwrap()
        .publish(|w| w.put(Table::Stubs, &stub_key(&h1), &1u32))
        .unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, &stub_key(&h1)), Some(1));

    // A rolled-back retirement transaction must not advance `retire-seq`.
    let rollback_pub = store.publisher_lease().unwrap();
    let rollback: Result<(), StoreError> = store.write(|w| {
        w.update_archives(&[(loc, h2)])?;
        Err(StoreError::Encoding("rollback update_archives".into()))
    });
    assert!(rollback.is_err());
    let after_rollback_pub = store.publisher_lease().unwrap();
    assert_eq!(
        after_rollback_pub.started_sequence(),
        rollback_pub.started_sequence(),
        "rolled-back update_archives must not advance retire-seq"
    );
    drop(after_rollback_pub);
    drop(rollback_pub);

    // A publisher starts before h1 is retired.
    let delayed = store.publisher_lease().unwrap();
    store.write(|w| w.update_archives(&[(loc, h2)])).unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, &stub_key(&h1)), None);
    assert_eq!(
        store.retired_archive_count().unwrap(),
        1,
        "marker must stay while pre-retirement publisher lease is held"
    );

    // A newer publisher starts after retirement; it cannot keep h1's marker alive
    // once `delayed` finishes.
    let fresh = store.publisher_lease().unwrap();
    assert!(fresh.started_sequence() > delayed.started_sequence());

    // The delayed publisher attempts to publish h1: retired content stays retired
    // and its marker is pruned in the same write transaction once `delayed` ends.
    let was_retired = delayed
        .publish(|w| {
            let retired = w.archive_retired(&h1)?;
            if !retired {
                w.put(Table::Stubs, &stub_key(&h1), &99u32)?;
            }
            Ok(retired)
        })
        .unwrap();
    assert!(was_retired, "delayed publisher must observe h1 as retired");
    assert_eq!(store.get::<u32>(Table::Stubs, &stub_key(&h1)), None);
    assert_eq!(
        store.retired_archive_count().unwrap(),
        0,
        "marker must be pruned once no pre-retirement publisher lease remains"
    );
    drop(fresh);

    // Give-up path: a publisher that drops without publishing still lets online
    // compaction prune the retirement marker.
    let abandoned = store.publisher_lease().unwrap();
    store.write(|w| w.update_archives(&[(loc, h3)])).unwrap();
    assert_eq!(store.retired_archive_count().unwrap(), 1);
    drop(abandoned);
    store.compact().unwrap();
    assert_eq!(
        store.retired_archive_count().unwrap(),
        0,
        "online compaction must prune eligible retirement markers"
    );

    // Cross-process peer publisher epoch tracking under `publishers/`:
    // Peer 1 starts at seq 0 before retirement; Peer 2 starts after retirement.
    // Once Peer 1 ends, the marker prunes even while Peer 2 remains live.
    let pub_dir = store.publishers.publishers_dir();
    let peer1_lock_path = pub_dir.join("p-99991-peer1.lock");
    let peer1_seq_path = pub_dir.join("p-99991-peer1.seq");
    let peer1_lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&peer1_lock_path)
        .unwrap();
    peer1_lock.try_lock().unwrap();
    std::fs::write(&peer1_seq_path, crate::lease::encode_seq_record(0)).unwrap();

    store.write(|w| w.update_archives(&[(loc, h4)])).unwrap();
    assert_eq!(
        store.retired_archive_count().unwrap(),
        1,
        "pre-retirement peer publisher must keep marker alive"
    );
    assert_eq!(store.prune_retired_archives().unwrap(), 0);

    // Peer 2 starts AFTER h4's retirement (at current seq).
    let current_seq = store.read_retire_seq_strict().unwrap();
    let peer2_lock_path = pub_dir.join("p-99992-peer2.lock");
    let peer2_seq_path = pub_dir.join("p-99992-peer2.seq");
    let peer2_lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&peer2_lock_path)
        .unwrap();
    peer2_lock.try_lock().unwrap();
    std::fs::write(
        &peer2_seq_path,
        crate::lease::encode_seq_record(current_seq),
    )
    .unwrap();

    // Peer 1 finishes (or crashes and releases its OS lock); marker prunes
    // immediately even though Peer 2 is still live!
    peer1_lock.unlock().unwrap();
    drop(peer1_lock);
    assert_eq!(
        store.prune_retired_archives().unwrap(),
        1,
        "overlapping post-retirement peer must not pin older retirement markers"
    );
    assert_eq!(store.retired_archive_count().unwrap(), 0);
    assert!(
        !peer1_lock_path.exists() && !peer1_seq_path.exists(),
        "dead peer lease files must be reclaimed automatically"
    );
    peer2_lock.unlock().unwrap();
    drop(peer2_lock);
    let _ = store.prune_retired_archives().unwrap();

    // Legacy empty `retired:` marker is treated as sequence 1: kept while a
    // seq-0 peer is active and pruned once that peer ends.
    let legacy_key = [b"retired:".as_slice(), &h5].concat();
    let seq0_lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(pub_dir.join("p-99993-legacy.lock"))
        .unwrap();
    seq0_lock.try_lock().unwrap();
    std::fs::write(
        pub_dir.join("p-99993-legacy.seq"),
        crate::lease::encode_seq_record(0),
    )
    .unwrap();
    store
        .write(|w| {
            store.meta().put(w.txn, &legacy_key, &[])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(store.prune_retired_archives().unwrap(), 0);
    assert_eq!(store.retired_archive_count().unwrap(), 1);
    seq0_lock.unlock().unwrap();
    drop(seq0_lock);
    assert_eq!(store.prune_retired_archives().unwrap(), 1);
    assert_eq!(store.retired_archive_count().unwrap(), 0);
}

#[test]
fn malformed_retirement_metadata_fails_as_corrupt() {
    let (_dir1, store1) = store();
    store1
        .write(|w| {
            store1.meta().put(w.txn, b"retire-seq", b"bad")?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store1.publisher_lease(),
        Err(StoreError::Corrupt { table: "meta" })
    ));
    assert!(store1.is_corrupt());

    let (_dir2, store2) = store();
    let bad_retired = [b"retired:".as_slice(), &[9u8; 16]].concat();
    store2
        .write(|w| {
            store2.meta().put(w.txn, &bad_retired, b"123")?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store2.prune_retired_archives(),
        Err(StoreError::Corrupt { table: "meta" })
    ));
    assert!(store2.is_corrupt());
}

#[test]
fn retirement_markers_stay_bounded_across_repeated_retirement_and_publication() {
    let (_dir, store) = store();
    let loc = [7u8; 16];
    let digest = |round: u32| -> [u8; 16] {
        let mut bytes = [0u8; 16];
        bytes[..4].copy_from_slice(&round.to_be_bytes());
        bytes
    };

    store
        .write(|w| w.update_archives(&[(loc, digest(0))]))
        .unwrap();
    let mut max_markers = 0usize;
    for round in 1..=50u32 {
        let prev = digest(round - 1);
        let next = digest(round);
        let delayed = store.publisher_lease().unwrap();
        store.write(|w| w.update_archives(&[(loc, next)])).unwrap();
        let during = store.retired_archive_count().unwrap();
        max_markers = max_markers.max(during);
        assert!(
            during <= 1,
            "at most one active retirement marker expected in round {round}, saw {during}"
        );
        // Delayed write for retired `prev` is rejected and prunes its marker.
        let rejected = delayed
            .publish(|w| {
                let retired = w.archive_retired(&prev)?;
                if !retired {
                    w.put(Table::Stubs, &archive_key(&prev, "p/Old.class"), &round)?;
                }
                Ok(retired)
            })
            .unwrap();
        assert!(rejected);
        assert_eq!(store.retired_archive_count().unwrap(), 0);

        // Fresh publisher writes `next` cleanly.
        store
            .publisher_lease()
            .unwrap()
            .publish(|w| {
                assert!(!w.archive_retired(&next)?);
                w.put(Table::Stubs, &archive_key(&next, "p/New.class"), &round)
            })
            .unwrap();
        assert_eq!(
            store.get::<u32>(Table::Stubs, &archive_key(&next, "p/New.class")),
            Some(round)
        );
    }
    assert_eq!(max_markers, 1);
    assert_eq!(store.retired_archive_count().unwrap(), 0);
}

/// REQ-1155: a publisher registering after `update_archives` scans active
/// leases and before `txn.commit()` still reads the pre-retirement `retire-seq`,
/// observes the retirement marker, cannot resurrect retired content, and lets
/// the marker prune once its lease ends.
#[test]
fn publisher_registering_between_update_archives_scan_and_commit_sees_retirement() {
    let (_dir, store) = store();
    let loc = [3u8; 16];
    let (h1, h2) = ([11u8; 16], [22u8; 16]);
    let key = archive_key(&h1, "p/Raced.class");
    store.write(|w| w.update_archives(&[(loc, h1)])).unwrap();
    store
        .publisher_lease()
        .unwrap()
        .publish(|w| w.put(Table::Stubs, &key, &1u32))
        .unwrap();

    // Register a publisher AFTER `w.update_archives` has scanned `publishers/`
    // (seeing no active publishers!) and BEFORE `txn.commit()` runs.
    let mut raced_publisher = None;
    store
        .write(|w| {
            w.update_archives(&[(loc, h2)])?;
            // `publisher_lease` takes no `writer.lock` and reads the committed
            // `retire-seq` (0), strictly before this uncommitted retirement (1).
            raced_publisher = Some(store.publisher_lease()?);
            Ok(())
        })
        .unwrap();
    let raced = raced_publisher.expect("racing publisher acquired");
    assert_eq!(raced.started_sequence(), 0);
    assert_eq!(
        store.retired_archive_count().unwrap(),
        1,
        "retiring transaction must record marker even when no publisher existed during its scan"
    );

    // An unrelated prune while `raced` is still held must keep the marker alive!
    assert_eq!(store.prune_retired_archives().unwrap(), 0);
    assert_eq!(store.retired_archive_count().unwrap(), 1);

    // When `raced` attempts to publish `h1`, it sees `h1` retired and prunes
    // the marker in its commit transaction.
    let publishable = raced
        .publish(|w| {
            let ok = w.archive_publishable(Some(&loc), &h1)?;
            if ok {
                w.put(Table::Stubs, &key, &99u32)?;
            }
            Ok(ok)
        })
        .unwrap();
    assert!(
        !publishable,
        "racing publisher must not resurrect retired content"
    );
    assert_eq!(store.get::<u32>(Table::Stubs, &key), None);
    assert_eq!(store.retired_archive_count().unwrap(), 0);
}

/// Opening a store stages and locks `t-*.lock` before renaming to `p-*.lock`,
/// so concurrent peer scans can never unlink a live opener's lock file.
#[test]
fn publisher_registry_open_racing_peer_scans_never_loses_liveness_lock() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let anchor = Store::open_lease(base, LeaseKind::Session).unwrap();
    let pub_dir = anchor.store().publishers.publishers_dir().to_path_buf();

    // A staged `t-*.lock` file is recognized for retention but ignored by peer
    // scans so an opener's unlocked staging file can never be deleted.
    let staged_name = "t-99999-staging.lock";
    assert!(crate::lease::is_publisher_lease_file(staged_name));
    let staged_path = pub_dir.join(staged_name);
    std::fs::write(&staged_path, b"").unwrap();
    let _ = anchor.store().prune_retired_archives().unwrap();
    assert!(
        staged_path.exists(),
        "peer scan must never unlink a staged t-*.lock file"
    );
    std::fs::remove_file(&staged_path).unwrap();

    // Race repeated `PublisherRegistry::open` calls against concurrent peer
    // pruning scans on the same format directory.
    let stop = AtomicBool::new(false);
    struct StopGuard<'a>(&'a AtomicBool);
    impl Drop for StopGuard<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    std::thread::scope(|scope| {
        let _guard = StopGuard(&stop);
        let scanner = scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                let _ = anchor.store().prune_retired_archives();
            }
        });
        for _ in 0..32 {
            let reg = crate::lease::PublisherRegistry::open(anchor.store().path()).unwrap();
            // The renamed `p-*.lock` file must exist on disk while live and
            // must not have been unlinked by the concurrent scanner.
            let entries: Vec<_> = std::fs::read_dir(&pub_dir)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".lock"))
                .collect();
            assert!(
                entries.len() >= 2,
                "both anchor and racing opener lock files must remain live on disk"
            );
            reg.release_files();
        }
        stop.store(true, Ordering::Release);
        scanner.join().unwrap();
    });
    drop(anchor);
}
