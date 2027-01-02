// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Processes killed in the middle of a write, a read and a wait.

use std::fs::File;
use std::io::Write as _;
use std::sync::atomic::Ordering;
use std::time::Duration;

use heed::CommitOrAbort;
use heed::types::Bytes;
use vlie_store::{Store, StoreOptions, Table, clear, inspect, publish_extent};

use super::{BATCH, KEYS, Peer, asked, put_batch, report, value_for, wait_to_be_killed};
use crate::support::peer::{hold, lock_file};
use crate::support::{SMALL_MAP, events, format_dir, page_size, payload, raw, small};

/// The key under which the killed writer counts its batches.
const BATCHES: &[u8] = b"batches";

fn batches(store: &Store) -> u64 {
    payload(store, Table::BodyCost, BATCHES)
        .map_or(0, |count| u64::from_le_bytes(count.try_into().unwrap()))
}

/// Writes batches until it is killed, each with the count of all batches, and
/// adds a byte to the file `written` when a batch is in.
#[test]
fn child_write_on() {
    let Some((dir, mut next)) = asked("crashes::child_write_on") else {
        return;
    };
    let store = Store::shared(&dir).unwrap();
    let written = dir.join("written");
    let mut written = File::options()
        .append(true)
        .create(true)
        .open(written)
        .unwrap();
    report("writing");
    loop {
        store
            .write(|w| {
                put_batch(w, next)?;
                let count = |stored: Option<&[u8]>| {
                    let count =
                        stored.map_or(0, |count| u64::from_le_bytes(count.try_into().unwrap()));
                    Ok((count + 1).to_le_bytes().to_vec())
                };
                w.update_raw(Table::BodyCost, BATCHES, count)
            })
            .unwrap();
        written.write_all(b"+").unwrap();
        report("writing");
        next = (next + BATCH) % KEYS;
    }
}

/// Killing a writer at any point, 1,000 times, leaves the store as its last
/// completed write left it, or with the write that was about to return, and no
/// value under the wrong key.
/// The writer reserves every page before publishing the commit, so a crash
/// may leave only an unused file tail.
#[test]
fn a_killed_writer_never_corrupts_the_store() {
    let runs: u32 = std::env::var("VLIE_STORE_CRASH_RUNS")
        .ok()
        .and_then(|runs| runs.parse().ok())
        .unwrap_or(1_000);
    let dir = tempfile::tempdir().unwrap();
    let written = dir.path().join("written");
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    let mut total = 0;
    let mut present = vec![false; KEYS as usize];
    for run in 0..runs {
        let first = (run * BATCH) % KEYS;
        let mut writer = Peer::spawn("crashes::child_write_on", dir.path(), first);
        // Some writers die while they open the store, and others after they
        // wrote a batch or two, however long the disk takes for one.
        for _ in 0..run % 4 {
            writer.expect("writing");
        }
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        std::thread::sleep(Duration::from_micros(2_000 + seed % 20_000));
        writer.kill();

        let completed = std::fs::metadata(&written).map_or(0, |file| file.len());
        let store = Store::shared(dir.path()).unwrap_or_else(|error| panic!("run {run}: {error}"));
        let found = batches(&store);
        assert!(
            (completed..=completed + 1).contains(&found),
            "run {run}: {found} of {completed} completed batches"
        );
        assert!(
            found >= total,
            "run {run} lost previously committed batches"
        );
        let mut batch = first;
        for _ in total..found {
            for offset in 0..BATCH {
                present[((batch + offset) % KEYS) as usize] = true;
            }
            batch = (batch + BATCH) % KEYS;
        }
        for (key, &expected) in present.iter().enumerate() {
            let key = u32::try_from(key).unwrap();
            let value = store.get::<(u32, u64)>(Table::ItemTree, &key.to_be_bytes());
            assert_eq!(
                value,
                expected.then(|| value_for(key)),
                "run {run} key {key}"
            );
        }
        assert!(!store.is_corrupt(), "run {run} failed a checksum");
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&written)
            .unwrap()
            .set_len(found)
            .unwrap();
        total = found;
    }
    assert!(total >= u64::from(runs / 2), "{total} batches");
}

/// Pause a real extent publication before commit or after commit but before
/// trimming the reservation, with the writer lock held throughout.
#[test]
fn child_pause_publication() {
    let Some((dir, committed)) = asked("crashes::child_pause_publication") else {
        return;
    };
    let path = format_dir(&dir);
    let _writer = hold(&path, "writer.lock");
    let env = raw::environment(&path, Some(SMALL_MAP));
    let file = File::options()
        .read(true)
        .write(true)
        .open(path.join("data.mdb"))
        .unwrap();
    let extent = || ((env.info().last_page_number + 1) * page_size()) as u64;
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
    let temporary = raw::versioned(0, b"temporary");
    db.put(
        &mut txn,
        &raw::versioned(0, b"published"),
        &raw::framed(b"new"),
    )
    .unwrap();
    db.put(&mut txn, &temporary, &vec![1; 12 * page_size()])
        .unwrap();
    assert!(db.delete(&mut txn, &temporary).unwrap());
    publish_extent(&file, extent(), env.info().map_size as u64, || {
        if committed == 0 {
            report("reserved");
            wait_to_be_killed();
        }
        txn.commit().unwrap();
        report("committed");
        wait_to_be_killed();
        Ok(((), extent()))
    })
    .unwrap();
}

/// The reservation protects zero-wait readers while the writer is suspended;
/// killing it at either publication boundary preserves all completed writes.
#[test]
fn publication_is_readable_and_crash_safe_on_both_sides_of_commit() {
    for committed in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let options = StoreOptions {
            writer_wait: Duration::ZERO,
            ..small()
        };
        let store = options.open(dir.path()).unwrap();
        store
            .write(|w| w.put_raw(Table::Stubs, b"prior", b"old"))
            .unwrap();
        let mut writer = Peer::spawn(
            "crashes::child_pause_publication",
            dir.path(),
            u32::from(committed),
        );
        writer.expect(if committed { "committed" } else { "reserved" });
        let data = format_dir(dir.path()).join("data.mdb");
        assert_eq!(std::fs::metadata(&data).unwrap().len(), SMALL_MAP as u64);
        let verify = |store: &Store| {
            assert_eq!(
                payload(store, Table::Stubs, b"prior"),
                Some(b"old".to_vec())
            );
            assert_eq!(
                payload(store, Table::Stubs, b"published"),
                committed.then(|| b"new".to_vec())
            );
            assert_eq!(payload(store, Table::Stubs, b"temporary"), None);
            assert!(!store.is_corrupt());
            assert!(!format_dir(dir.path()).join("corrupt").exists());
        };
        verify(&store);
        writer.kill();
        verify(&store);
        drop(store);
        let store = options.open(dir.path()).unwrap();
        verify(&store);
        store
            .write(|w| w.put_raw(Table::Stubs, b"next", b"value"))
            .unwrap();
        verify(&store);
        assert_eq!(
            payload(&store, Table::Stubs, b"next"),
            Some(b"value".to_vec())
        );
    }
}

/// Simulate a live writer using the pre-reservation format-3 protocol. LMDB
/// alone can commit an extent longer than its file, so leave that window open
/// with both peer leases held. No historical product binary is required.
#[test]
fn child_unreserved_format_three() {
    let Some((dir, _)) = asked("crashes::child_unreserved_format_three") else {
        return;
    };
    let old = dir.join("format-3");
    std::fs::create_dir_all(&old).unwrap();
    let recovery = lock_file(&old, "recovery.lock");
    recovery.lock_shared().unwrap();
    let _writer = hold(&old, "writer.lock");
    raw::edit_within(&old, Some(SMALL_MAP), |records| {
        records.put("meta", b"format", &3u32.to_le_bytes());
        records.put(
            "stubs",
            &raw::versioned(0, b"shared"),
            &raw::framed(b"legacy"),
        );
    });
    let [length, whole] = raw::commit_without_reserving(&old);
    assert!(length < whole);
    let _env = raw::environment(&old, None);
    report("short");
    wait_to_be_killed();
}

/// The reservation invariant belongs to the format boundary. Old and current
/// builds may work in the same cache even when a format-3 commit is short.
#[test]
fn an_unreserved_format_three_writer_cannot_quarantine_the_current_store() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("format-3");
    let options = StoreOptions {
        writer_wait: Duration::ZERO,
        ..small()
    };
    let mut peer = Peer::spawn("crashes::child_unreserved_format_three", dir.path(), 0);
    peer.expect("short");
    let before = std::fs::read(old.join("data.mdb")).unwrap();
    let store = options.open(dir.path()).unwrap();
    assert_ne!(format_dir(dir.path()), old);
    assert_eq!(payload(&store, Table::Stubs, b"shared"), None);
    store
        .write(|w| w.put_raw(Table::Stubs, b"shared", b"current"))
        .unwrap();
    assert_eq!(
        payload(&store, Table::Stubs, b"shared"),
        Some(b"current".to_vec())
    );
    assert!(!store.is_corrupt());
    assert!(!inspect(dir.path()).unwrap().corrupt);
    drop(store);
    clear(dir.path()).unwrap();
    assert_eq!(std::fs::read(old.join("data.mdb")).unwrap(), before);
    assert!(!old.join("corrupt").exists());
    let store = options.open(dir.path()).unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"shared"), None);
    store
        .write(|w| w.put_raw(Table::Stubs, b"shared", b"again"))
        .unwrap();
    peer.kill();
    assert_eq!(std::fs::read(old.join("data.mdb")).unwrap(), before);
    assert_eq!(
        payload(&store, Table::Stubs, b"shared"),
        Some(b"again".to_vec())
    );
    assert!(!store.is_corrupt());
    assert!(!old.join("corrupt").exists());
}

/// Commits a value larger than the map the other processes have, in a larger
/// one, then waits to be killed.
#[test]
fn child_outgrow() {
    let Some((dir, _)) = asked("crashes::child_outgrow") else {
        return;
    };
    raw::edit_within(&format_dir(&dir), Some(8 * SMALL_MAP), |records| {
        let key = raw::versioned(0, b"large");
        records.put("stubs", &key, &raw::framed(&vec![9; 2 * SMALL_MAP]));
    });
    report("written");
    wait_to_be_killed();
}

/// A peer that grows the map, commits and is killed right after it lost
/// nothing, and a process still on the smaller map adopts the larger one,
/// whether it reads or writes first.
#[test]
fn a_process_adopts_the_map_of_a_peer_killed_after_its_commit() {
    for write_first in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let store = small().open(dir.path()).unwrap();
        store
            .write(|w| w.put_raw(Table::Stubs, b"k", b"v"))
            .unwrap();
        let mut peer = Peer::spawn("crashes::child_outgrow", dir.path(), 0);
        peer.expect("written");
        peer.kill();

        if write_first {
            store
                .write(|w| w.put_raw(Table::Stubs, b"k", b"w"))
                .unwrap();
        }
        let large = payload(&store, Table::Stubs, b"large");
        assert!(large.is_some_and(|large| large == vec![9; 2 * SMALL_MAP]));
        let kept = if write_first { b"w" } else { b"v" };
        assert_eq!(payload(&store, Table::Stubs, b"k"), Some(kept.to_vec()));
        store
            .write(|w| w.put_raw(Table::Stubs, b"k", b"x"))
            .unwrap();
        assert!(!store.is_corrupt());
        drop(store);
        let store = small().open(dir.path()).unwrap();
        assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"x".to_vec()));
    }
}

/// Holds the write lock, inside one write transaction, until it is killed.
#[test]
fn child_hold() {
    let Some((dir, _)) = asked("crashes::child_hold") else {
        return;
    };
    let store = Store::shared(&dir).unwrap();
    store
        .write(|w| {
            w.put(Table::ItemTree, &KEYS.to_be_bytes(), &value_for(KEYS))?;
            report("held");
            wait_to_be_killed();
            Ok(())
        })
        .unwrap();
}

/// The system releases the lock of a process that died, so a write that
/// doesn't wait at all takes it, and nothing of the killed transaction reached
/// the store.
#[test]
fn the_lock_of_a_dead_process_is_taken_at_once() {
    let dir = tempfile::tempdir().unwrap();
    drop(small().open(dir.path()).unwrap());
    let mut holder = Peer::spawn("crashes::child_hold", dir.path(), 0);
    holder.expect("held");
    let impatient = StoreOptions {
        writer_wait: Duration::ZERO,
        ..small()
    };
    let store = impatient.open(dir.path()).unwrap();
    let write = || store.write(|w| w.put(Table::ItemTree, b"own", &value_for(5)));
    let refused = write().unwrap_err().to_string();
    let named = format!("process {} holds", holder.process.id());
    assert!(refused.contains(&named), "{refused}");

    holder.kill();
    write().unwrap();
    assert!(!store.is_read_only());
    let killed = store.get::<(u32, u64)>(Table::ItemTree, &KEYS.to_be_bytes());
    assert_eq!(killed, None);
    let recorded = std::fs::read_to_string(format_dir(dir.path()).join("writer.lock")).unwrap();
    assert_eq!(recorded, std::process::id().to_string());
}

/// Waits for the write lock until it is killed.
#[test]
fn child_wait() {
    let Some((dir, _)) = asked("crashes::child_wait") else {
        return;
    };
    let patient = StoreOptions {
        writer_wait: Duration::from_secs(120),
        ..small()
    };
    // An opening writes the version of its build, and waits for that.
    patient.open(&dir).unwrap();
}

/// A process killed while it waited for the write lock leaves its place in the
/// queue, and nobody waits behind it.
#[test]
fn a_killed_waiter_holds_up_nobody() {
    use crate::support::peer::{Queue, hold};

    let dir = tempfile::tempdir().unwrap();
    let store = small().open(dir.path()).unwrap();
    let writer = hold(&format_dir(dir.path()), "writer.lock");
    let mut waiter = Peer::spawn("crashes::child_wait", dir.path(), 0);
    let queue = Queue::of(&format_dir(dir.path()));
    queue.wait_for(1);
    assert_eq!(queue.waiters()[0].pid, waiter.process.id());
    waiter.process.kill().unwrap();
    waiter.process.wait().unwrap();
    assert_eq!(queue.waiters().len(), 1, "its place is left");
    drop(writer);
    store.write(|_| Ok(())).unwrap();
    assert_eq!(queue.waiters(), []);
}

/// Holds a read transaction until it is killed.
#[test]
fn child_read_on() {
    let Some((dir, _)) = asked("crashes::child_read_on") else {
        return;
    };
    let store = small().open(&dir).unwrap();
    store
        .write(|w| w.put(Table::ItemTree, b"k", &7u32))
        .unwrap();
    store.get_each_with(Table::ItemTree, &[b"k"], |_| {
        report("reading");
        wait_to_be_killed();
    });
}

/// Opening a store clears the reader slot of a process killed while it read,
/// which would otherwise keep LMDB from reusing the pages that reader saw.
/// LMDB starts the reader table over when the opener is the only process
/// with the store open, so a peer keeps it open meanwhile.
#[test]
fn opening_clears_the_reader_slot_of_a_killed_process() {
    let dir = tempfile::tempdir().unwrap();
    let peer = Peer::driven(dir.path());
    let mut reader = Peer::spawn("crashes::child_read_on", dir.path(), 0);
    reader.expect("reading");

    let (_watch, cleared) = events::observe("vlie_store::open", "cleared");
    drop(small().open(dir.path()).unwrap());
    assert_eq!(
        cleared.load(Ordering::Relaxed),
        u64::MAX,
        "the reader lives"
    );
    reader.kill();
    drop(small().open(dir.path()).unwrap());
    assert_eq!(cleared.load(Ordering::Relaxed), 1);
    peer.finish();
}
