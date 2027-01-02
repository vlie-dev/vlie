// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Processes that use one store at once.

use std::time::{Duration, Instant};

use vlie_store::{Store, StoreError, StoreOptions, Table, archive_key};

use super::{BATCH, KEYS, Peer, asked, big_value, holds, is_sound, report, value_for, write_batch};
use crate::support::{payload, small};

/// Writes half of all keys from a first one, again and again until each batch
/// is in.
#[test]
fn child_write_half() {
    let Some((dir, mut next)) = asked("sharing::child_write_half") else {
        return;
    };
    let store = small().open(&dir).unwrap();
    let mut reported_refusal = false;
    for _ in 0..(KEYS / 2).div_ceil(BATCH) {
        // A peer that holds the lock for the whole wait refuses the write for
        // now, and nothing of the batch is committed.
        while let Err(error) = write_batch(&store, next) {
            assert!(matches!(error, StoreError::ReadOnly { .. }), "{error}");
            if !reported_refusal {
                report("read-only");
                reported_refusal = true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        next = (next + BATCH) % KEYS;
    }
}

/// Two processes writing at once both commit every write.
#[test]
fn two_writers_at_once_both_commit() {
    let dir = tempfile::tempdir().unwrap();
    let store = small().open(dir.path()).unwrap();
    // Hold a real write transaction until both peers were refused. Releasing
    // it lets the two compete for the lock without depending on the machine's
    // scheduling.
    let writers = store
        .write(|_| {
            let mut writers = [0, KEYS / 2]
                .map(|first| Peer::spawn("sharing::child_write_half", dir.path(), first));
            for writer in &mut writers {
                writer.expect("read-only");
            }
            Ok(writers)
        })
        .unwrap();
    for writer in writers {
        writer.finish();
    }

    for key in 0..KEYS {
        assert_eq!(
            store.get::<(u32, u64)>(Table::ItemTree, &key.to_be_bytes()),
            Some(value_for(key)),
            "key {key} is missing"
        );
    }
    assert!(is_sound(dir.path()), "a fresh process reads the same");
}

/// A process keeps reading and writing correct values after a peer grows the
/// map past the size this process mapped, with both still open.
#[test]
fn a_process_adopts_the_map_size_another_process_grew() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = Peer::driven(dir.path());
    a.run("write 0 1");
    let mut b = Peer::driven(dir.path());

    // B grows the map past 1 MiB, then A reads through its stale map.
    b.run("write 100 6");
    a.run("read 0 1");
    a.run("read 100 6");

    // B grows it again, and A's next transaction is a write.
    b.run("write 200 12");
    a.run("write 1 1");
    a.run("read 0 2");
    a.run("read 100 6");
    a.run("read 200 12");

    // B sees A's write, and A sees B's write after that.
    b.run("read 1 1");
    b.run("write 300 1");
    a.run("read 300 1");

    a.finish();
    b.finish();

    let store = small().open(dir.path()).unwrap();
    for key in [0, 1, 100, 105, 200, 211, 300] {
        assert!(holds(&store, key), "key {key} is missing");
    }
}

/// The key under which contending writers count their turns.
const TURNS: &[u8] = b"turns";

/// The most turns a peer takes while a writer waits. A fair lock gives it the
/// turn it is in and the few it can take between two polls of the turnstile.
const FAIR_TURNS: u64 = 8;

/// The count of turns in the payload stored under [`TURNS`].
fn turn_count(payload: &[u8]) -> u64 {
    u64::from_le_bytes(payload.try_into().unwrap())
}

/// Writes large transactions back to back for a few seconds and reports how
/// many it made and the most turns its peer took while one of them waited.
///
/// Every transaction counts its turn, so the wait is measured in the peer's
/// turns and not in time: a commit waits for the disk, which can take longer
/// than the bound on a loaded machine and then rightly refuses the write.
#[test]
fn child_contend() {
    let Some((dir, first)) = asked("sharing::child_contend") else {
        return;
    };
    let store = Store::shared(&dir).unwrap();
    let turns = || payload(&store, Table::ItemTree, TURNS).map_or(0, |count| turn_count(&count));
    let until = Instant::now() + Duration::from_secs(4);
    let (mut writes, mut passed) = (0_u32, 0);
    while writes == 0 || Instant::now() < until {
        // A read-only instance tries the lock once and doesn't queue for it.
        let queues = !store.is_read_only();
        let before = turns();
        let written = store.write(|w| {
            let mut turn = 0;
            w.update_raw(Table::ItemTree, TURNS, |stored| {
                turn = stored.map_or(0, turn_count);
                Ok((turn + 1).to_le_bytes().to_vec())
            })?;
            for index in 0..4 {
                let key = (first + index).to_be_bytes();
                w.put_raw(Table::ItemTree, &key, &big_value(index))?;
            }
            Ok(turn)
        });
        let reached = match written {
            Ok(turn) => {
                writes += 1;
                turn
            }
            Err(StoreError::ReadOnly { .. }) => {
                let reached = turns();
                std::thread::sleep(Duration::from_millis(2));
                reached
            }
            Err(error) => panic!("{error}"),
        };
        if queues {
            passed = passed.max(reached - before);
        }
    }
    report(&format!("{writes} {passed}"));
}

/// Two processes writing back to back for seconds share the lock fairly, so
/// neither takes it again and again while the other waits.
#[test]
fn two_busy_writers_never_starve_each_other() {
    let dir = tempfile::tempdir().unwrap();
    // The tables exist before the writers contend, so both can open the store
    // whatever a peer's commit takes.
    drop(Store::shared(dir.path()).unwrap());
    let writers = [0, 100].map(|first| Peer::spawn("sharing::child_contend", dir.path(), first));
    for mut writer in writers {
        let result = writer.reported();
        let passed: u64 = result.split_once(' ').unwrap().1.parse().unwrap();
        assert!(
            passed <= FAIR_TURNS,
            "a peer took {passed} turns while a writer waited ({result})"
        );
        writer.finish();
    }
}

/// A peer that registers a publisher between the scan of a retirement and its
/// commit still finds the marker, and once it ends, a peer whose publisher
/// began later doesn't keep older markers.
#[test]
fn publishers_of_other_processes_keep_the_markers_they_need() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreOptions {
        writer_wait: StoreOptions::default().writer_wait,
        ..small()
    }
    .open(dir.path())
    .unwrap();
    let location = [5; 16];
    let replace = |content: u8| {
        store
            .write(|w| w.update_archives(&[(location, [content; 16])]))
            .unwrap();
    };
    let retired = |content: u8| {
        let publishable = store.write(|w| w.archive_publishable(None, &[content; 16]));
        !publishable.unwrap()
    };
    let stub = |content: u8| store.get::<u32>(Table::Stubs, &archive_key(&[content; 16], "p/Peer"));
    // A commit without a publisher removes the markers nobody needs.
    let prune = || store.publish_with_leases(Vec::new(), |_| Ok(())).unwrap();
    replace(1);

    let mut first = Peer::driven(dir.path());
    store
        .write(|w| {
            w.update_archives(&[(location, [2; 16])])?;
            first.run("begin");
            Ok(())
        })
        .unwrap();
    prune();
    assert!(retired(1));
    first.run("publish 1 retired");
    assert_eq!(stub(1), None);
    assert!(!retired(1), "its commit removed the marker");

    first.run("begin");
    replace(3);
    prune();
    assert!(retired(2));
    let mut second = Peer::driven(dir.path());
    second.run("begin");
    first.run("end");
    prune();
    assert!(!retired(2));

    second.run("publish 3 wanted");
    assert_eq!(stub(3), Some(3));
    first.finish();
    second.finish();
}
