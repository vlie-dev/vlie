// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The map of one process as its data grows. Maps of several processes are in
//! `processes.rs`.

use std::sync::atomic::Ordering;

use vlie_store::{StoreError, StoreOptions, Table};

use crate::support::{SMALL_MAP, events, payload, small, store};

#[test]
fn a_write_larger_than_the_map_grows_it() {
    let (_dir, store) = store();
    let (_watch, map_size) = events::observe("vlie_store::mapping", "map_size");
    let chunk = vec![0xA5u8; 512 * 1024];
    for i in 0u32..8 {
        store
            .write(|w| w.put_raw(Table::Stubs, &i.to_le_bytes(), &chunk))
            .unwrap();
    }
    let grown = map_size.load(Ordering::Relaxed);
    assert!(grown != u64::MAX && grown > SMALL_MAP as u64);
    assert!((grown / SMALL_MAP as u64).is_power_of_two(), "{grown}");
    for i in 0u32..8 {
        assert_eq!(
            payload(&store, Table::Stubs, &i.to_le_bytes()).as_ref(),
            Some(&chunk)
        );
    }
}

/// A transaction that fills the map starts over after the map grew, so what it
/// wrote is stored once and its caller's result is that of the last run.
#[test]
fn a_write_that_grows_the_map_runs_again_from_the_start() {
    let (_dir, store) = store();
    let mut runs = 0;
    let result = store
        .write(|w| {
            runs += 1;
            w.update_raw(Table::Usage, b"count", |stored| {
                Ok([stored.unwrap_or_default(), b"+"].concat())
            })?;
            w.put_raw(Table::Stubs, b"large", &vec![1; 3 * SMALL_MAP])?;
            Ok(runs)
        })
        .unwrap();
    assert!(result > 1, "the write fit the map");
    assert_eq!(payload(&store, Table::Usage, b"count"), Some(b"+".to_vec()));
}

/// A write that needs more than the largest map fails with LMDB's own capacity
/// error, changes nothing, and leaves the store usable.
#[test]
fn a_write_larger_than_the_largest_map_fails_alone() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreOptions {
        max_map_size: 2 * SMALL_MAP,
        ..small()
    }
    .open(dir.path())
    .unwrap();
    let put = |size: usize| store.write(|w| w.put_raw(Table::Stubs, b"k", &vec![1; size]));
    put(SMALL_MAP).unwrap();
    let refused = put(3 * SMALL_MAP);
    assert!(
        matches!(
            refused,
            Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapFull)))
        ),
        "{refused:?}"
    );
    let kept = payload(&store, Table::Stubs, b"k").unwrap();
    assert_eq!(kept.len(), SMALL_MAP);
    assert!(!store.is_corrupt());
    put(1).unwrap();
}

/// Reads of other threads and a growing map never overlap: each read sees one
/// committed value, whole.
#[test]
fn reads_beside_a_growing_map_see_whole_values() {
    use std::sync::atomic::AtomicBool;

    let (_dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", &[0; 64]))
        .unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                while !done.load(Ordering::Acquire) {
                    let value = payload(&store, Table::Stubs, b"k").unwrap();
                    assert!(value.iter().all(|byte| *byte == value[0]));
                }
            });
        }
        for round in 1u8..=6 {
            let value = vec![round; (SMALL_MAP / 4) << (round / 2)];
            store
                .write(|w| {
                    w.put_raw(Table::Stubs, b"k", &value)?;
                    w.put_raw(Table::Usage, &[round], &value)
                })
                .unwrap();
        }
        done.store(true, Ordering::Release);
    });
    assert!(!store.is_corrupt());
}
