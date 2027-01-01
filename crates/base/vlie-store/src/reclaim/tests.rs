// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the reclaim pass, alone and beside other writers.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::{Checkout, FileReference, content_key, path_identity, path_key};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

struct Fixture {
    _cache: tempfile::TempDir,
    roots: tempfile::TempDir,
    store: Arc<Store>,
}

impl Fixture {
    fn new() -> Self {
        let cache = tempfile::tempdir().unwrap();
        let store = Store::shared(cache.path()).unwrap();
        Self {
            _cache: cache,
            roots: tempfile::tempdir().unwrap(),
            store,
        }
    }

    fn checkout(&self, name: &str) -> Checkout {
        let root = self.roots.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        Checkout::new(&root)
    }

    /// Store an entry of `file` in a content table and a path table.
    fn put(&self, file: FileReference) {
        self.store
            .write(|w| {
                w.put(Table::ItemTree, &content_key(&file.content, 1), &1u8)?;
                w.put(
                    Table::Symbols,
                    &path_key(&file.identity, &file.content),
                    &1u8,
                )
            })
            .unwrap();
    }

    /// Whether the content entry and the path entry of `file` are stored.
    fn holds(&self, file: FileReference) -> [bool; 2] {
        [
            self.store
                .get::<u8>(Table::ItemTree, &content_key(&file.content, 1))
                .is_some(),
            self.store
                .get::<u8>(Table::Symbols, &path_key(&file.identity, &file.content))
                .is_some(),
        ]
    }

    /// Set the time under the meta key `key`.
    fn set_time(&self, key: &[u8], at: u64) {
        self.store
            .write(|w| Ok(self.store.meta().put(w.txn, key, &at.to_le_bytes())?))
            .unwrap();
    }

    /// Move every recorded touch and checkout time `age` into the past.
    fn age(&self, age: Duration) {
        self.store
            .write(|w| {
                for prefix in [META_TOUCH, META_CHECKOUT] {
                    let entries: Vec<(Vec<u8>, Vec<u8>)> = self
                        .store
                        .meta()
                        .prefix_iter(w.txn, prefix)?
                        .map(|entry| entry.map(|(k, v)| (k.to_vec(), v.to_vec())))
                        .collect::<Result<_, _>>()?;
                    for (key, mut value) in entries {
                        let at = time(&value).unwrap() - millis(age);
                        value[..8].copy_from_slice(&at.to_le_bytes());
                        self.store.meta().put(w.txn, &key, &value)?;
                    }
                }
                Ok(())
            })
            .unwrap();
    }
}

fn file(path: &str, content: u8) -> FileReference {
    FileReference {
        identity: path_identity(None, path),
        content: [content; 16],
    }
}

/// REQ-6223: an entry goes only when no checkout references it and its
/// content was given up longer ago than the limit.
#[test]
fn reclaim_removes_only_old_entries_no_checkout_references() {
    let fixture = Fixture::new();
    let (main, linked) = (fixture.checkout("main"), fixture.checkout("linked"));
    let (old, new, other) = (file("A.java", 1), file("A.java", 2), file("B.java", 3));
    for entry in [old, new, other] {
        fixture.put(entry);
    }
    let store = &fixture.store;
    store.reference_exactly(&main, &[old, other]).unwrap();
    store.reference_exactly(&linked, &[old, other]).unwrap();

    // One worktree edits the file: the other still holds the old text.
    store.reference_exactly(&main, &[new, other]).unwrap();
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 0);
    assert_eq!(fixture.holds(old), [true, true]);

    // Both have edited it, but only just.
    store.reference_exactly(&linked, &[new, other]).unwrap();
    assert_eq!(store.reclaim(DAY).unwrap(), 0);
    assert_eq!(fixture.holds(old), [true, true]);

    fixture.age(2 * DAY);
    assert_eq!(store.reclaim(3 * DAY).unwrap(), 0);
    assert_eq!(store.reclaim(DAY).unwrap(), 2);
    assert_eq!(fixture.holds(old), [false, false]);
    assert_eq!(fixture.holds(new), [true, true]);
    assert_eq!(fixture.holds(other), [true, true]);
}

/// A renamed file keeps its content entry, which the new path shares, and
/// loses the entry of the old path.
#[test]
fn a_rename_gives_up_only_the_path_entry() {
    let fixture = Fixture::new();
    let main = fixture.checkout("main");
    let (before, after) = (file("A.java", 1), file("B.java", 1));
    fixture.put(before);
    fixture.put(after);
    fixture.store.reference_exactly(&main, &[before]).unwrap();
    fixture.store.reference_exactly(&main, &[after]).unwrap();
    assert_eq!(fixture.store.reclaim(Duration::ZERO).unwrap(), 1);
    assert_eq!(fixture.holds(before), [true, false]);
    assert_eq!(fixture.holds(after), [true, true]);
}

/// A deleted worktree gives up its references as of its last use, and
/// never those another worktree shares.
#[test]
fn a_deleted_checkout_gives_up_its_references() {
    let fixture = Fixture::new();
    let (main, linked) = (fixture.checkout("main"), fixture.checkout("linked"));
    let (shared, own) = (file("A.java", 1), file("B.java", 2));
    fixture.put(shared);
    fixture.put(own);
    fixture.store.reference_exactly(&main, &[shared]).unwrap();
    fixture
        .store
        .reference_exactly(&linked, &[shared, own])
        .unwrap();
    fixture.age(2 * DAY);
    assert_eq!(fixture.store.reclaim(DAY).unwrap(), 0, "both still exist");

    std::fs::remove_dir(linked.root()).unwrap();
    assert_eq!(fixture.store.reclaim(3 * DAY).unwrap(), 0);
    assert_eq!(fixture.store.reclaim(DAY).unwrap(), 2);
    assert_eq!(fixture.holds(own), [false, false]);
    assert_eq!(fixture.holds(shared), [true, true]);
}

/// An entry a killed run wrote without a reference counts from the first
/// pass that finds it, so no pass removes an entry of unknown age.
#[test]
fn an_entry_without_a_time_survives_the_pass_that_finds_it() {
    let fixture = Fixture::new();
    let orphan = file("A.java", 1);
    fixture.put(orphan);
    assert_eq!(fixture.store.reclaim(Duration::ZERO).unwrap(), 0);
    assert_eq!(fixture.holds(orphan), [true, true]);
    assert_eq!(fixture.store.reclaim(Duration::ZERO).unwrap(), 2);
}

/// A checkout that takes a content up between the read step and the write step
/// keeps its entries, with no grace period and in the scan's own millisecond.
#[test]
fn an_entry_taken_up_after_the_scan_stays() {
    let fixture = Fixture::new();
    let main = fixture.checkout("main");
    let (kept, dropped) = (file("A.java", 1), file("B.java", 2));
    for entry in [kept, dropped] {
        fixture.put(entry);
    }
    let store = &fixture.store;
    store.reference_exactly(&main, &[kept, dropped]).unwrap();
    store.reference_exactly(&main, &[]).unwrap();
    // The touch of the take-up is no later than the start of the pass.
    let limit = Limit {
        started: now() + 60_000,
        age: 0,
    };
    // Scan first with the shipped step helper, take `kept` up before the write
    // step runs, then apply through the shipped `apply_table_step` and finish
    // the rest of the pass through shipped `reclaim_core`.
    let step = store
        .read(|txn| store.scan_table_step(txn, Table::ItemTree, None, limit, 4))
        .unwrap();
    assert_eq!(step.unreferenced.len(), 2);
    store.reference_exactly(&main, &[kept]).unwrap();
    let removed_first = store
        .apply_table_step(Table::ItemTree, &step.unreferenced, &step.reduced, limit)
        .unwrap();
    assert_eq!(removed_first, 1);
    let removed_rest = store.reclaim_core(limit, 4).unwrap();
    assert_eq!(removed_first + removed_rest, 2);
    assert_eq!(fixture.holds(kept), [true, true]);
    assert_eq!(fixture.holds(dropped), [false, false]);
    let touched = |file: FileReference| store.write(|w| w.touched(&file.content)).unwrap();
    assert!(touched(kept).is_some());
    assert_eq!(touched(dropped), None);
}

/// Ownership take-up specifically between `scan_stale_touch_step` and
/// `apply_stale_touch_step` keeps the taken-up content's `touch:` record.
#[test]
fn stale_touch_taken_up_between_read_and_write_stays() {
    let fixture = Fixture::new();
    let main = fixture.checkout("main");
    let (kept, dropped) = (file("TouchKeep.java", 31), file("TouchDrop.java", 32));
    let store = &fixture.store;
    // Record references without table entries so only `touch:` records remain stale.
    store.reference_exactly(&main, &[kept, dropped]).unwrap();
    store.reference_exactly(&main, &[]).unwrap();

    let limit = Limit {
        started: now() + 60_000,
        age: 0,
    };
    let step = store
        .read(|txn| store.scan_stale_touch_step(txn, None, limit, 4))
        .unwrap();
    assert_eq!(step.stale.len(), 2);
    store.reference_exactly(&main, &[kept]).unwrap();
    store.apply_stale_touch_step(&step.stale, limit).unwrap();

    let touched = |entry: FileReference| store.write(|w| w.touched(&entry.content)).unwrap();
    assert!(
        touched(kept).is_some(),
        "touch record taken up before stale-touch write must stay"
    );
    assert_eq!(touched(dropped), None);
}

/// A worktree that is there again when its release is decided keeps what it
/// recorded, and one that is still gone loses it.
#[test]
fn a_checkout_that_came_back_keeps_its_references() {
    let fixture = Fixture::new();
    let linked = fixture.checkout("linked");
    let held = file("A.java", 1);
    fixture.put(held);
    let store = &fixture.store;
    store.reference_exactly(&linked, &[held]).unwrap();
    std::fs::remove_dir(linked.root()).unwrap();
    let step = store
        .read(|txn| store.scan_gone_checkouts_step(txn, None, RECLAIM_BATCH))
        .unwrap();
    assert_eq!(step.gone, [linked.id()]);

    std::fs::create_dir(linked.root()).unwrap();
    store.release_if_gone(&linked.id(), RECLAIM_BATCH).unwrap();
    assert!(store.holds_all(&linked, &[held]).unwrap());

    std::fs::remove_dir(linked.root()).unwrap();
    store.release_if_gone(&linked.id(), RECLAIM_BATCH).unwrap();
    assert!(!store.holds_all(&linked, &[held]).unwrap());
    store.release_if_gone(&linked.id(), RECLAIM_BATCH).unwrap();
}

/// Of callers that find a scheduled pass due at once, one runs it, and the
/// next day another does.
#[test]
fn one_of_many_callers_runs_the_scheduled_pass() {
    let fixture = Fixture::new();
    let store = &fixture.store;
    let ran = AtomicUsize::new(0);
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                store
                    .run_if_due(|| {
                        ran.fetch_add(1, Ordering::Relaxed);
                        store.reclaim(DAY)
                    })
                    .unwrap();
            });
        }
    });
    assert_eq!(ran.load(Ordering::Relaxed), 1);
    assert_eq!(store.run_if_due(|| Ok(())).unwrap(), None);

    fixture.set_time(META_RECLAIMED, now() - millis(DAY));
    assert_eq!(store.run_if_due(|| Ok(())).unwrap(), Some(()));
}

/// A pass that fails is run by the next caller, and one whose process died
/// holds the others off for the lease alone.
#[test]
fn a_scheduled_pass_recovers_after_a_failure() {
    let fixture = Fixture::new();
    let store = &fixture.store;
    let failed = store.run_if_due(|| Err::<(), _>(StoreError::Encoding("failed".into())));
    assert!(matches!(failed, Err(StoreError::Encoding(_))));

    // A pass that starts and never ends stands for a killed process.
    let within = store
        .run_if_due(|| store.run_if_due(|| Ok(())))
        .unwrap()
        .expect("the failed pass released its claim");
    assert_eq!(within, None, "one runs");
    assert_eq!(store.run_if_due(|| Ok(())).unwrap(), None);
    fixture.set_time(META_RECLAIMING, now() - millis(RECLAIM_LEASE));
    assert_eq!(store.run_if_due(|| Ok(())).unwrap(), Some(()));

    // A clock set back must not put the pass off until it catches up.
    fixture.set_time(META_RECLAIMING, now() + millis(DAY));
    assert_eq!(store.run_if_due(|| Ok(())).unwrap(), Some(()));
}

/// The value the claim tests store: one byte per part, and the first byte of
/// the id of the checkout that claims it.
fn retire(stored: &[u8], holders: &FxHashSet<CheckoutId>) -> Result<Option<Vec<u8>>, StoreError> {
    let left: Vec<u8> = stored
        .iter()
        .copied()
        .filter(|claim| holders.iter().any(|holder| holder[0] == *claim))
        .collect();
    Ok((!left.is_empty()).then_some(left))
}

/// REQ-6223: a value that stays because one checkout holds its file loses
/// the parts of the checkouts that gave the content up, once that is longer
/// ago than the limit.
#[test]
fn reclaim_retires_the_claims_of_checkouts_that_gave_a_content_up() {
    let fixture = Fixture::new();
    let (main, linked) = (fixture.checkout("main"), fixture.checkout("linked"));
    let (old, new) = (file("A.java", 1), file("A.java", 2));
    let claims = [main.id()[0], linked.id()[0]];
    assert_ne!(claims[0], claims[1], "two ids of one first byte");
    let store = &fixture.store;
    store.retire_claims_with(Table::Usage, retire);
    let key = path_key(&old.identity, &old.content);
    store
        .write(|w| w.put_raw(Table::Usage, &key, &claims))
        .unwrap();
    let stored = || store.get_with(Table::Usage, &key, <[u8]>::to_vec);
    store.reference_exactly(&main, &[old]).unwrap();
    store.reference_exactly(&linked, &[old]).unwrap();
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 0);
    assert_eq!(stored(), Some(claims.to_vec()));

    store.reference_exactly(&linked, &[new]).unwrap();
    store.reclaim(DAY).unwrap();
    assert_eq!(stored(), Some(claims.to_vec()), "only just given up");
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 0);
    assert_eq!(stored(), Some(claims[..1].to_vec()));

    // Another version's value is in a format this build can't read.
    store.use_table_version(Table::Usage, 7).unwrap();
    store.reference_exactly(&linked, &[old]).unwrap();
    store.reference_exactly(&main, &[]).unwrap();
    store.reclaim(Duration::ZERO).unwrap();
    store.use_table_version(Table::Usage, 0).unwrap();
    assert_eq!(stored(), Some(claims[..1].to_vec()));
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 1);
    assert_eq!(stored(), None);
}

fn numbered_file(index: u32) -> FileReference {
    let mut content = [0u8; 16];
    content[..4].copy_from_slice(&index.to_be_bytes());
    FileReference {
        identity: path_identity(None, &format!("src/F{index}.java")),
        content,
    }
}

/// Reclaim walks gone checkouts, file-keyed tables, reducible claims, sparse
/// ranges, stale `touch:` records, and untimed entries in bounded cursor steps:
/// every shipped read step's scanned keys and candidates and every shipped
/// write step's batch stay bounded by `step_size` even as live references and
/// checkouts grow.
#[test]
fn reclaim_bounds_step_batch_and_transaction_size_across_many_candidates() {
    let populate = || {
        let fixture = Fixture::new();
        let store = &fixture.store;
        store.retire_claims_with(Table::Usage, retire);

        let mut live_files = Vec::new();
        for c in 0u32..12 {
            let co = fixture.checkout(&format!("live-{c}"));
            let chunk: Vec<_> = (0u32..16).map(|j| numbered_file(c * 16 + j)).collect();
            for entry in &chunk {
                fixture.put(*entry);
            }
            store.reference_exactly(&co, &chunk).unwrap();
            live_files.extend(chunk);
        }

        let main = fixture.checkout("main");
        let linked = fixture.checkout("linked");
        let reducible = numbered_file(500);
        let claims = [main.id()[0], linked.id()[0]];
        assert_ne!(claims[0], claims[1]);
        let usage_key = path_key(&reducible.identity, &reducible.content);
        store
            .write(|w| w.put_raw(Table::Usage, &usage_key, &claims))
            .unwrap();
        store.reference_exactly(&main, &[reducible]).unwrap();
        store.reference_exactly(&linked, &[reducible]).unwrap();
        store.reference_exactly(&linked, &[]).unwrap();

        let stale_files: Vec<_> = (1000u32..1060).map(numbered_file).collect();
        for entry in &stale_files {
            fixture.put(*entry);
        }
        let stale_owner = fixture.checkout("stale-owner");
        store.reference_exactly(&stale_owner, &stale_files).unwrap();
        store.reference_exactly(&stale_owner, &[]).unwrap();

        let untimed_files: Vec<_> = (2000u32..2010).map(numbered_file).collect();
        for entry in &untimed_files {
            fixture.put(*entry);
        }

        for g in 0u32..6 {
            let gone = fixture.checkout(&format!("gone-{g}"));
            let f = numbered_file(3000 + g);
            fixture.put(f);
            store.reference_exactly(&gone, &[f]).unwrap();
            std::fs::remove_dir(gone.root()).unwrap();
        }
        (
            fixture,
            live_files,
            stale_files,
            untimed_files,
            usage_key,
            claims,
        )
    };

    // 1. Measure actual step bounds directly on the shipped scan/apply steps.
    let (fixture, live_files, stale_files, untimed_files, usage_key, claims) = populate();
    let store = &fixture.store;
    let step_size = 4;
    let max_scan_bound = step_size * SCAN_LIMIT_MULTIPLIER;
    let limit = Limit::new(Duration::ZERO);
    let mut max_scanned = 0usize;
    let mut max_candidates = 0usize;
    let mut write_steps = 0usize;

    let mut checkout_cursor: Option<Vec<u8>> = None;
    let mut gone_steps = 0usize;
    loop {
        let step = store
            .read(|txn| store.scan_gone_checkouts_step(txn, checkout_cursor.as_deref(), step_size))
            .unwrap();
        gone_steps += 1;
        assert!(step.scanned <= max_scan_bound);
        assert!(step.gone.len() <= step_size);
        max_scanned = max_scanned.max(step.scanned);
        max_candidates = max_candidates.max(step.gone.len());
        for checkout in &step.gone {
            store.release_if_gone(checkout, step_size).unwrap();
            write_steps += 1;
        }
        if step.exhausted {
            break;
        }
        checkout_cursor = step.next_cursor;
        if checkout_cursor.is_none() {
            break;
        }
    }
    assert!(
        gone_steps >= 2,
        "6 gone checkouts with step_size 4 require >= 2 steps"
    );

    let mut removed = 0usize;
    let mut saw_untimed = false;
    for table in Table::ALL {
        if table.keying() == Keying::Other {
            continue;
        }
        let mut cursor: Option<Vec<u8>> = None;
        loop {
            let step = store
                .read(|txn| store.scan_table_step(txn, table, cursor.as_deref(), limit, step_size))
                .unwrap();
            let batch_len = step.unreferenced.len() + step.reduced.len();
            assert!(step.scanned <= max_scan_bound);
            assert!(batch_len <= step_size);
            max_scanned = max_scanned.max(step.scanned);
            max_candidates = max_candidates.max(batch_len);
            saw_untimed |= step.saw_untimed;
            if batch_len > 0 {
                write_steps += 1;
                let deleted = store
                    .apply_table_step(table, &step.unreferenced, &step.reduced, limit)
                    .unwrap();
                assert!(deleted <= step_size);
                removed += deleted;
            }
            if step.exhausted {
                break;
            }
            cursor = step.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
    }
    assert!(saw_untimed);

    let mut touch_cursor: Option<Vec<u8>> = None;
    let mut touch_steps = 0usize;
    loop {
        let step = store
            .read(|txn| store.scan_stale_touch_step(txn, touch_cursor.as_deref(), limit, step_size))
            .unwrap();
        assert!(step.scanned <= max_scan_bound);
        assert!(step.stale.len() <= step_size);
        max_scanned = max_scanned.max(step.scanned);
        max_candidates = max_candidates.max(step.stale.len());
        if !step.stale.is_empty() {
            touch_steps += 1;
            write_steps += 1;
            store.apply_stale_touch_step(&step.stale, limit).unwrap();
        }
        if step.exhausted {
            break;
        }
        touch_cursor = step.next_cursor;
        if touch_cursor.is_none() {
            break;
        }
    }
    assert!(touch_steps > 10);

    let mut untimed_steps = 0usize;
    for table in Table::ALL {
        if table.keying() == Keying::Other {
            continue;
        }
        let mut cursor: Option<Vec<u8>> = None;
        loop {
            let step = store
                .read(|txn| store.scan_untimed_step(txn, table, cursor.as_deref(), step_size))
                .unwrap();
            assert!(step.scanned <= max_scan_bound);
            assert!(step.untimed.len() <= step_size);
            max_scanned = max_scanned.max(step.scanned);
            max_candidates = max_candidates.max(step.untimed.len());
            if !step.untimed.is_empty() {
                untimed_steps += 1;
                write_steps += 1;
                store.apply_untimed_step(&step.untimed, limit).unwrap();
            }
            if step.exhausted {
                break;
            }
            cursor = step.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
    }
    assert!(untimed_steps >= 3);
    assert_eq!(removed, 132);
    assert!(write_steps > 20);
    assert_eq!(max_candidates, step_size);
    assert!(max_scanned <= max_scan_bound);

    for entry in &live_files {
        assert_eq!(fixture.holds(*entry), [true, true]);
    }
    assert_eq!(
        store.get_with(Table::Usage, &usage_key, <[u8]>::to_vec),
        Some(claims[..1].to_vec())
    );
    for entry in &stale_files {
        assert_eq!(fixture.holds(*entry), [false, false]);
    }
    for entry in &untimed_files {
        assert_eq!(fixture.holds(*entry), [true, true]);
        assert!(
            store
                .write(|w| w.touched(&entry.content))
                .unwrap()
                .is_some()
        );
    }

    // 2. Also verify shipped `reclaim_core` end-to-end produces the exact same
    //    result at small step size.
    let (fixture2, live2, stale2, untimed2, usage_key2, claims2) = populate();
    assert_eq!(
        fixture2
            .store
            .reclaim_core(Limit::new(Duration::ZERO), step_size)
            .unwrap(),
        132
    );
    for entry in &live2 {
        assert_eq!(fixture2.holds(*entry), [true, true]);
    }
    assert_eq!(
        fixture2
            .store
            .get_with(Table::Usage, &usage_key2, <[u8]>::to_vec),
        Some(claims2[..1].to_vec())
    );
    for entry in &stale2 {
        assert_eq!(fixture2.holds(*entry), [false, false]);
    }
    for entry in &untimed2 {
        assert_eq!(fixture2.holds(*entry), [true, true]);
        assert!(
            fixture2
                .store
                .write(|w| w.touched(&entry.content))
                .unwrap()
                .is_some()
        );
    }
}

/// A real failure inside a shipped `apply_table_step_in_txn` write transaction
/// after deleting keys rolls back that batch atomically, preserves earlier
/// committed batches, leaves `META_RECLAIMED` unset, and lets the next
/// `Store::reclaim` pass finish all remaining entries cleanly.
#[test]
fn failed_reclaim_step_leaves_store_consistent_and_next_pass_finishes() {
    let fixture = Fixture::new();
    let main = fixture.checkout("main");
    let stale_files: Vec<_> = (0u32..30).map(numbered_file).collect();
    for entry in &stale_files {
        fixture.put(*entry);
    }
    fixture
        .store
        .reference_exactly(&main, &stale_files)
        .unwrap();
    fixture.store.reference_exactly(&main, &[]).unwrap();

    let store = &fixture.store;
    let limit = Limit::new(Duration::ZERO);
    let mut cursor: Option<Vec<u8>> = None;

    // Steps 1 and 2 commit 5 + 5 = 10 deletes through shipped `apply_table_step`.
    for _ in 0..2 {
        let step = store
            .read(|txn| store.scan_table_step(txn, Table::ItemTree, cursor.as_deref(), limit, 5))
            .unwrap();
        assert_eq!(step.unreferenced.len(), 5);
        assert_eq!(
            store
                .apply_table_step(Table::ItemTree, &step.unreferenced, &step.reduced, limit)
                .unwrap(),
            5
        );
        cursor = step.next_cursor;
    }

    // Step 3 executes the shipped `apply_table_step_in_txn` inside `store.write`
    // (mutating 5 keys in LMDB) and then returns an error so LMDB aborts the
    // transaction and rolls back all 5 deletes atomically.
    let step3 = store
        .read(|txn| store.scan_table_step(txn, Table::ItemTree, cursor.as_deref(), limit, 5))
        .unwrap();
    assert_eq!(step3.unreferenced.len(), 5);
    let failed: Result<(), StoreError> = store.write(|writer| {
        let deleted = store.apply_table_step_in_txn(
            writer,
            Table::ItemTree,
            &step3.unreferenced,
            &step3.reduced,
            limit,
        )?;
        assert_eq!(
            deleted, 5,
            "step 3 must actually mutate LMDB before aborting"
        );
        Err(StoreError::Encoding(
            "injected mid-transaction failure after 5 deletes".into(),
        ))
    });
    assert!(matches!(failed, Err(StoreError::Encoding(_))));
    assert!(!store.is_corrupt());
    let reclaimed_stamp = store
        .read(|txn| store.db_get_u64_le(store.meta(), txn, META_RECLAIMED))
        .unwrap();
    assert_eq!(
        reclaimed_stamp, None,
        "incomplete pass must not record META_RECLAIMED"
    );

    // Steps 1 and 2 committed 10 deletes; step 3 rolled back all 5 of its deletes,
    // leaving 50 entries intact.
    let remaining_before: usize = stale_files
        .iter()
        .map(|entry| {
            let [c, p] = fixture.holds(*entry);
            usize::from(c) + usize::from(p)
        })
        .sum();
    assert_eq!(
        remaining_before, 50,
        "aborted step 3 must roll back all 5 keys cleanly"
    );

    // The next shipped `Store::reclaim` pass finishes all 50 remaining entries.
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 50);
    for entry in &stale_files {
        assert_eq!(fixture.holds(*entry), [false, false]);
    }
    let reclaimed_stamp = store
        .read(|txn| store.db_get_u64_le(store.meta(), txn, META_RECLAIMED))
        .unwrap();
    assert!(reclaimed_stamp.is_some());
}

/// Deleting a checkout with many files releases its references across bounded
/// batches, stops cleanly if the checkout directory reappears between batches
/// (retaining its checkout record and remaining references), and deletes the
/// checkout record only after the final batch completes.
#[test]
fn gone_checkout_releases_many_references_in_bounded_batches() {
    let fixture = Fixture::new();
    let linked = fixture.checkout("linked");
    let files: Vec<_> = (0u32..10).map(numbered_file).collect();
    for entry in &files {
        fixture.put(*entry);
    }
    fixture.store.reference_exactly(&linked, &files).unwrap();
    std::fs::remove_dir(linked.root()).unwrap();

    // Commit batch 1 (4 of 10 refs) via shipped `release_checkout_batch`.
    let has_more = fixture
        .store
        .write(|writer| {
            fixture
                .store
                .release_checkout_batch(writer, &linked.id(), 4)
        })
        .unwrap();
    assert!(has_more);

    // Recreate the checkout directory before calling shipped `release_if_gone`:
    // it sees the directory back and preserves the remaining 6 refs and record.
    std::fs::create_dir(linked.root()).unwrap();
    fixture.store.release_if_gone(&linked.id(), 4).unwrap();

    let remaining_refs = fixture
        .store
        .read(|txn| {
            let prefix = [META_REFERENCE, &linked.id()].concat();
            let mut iter = fixture
                .store
                .prefix_cursor(fixture.store.meta(), txn, &prefix)?;
            let mut count = 0;
            while fixture.store.step_prefix(&mut iter)?.is_some() {
                count += 1;
            }
            Ok(count)
        })
        .unwrap();
    assert_eq!(remaining_refs, 6);
    assert!(
        fixture
            .store
            .read(|txn| {
                fixture
                    .store
                    .db_get_exists(fixture.store.meta(), txn, &checkout_key(&linked.id()))
            })
            .unwrap()
    );

    // Removing the directory again finishes releasing the final 6 references
    // across 2 more bounded batches and deletes the checkout record.
    std::fs::remove_dir(linked.root()).unwrap();
    fixture.store.release_if_gone(&linked.id(), 4).unwrap();
    let step = fixture
        .store
        .read(|txn| {
            fixture
                .store
                .scan_gone_checkouts_step(txn, None, RECLAIM_BATCH)
        })
        .unwrap();
    assert!(step.gone.is_empty());
    assert_eq!(fixture.store.reclaim(Duration::ZERO).unwrap(), 20);
}

/// Malformed leading `ref:` metadata under a gone checkout fails shipped
/// `release_if_gone` with `StoreError::Corrupt` instead of spinning forever.
#[test]
fn malformed_ref_value_in_gone_checkout_fails_instead_of_spinning() {
    let fixture = Fixture::new();
    let linked = fixture.checkout("linked");
    let valid_files: Vec<_> = (0u32..5).map(numbered_file).collect();
    fixture
        .store
        .reference_exactly(&linked, &valid_files)
        .unwrap();
    // Plant malformed non-16-byte values under leading `ref:<linked>` keys.
    fixture
        .store
        .write(|w| {
            for i in 0u8..4 {
                let mut key = [META_REFERENCE, &linked.id(), &[0u8; 16]].concat();
                let last = key.len() - 1;
                key[last] = i;
                fixture.store.meta().put(w.txn, &key, b"short")?;
            }
            Ok(())
        })
        .unwrap();
    std::fs::remove_dir(linked.root()).unwrap();

    let err = fixture.store.release_if_gone(&linked.id(), 4);
    assert!(matches!(err, Err(StoreError::Corrupt { table: "meta" })));
    assert!(fixture.store.is_corrupt());
}
