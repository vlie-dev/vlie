// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A data file whose length says what happened to it: pages a commit never
//! wrote are no loss, and pages cut off are.

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use heed::CommitOrAbort;
use heed::types::Bytes;
use vlie_store::{
    ExtentFile, Store, StoreError, StoreOptions, Table, compact, inspect, publish_extent,
};

use crate::support::peer::hold;
use crate::support::{SMALL_MAP, format_dir, page_size, payload, raw, small, store};

fn data_file(path: &Path) -> File {
    let data = path.join("data.mdb");
    File::options().write(true).open(data).unwrap()
}

/// Put a small value, and a large one that the same transaction removes again,
/// which frees its pages.
fn free_within_a_write(store: &Store, pages: usize) -> Result<(), StoreError> {
    store.write(|w| {
        w.put_raw(Table::Stubs, b"kept", b"small")?;
        w.put_raw(Table::Stubs, b"big", &vec![1; pages * page_size()])?;
        w.retain(Table::Stubs, |key| key != b"big")
    })
}

/// LMDB counts pages that one transaction took and freed, and never writes
/// them. The data file covers them all the same, so the store doesn't take
/// its own commit for a truncated one, in this process or the next.
#[test]
fn pages_freed_by_the_transaction_that_took_them_are_no_loss() {
    let (dir, store) = store();
    let data = data_file(&format_dir(dir.path()));
    for pages in 1..=40 {
        // LMDB hands out the pages a write gave up two writes later.
        store
            .write(|w| w.put_raw(Table::Stubs, b"k", b"v"))
            .unwrap();
        store
            .write(|w| w.put_raw(Table::Stubs, b"k", b"w"))
            .unwrap();
        free_within_a_write(&store, pages).unwrap();
        let length = data.metadata().unwrap().len();
        assert_eq!(
            payload(&store, Table::Stubs, b"kept"),
            Some(b"small".to_vec())
        );
        assert!(!store.is_corrupt(), "{pages} pages");
        // The write left nothing for the read to cover.
        assert_eq!(data.metadata().unwrap().len(), length, "{pages} pages");
    }
    let path = format_dir(dir.path());
    drop(store);
    let pages = raw::environment(&path, None).info().last_page_number + 1;
    let length = std::fs::metadata(path.join("data.mdb")).unwrap().len();
    assert!(length >= (pages * page_size()) as u64);
    let reopened = small().open(dir.path()).unwrap();
    assert_eq!(
        payload(&reopened, Table::Stubs, b"kept"),
        Some(b"small".to_vec())
    );
}

/// Readers with no writer wait still see valid extents during publication.
#[test]
fn reads_beside_such_commits_see_a_sound_store() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreOptions {
        writer_wait: Duration::ZERO,
        ..small()
    }
    .open(dir.path())
    .unwrap();
    free_within_a_write(&store, 1).unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    let found = payload(&store, Table::Stubs, b"kept");
                    assert_eq!(found.as_deref(), Some(&b"small"[..]));
                }
            });
        }
        for round in 0..60 {
            let written = free_within_a_write(&store, round % 12 + 1);
            done.store(written.is_err() || round == 59, Ordering::Relaxed);
            written.unwrap();
        }
    });
    assert!(!store.is_corrupt());
}

/// Exercise the production file adapter with an LMDB mapping alive. Its
/// reservation must extend the actual mapped file, and trimming must retain
/// all committed pages even on platforms that defer it until unmap.
#[test]
fn mapped_publication_reserves_and_trims_after_close() {
    let (dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"prior", b"old"))
        .unwrap();
    drop(store);
    let path = format_dir(dir.path());
    let file = File::options()
        .read(true)
        .write(true)
        .open(path.join("data.mdb"))
        .unwrap();
    let extent = |env: &heed::Env<heed::WithoutTls>| {
        ((env.info().last_page_number + 1) * page_size()) as u64
    };
    let initial = raw::environment(&path, None);
    let prior = extent(&initial);
    drop(initial);
    file.set_length(prior).unwrap();
    let env = raw::environment(&path, Some(SMALL_MAP));
    let map_size = env.info().map_size as u64;
    assert!(map_size > prior);
    assert_eq!(
        file.length().unwrap(),
        prior,
        "the reservation must extend a live mapping"
    );
    let db = env
        .open_databases_and_commit(env.read_txn().unwrap(), |opener, txn| {
            let db = opener
                .open_database::<Bytes, Bytes>(txn, Some("stubs"))?
                .unwrap();
            Ok::<_, heed::Error>(CommitOrAbort::<_, ()>::Commit(db))
        })
        .unwrap()
        .unwrap_commit();
    let mut txn = env.write_txn().unwrap();
    let large = raw::versioned(0, b"large");
    db.put(&mut txn, &raw::versioned(0, b"next"), &raw::framed(b"new"))
        .unwrap();
    db.put(&mut txn, &large, &vec![7; 12 * page_size()])
        .unwrap();
    assert!(db.delete(&mut txn, &large).unwrap());
    let committed = publish_extent(&file, prior, map_size, || {
        assert_eq!(file.length().unwrap(), map_size);
        txn.commit()?;
        let end = extent(&env);
        assert!(end > prior && end < map_size);
        Ok((end, end))
    })
    .unwrap();
    let txn = env.read_txn().unwrap();
    assert_eq!(
        db.get(&txn, &raw::versioned(0, b"prior")).unwrap(),
        Some(raw::framed(b"old").as_slice())
    );
    assert_eq!(
        db.get(&txn, &raw::versioned(0, b"next")).unwrap(),
        Some(raw::framed(b"new").as_slice())
    );
    assert_eq!(db.get(&txn, &large).unwrap(), None);
    drop(txn);
    assert!((committed..=map_size).contains(&file.length().unwrap()));
    drop(env);
    file.set_length(committed).unwrap();
    assert_eq!(file.length().unwrap(), committed);
    drop(file);
    let store = small().open(dir.path()).unwrap();
    assert_eq!(
        payload(&store, Table::Stubs, b"prior"),
        Some(b"old".to_vec())
    );
    assert_eq!(
        payload(&store, Table::Stubs, b"next"),
        Some(b"new".to_vec())
    );
    drop(store);
    let report = compact(dir.path()).unwrap();
    let env = raw::environment(&path, None);
    assert_eq!(report.size_after, extent(&env));
    assert_eq!(
        std::fs::metadata(path.join("data.mdb")).unwrap().len(),
        extent(&env)
    );
    drop(env);
    let store = small().open(dir.path()).unwrap();
    assert_eq!(
        payload(&store, Table::Stubs, b"prior"),
        Some(b"old".to_vec())
    );
    assert_eq!(
        payload(&store, Table::Stubs, b"next"),
        Some(b"new".to_vec())
    );
    assert!(!store.is_corrupt());
}

/// An externally created short commit is corrupt and every path detects it.
#[test]
fn a_short_unreserved_commit_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    drop(small().open(dir.path()).unwrap());
    let [length, whole] = raw::commit_without_reserving(&format_dir(dir.path()));
    assert!(inspect(dir.path()).unwrap().corrupt);
    assert!(matches!(
        compact(dir.path()),
        Err(StoreError::Corrupt { table: "data.mdb" })
    ));
    let data = data_file(&format_dir(dir.path()));
    assert_eq!(data.metadata().unwrap().len(), length, "both only look");

    // Restoring the externally omitted pages makes this commit sound.
    // A peer that writes keeps the opening from a commit of its own.
    data.set_len(whole).unwrap();
    let peer = hold(&format_dir(dir.path()), "writer.lock");
    let store = small().open(dir.path()).unwrap();
    drop(peer);
    assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"v".to_vec()));
    data.set_len(length).unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"k"), None);
    assert!(store.is_corrupt());
    drop(store);

    let store = small().open(dir.path()).unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"k"), None);
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"w"))
        .unwrap();
    assert!(!store.is_corrupt());
}

/// A value of sixteen pages, which a cut at [`middle`] goes through.
fn write_long_value(store: &Store) -> Vec<u8> {
    let value = vec![3; 16 * page_size()];
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", &value))
        .unwrap();
    value
}

fn middle(length: u64) -> u64 {
    length - 8 * page_size() as u64
}

/// A short committed extent is genuine corruption even when a writer is
/// active. A valid publication has reserved the necessary pages already.
#[test]
fn a_short_file_is_corrupt_even_while_a_writer_holds_the_lock() {
    let (dir, store) = store();
    write_long_value(&store);
    let _writer = hold(&format_dir(dir.path()), "writer.lock");
    let data = data_file(&format_dir(dir.path()));
    data.set_len(middle(data.metadata().unwrap().len()))
        .unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"k"), None);
    assert!(store.is_corrupt());
}

/// Cut the file off at every kind of place. The next read finds out, marks
/// the store for its rebuild, and every use fails from then on without
/// touching the map.
#[test]
fn a_file_cut_off_under_a_live_store_sets_it_aside() {
    let cuts: [fn(u64) -> u64; 5] = [
        |_| 0,
        |_| 1,
        |_| page_size() as u64,
        middle,
        |length| length - 1,
    ];
    for (case, cut) in cuts.into_iter().enumerate() {
        let (dir, store) = store();
        write_long_value(&store);
        let data = data_file(&format_dir(dir.path()));
        let length = data.metadata().unwrap().len();
        data.set_len(cut(length)).unwrap();

        if case % 2 == 0 {
            assert_eq!(payload(&store, Table::Stubs, b"k"), None);
        } else {
            let refused = store.write(|w| w.put_raw(Table::Stubs, b"k", b"w"));
            assert!(matches!(
                refused,
                Err(StoreError::Corrupt { table: "data.mdb" })
            ));
        }
        assert!(store.is_corrupt(), "case {case}");
        assert!(format_dir(dir.path()).join("corrupt").exists());
        // Even when the file is whole again.
        data.set_len(length).unwrap();
        let refused = store.write(|_| Ok(()));
        assert!(matches!(
            refused,
            Err(StoreError::Corrupt { table: "data.mdb" })
        ));
        assert_eq!(payload(&store, Table::Stubs, b"k"), None);
        assert_eq!(store.present_masks(&[b"k".to_vec()], &[Table::Stubs]), [0]);
        assert!(store.publisher_lease().is_err());
        drop((data, store));

        let rebuilt = small().open(dir.path()).unwrap();
        assert!(!format_dir(dir.path()).join("corrupt").exists());
        assert_eq!(payload(&rebuilt, Table::Stubs, b"k"), None);
        rebuilt
            .write(|w| w.put_raw(Table::Stubs, b"k", b"2"))
            .unwrap();
        assert_eq!(payload(&rebuilt, Table::Stubs, b"k"), Some(b"2".to_vec()));
    }
}

/// Cut a file back to where it ended before its latest commit, as a copy
/// taken too early does. The header names pages past the end, and the scans
/// for presence find out as the lookups of values do.
#[test]
fn a_file_cut_back_to_an_earlier_commit_sets_the_store_aside() {
    let (dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"a", b"1"))
        .unwrap();
    let data = data_file(&format_dir(dir.path()));
    let before = data.metadata().unwrap().len();
    store
        .write(|w| w.put_raw(Table::Stubs, b"b", &vec![2; 8 * page_size()]))
        .unwrap();
    assert!(data.metadata().unwrap().len() > before);
    data.set_len(before).unwrap();
    let keys = [b"a".to_vec(), b"b".to_vec()];
    assert_eq!(store.present_masks(&keys, &[Table::Stubs]), [0, 0]);
    assert!(store.is_corrupt());
}

/// The length of a file cut inside its last page, where reading the rest of
/// the page gives zeros and no fault, tells all the same.
#[test]
fn a_transaction_that_outlives_its_file_is_never_committed() {
    let (dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"v"))
        .unwrap();
    let data = data_file(&format_dir(dir.path()));
    let length = data.metadata().unwrap().len();
    let refused = store.write(|w| {
        w.put_raw(Table::Stubs, b"k", b"w")?;
        data.set_len(length - 1)?;
        Ok(())
    });
    assert!(matches!(
        refused,
        Err(StoreError::Corrupt { table: "data.mdb" })
    ));
    assert!(store.is_corrupt());
    drop((data, store));
    assert!(format_dir(dir.path()).join("corrupt").exists());
}

/// A map that must grow is not grown over a file that lost pages.
#[test]
fn a_file_cut_off_before_its_map_grows_sets_the_store_aside() {
    let (dir, store) = store();
    let data = data_file(&format_dir(dir.path()));
    let length = data.metadata().unwrap().len();
    let mut runs = 0;
    let refused = store.write(|w| {
        runs += 1;
        let written = w.put_raw(Table::Stubs, b"big", &vec![1; 2 << 20]);
        data.set_len(length - 1)?;
        written
    });
    assert!(matches!(
        refused,
        Err(StoreError::Corrupt { table: "data.mdb" })
    ));
    assert_eq!(runs, 1, "the write was not repeated in a larger map");
}

/// A read hands out nothing it read beside the cut: the values before it are
/// dropped with the rest. The callback still has its own copy of the payload.
#[cfg(unix)]
#[test]
fn a_file_cut_off_during_a_read_discards_every_value_of_it() {
    let (dir, store) = store();
    let big = vec![7; 5 * page_size()];
    store
        .write(|w| {
            w.put_raw(Table::Stubs, b"a", &big)?;
            w.put_raw(Table::Stubs, b"b", b"2")
        })
        .unwrap();
    let data = data_file(&format_dir(dir.path()));
    let mut seen = 0;
    let found = store.get_each_with(Table::Stubs, &[b"a", b"b"], |payload| {
        data.set_len(0).unwrap();
        seen += 1;
        assert!(payload == big, "the copy outlives the page");
        payload.len()
    });
    assert_eq!(found, [None, None]);
    assert_eq!(seen, 1);
    assert!(store.is_corrupt());

    // Cut after the last value was read, which touched no lost page.
    let (dir, store) = crate::support::store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"a", b"1"))
        .unwrap();
    let data = data_file(&format_dir(dir.path()));
    let length = data.metadata().unwrap().len();
    let found = store.get_each_with(Table::Stubs, &[b"a"], |_| data.set_len(length - 1).unwrap());
    assert_eq!(found, [None]);
    assert!(store.is_corrupt());
}

/// The root page of LMDB's list of free pages, from the later of the two
/// header pages.
fn free_list_root(data: &[u8]) -> usize {
    let word = |at: usize| u64::from_le_bytes(data[at..][..8].try_into().unwrap());
    // Behind a page header of 16 bytes: the magic number and the version, the
    // address and the size of the map, then two records of 48 bytes that end
    // in a root page, the last page and the transaction.
    let latest = [0, page_size()]
        .into_iter()
        .max_by_key(|header| word(header + 16 + 24 + 2 * 48 + 8))
        .unwrap();
    usize::try_from(word(latest + 16 + 24 + 40)).unwrap()
}

/// Cut a closed store between any two pages. What is lost may be the list of
/// free pages alone, which no read of an entry meets and the next writes walk,
/// so a short file is never kept in use.
#[test]
fn a_closed_file_cut_between_two_pages_is_rebuilt() {
    let dir = tempfile::tempdir().unwrap();
    drop(small().open(dir.path()).unwrap());
    let key = |index: u32| raw::versioned(0, &index.to_be_bytes());
    let fill = |held: std::ops::Range<u32>, value: &[u8]| {
        raw::edit(dir.path(), |records| {
            held.for_each(|index| records.put("stubs", &key(index), &raw::framed(value)));
        });
    };
    fill(0..40, &[1; 300]);
    let path = format_dir(dir.path());
    let data = path.join("data.mdb");
    // Free pages in the middle, until their list moves to the end.
    let whole = (0..40)
        .find_map(|round| {
            fill(40..100, &vec![2; 2 * page_size()]);
            raw::edit(dir.path(), |records| {
                (40..100 - round).for_each(|index| {
                    records.delete("stubs", &key(index));
                });
            });
            let whole = std::fs::read(&data).unwrap();
            let pages = whole.len() / page_size();
            (free_list_root(&whole) + 4 >= pages).then_some(whole)
        })
        .expect("the free list ends the file");
    let pages = whole.len() / page_size();
    let mut condemned = 0;
    for kept in pages - 12..pages {
        std::fs::write(&data, &whole[..kept * page_size()]).unwrap();
        assert!(
            matches!(
                small().open(dir.path()).map(drop),
                Err(StoreError::Corrupt { table: "data.mdb" })
            ),
            "{kept} of {pages} pages"
        );
        condemned += 1;
        let store = small().open(dir.path()).unwrap();
        for round in 0..6 {
            store
                .write(|w| {
                    (0..30u32).try_for_each(|index| {
                        let value = vec![round; 400 * usize::from(round + 1)];
                        w.put_raw(Table::Stubs, &index.to_be_bytes(), &value)
                    })
                })
                .unwrap();
        }
        assert!(!store.is_corrupt());
    }
    assert_eq!(condemned, 12);
}
