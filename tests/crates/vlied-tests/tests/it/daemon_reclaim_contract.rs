// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use std::sync::Arc;
use std::time::{Duration, Instant};
use vlied::daemon::host::{CanonicalRoot, DaemonHost, WorkspaceSlot};
use vlied::daemon::reclaim::{IDLE_STAGE, budget};

/// Run one check on the slot, and say whether it was warm and what it
/// found.
fn check(slot: &WorkspaceSlot, dir: &Path) -> (bool, Vec<String>) {
    slot.run(&vlie_salsa::CallCancellation::default(), |workspace| {
        let outcome = workspace
            .check(
                vlied_check::CheckRequest {
                    project_dir: dir,
                    config_path: None,
                    jobs_flag: Some(1),
                    scope: vlied_check::CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: vlied_check::CheckReporting {
                        strict: false,
                        measure: vlied_check::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap();
        let found = outcome
            .diagnostics
            .iter()
            .map(|diagnostic| format!("{:?}", diagnostic.diagnostic))
            .collect();
        (outcome.timings.warm, found)
    })
    .unwrap()
    .unwrap()
}

fn workspaces(host: &DaemonHost) -> Vec<(tempfile::TempDir, Arc<WorkspaceSlot>)> {
    (0..2)
        .map(|_| {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("A.java"), "class A { Missing m; }").unwrap();
            let slot = host.workspace(CanonicalRoot::new(dir.path()).unwrap());
            (dir, slot)
        })
        .collect()
}

#[test]
fn past_the_budget_the_least_recently_used_session_is_hibernated_first() {
    let _cache = crate::engine_test_cache();
    let host = DaemonHost::of_this_process(None).unwrap();
    let sessions = workspaces(&host);
    let [(old_dir, old), (new_dir, new)] = &sessions[..] else {
        unreachable!()
    };
    let (_, found) = check(old, old_dir.path());
    assert!(!found.is_empty());
    check(new, new_dir.path());

    // Memory is past the budget until a session has given up its database.
    let rss = || {
        let hibernated = old.is_hibernated() || new.is_hibernated();
        Some(if hibernated { 1 } else { 100 })
    };
    host.reclaim(Instant::now(), Some(10), rss);
    assert!(old.is_hibernated());
    assert!(!new.is_hibernated());
    assert!(check(new, new_dir.path()).0, "the newer one stayed warm");

    assert_eq!(check(old, old_dir.path()), (false, found));
    assert!(!old.is_hibernated());
}

#[test]
fn an_idle_session_is_swept_and_later_hibernated() {
    let _cache = crate::engine_test_cache();
    let host = DaemonHost::of_this_process(None).unwrap();
    let sessions = workspaces(&host);
    let (dir, slot) = &sessions[0];
    check(slot, dir.path());
    let used = slot.last_used();

    host.reclaim(used + IDLE_STAGE / 2, None, || None);
    assert!(!slot.is_swept() && !slot.is_hibernated());
    host.reclaim(used + IDLE_STAGE, None, || None);
    assert!(slot.is_swept() && !slot.is_hibernated());
    assert!(check(slot, dir.path()).0, "a swept session stays warm");
    assert!(!slot.is_swept());
    host.reclaim(slot.last_used() + IDLE_STAGE * 2, None, || None);
    assert!(slot.is_hibernated());
}

#[test]
fn a_session_a_call_holds_is_left_alone() {
    let _cache = crate::engine_test_cache();
    let host = DaemonHost::of_this_process(None).unwrap();
    let sessions = workspaces(&host);
    let (dir, slot) = &sessions[0];
    check(slot, dir.path());
    slot.run(&vlie_salsa::CallCancellation::default(), |_| {
        host.reclaim(Instant::now() + IDLE_STAGE * 2, Some(0), || Some(1));
    })
    .unwrap();
    assert!(!slot.is_hibernated());

    // A call waiting for batch admission already owns this root.
    let _admitted = slot.admission().try_lock().unwrap();
    host.reclaim(Instant::now() + IDLE_STAGE * 2, Some(0), || Some(1));
    assert!(!slot.is_swept() && !slot.is_hibernated());
}

/// A call that ends after its session was chosen keeps it from being
/// degraded as idle.
#[test]
fn a_session_used_since_it_was_chosen_is_left_alone() {
    let _cache = crate::engine_test_cache();
    let host = DaemonHost::of_this_process(None).unwrap();
    let sessions = workspaces(&host);
    let (dir, slot) = &sessions[0];
    check(slot, dir.path());
    let chosen = host.least_recently_used();
    let used = slot.last_used();
    check(slot, dir.path());

    host.degrade(&chosen, used + IDLE_STAGE * 2, || false, |_| 0);
    assert!(!slot.is_swept() && !slot.is_hibernated());
}

/// A call that ends between two stages takes its session out of them.
#[test]
fn a_call_during_a_reclaim_keeps_its_session() {
    let _cache = crate::engine_test_cache();
    let host = DaemonHost::of_this_process(None).unwrap();
    let sessions = workspaces(&host);
    let [(old_dir, old), (new_dir, new)] = &sessions[..] else {
        unreachable!()
    };
    check(old, old_dir.path());
    check(new, new_dir.path());

    let called = std::cell::Cell::new(false);
    host.reclaim(Instant::now(), Some(10), || {
        if !called.replace(true) {
            check(old, old_dir.path());
        }
        Some(100)
    });
    assert!(!old.is_swept() && !old.is_hibernated());
    assert!(new.is_hibernated());
}

#[test]
fn every_archive_goes_only_when_no_session_is_awake() {
    let _cache = crate::engine_test_cache();
    let host = DaemonHost::of_this_process(None).unwrap();
    let sessions = workspaces(&host);
    let (dir, slot) = &sessions[0];
    check(slot, dir.path());
    let evicted = |over: bool| {
        let times = std::cell::RefCell::new(Vec::new());
        let evict = |unused| {
            times.borrow_mut().push(unused);
            0
        };
        host.degrade(&host.least_recently_used(), Instant::now(), || over, evict);
        times.into_inner()
    };

    assert_eq!(evicted(false), [IDLE_STAGE * 3]);
    slot.run(&vlie_salsa::CallCancellation::default(), |_| {
        assert_eq!(evicted(true), [IDLE_STAGE * 3]);
    })
    .unwrap();
    let batch = host.scheduler().batch().try_acquire_owned().unwrap();
    assert_eq!(evicted(true), [IDLE_STAGE * 3]);
    assert!(slot.is_hibernated());
    drop(batch);
    assert_eq!(evicted(true), [IDLE_STAGE * 3, Duration::ZERO]);
}

#[test]
fn each_editor_is_asked_for_memory_while_the_budget_is_passed() {
    let _cache = crate::engine_test_cache();
    let host = DaemonHost::of_this_process(None).unwrap();
    let over = || host.reclaim(Instant::now(), Some(10), || Some(100));
    let first = host.lsp_link();
    over();
    assert!(first.relief_pending());
    let joined = host.lsp_link();
    over();
    assert!(first.relief_pending() && joined.relief_pending());
    host.reclaim(Instant::now(), Some(10), || Some(1));
    assert!(!first.relief_pending() && !joined.relief_pending());
}

#[test]
fn the_budget_is_configured_or_half_of_physical_memory() {
    let _cache = crate::engine_test_cache();
    assert_eq!(budget(None, Some(8 << 30)), Some(4 << 30));
    assert_eq!(budget(Some(100), Some(8 << 30)), Some(100 << 20));
    assert_eq!(budget(Some(0), Some(8 << 30)), None);
    assert_eq!(budget(None, None), None);
    assert_eq!(budget(Some(u64::MAX), None), Some(u64::MAX));
}
