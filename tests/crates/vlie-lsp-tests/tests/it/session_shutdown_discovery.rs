// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_salsa::VlieDatabase;

use std::sync::Arc;
use tokio::sync::oneshot;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_execution::Lease;
use vlie_lsp_session::executor::{runs, wanted_run};
use vlie_lsp_scheduling::execution::Run;
use vlie_lsp_scheduling::revisions::{Reruns, StartKind};
use vlie_lsp_scheduling::retry::Rerun;
use crate::session_disk_membership::reconcile_now;

/// REQ-9895: a flush must take its snapshot after a pending discovery
/// places a newly saved source, even if shutdown arrives first.
#[tokio::test(flavor = "multi_thread")]
async fn a_shutdown_flush_waits_for_membership_discovery() {
    use vlie_salsa::Db as _;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut state = vlie_lsp_tests::state::closed_state();
    state.roots = vec![root.clone()];
    std::fs::write(root.join("Z.java"), "class Z {}").unwrap();
    vlie_workspace::bootstrap_workspace(&mut state.workspace.db, &mut state.workspace.vfs, &root);
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    std::fs::write(root.join("B.kt"), "class B").unwrap();
    vlie_lsp_session::disk_sync::reconcile_later(&mut state, Vec::new());

    let prepared = Arc::new(AtomicUsize::new(0));
    let counted = prepared.clone();
    let prepare = move |state: &ServerState| {
        counted.fetch_add(1, Ordering::SeqCst);
        let files: Vec<_> = state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .iter()
            .map(|&file| state.workspace.vfs.file_path(file).to_path_buf())
            .collect();
        move |_: &VlieDatabase| files
    };
    let initial = runs(
        &mut state,
        prepare.clone(),
        Reruns::AFTER_MEMBERSHIP,
        None,
        None,
    );
    assert_eq!(
        prepared.load(Ordering::SeqCst),
        0,
        "shutdown prepared before discovery"
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
    drop(initial);

    let (sender, receiver) = oneshot::channel();
    let wanted = wanted_run(
        sender,
        state.snapshot_version(),
        Reruns::AFTER_MEMBERSHIP,
        StartKind::Initial,
        Arc::new(prepare),
        Lease::default(),
    );
    vlie_lsp_session::executor::deliver_snapshot(&mut state, wanted);
    assert_eq!(
        prepared.load(Ordering::SeqCst),
        0,
        "shutdown must remain parked"
    );
    reconcile_now(&mut state);
    assert_eq!(prepared.load(Ordering::SeqCst), 1);
    let Ok(Rerun::Started { run, .. }) = receiver.await else {
        panic!("shutdown did not resume after discovery");
    };
    assert!(
        matches!(run.await, Run::Done(files) if files == [root.join("A.java"), root.join("B.kt"), root.join("Z.java")])
    );
}

