// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the reclaim pass shares a store with its other users: step by step,
//! with each decision made again in the write that acts on it.

use std::cell::Cell;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use vlie_store::{
    Checkout, CheckoutId, FileReference, ReclaimPhase, Store, StoreError, StoreOptions, Table,
    path_key, scan_bounded,
};

use crate::support::peer::hold;
use crate::support::{
    DAY, Shared, file, format_dir, now_ms, numbered_file, payload, retire, small,
};

fn steps_of(batch: usize) -> StoreOptions {
    StoreOptions {
        reclaim_batch: batch,
        ..small()
    }
}

fn touch_key(file: &FileReference) -> Vec<u8> {
    [&b"touch:"[..], &file.content].concat()
}

/// Call `act` once, between the first read of `records` and the write that
/// follows it.
fn between(store: &Store, limit: Duration, phase: ReclaimPhase, mut act: impl FnMut()) -> usize {
    let mut pass = store.reclaim_pass(limit);
    let mut acted = false;
    while let Some(step) = pass.prepare().unwrap() {
        if step.phase() == phase && !acted {
            act();
            acted = true;
        }
        step.commit().unwrap();
    }
    assert!(acted, "the requested scan was reached");
    pass.removed()
}

/// Each read step looks at a bounded number of keys and collects no more
/// than one write may change, however many checkouts, held entries, old
/// entries, claims, times and entries without one there are.
#[test]
fn every_step_is_bounded_however_much_the_store_holds() {
    const BATCH: usize = 4;
    for stepped in [true, false] {
        let mut shared = Shared::within(steps_of(BATCH));
        shared.store().retire_claims_with(Table::Usage, retire);

        let mut live_files = Vec::new();
        for c in 0u32..12 {
            let checkout = shared.checkout(&format!("live-{c}"));
            let chunk: Vec<_> = (0..16).map(|j| numbered_file(c * 16 + j)).collect();
            shared.put_all(&chunk);
            shared.store().reference_exactly(&checkout, &chunk).unwrap();
            live_files.extend(chunk);
        }

        let (main, linked) = (shared.checkout("main"), shared.checkout("linked"));
        let reducible = numbered_file(500);
        let claims = [main.id(), linked.id()];
        assert_ne!(claims[0], claims[1]);
        let usage_key = path_key(&reducible.identity, &reducible.content);
        let store = shared.store();
        store
            .write(|w| w.put_raw(Table::Usage, &usage_key, claims.as_flattened()))
            .unwrap();
        store.reference_exactly(&main, &[reducible]).unwrap();
        store.reference_exactly(&linked, &[reducible]).unwrap();
        store.reference_exactly(&linked, &[]).unwrap();

        let stale_files: Vec<_> = (1000..1060).map(numbered_file).collect();
        shared.put_all(&stale_files);
        let stale_owner = shared.checkout("stale-owner");
        store.reference_exactly(&stale_owner, &stale_files).unwrap();
        store.reference_exactly(&stale_owner, &[]).unwrap();

        let untimed_files: Vec<_> = (2000..2010).map(numbered_file).collect();
        shared.put_all(&untimed_files);

        for g in 0..6 {
            let gone = shared.checkout(&format!("gone-{g}"));
            let file = numbered_file(3000 + g);
            shared.put(file);
            store.reference_exactly(&gone, &[file]).unwrap();
            std::fs::remove_dir(gone.root()).unwrap();
        }

        if stepped {
            let mut seen = Vec::new();
            let mut pass = shared.store().reclaim_pass(Duration::ZERO);
            while let Some(step) = pass.prepare().unwrap() {
                seen.push(step.phase());
                step.commit().unwrap();
            }
            assert_eq!(pass.removed(), 132);
            let count = |phase| seen.iter().filter(|&&seen| seen == phase).count();
            let steps_over = |entries: usize| entries.div_ceil(BATCH);
            assert!(count(ReclaimPhase::Checkouts) >= steps_over(6), "{seen:?}");
            for table in [Table::ItemTree, Table::Symbols] {
                assert!(
                    count(ReclaimPhase::Table(table)) >= steps_over(66),
                    "{table:?}: {seen:?}"
                );
                assert!(
                    count(ReclaimPhase::Untimed(table)) >= steps_over(10),
                    "{table:?}: {seen:?}"
                );
            }
            assert!(count(ReclaimPhase::Touched) >= steps_over(66), "{seen:?}");
            assert_eq!(count(ReclaimPhase::Table(Table::Usage)), 1);
            drop(pass);
        } else {
            assert_eq!(shared.store().reclaim(Duration::ZERO).unwrap(), 132);
        }

        for entry in &live_files {
            assert_eq!(shared.holds(*entry), [true, true]);
        }
        let claimed = payload(shared.store(), Table::Usage, &usage_key);
        assert_eq!(claimed, Some(claims[0].to_vec()));
        for entry in &stale_files {
            assert_eq!(shared.holds(*entry), [false, false]);
        }
        for entry in &untimed_files {
            assert_eq!(shared.holds(*entry), [true, true]);
        }
        shared.edit(|records| {
            for entry in &untimed_files {
                assert!(records.number(&touch_key(entry)).is_some());
            }
        });
    }
}

/// A step ends at the entries it may collect when each key is one, and at the
/// keys it may look at when none is.
#[test]
fn a_step_ends_at_either_of_its_limits() {
    let scanned = |files: u32, held: bool| {
        let mut keys = 0..files;
        let mut counts = Vec::new();
        loop {
            let mut scanned = 0;
            let (found, next) = scan_bounded(
                NonZeroUsize::new(2).unwrap(),
                Vec::new(),
                || {
                    let next = keys.next().map(|key| (key, ()));
                    scanned += usize::from(next.is_some());
                    Ok::<_, StoreError>(next)
                },
                |found, key, ()| {
                    if !held {
                        found.push(*key);
                    }
                    Ok(found.len())
                },
            )
            .unwrap();
            assert!(found.len() <= 2);
            counts.push(scanned);
            if next.is_none() {
                break;
            }
        }
        counts
    };
    assert_eq!(scanned(5, false), [2, 2, 1]);
    assert_eq!(scanned(4, false), [2, 2, 0], "the last step finds the end");
    assert_eq!(scanned(33, true), [32, 1]);
    assert_eq!(scanned(31, true), [31]);
    assert_eq!(scanned(1, true), [1]);
    assert_eq!(scanned(0, true), [0]);
}

#[test]
fn a_cursor_or_candidate_error_stops_the_step() {
    let batch = NonZeroUsize::new(2).unwrap();
    let mut keys = 0..5;
    let mut seen = Vec::new();
    let error = scan_bounded(
        batch,
        (),
        || {
            let key = keys.next().unwrap();
            if key == 2 {
                Err("cursor fault")
            } else {
                Ok(Some((key, ())))
            }
        },
        |_, key, ()| {
            seen.push(*key);
            Ok(0)
        },
    );
    assert_eq!(error, Err("cursor fault"));
    assert_eq!(seen, [0, 1]);
    let mut keys = 0..5;
    let error = scan_bounded(
        batch,
        (),
        || Ok(keys.next().map(|key| (key, ()))),
        |_, key, ()| {
            if *key == 2 {
                Err("candidate fault")
            } else {
                Ok(0)
            }
        },
    );
    assert_eq!(error, Err("candidate fault"));
    assert_eq!(keys.next(), Some(3));
}

/// Entries of one old content, each held by nothing when the pass reads it.
/// `taken` has a reference whose holder record is missing, so a checkout can
/// take it up again without a new time.
fn old_entries(taken: FileReference, others: &[FileReference]) -> (Shared, Checkout) {
    let mut shared = Shared::within(steps_of(4));
    let main = shared.checkout("main");
    shared.put(taken);
    shared.put_all(others);
    shared.store().reference_exactly(&main, others).unwrap();
    shared.store().reference_exactly(&main, &[]).unwrap();
    shared
        .store()
        .write(|w| w.reference(&main, &[taken]))
        .unwrap();
    shared.age(2 * DAY);
    shared.edit(|records| {
        let holder = [&b"cref:"[..], &taken.content, &taken.identity, &main.id()];
        assert!(records.delete("meta", &holder.concat()));
    });
    (shared, main)
}

/// A checkout that takes a content up between the read and the write of a step
/// keeps its entries, whatever the time of the content says.
#[test]
fn an_entry_taken_up_after_the_scan_stays() {
    let (kept, dropped) = (file("A.java", 1), file("B.java", 2));
    for table in [Table::ItemTree, Table::Symbols] {
        let (shared, main) = old_entries(kept, &[dropped]);
        let store = Arc::clone(shared.store());
        let removed = between(shared.store(), DAY, ReclaimPhase::Table(table), move || {
            store.write(|w| w.reference(&main, &[kept])).unwrap();
        });
        // The pass took the content entry before the path entry was read.
        let early = usize::from(table == Table::Symbols);
        assert_eq!(removed, 2 + early, "{table:?}");
        assert_eq!(shared.holds(kept), [early == 0, true], "{table:?}");
        assert_eq!(shared.holds(dropped), [false, false]);
    }
}

/// A content taken up and given up again between the two starts a new wait.
#[test]
fn an_entry_given_up_again_after_the_scan_waits_anew() {
    let (kept, dropped) = (file("A.java", 1), file("B.java", 2));
    let other = file("C.java", 3);
    let (shared, main) = old_entries(other, &[kept, dropped]);
    let store = Arc::clone(shared.store());
    let removed = between(
        shared.store(),
        DAY,
        ReclaimPhase::Table(Table::ItemTree),
        move || {
            store.write(|w| w.reference(&main, &[kept])).unwrap();
            // Gives up the other file too.
            store.reference_exactly(&main, &[]).unwrap();
        },
    );
    assert_eq!(removed, 2);
    assert_eq!(shared.holds(other), [true, true]);
    assert_eq!(shared.holds(kept), [true, true]);
    assert_eq!(shared.holds(dropped), [false, false]);
}

/// An entry that a peer removed between the two isn't counted.
#[test]
fn an_entry_that_went_after_the_scan_is_not_counted() {
    let (first, second) = (file("A.java", 1), file("B.java", 2));
    let (shared, _) = old_entries(file("C.java", 3), &[first, second]);
    let store = Arc::clone(shared.store());
    let removed = between(
        shared.store(),
        DAY,
        ReclaimPhase::Table(Table::Symbols),
        move || {
            store
                .write(|w| {
                    w.retain(Table::Symbols, |key| {
                        key != path_key(&first.identity, &first.content)
                    })
                })
                .unwrap();
        },
    );
    assert_eq!(removed, 2 * 3 - 1);
    for file in [first, second] {
        assert_eq!(shared.holds(file), [false, false]);
    }
}

/// The time of a content that a checkout took up between the two stays, and
/// so does that of one given up again.
#[test]
fn a_time_in_use_after_the_scan_stays() {
    let (held, again, dropped) = (file("A.java", 1), file("B.java", 2), file("C.java", 3));
    let (mut shared, main) = old_entries(held, &[again, dropped]);
    let store = Arc::clone(shared.store());
    let begun = now_ms();
    let removed = between(shared.store(), DAY, ReclaimPhase::Touched, move || {
        store.write(|w| w.reference(&main, &[held, again])).unwrap();
        store.reference_exactly(&main, &[held]).unwrap();
    });
    assert_eq!(removed, 6);
    shared.edit(|records| {
        let held = records.number(&touch_key(&held)).unwrap();
        assert!(held < begun, "it was taken up without a new time");
        assert!(records.number(&touch_key(&again)).unwrap() >= begun);
        assert_eq!(records.number(&touch_key(&dropped)), None);
    });
}

/// A content found without a time that a checkout took up before the write
/// gets none from the pass, and one that got a time keeps it.
#[test]
fn a_content_in_use_after_the_scan_starts_no_wait() {
    let (held, given_up, orphan) = (file("A.java", 1), file("B.java", 2), file("C.java", 3));
    let (mut shared, main) = old_entries(held, &[]);
    shared.put_all(&[given_up, orphan]);
    shared.edit(|records| assert!(records.delete("meta", &touch_key(&held))));
    let store = Arc::clone(shared.store());
    let times: Arc<Mutex<u64>> = Arc::default();
    let later = Arc::clone(&times);
    let removed = between(
        shared.store(),
        Duration::ZERO,
        ReclaimPhase::Untimed(Table::ItemTree),
        move || {
            store.write(|w| w.reference(&main, &[held])).unwrap();
            // A clock tick after the start of the pass.
            let begun = now_ms();
            crate::support::wait_until("a clock tick", || now_ms() > begun);
            store.write(|w| w.reference(&main, &[given_up])).unwrap();
            store.reference_exactly(&main, &[held]).unwrap();
            *later.lock() = begun;
        },
    );
    assert_eq!(removed, 0);
    let begun = *times.lock();
    shared.edit(|records| {
        assert_eq!(records.number(&touch_key(&held)), None);
        assert!(records.number(&touch_key(&given_up)).unwrap() > begun);
        assert!(records.number(&touch_key(&orphan)).unwrap() <= begun);
    });
}

/// A value with claims that no checkout makes, in the store of `old_entries`:
/// `taken` is held by one checkout, and `linked` can take it up again.
fn claimed(taken: FileReference) -> (Shared, Checkout, Vec<u8>, [CheckoutId; 2]) {
    let (mut shared, linked) = old_entries(taken, &[]);
    let holder = shared.checkout("holder");
    shared.store().reference_exactly(&holder, &[taken]).unwrap();
    shared.age(2 * DAY);
    let claims = [holder.id(), linked.id()];
    assert_ne!(claims[0], claims[1]);
    let key = path_key(&taken.identity, &taken.content).to_vec();
    let store = shared.store();
    store.retire_claims_with(Table::Usage, retire);
    store
        .write(|w| w.put_raw(Table::Usage, &key, claims.as_flattened()))
        .unwrap();
    (shared, linked, key, claims)
}

/// A claim made again between the two stays in the value, and so does one
/// whose checkout gave the content up again. A value that a peer replaced is
/// reduced as it is now, and one that is gone stays gone.
#[test]
fn claims_are_checked_again_by_the_write_that_retires_them() {
    let taken = file("A.java", 1);
    type Act = fn(&Store, &Checkout, FileReference, &[u8], [CheckoutId; 2]);
    let cases: [(Act, &[usize]); 5] = [
        (|_, _, _, _, _| {}, &[0]),
        (
            |store, linked, taken, _, _| {
                store.write(|w| w.reference(linked, &[taken])).unwrap();
            },
            &[0, 1],
        ),
        (
            |store, linked, taken, _, _| {
                store.write(|w| w.reference(linked, &[taken])).unwrap();
                store.reference_exactly(linked, &[]).unwrap();
            },
            &[0, 1],
        ),
        (
            |store, _, _, key, claims| {
                let twice = [claims[0], claims[0], claims[1]];
                store
                    .write(|w| w.put_raw(Table::Usage, key, twice.as_flattened()))
                    .unwrap();
            },
            &[0, 0],
        ),
        (
            |store, _, _, _, _| {
                store.write(|w| w.retain(Table::Usage, |_| false)).unwrap();
            },
            &[],
        ),
    ];
    for (case, (act, left)) in cases.into_iter().enumerate() {
        let (shared, linked, key, claims) = claimed(taken);
        let (store, name) = (Arc::clone(shared.store()), key.clone());
        let removed = between(
            shared.store(),
            DAY,
            ReclaimPhase::Table(Table::Usage),
            move || {
                act(&store, &linked, taken, &name, claims);
            },
        );
        assert_eq!(removed, 0, "case {case}");
        let left: Vec<u8> = left.iter().flat_map(|claim| claims[*claim]).collect();
        assert_eq!(
            payload(shared.store(), Table::Usage, &key),
            (!left.is_empty()).then_some(left),
            "case {case}"
        );
    }
}

/// A worktree that is there again when its release is decided keeps what it
/// recorded, and one that is still gone loses it.
#[test]
fn a_checkout_that_came_back_after_the_scan_keeps_its_references() {
    let shared = Shared::new();
    let linked = shared.checkout("linked");
    let held = file("A.java", 1);
    shared.put(held);
    let store = shared.store();
    store.reference_exactly(&linked, &[held]).unwrap();
    std::fs::remove_dir(linked.root()).unwrap();
    let root = linked.root().to_path_buf();
    let removed = between(store, Duration::ZERO, ReclaimPhase::Checkouts, move || {
        std::fs::create_dir(&root).unwrap();
    });
    assert_eq!(removed, 0);
    assert!(store.holds_all(&linked, &[held]).unwrap());

    std::fs::remove_dir(linked.root()).unwrap();
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 2);
    assert!(!store.holds_all(&linked, &[held]).unwrap());
}

/// A deleted checkout with many files gives them up in bounded writes. When
/// its directory is back between two of them, it keeps its record and the
/// references it has left, and its record goes with the last of them.
#[test]
fn a_gone_checkout_gives_up_many_references_in_bounded_writes() {
    let mut shared = Shared::within(steps_of(4));
    let linked = shared.checkout("linked");
    let files: Vec<_> = (0..10).map(numbered_file).collect();
    shared.put_all(&files);
    shared.store().reference_exactly(&linked, &files).unwrap();
    std::fs::remove_dir(linked.root()).unwrap();

    let release = |store: &Store, act: Option<&std::path::Path>| {
        let mut writes = 0;
        let mut pass = store.reclaim_pass(DAY);
        while let Some(step) = pass.prepare().unwrap() {
            let is_release = step.phase() == ReclaimPhase::CheckoutRelease;
            step.commit().unwrap();
            if is_release {
                writes += 1;
                if let Some(root) = act.filter(|_| writes == 1) {
                    std::fs::create_dir(root).unwrap();
                }
            }
        }
        writes
    };
    let writes = release(shared.store(), Some(linked.root()));
    assert_eq!(writes, 2, "the second found it back");
    shared.edit(|records| {
        assert_eq!(records.entries("meta", b"ref:").len(), 6);
        assert_eq!(records.entries("meta", b"cref:").len(), 6);
        assert_eq!(records.entries("meta", b"checkout:").len(), 1);
    });

    std::fs::remove_dir(linked.root()).unwrap();
    assert_eq!(release(shared.store(), None), 2);
    shared.edit(|records| {
        for prefix in [&b"ref:"[..], b"cref:", b"checkout:"] {
            assert_eq!(records.entries("meta", prefix), []);
        }
    });
    assert_eq!(shared.store().reclaim(Duration::ZERO).unwrap(), 20);
}

thread_local! {
    /// How many more calls of [`failing`] on this thread succeed.
    static CALLS_LEFT: Cell<usize> = const { Cell::new(usize::MAX) };
}

fn failing(stored: &[u8], holders: &FxHashSet<CheckoutId>) -> Result<Option<Vec<u8>>, StoreError> {
    let Some(left) = CALLS_LEFT.get().checked_sub(1) else {
        return Err(StoreError::Encoding(
            "the values changed their format".into(),
        ));
    };
    CALLS_LEFT.set(left);
    retire(stored, holders)
}

/// A write that fails after it removed some entries removes none. The steps
/// before it stand, the pass doesn't count as complete, and the next one
/// finishes what is left.
#[test]
fn a_failed_step_leaves_the_store_consistent_and_the_next_pass_finishes() {
    let mut shared = Shared::within(steps_of(5));
    let main = shared.checkout("main");
    let files: Vec<_> = (0..15).map(numbered_file).collect();
    let mut claim = main.id();
    claim[15] = claim[15].wrapping_add(1);
    let store = shared.store();
    store.retire_claims_with(Table::Usage, failing);
    store
        .write(|w| {
            files.iter().try_for_each(|file| {
                w.put_raw(
                    Table::Usage,
                    &path_key(&file.identity, &file.content),
                    &claim,
                )
            })
        })
        .unwrap();
    store.reference_exactly(&main, &files).unwrap();
    let left = |store: &Store| {
        let keys: Vec<_> = files
            .iter()
            .map(|file| path_key(&file.identity, &file.content))
            .collect();
        let found = store.get_each_with(Table::Usage, &keys, <[u8]>::to_vec);
        found.iter().flatten().count()
    };

    // Each step asks for its five values when it reads and when it writes.
    // The third write fails at its fourth entry.
    CALLS_LEFT.set(10 + 10 + 5 + 3);
    let failed = store.reclaim(Duration::ZERO);
    assert!(matches!(failed, Err(StoreError::Encoding(_))), "{failed:?}");
    assert_eq!(CALLS_LEFT.get(), 0);
    assert!(!store.is_corrupt());
    assert_eq!(left(store), 5, "the third step removed nothing");
    shared.edit(|records| assert_eq!(records.get("meta", b"reclaimed"), None));

    CALLS_LEFT.set(usize::MAX);
    let store = shared.store();
    store.retire_claims_with(Table::Usage, failing);
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 5);
    assert_eq!(left(store), 0);
    shared.edit(|records| assert!(records.number(b"reclaimed").is_some()));
}

/// A peer that holds the write lock fails the step that needs it, and leaves
/// everything for the next pass.
#[test]
fn a_pass_beside_a_busy_peer_fails_and_removes_nothing() {
    let shared = Shared::new();
    let main = shared.checkout("main");
    let old = file("A.java", 1);
    shared.put(old);
    shared.store().reference_exactly(&main, &[old]).unwrap();
    shared.store().reference_exactly(&main, &[]).unwrap();
    let peer = hold(&format_dir(shared.dir()), "writer.lock");
    let refused = shared.store().reclaim(Duration::ZERO);
    assert!(matches!(refused, Err(StoreError::ReadOnly { .. })));
    assert_eq!(shared.holds(old), [true, true]);
    drop(peer);
    assert_eq!(shared.store().reclaim(Duration::ZERO).unwrap(), 2);
}
