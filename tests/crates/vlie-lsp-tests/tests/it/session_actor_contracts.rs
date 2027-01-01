// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use async_lsp::ErrorCode;
use tower::Service;
use parking_lot::Mutex;
use vlie_lsp_session::router::Router;
use vlie_lsp_session::session::{SessionRouter, WorkspaceActor};
use vlie_lsp_session::session::actor::{Dispatch, dispatch};

/// One disk read suffices for all owners of a physical file. Its most
/// recent unsaved editor wins over an even later saved buffer.
#[test]
fn inspecting_unsaved_buffers_reads_each_physical_file_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A.java");
    std::fs::write(&path, "saved").unwrap();
    let mut state = vlie_lsp_tests::state::closed_state();
    for text in ["older", "newer", "saved"] {
        let mut connection = vlie_lsp_tests::state::closed_state();
        std::mem::swap(&mut state.workspace, &mut connection.workspace);
        connection.register_connection();
        connection.workspace.overlays.set(
            connection.connection_id,
            path.clone(),
            text.into(),
            vlie_lsp_editor_state::overlays::Document {
                uri: vlie_lsp_session::uri::from_path(&path),
                version: 1,
                encoding: connection.encoding,
            },
        );
        std::mem::swap(&mut state.workspace, &mut connection.workspace);
    }
    let actor = WorkspaceActor::new().unwrap();
    let filter = state.client().filter().clone();
    let router = Arc::new(Mutex::new(Router::new(state, filter)));
    actor.turn(router, |_| ()).unwrap();
    assert_eq!(
        actor.unsaved_buffers(),
        [(path.clone(), Arc::from("newer"))]
    );
    assert_eq!(actor.buffer_disk_reads(), 1);
    let overlays = actor.unsaved_overlays();
    assert_eq!(overlays.len(), 2);
    assert!(overlays.iter().all(|buffer| buffer.path == path));
    assert_eq!(actor.buffer_disk_reads(), 2);
}

#[tokio::test]
async fn a_closed_writer_answers_the_request_with_an_error() {
    let mut actor = WorkspaceActor::new().unwrap();
    Arc::get_mut(&mut actor).unwrap().close_writer_for_test();

    let state = vlie_lsp_tests::state::closed_state();
    let filter = state.client().filter().clone();
    let mut router = SessionRouter::new(Router::new(state, filter), actor);
    let request = serde_json::from_value(serde_json::json!({
        "id": 1, "method": "shutdown", "params": null
    }))
    .unwrap();
    let error = router.call(request).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
    assert_eq!(error.message, "the editor workspace closed");
}

#[tokio::test]
async fn a_file_operation_barrier_defers_the_whole_handler() {
    let state = vlie_lsp_tests::state::closed_state();
    let filter = state.client().filter().clone();
    let mut router = Router::new(state, filter);
    let called = Arc::new(AtomicBool::new(false));
    let ran = called.clone();
    router.request::<gen_lsp_types::ShutdownRequest, _>(move |_, ()| {
        ran.store(true, Ordering::Release);
        std::future::ready(Ok(()))
    });
    let request = || {
        serde_json::from_value(serde_json::json!({
            "id": 1, "method": "shutdown", "params": null
        }))
        .unwrap()
    };

    router
        .state_mut()
        .workspace
        .membership
        .begin_file_operations();
    let Dispatch::Waiting(wait, request) = dispatch(&mut router, request(), None) else {
        panic!("the handler must wait for the file operation");
    };
    assert!(!called.load(Ordering::Acquire));
    vlie_lsp_session::disk_sync::sync_paths(router.state_mut(), std::iter::empty());
    wait.ready().await.unwrap();
    let Dispatch::Ready(response) = dispatch(&mut router, request, None) else {
        panic!("the completed operation must release the request");
    };
    response.await.unwrap();
    assert!(called.load(Ordering::Acquire));

    router
        .state_mut()
        .workspace
        .membership
        .begin_file_operations();
    let wait = router
        .state()
        .workspace
        .membership
        .wait_for_file_operations()
        .unwrap();
    router.state_mut().workspace.membership.forget();
    assert!(
        wait.ready().await.is_err(),
        "reload must release waiting requests"
    );
}

#[test]
fn commit_admission_serializes_and_honors_cancellation() {
    let actor = WorkspaceActor::new().unwrap();
    let cancelled = AtomicBool::new(false);
    let admitted = actor.admit_commit(&cancelled).unwrap();
    assert!(actor.commit_is_held());
    cancelled.store(true, Ordering::Release);
    assert!(actor.admit_commit(&cancelled).is_none());
    drop(admitted);
    cancelled.store(false, Ordering::Release);
    assert!(actor.admit_commit(&cancelled).is_some());
}
