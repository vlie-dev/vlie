// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicUsize, Ordering};

use std::sync::Arc;
use vlie_lsp_session::host_link::relieve;
use vlie_lsp_memory::host_link::HostLink;

#[test]
fn a_request_waits_until_the_session_joins_and_flushes() {
    let link = HostLink::default();
    link.request_relief();
    assert!(link.relief_pending(), "kept before the session joins");

    let woken = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&woken);
    link.on_relieve(move || {
        count.fetch_add(1, Ordering::Relaxed);
    });
    link.request_relief();
    assert_eq!(woken.load(Ordering::Relaxed), 1);
    link.relieved();
    link.request_relief();
    assert!(
        !link.relief_pending(),
        "one flush while the budget is passed"
    );
    assert_eq!(woken.load(Ordering::Relaxed), 1);
    link.budget_held();
    link.request_relief();
    assert_eq!(woken.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn host_relief_waits_for_background_admission() {
    use vlie_runtime::scheduler::{Lane, Scheduler};

    let scheduler = Scheduler::new(2, 1).unwrap();
    let _entered = scheduler.enter(Lane::Interactive);
    let permit = scheduler.background().0.try_acquire_owned().unwrap();
    let mut state = vlie_lsp_tests::state::closed_state();
    let link = Arc::<HostLink>::default();
    state.join_host(Arc::clone(&link));
    link.request_relief();

    relieve(&mut state);
    assert!(link.relief_pending());
    assert!(link.memo_bytes().is_none());

    drop(permit);
    relieve(&mut state);
    assert!(!link.relief_pending());
    assert!(link.memo_bytes().is_some());
}

#[tokio::test]
async fn a_busy_session_flushes_once_its_work_ends() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let link = Arc::<HostLink>::default();
    state.join_host(Arc::clone(&link));
    link.request_relief();

    let snapshot = state.snapshot();
    relieve(&mut state);
    assert!(link.relief_pending(), "a snapshot is outstanding");
    drop(snapshot);
    link.request_relief();
    relieve(&mut state);
    assert!(!link.relief_pending());
    assert!(link.memo_bytes().is_some());
}
