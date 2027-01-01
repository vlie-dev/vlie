// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Uri;
use std::sync::atomic::{AtomicBool, Ordering};
use vlie_core::FileId;
use vlie_lsp_scheduling::superseding::Superseding;
use vlie_lsp_tests::scheduling::{holding, occupied};

use std::sync::Arc;
use vlie_lsp_session::executor::{Lease, start_on};
use vlie_salsa::VlieDatabase;
use vlie_lsp_scheduling::execution::Run;

/// REQ-1355: superseding a run still queued for a busy analysis thread
/// releases its unclaimed database snapshot immediately and skips running
/// the worker closure once a thread becomes free.
#[tokio::test(flavor = "multi_thread")]
async fn superseding_releases_unclaimed_snapshot_and_skips_worker() {
    let (runtime, release) = occupied();
    let file = FileId::new(0);
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
    let tracker = Superseding::default();
    let uri = Uri::from("file:///queued/A.java");
    let mut first = tracker.begin(&uri);
    let cancel = first.cancel.clone();
    let ran = Arc::new(AtomicBool::new(false));
    let ran_flag = ran.clone();

    let snapshot = state.snapshot();
    let run = start_on(
        &runtime,
        snapshot,
        move |_: &VlieDatabase| ran_flag.store(true, Ordering::SeqCst),
        &mut state.workspace.snapshots,
        Lease::new(Some(cancel.clone()), None),
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 1);

    let _newer = tracker.begin(&uri);
    assert_eq!(
        state.workspace.db.outstanding_snapshots(),
        0,
        "superseding must drop the unclaimed snapshot immediately"
    );
    assert!(first.superseded.try_recv().is_ok());

    let _ = release.send(());
    assert!(matches!(run.await, Run::Cancelled));
    assert!(
        !ran.load(Ordering::SeqCst),
        "superseded queued run must not execute its worker"
    );
    drop(runtime);
}
