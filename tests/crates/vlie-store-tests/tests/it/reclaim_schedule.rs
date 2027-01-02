// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When the scheduled reclaim pass runs, and who runs it.

use std::cell::Cell;
use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use vlie_store::{Store, StoreError, StoreOptions, Table, UNREFERENCED_RETENTION, path_key};

use crate::support::peer::hold;
use crate::support::{DAY, LONG, Shared, file, format_dir, now_ms, small};

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);

fn ago(age: Duration) -> [u8; 8] {
    (now_ms() - u64::try_from(age.as_millis()).unwrap()).to_le_bytes()
}

fn ahead(by: Duration) -> [u8; 8] {
    (now_ms() + u64::try_from(by.as_millis()).unwrap()).to_le_bytes()
}

/// Call the schedule, and say how many passes this thread began.
fn passes(store: &Store) -> usize {
    let Some(mut pass) = store.reclaim_pass_if_due().unwrap() else {
        return 0;
    };
    while let Some(step) = pass.prepare().unwrap() {
        step.commit().unwrap();
    }
    1
}

/// A scheduled pass removes what nobody needed for a week.
#[test]
fn a_scheduled_pass_removes_what_was_unused_for_a_week() {
    let mut shared = Shared::new();
    let (old, recent) = (file("A.java", 1), file("B.java", 2));
    shared.put_all(&[old, recent]);
    shared.edit(|records| {
        for (file, age) in [
            (old, UNREFERENCED_RETENTION),
            (recent, UNREFERENCED_RETENTION - MINUTE),
        ] {
            let key = [&b"touch:"[..], &file.content].concat();
            records.put("meta", &key, &ago(age));
        }
    });
    assert_eq!(UNREFERENCED_RETENTION, 7 * DAY);
    assert_eq!(shared.store().reclaim_if_due().unwrap(), 2);
    assert_eq!(shared.holds(old), [false, false]);
    assert_eq!(shared.holds(recent), [true, true]);
}

/// Of callers that find a scheduled pass due at once, one runs it, and the
/// next day another does.
#[test]
fn one_of_many_callers_runs_the_scheduled_pass() {
    let mut shared = Shared::within(StoreOptions {
        writer_wait: LONG,
        ..small()
    });
    let ran = AtomicUsize::new(0);
    let start = Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                ran.fetch_add(passes(shared.store()), Ordering::Relaxed);
            });
        }
    });
    assert_eq!(ran.load(Ordering::Relaxed), 1);
    assert_eq!(passes(shared.store()), 0);

    shared.edit(|records| records.put("meta", b"reclaimed", &ago(DAY - MINUTE)));
    assert_eq!(passes(shared.store()), 0);
    shared.edit(|records| records.put("meta", b"reclaimed", &ago(DAY)));
    assert_eq!(passes(shared.store()), 1);
}

/// A pass that began and never ended stands for a killed process. It holds the
/// others off for an hour.
#[test]
fn a_pass_that_never_ends_holds_the_others_off_for_an_hour() {
    let mut shared = Shared::new();
    shared.edit(|records| records.put("meta", b"reclaiming", &ago(HOUR - MINUTE)));
    assert_eq!(passes(shared.store()), 0);
    shared.edit(|records| {
        assert_eq!(records.get("meta", b"reclaimed"), None);
        records.put("meta", b"reclaiming", &ago(HOUR));
    });
    assert_eq!(passes(shared.store()), 1);
    shared.edit(|records| assert_eq!(records.get("meta", b"reclaiming"), None));
}

/// Dropping an unfinished pass runs no write transaction. Its persisted
/// scheduling lease can still be recovered through the normal expiry rule.
#[test]
fn dropping_a_scheduled_pass_leaves_lease_recovery_to_the_next_caller() {
    let mut shared = Shared::new();
    let scheduled = shared.store().reclaim_pass_if_due().unwrap().unwrap();
    drop(scheduled);
    shared.edit(|records| {
        assert!(records.number(b"reclaiming").is_some());
        assert_eq!(records.number(b"reclaimed"), None);
    });
    assert_eq!(passes(shared.store()), 0);
    shared.edit(|records| records.put("meta", b"reclaiming", &ago(HOUR)));
    assert_eq!(passes(shared.store()), 1);
}

/// Explicit cancellation releases the claim, while a failed cancellation
/// leaves the lease available for normal recovery.
#[test]
fn cancel_releases_only_the_claim_it_can_finish() {
    let mut shared = Shared::new();
    let scheduled = shared.store().reclaim_pass_if_due().unwrap().unwrap();
    scheduled.cancel().unwrap();
    let scheduled = shared.store().reclaim_pass_if_due().unwrap().unwrap();
    let peer = hold(&format_dir(shared.dir()), "writer.lock");
    assert!(matches!(
        scheduled.cancel(),
        Err(StoreError::ReadOnly { .. })
    ));
    drop(peer);
    shared.edit(|records| assert!(records.number(b"reclaiming").is_some()));
    assert_eq!(passes(shared.store()), 0);
    shared.edit(|records| records.put("meta", b"reclaiming", &ago(HOUR)));
    assert_eq!(passes(shared.store()), 1);
}

/// An independently started pass does not own the active scheduler claim.
#[test]
fn an_explicit_pass_keeps_another_pass_scheduling_claim() {
    let mut shared = Shared::new();
    let store = shared.store();
    let scheduled = store.reclaim_pass_if_due().unwrap().unwrap();
    store.reclaim(Duration::ZERO).unwrap();
    // Dropping the unfinished scheduled pass leaves its persisted claim,
    // so the record can be checked after both handles are closed.
    drop(scheduled);
    shared.edit(|records| {
        assert!(records.number(b"reclaimed").is_some());
        assert!(records.number(b"reclaiming").is_some());
    });
}

/// A time ahead of the clock, which was set back since, doesn't put the pass
/// off until the clock catches up. Neither does one that can't be read.
#[test]
fn a_time_ahead_of_the_clock_puts_no_pass_off() {
    for key in [&b"reclaimed"[..], b"reclaiming"] {
        for time in [&ahead(DAY)[..], b"short"] {
            let mut shared = Shared::new();
            shared.edit(|records| records.put("meta", key, time));
            assert_eq!(passes(shared.store()), 1, "{key:?} {time:?}");
            assert_eq!(passes(shared.store()), 0);
        }
    }
}

thread_local! {
    static FAILS: Cell<bool> = const { Cell::new(true) };
}

/// A store whose next scheduled pass fails with `error`.
fn failing(retire: vlie_store::RetireClaims) -> Shared {
    let mut shared = Shared::new();
    let main = shared.checkout("main");
    let held = file("A.java", 1);
    let key = path_key(&held.identity, &held.content);
    let store = shared.store();
    store
        .write(|w| w.put_raw(Table::Usage, &key, b"claims"))
        .unwrap();
    store.reference_exactly(&main, &[held]).unwrap();
    shared.age(2 * UNREFERENCED_RETENTION);
    shared.store().retire_claims_with(Table::Usage, retire);
    shared
}

/// A pass that fails is run by the next caller, which needn't wait for the
/// failed one to count as dead.
#[test]
fn a_failed_pass_is_run_again_by_the_next_caller() {
    let mut shared = failing(|_, _| {
        if FAILS.get() {
            return Err(StoreError::Encoding("failed".into()));
        }
        Ok(None)
    });
    let failed = shared.store().reclaim_if_due();
    assert!(matches!(failed, Err(StoreError::Encoding(_))), "{failed:?}");
    FAILS.set(false);
    assert_eq!(shared.store().reclaim_if_due().unwrap(), 1);
    assert_eq!(shared.store().reclaim_if_due().unwrap(), 0);

    shared.edit(|records| {
        assert!(records.number(b"reclaimed").is_some());
        assert_eq!(records.get("meta", b"reclaiming"), None);
    });
}

/// A pass that finds the store corrupt reports that, although it can't give up
/// its claim in a store that takes no writes any more.
#[test]
fn a_pass_in_a_corrupt_store_reports_the_corruption() {
    let shared = failing(|_, _| Err(StoreError::Corrupt { table: "usage" }));
    let store = shared.store();
    let failed = store.reclaim_if_due();
    assert!(matches!(
        failed,
        Err(StoreError::Corrupt { table: "usage" })
    ));
    assert!(store.is_corrupt());
}

/// A caller beside a peer that holds the write lock can't claim the pass, and
/// leaves it due.
#[test]
fn a_pass_that_cannot_be_claimed_stays_due() {
    let shared = Shared::new();
    let peer = hold(&format_dir(shared.dir()), "writer.lock");
    let refused = shared.store().reclaim_if_due();
    assert!(matches!(refused, Err(StoreError::ReadOnly { .. })));
    drop(peer);
    assert_eq!(passes(shared.store()), 1);
}
