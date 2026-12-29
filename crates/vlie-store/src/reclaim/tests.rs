// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the reclaim pass, alone and beside other writers.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::{Checkout, content_key, path_identity, path_key};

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

/// A checkout that takes a content up between the scan and the removal keeps
/// its entries, with no grace period and in the scan's own millisecond.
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
    let found = store.read(|txn| store.candidates(txn, limit)).unwrap();
    assert_eq!(found.unreferenced.len(), 4);
    assert_eq!(found.stale.len(), 2);

    store.reference_exactly(&main, &[kept]).unwrap();
    assert_eq!(store.remove(&found, limit).unwrap(), 2);
    assert_eq!(fixture.holds(kept), [true, true]);
    assert_eq!(fixture.holds(dropped), [false, false]);
    let touched = |file: FileReference| store.write(|w| w.touched(&file.content)).unwrap();
    assert!(touched(kept).is_some());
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
    let gone = store.read(|txn| store.gone_checkouts(txn)).unwrap();
    assert_eq!(gone, [linked.id()]);

    std::fs::create_dir(linked.root()).unwrap();
    store.release_if_gone(&linked.id()).unwrap();
    assert!(store.holds_all(&linked, &[held]).unwrap());

    std::fs::remove_dir(linked.root()).unwrap();
    store.release_if_gone(&linked.id()).unwrap();
    assert!(!store.holds_all(&linked, &[held]).unwrap());
    store.release_if_gone(&linked.id()).unwrap();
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
