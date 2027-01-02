// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Publishers of archive content, which a retirement must reach however late
//! they commit, and the markers that tell them.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_store::{PublisherLease, Store, StoreError, Table, archive_key};

use crate::support::peer::{Publisher, lock_file, sequence_record};
use crate::support::{Shared, format_dir, payload, small, store};

const LOCATION: [u8; 16] = [1; 16];

fn stub(content: &[u8; 16]) -> Vec<u8> {
    archive_key(content, "p/A.class")
}

/// Make `content` the archive at the one location the tests use.
fn replace(store: &Store, content: [u8; 16]) {
    store
        .write(|w| w.update_archives(&[(LOCATION, content)]))
        .unwrap();
}

/// Whether `content` carries a retirement marker.
fn retired(store: &Store, content: &[u8; 16]) -> bool {
    !store
        .write(|w| w.archive_publishable(None, content))
        .unwrap()
}

/// Commit without a publisher of its own, which removes the markers nobody
/// needs any more, and say how many of `contents` lost theirs.
fn pruned(store: &Store, contents: &[[u8; 16]]) -> usize {
    let markers = || {
        contents
            .iter()
            .filter(|content| retired(store, content))
            .count()
    };
    let before = markers();
    store.publish_with_leases(Vec::new(), |_| Ok(())).unwrap();
    before - markers()
}

/// Publish a stub of `content` unless it is retired, and say whether it was.
fn publish(lease: PublisherLease, content: &[u8; 16]) -> bool {
    lease
        .publish(|w| {
            let publishable = w.archive_publishable(None, content)?;
            if publishable {
                w.put_raw(Table::Stubs, &stub(content), b"stub")?;
            }
            Ok(publishable)
        })
        .unwrap()
}

/// The lowest retirement sequence this process shows to its peers.
fn shown_sequence(dir: &Path) -> u64 {
    let own = format!("p-{}-", std::process::id());
    let mut records = std::fs::read_dir(format_dir(dir).join("publishers"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| {
            let name = entry.file_name().into_string().unwrap();
            name.starts_with(&own) && name.ends_with(".seq")
        });
    let record = std::fs::read(records.next().unwrap().path()).unwrap();
    assert!(records.next().is_none(), "one record per environment");
    let sequence = u64::from_le_bytes(record[..8].try_into().unwrap());
    assert_eq!(record, sequence_record(sequence));
    sequence
}

/// A peer that opens the store sees the lowest sequence of this process's
/// publishers, whichever ends first, and that none is left.
#[test]
fn a_process_shows_the_sequence_of_its_oldest_publisher() {
    let (dir, store) = store();
    assert_eq!(shown_sequence(dir.path()), u64::MAX, "no publisher");
    let first = store.publisher_lease().unwrap();
    assert_eq!(shown_sequence(dir.path()), 0);
    replace(&store, [10; 16]);
    replace(&store, [11; 16]);
    let second = store.publisher_lease().unwrap();
    assert_eq!(shown_sequence(dir.path()), 0);
    drop(first);
    assert_eq!(shown_sequence(dir.path()), 1);
    let third = store.publisher_lease().unwrap();
    drop(third);
    assert_eq!(shown_sequence(dir.path()), 1);
    drop(second);
    assert_eq!(shown_sequence(dir.path()), u64::MAX);
}

/// A publisher that began before its content was retired finds the marker
/// when it commits at last, and the marker ends with it. A later publisher
/// doesn't prolong it.
#[test]
fn a_delayed_publisher_keeps_retired_content_rejected_until_it_ends() {
    let (_dir, store) = store();
    let (old, new) = ([10; 16], [20; 16]);
    replace(&store, old);
    assert!(publish(store.publisher_lease().unwrap(), &old));
    assert!(payload(&store, Table::Stubs, &stub(&old)).is_some());

    let delayed = store.publisher_lease().unwrap();
    replace(&store, new);
    assert!(payload(&store, Table::Stubs, &stub(&old)).is_none());
    let fresh = store.publisher_lease().unwrap();
    assert_eq!(pruned(&store, &[old]), 0);
    assert!(retired(&store, &old));

    assert!(
        !publish(delayed, &old),
        "the delayed publisher was not told"
    );
    assert!(payload(&store, Table::Stubs, &stub(&old)).is_none());
    assert!(!retired(&store, &old), "nobody is left to tell");
    assert!(publish(fresh, &new));
}

/// A retirement that rolls back happened for nobody.
#[test]
fn a_rolled_back_retirement_leaves_no_marker_and_no_sequence() {
    let (dir, store) = store();
    let (old, new) = ([10; 16], [20; 16]);
    replace(&store, old);
    assert!(publish(store.publisher_lease().unwrap(), &old));
    let before = store.publisher_lease().unwrap();
    let rolled_back: Result<(), StoreError> = store.write(|w| {
        w.update_archives(&[(LOCATION, new)])?;
        Err(StoreError::Encoding("rolled back".into()))
    });
    assert!(rolled_back.is_err());
    let after = store.publisher_lease().unwrap();
    drop(before);
    assert_eq!(
        shown_sequence(dir.path()),
        0,
        "the sequence did not advance"
    );
    assert!(!retired(&store, &old));
    assert!(publish(after, &old));
    assert!(payload(&store, Table::Stubs, &stub(&old)).is_some());
}

/// A publisher that gives up without publishing leaves its marker to the next
/// compaction of the live store.
#[test]
fn online_compaction_removes_the_marker_of_a_publisher_that_gave_up() {
    let (_dir, store) = store();
    replace(&store, [10; 16]);
    let abandoned = store.publisher_lease().unwrap();
    replace(&store, [20; 16]);
    store.compact().unwrap();
    assert!(retired(&store, &[10; 16]), "the publisher may still come");
    drop(abandoned);
    assert!(retired(&store, &[10; 16]));
    store.compact().unwrap();
    assert!(!retired(&store, &[10; 16]));
}

/// Several leases may publish in one transaction, which ends them all. What
/// fails ends them too.
#[test]
fn leases_end_with_the_transaction_that_publishes_them() {
    let (dir, store) = store();
    replace(&store, [10; 16]);
    let leases = [(); 3].map(|()| store.publisher_lease().unwrap());
    replace(&store, [20; 16]);
    assert!(retired(&store, &[10; 16]));
    store
        .publish_with_leases(leases.into(), |w| {
            assert!(!w.archive_publishable(None, &[10; 16])?);
            w.put_raw(Table::Stubs, &stub(&[20; 16]), b"stub")
        })
        .unwrap();
    assert!(!retired(&store, &[10; 16]));
    assert_eq!(Arc::strong_count(&store), 1);

    let lease = store.publisher_lease().unwrap();
    let failed: Result<(), _> = store.publish_with_leases(vec![lease], |_| {
        Err(StoreError::Encoding("no content".into()))
    });
    assert!(matches!(failed, Err(StoreError::Encoding(_))));
    assert_eq!(Arc::strong_count(&store), 1);
    assert_eq!(shown_sequence(dir.path()), u64::MAX);
}

/// A publisher that registers after the retiring transaction looked for
/// publishers and before it commits still reads the sequence from before the
/// retirement, so the marker waits for it.
#[test]
fn a_publisher_that_registers_during_a_retirement_finds_its_marker() {
    let (dir, store) = store();
    let (old, new) = ([11; 16], [22; 16]);
    replace(&store, old);
    assert!(publish(store.publisher_lease().unwrap(), &old));

    let mut raced = None;
    store
        .write(|w| {
            w.update_archives(&[(LOCATION, new)])?;
            // A publisher takes no write lock and reads what is committed.
            raced = Some(store.publisher_lease()?);
            Ok(())
        })
        .unwrap();
    let raced = raced.unwrap();
    assert_eq!(shown_sequence(dir.path()), 0);
    assert!(retired(&store, &old));
    assert_eq!(pruned(&store, &[old]), 0);
    assert!(retired(&store, &old));

    let published = raced
        .publish(|w| w.archive_publishable(Some(&LOCATION), &old))
        .unwrap();
    assert!(!published);
    assert!(payload(&store, Table::Stubs, &stub(&old)).is_none());
    assert!(!retired(&store, &old));
}

/// However often an archive changes, no more markers stay than publishers
/// that still need one.
#[test]
fn markers_stay_bounded_across_repeated_retirement_and_publication() {
    let (_dir, store) = store();
    let content = |round: u32| -> [u8; 16] {
        let mut bytes = [0u8; 16];
        bytes[..4].copy_from_slice(&round.to_be_bytes());
        bytes
    };
    let markers = |rounds: u32| {
        store
            .write(|w| {
                let mut count = 0;
                for round in 0..=rounds {
                    count += usize::from(!w.archive_publishable(None, &content(round))?);
                }
                Ok(count)
            })
            .unwrap()
    };
    replace(&store, content(0));
    for round in 1..=50 {
        let delayed = store.publisher_lease().unwrap();
        replace(&store, content(round));
        assert_eq!(markers(round), 1, "round {round}");
        assert!(!publish(delayed, &content(round - 1)));
        assert_eq!(markers(round), 0, "round {round}");
        assert!(publish(store.publisher_lease().unwrap(), &content(round)));
        assert!(payload(&store, Table::Stubs, &stub(&content(round))).is_some());
    }
}

/// A store in which the content `[10; 16]` was retired at sequence one while
/// a peer's publisher with the record `record` lived.
fn retired_beside(record: &[u8]) -> (tempfile::TempDir, Arc<Store>, Publisher) {
    let (dir, store) = store();
    replace(&store, [10; 16]);
    let peer = Publisher::live(&format_dir(dir.path()), "99991-peer", record);
    replace(&store, [20; 16]);
    assert!(retired(&store, &[10; 16]));
    (dir, store, peer)
}

/// A peer's publisher that began before a retirement keeps its marker. One
/// that began after it, or a live peer that publishes nothing, doesn't. When
/// the peer dies, its files go with the next look.
#[test]
fn a_peers_record_decides_whether_a_marker_stays() {
    for (sequence, kept) in [(0, true), (1, false), (7, false), (u64::MAX, false)] {
        let (_dir, store, mut peer) = retired_beside(&sequence_record(sequence));
        let gone = pruned(&store, &[[10; 16]]);
        assert_eq!(gone, usize::from(!kept), "sequence {sequence}");
        assert_eq!(retired(&store, &[10; 16]), kept, "sequence {sequence}");
        assert!(peer.lock.exists() && peer.record.exists(), "it lives");

        peer.die();
        assert_eq!(pruned(&store, &[[10; 16]]), usize::from(kept));
        assert!(!retired(&store, &[10; 16]));
        assert!(!peer.lock.exists() && !peer.record.exists());
    }
}

/// An older publisher of one peer holds the marker while a newer one of
/// another lives, and ends it with its own end.
#[test]
fn the_oldest_of_several_peers_decides() {
    let (dir, store, mut oldest) = retired_beside(&sequence_record(0));
    let _newer = Publisher::live(&format_dir(dir.path()), "99992-newer", &sequence_record(1));
    assert_eq!(pruned(&store, &[[10; 16]]), 0);
    oldest.die();
    assert_eq!(pruned(&store, &[[10; 16]]), 1);
}

/// A live peer whose record can't be read may have begun at any time, so every
/// marker stays until it ends.
#[test]
fn a_live_peer_without_a_valid_record_keeps_every_marker() {
    let mut torn = sequence_record(5);
    torn[15] ^= 1;
    for record in [&b""[..], &sequence_record(5)[..15], &[0; 17], &torn] {
        let (_dir, store, mut peer) = retired_beside(record);
        assert_eq!(pruned(&store, &[[10; 16]]), 0, "{record:?}");
        peer.die();
        assert_eq!(pruned(&store, &[[10; 16]]), 1, "{record:?}");
    }
    let (_dir, store, _peer) = retired_beside(&sequence_record(5));
    std::fs::remove_file(&_peer.record).unwrap();
    assert_eq!(pruned(&store, &[[10; 16]]), 0, "no record");
}

/// A directory of publishers that can't be read hides who lives, so every
/// marker stays.
#[test]
fn an_unreadable_publisher_keeps_every_marker() {
    let (dir, store, _peer) = retired_beside(&sequence_record(9));
    let publishers = format_dir(dir.path()).join("publishers");
    std::fs::create_dir(publishers.join("p-1-odd.lock")).unwrap();
    assert_eq!(pruned(&store, &[[10; 16]]), 0);
    std::fs::remove_dir(publishers.join("p-1-odd.lock")).unwrap();

    let away = format_dir(dir.path()).join("publishers-away");
    std::fs::rename(&publishers, &away).unwrap();
    assert_eq!(pruned(&store, &[[10; 16]]), 0);
    std::fs::rename(&away, &publishers).unwrap();
    assert_eq!(pruned(&store, &[[10; 16]]), 1);
}

/// Only a peer's finished lock file tells whether the peer lives. A file that
/// an opening has not finished, and anything else, is left alone and decides
/// nothing.
#[test]
fn other_files_beside_the_publishers_decide_nothing() {
    let (dir, store, mut peer) = retired_beside(&sequence_record(0));
    peer.die();
    let publishers = format_dir(dir.path()).join("publishers");
    let mut others = vec![
        publishers.join("t-99999-staging.lock"),
        publishers.join("notes.lock"),
        publishers.join("p-1-orphan.seq"),
        publishers.join("p-1-copy.lock.bak"),
    ];
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt as _;
        others.push(publishers.join(std::ffi::OsStr::from_bytes(b"p-1-\xff.lock")));
    }
    for other in &others {
        std::fs::write(other, sequence_record(0)).unwrap();
    }
    assert_eq!(pruned(&store, &[[10; 16]]), 1);
    for other in &others {
        assert!(other.exists(), "{}", other.display());
    }
}

/// A marker written before sequences existed is empty. It counts as the first
/// retirement.
#[test]
fn a_marker_without_a_sequence_counts_as_the_first_retirement() {
    let mut shared = Shared::new();
    let key = [&b"retired:"[..], &[50; 16]].concat();
    shared.edit(|records| records.put("meta", &key, b""));
    let store = shared.store();
    let mut peer = Publisher::live(
        &format_dir(shared.dir()),
        "99993-legacy",
        &sequence_record(0),
    );
    assert_eq!(pruned(store, &[[50; 16]]), 0);
    assert!(retired(store, &[50; 16]));
    peer.die();
    assert_eq!(pruned(store, &[[50; 16]]), 1);
}

/// A sequence or a marker of the wrong length can't tell whom a retirement
/// reached, so the store is set aside.
#[test]
fn malformed_retirement_metadata_fails_as_corrupt() {
    let corrupt = |result: Result<(), StoreError>, store: &Store| {
        assert!(matches!(result, Err(StoreError::Corrupt { table: "meta" })));
        assert!(store.is_corrupt());
    };
    for bad in [&b""[..], b"bad", &[0; 9]] {
        let mut shared = Shared::new();
        shared.edit(|records| records.put("meta", b"retire-seq", bad));
        let store = shared.store();
        corrupt(store.publisher_lease().map(drop), store);
        assert_eq!(
            shown_sequence(shared.dir()),
            u64::MAX,
            "the failed lease is gone"
        );
        assert_eq!(Arc::strong_count(store), 1);

        let mut shared = Shared::new();
        shared.edit(|records| records.put("meta", b"retire-seq", bad));
        let store = shared.store();
        corrupt(store.publish_with_leases(Vec::new(), |_| Ok(())), store);
    }
    for bad in [&b"123"[..], &[0; 9]] {
        let mut shared = Shared::new();
        let key = [&b"retired:"[..], &[9; 16]].concat();
        shared.edit(|records| records.put("meta", &key, bad));
        let store = shared.store();
        corrupt(store.publish_with_leases(Vec::new(), |_| Ok(())), store);
    }
}

/// The names of the lock files of all publishers in the format directory
/// `path`.
fn publisher_locks(path: &Path) -> Vec<String> {
    std::fs::read_dir(path.join("publishers"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".lock"))
        .collect()
}

/// A store names its publisher file only after it locked it, so at no moment
/// of an opening can a peer's look take it for the file of a dead process.
#[test]
fn an_opening_store_never_shows_an_unlocked_publisher_file() {
    let (dir, closed) = store();
    let path = format_dir(dir.path());
    drop(closed);
    assert_eq!(
        publisher_locks(&path),
        [""; 0],
        "a closed store leaves none"
    );

    let (running, opening) = (AtomicBool::new(true), AtomicBool::new(false));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while running.load(Ordering::Acquire) {
                for name in publisher_locks(&path) {
                    if !name.starts_with("p-") || !opening.load(Ordering::Acquire) {
                        continue;
                    }
                    let publishers = path.join("publishers");
                    let Ok(file) = std::fs::File::open(publishers.join(&name)) else {
                        continue;
                    };
                    let free = file.try_lock().is_ok();
                    // A store that closes removes the name and then unlocks.
                    assert!(
                        !free || !publishers.join(&name).exists(),
                        "{name} was there without its lock"
                    );
                }
            }
        });
        for _ in 0..40 {
            opening.store(true, Ordering::Release);
            let store = small().open(dir.path()).unwrap();
            assert_eq!(publisher_locks(&path).len(), 1);
            drop(store);
        }
        running.store(false, Ordering::Release);
    });
    assert_eq!(publisher_locks(&path), [""; 0]);
}

/// A live store's file outlives the looks of its peers, each of which opens
/// and tries it.
#[test]
fn a_live_publisher_file_survives_a_peers_look() {
    let (dir, store) = store();
    let locks = publisher_locks(&format_dir(dir.path()));
    assert_eq!(locks.len(), 1);
    let file = lock_file(&format_dir(dir.path()).join("publishers"), &locks[0]);
    assert!(file.try_lock().is_err(), "the store holds it");
    store.publish_with_leases(Vec::new(), |_| Ok(())).unwrap();
    assert_eq!(publisher_locks(&format_dir(dir.path())), locks);
}
