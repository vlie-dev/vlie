// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of one store in one process.

use super::*;
use crate::open::INITIAL_MAP_SIZE;

fn store() -> (tempfile::TempDir, Arc<Store>) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::shared(dir.path()).unwrap();
    (dir, store)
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
    let _opening = StorePathGuard::acquire(path.canonicalize().unwrap());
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
