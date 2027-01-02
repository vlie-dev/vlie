// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gen_lsp_types::{
    DidOpenTextDocumentParams, LspRequestMethod, MessageDirection, Request, TextDocumentItem,
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use vlie_lsp_execution::Lease;
use vlie_lsp_scheduling::execution::Run;
use vlie_lsp_scheduling::retry::Rerun;
use vlie_lsp_scheduling::revisions::{Reruns, StartKind};
use vlie_lsp_scheduling::session_error::SessionError;
use vlie_lsp_session::executor::jobs::{DiskKind, DiskOrigin};
use vlie_lsp_session::executor::{runs, wanted_run};
use vlie_lsp_session::idle::tick;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::session::SessionEndpoint;
use vlie_lsp_session::{uri, window};
use vlie_salsa::{CallCancellation, VlieDatabase};
use vlie_vfs::Vfs;

use crate::disk_sync_membership::reconcile_now;
use crate::support::state::closed_state;
use crate::support::wire::{ServeWire as _, Wire};

/// REQ-9895: a flush must take its snapshot after a pending discovery
/// places a newly saved source, even if shutdown arrives first.
#[tokio::test(flavor = "multi_thread")]
async fn a_shutdown_flush_waits_for_membership_discovery() {
    use vlie_salsa::Db as _;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut state = closed_state();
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
    assert!(matches!(
        run.await,
        Run::Done(files) if files == [root.join("A.java"), root.join("B.kt"), root.join("Z.java")]
    ));
}

/// Shutting down a session before `initialized` (`workspace.started == false`)
/// marks `shutting_down`, cancels archive prefetching, and resolves `Ok(())`
/// immediately without waiting for membership discovery.
#[tokio::test]
async fn shutdown_before_initialized_skips_store_flush_and_cancels_prefetch() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = closed_state();
    state.roots = vec![dir.path().to_path_buf()];
    vlie_lsp_session::disk_sync::reconcile_later(&mut state, Vec::new());
    assert!(state.workspace.membership.discovery_pending());
    assert!(!state.workspace.started);
    assert!(!state.shutting_down);

    let flushed = state.flush_workspace_stores().await;
    assert!(flushed.is_ok());
    assert!(state.shutting_down);
    assert!(state.workspace.classpath_prefetch.is_cancelled());
}

/// On a started workspace, `flush_workspace_stores` (`shutdown`) persists saved
/// open-file usage data to the workspace store, cancels active prefetching, and
/// causes subsequent background/idle/disk admission checks to refuse work.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_flushes_usage_store_and_refuses_post_shutdown_background_work() {
    enum PostShutdownCheck {}
    impl Request for PostShutdownCheck {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/postShutdown");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let source = root.join("Used.java");
    let code = "class Helper { static int v() { return 1; } }\n\
                class Used { int f() { return Helper.v(); } }\n";
    std::fs::write(&source, code).unwrap();

    // Verify post-shutdown state guards directly on `ServerState` AND end-to-end
    // `shutdown` store flush over `Wire::serve`.
    let mut wire = Wire::serve(|router| {
        router.request::<PostShutdownCheck, _>(|state, _| {
            std::future::ready(Ok(json!({
                "hasStores": state.workspace.usages.has_stores(),
                "shuttingDown": state.shutting_down,
            })))
        });
    });
    wire.initialize_ready(json!({
        "processId": null,
        "rootUri": uri::from_path(&root),
        "capabilities": {},
        "trace": "messages"
    }))
    .await;
    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri::from_path(&source),
                "languageId": "java",
                "version": 1,
                "text": code
            }
        }),
    )
    .await;
    wire.wait_for_usage_collection().await;

    wire.send_request(1, "test/postShutdown", Value::Null).await;
    assert_eq!(
        wire.response(1).await["result"],
        json!({"hasStores": true, "shuttingDown": false})
    );

    wire.send_request(2, "shutdown", Value::Null).await;
    let shutdown_reply = wire.response(2).await;
    assert_eq!(shutdown_reply["result"], Value::Null, "{shutdown_reply}");
    wire.notify("exit", Value::Null).await;

    // Also verify post-shutdown refusals on a `ServerState` after `flush_workspace_stores`
    // marks `shutting_down = true`: `DiskOrigin::is_current` is false, `idle::tick` is None,
    // and `refresh_extension_trust` refuses to reload extensions.
    let mut post = closed_state();
    post.roots = vec![root.clone()];
    post.client_trust = vlie_sync_dispatch::TrustPolicy::ClientTrusted;
    assert!(post.reload_project_configs(|_| true));
    let origin = DiskOrigin::new(&post, &post.roots, DiskKind::Request);
    assert!(origin.is_current(&post));

    post.client_trust = vlie_sync_dispatch::TrustPolicy::ClientUntrusted;
    drop(post.flush_workspace_stores());
    assert!(post.shutting_down);
    assert!(post.workspace.classpath_prefetch.is_cancelled());
    assert!(!origin.is_current(&post));
    assert!(!DiskOrigin::new(&post, &post.roots, DiskKind::Request).is_current(&post));
    assert_eq!(
        tick(&mut post, Instant::now() + Duration::from_secs(300)),
        None
    );
    assert!(!post.refresh_extension_trust());
}

/// Dropping `ServerState` detaches any attached `SessionEndpoint` (removing its
/// published roots and closing its client channel), cancels active window
/// progress tokens, and cancels outstanding Salsa snapshots asynchronously.
#[tokio::test]
async fn dropping_server_state_detaches_endpoint_and_cancels_progress_and_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(dir.path());
    type RootTransitions = Vec<(Vec<PathBuf>, Vec<PathBuf>)>;
    let transitions: Arc<Mutex<RootTransitions>> = Arc::default();
    let recorded = Arc::clone(&transitions);
    let endpoint = SessionEndpoint::new(move |_, added, removed| {
        recorded.lock().push((added.to_vec(), removed.to_vec()));
        Ok(())
    });

    let mut state = closed_state();
    state.roots = vec![root.clone()];
    state.connection_roots = Some(vec![root.clone()]);
    endpoint.attach(&mut state);
    state.publish_roots().unwrap();

    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(Path::new("/teardown/A.java")),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: "class A {}\n".to_owned(),
        },
    });
    window::start_progress(&mut state, "Background scan", ());
    let held_snapshot = state.snapshot();

    drop(state);

    assert_eq!(
        *transitions.lock(),
        vec![
            (vec![root.clone()], Vec::new()),
            (Vec::new(), vec![root.clone()]),
        ]
    );
    let closed = endpoint.call(root, &Arc::<CallCancellation>::default(), |_| ());
    assert!(matches!(closed, Err(SessionError::Closed)));

    let deadline = Instant::now() + Duration::from_secs(10);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        while Instant::now() < deadline {
            salsa::Database::unwind_if_revision_cancelled(&held_snapshot);
            std::thread::sleep(Duration::from_millis(1));
        }
    }));
    assert!(
        unwound
            .expect_err("snapshot must cancel on drop")
            .is::<salsa::Cancelled>()
    );
}
