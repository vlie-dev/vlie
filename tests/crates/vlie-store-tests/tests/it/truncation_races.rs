// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A data file cut off while several threads read the store. The cut lands
//! wherever LMDB happens to be, and a fault it isn't ready for ends the
//! process of the test.

use std::cell::Cell;
use std::fs::File;
use std::path::Path;
use std::sync::Barrier;
use std::time::Duration;

use vlie_store::{Checkout, FileReference, Store, Table, content_key};

use crate::support::peer::hold;
use crate::support::{DAY, format_dir, payload, small};

/// Cut the file of a store `fill` prepared while `readers` threads repeat
/// `read`, `rounds` times at different moments. `opened` sees each store
/// before its readers do, and `cut` truncates the file it is given.
fn race(
    rounds: u64,
    readers: usize,
    fill: impl Fn(&Store),
    opened: impl Fn(&Store, &Path),
    read: impl Fn(&Store) + Sync,
    cut: impl Fn(&Store, &File) + Sync,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = format_dir(dir.path());
    fill(&small().open(dir.path()).unwrap());
    let whole = std::fs::read(path.join("data.mdb")).unwrap();
    for round in 0..rounds {
        std::fs::write(path.join("data.mdb"), &whole).unwrap();
        let store = small().open(dir.path()).unwrap();
        opened(&store, &path);
        let data = File::options()
            .write(true)
            .open(path.join("data.mdb"))
            .unwrap();
        let ready = Barrier::new(readers + 1);
        std::thread::scope(|scope| {
            for _ in 0..readers {
                scope.spawn(|| {
                    read(&store);
                    assert!(!store.is_corrupt());
                    ready.wait();
                    while !store.is_corrupt() {
                        read(&store);
                    }
                });
            }
            scope.spawn(|| {
                ready.wait();
                std::thread::sleep(Duration::from_micros(100 + (round % 10) * 100));
                cut(&store, &data);
            });
        });
        drop(store);
        // Only the marker tells the next opening that the file was cut.
        std::fs::remove_file(path.join("corrupt")).unwrap();
    }
}

fn as_opened(_: &Store, _: &Path) {}

fn cut_off(_: &Store, data: &File) {
    data.set_len(0).unwrap();
}

fn numbered(index: u32) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&index.to_be_bytes());
    bytes
}

const KEYS: u32 = 512;

fn keys() -> Vec<Vec<u8>> {
    (0..KEYS).map(|key| key.to_be_bytes().to_vec()).collect()
}

fn fill_stubs(store: &Store) {
    store
        .write(|w| {
            keys()
                .iter()
                .try_for_each(|key| w.put_raw(Table::Stubs, key, &[key.as_slice(); 3].concat()))
        })
        .unwrap();
}

#[test]
fn a_cut_beside_lookups_of_values_ends_no_process() {
    let keys = keys();
    race(
        32,
        8,
        fill_stubs,
        as_opened,
        |store| {
            for key in &keys {
                if let Some(value) = payload(store, Table::Stubs, key) {
                    assert_eq!(value, [key.as_slice(); 3].concat());
                }
            }
        },
        cut_off,
    );
}

#[test]
fn a_cut_beside_scans_for_presence_ends_no_process() {
    let keys = keys();
    race(
        48,
        16,
        fill_stubs,
        as_opened,
        |store| {
            store.present_masks(&keys, &[Table::Stubs]);
        },
        cut_off,
    );
}

/// A callback that runs over its own copy never makes the fault handler put
/// zeros under the pages that other threads walk.
#[test]
fn a_cut_from_a_callback_beside_scans_ends_no_process() {
    let keys = keys();
    race(
        32,
        4,
        fill_stubs,
        as_opened,
        |store| {
            store.present_masks(&keys, &[Table::Stubs]);
        },
        |store, data| {
            let found = store.get_each_with(Table::Stubs, &keys[7..8], |bytes| {
                data.set_len(0).unwrap();
                bytes.iter().map(|byte| u64::from(*byte)).sum::<u64>()
            });
            assert_eq!(found, [None]);
        },
    );
}

#[test]
fn a_cut_beside_checks_of_the_archives_ends_no_process() {
    let archives: Vec<_> = (0..256)
        .map(|index| (numbered(index), numbered(index ^ 0xA5A5_5A5A)))
        .collect();
    race(
        32,
        8,
        |store| {
            store.write(|w| w.update_archives(&archives)).unwrap();
            assert!(store.archives_registered(&archives));
        },
        as_opened,
        |store| {
            store.archives_registered(&archives);
        },
        cut_off,
    );
}

fn files() -> Vec<FileReference> {
    (0..256)
        .map(|index| FileReference {
            identity: numbered(index),
            content: numbered(index + 1),
        })
        .collect()
}

#[test]
fn a_cut_beside_checks_of_references_ends_no_process() {
    let root = tempfile::tempdir().unwrap();
    let (checkout, files) = (Checkout::new(root.path()), files());
    race(
        32,
        8,
        |store| {
            store.write(|w| w.reference(&checkout, &files)).unwrap();
            assert!(store.holds_all(&checkout, &files).unwrap());
        },
        as_opened,
        |store| {
            let _ = store.holds_all(&checkout, &files);
        },
        cut_off,
    );
}

/// The scans of the pass alone: a peer keeps the write lock, so each pass ends
/// at its first write.
#[test]
fn a_cut_beside_scans_for_reclaim_ends_no_process() {
    let root = tempfile::tempdir().unwrap();
    let (checkout, files) = (Checkout::new(root.path()), files());
    let peer = Cell::new(None);
    race(
        32,
        8,
        |store| {
            store
                .write(|w| {
                    w.reference(&checkout, &files)?;
                    files.iter().try_for_each(|file| {
                        w.put(Table::ItemTree, &content_key(&file.content, 1), &1u8)
                    })
                })
                .unwrap();
        },
        |store, path| {
            // The peer of the round before goes first.
            drop(peer.take());
            peer.set(Some(hold(path, "writer.lock")));
            assert!(store.write(|_| Ok(())).is_err());
        },
        |store| {
            assert!(store.reclaim(365 * DAY).is_err());
        },
        cut_off,
    );
}
