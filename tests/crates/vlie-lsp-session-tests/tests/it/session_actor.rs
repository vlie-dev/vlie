// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use async_lsp::{ErrorCode, LspService as _};
use gen_lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, LspNotificationMethod,
    LspRequestMethod, MessageDirection, Notification, Request, TextDocumentContentChangeEvent,
    TextDocumentContentChangeWholeDocument, TextDocumentIdentifier, TextDocumentItem,
    VersionedTextDocumentIdentifier,
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tower::Service;
use vlie_lsp_memory::host_link::HostLink;
use vlie_lsp_session::router::Router;
use vlie_lsp_session::session::actor::{Dispatch, dispatch};
use vlie_lsp_session::session::{SessionEndpoint, SessionRouter, WorkspaceActor};
use vlie_lsp_workspace_indexing::{WorkspaceSharing, scan_sources};
use vlie_test_mocks::lsp_ports::CountingSavedFileReader;
use vlie_vfs::Vfs;
use vlie_workspace::{ContentInterner, InternerPartition, TenantId, repo_group_id};

use crate::support::state::closed_state;

/// One disk read suffices for all owners of a physical file. Its most
/// recent unsaved editor wins over an even later saved buffer.
#[test]
fn inspecting_unsaved_buffers_reads_each_physical_file_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A.java");
    std::fs::write(&path, "saved").unwrap();
    let mut state = closed_state();
    for text in ["older", "newer", "saved"] {
        let mut connection = closed_state();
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
    let saved_reader = Arc::new(CountingSavedFileReader::new());
    saved_reader.set_saved(&path, "saved");
    let actor = WorkspaceActor::with_saved_reader(saved_reader.clone()).unwrap();
    let filter = state.client().filter().clone();
    let router = Arc::new(Mutex::new(Router::new(state, filter)));
    actor.turn(router, |_| ()).unwrap();
    assert_eq!(
        actor.unsaved_buffers(),
        [(path.clone(), Arc::from("newer"))]
    );
    assert_eq!(saved_reader.read_count(), 1);
    let overlays = actor.unsaved_overlays();
    assert_eq!(overlays.len(), 2);
    assert!(overlays.iter().all(|buffer| buffer.path == path));
    assert_eq!(saved_reader.read_count(), 2);
}

#[tokio::test]
async fn a_closed_writer_answers_the_request_with_an_error() {
    let saved_reader = Arc::new(CountingSavedFileReader::new());
    let path = PathBuf::from("/virtual/closed/A.java");
    saved_reader.set_saved(&path, "saved");
    let actor = WorkspaceActor::with_saved_reader(saved_reader).unwrap();

    // Start a real private transport (`SessionRouter`) with an unsaved overlay so
    // `actor.unsaved_buffers()` and `actor.open_buffers()` are populated.
    let mut state = closed_state();
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: vlie_lsp_session::uri::from_path(&path),
            language_id: "java".into(),
            version: 1,
            text: "unsaved".to_owned(),
        },
    });
    let filter = state.client().filter().clone();
    let mut private_router = SessionRouter::new(Router::new(state, filter), Arc::clone(&actor));
    let _ = private_router
        .notify(serde_json::from_value(json!({"method": "initialized", "params": {}})).unwrap());
    assert_eq!(
        actor.unsaved_buffers(),
        [(path.clone(), Arc::from("unsaved"))]
    );
    assert_eq!(actor.open_buffers().len(), 1);

    // Dropping the owning private `SessionRouter` shuts down its private actor
    // and clears published `BufferSnapshot` state on writer exit.
    drop(private_router);
    for _ in 0..200 {
        let probe = closed_state();
        let filter = probe.client().filter().clone();
        if actor
            .turn(Arc::new(Mutex::new(Router::new(probe, filter))), |_| ())
            .is_err()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        actor.unsaved_buffers().is_empty(),
        "writer exit must clear published unsaved buffers"
    );
    assert!(
        actor.unsaved_overlays().is_empty(),
        "writer exit must clear published unsaved overlays"
    );
    assert!(
        actor.open_buffers().is_empty(),
        "writer exit must clear published open buffers"
    );

    let state = closed_state();
    let filter = state.client().filter().clone();
    let mut router = SessionRouter::new(Router::new(state, filter), actor);
    let request = serde_json::from_value(json!({
        "id": 1, "method": "shutdown", "params": null
    }))
    .unwrap();
    let error = router.call(request).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
    assert_eq!(error.message, "the editor workspace closed");
}

#[tokio::test]
async fn a_file_operation_barrier_defers_the_whole_handler() {
    let state = closed_state();
    let filter = state.client().filter().clone();
    let mut router = Router::new(state, filter);
    let called = Arc::new(AtomicBool::new(false));
    let ran = called.clone();
    router.request::<gen_lsp_types::ShutdownRequest, _>(move |_, ()| {
        ran.store(true, Ordering::Release);
        std::future::ready(Ok(()))
    });
    let request = || {
        serde_json::from_value(json!({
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

    // A second contender on another thread blocks while `admitted` is held,
    // and exits cleanly when cancelled.
    let contender_cancel = Arc::new(AtomicBool::new(false));
    let actor_contender = actor.clone();
    let flag = contender_cancel.clone();
    let waiter = std::thread::spawn(move || actor_contender.admit_commit(&flag).is_some());
    std::thread::sleep(Duration::from_millis(20));
    assert!(!waiter.is_finished(), "second commit must wait while held");
    contender_cancel.store(true, Ordering::Release);
    assert!(!waiter.join().unwrap());

    cancelled.store(true, Ordering::Release);
    assert!(actor.admit_commit(&cancelled).is_none());
    drop(admitted);
    cancelled.store(false, Ordering::Release);
    assert!(actor.admit_commit(&cancelled).is_some());
}

/// `WorkspaceActor::hosted_with_sharing` wires `HostLink` and `WorkspaceSharing`
/// into the workspace, and detaching the endpoint + dropping the hosted actor
/// unpublishes every sibling root (`None`) and prunes dead entries from the
/// `ContentInterner` partition.
#[tokio::test]
async fn hosted_with_sharing_unpublishes_siblings_and_prunes_interner_on_close() {
    vlie_runtime::context::scope_tasks(async {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("Shared.java"), "class Shared { int x = 1; }\n").unwrap();

        let host = Arc::<HostLink>::default();
        let interner = Arc::new(ContentInterner::new());
        let publications: Arc<Mutex<Vec<(PathBuf, bool)>>> = Arc::default();
        let pub_sink = Arc::clone(&publications);
        let sharing = WorkspaceSharing {
            interner: Arc::clone(&interner),
            tenant: TenantId::LOCAL,
            find_sibling: Arc::new(|_, _| None),
            publish_sibling: Arc::new(move |folder, base| {
                pub_sink.lock().push((folder.to_path_buf(), base.is_some()));
            }),
        };

        let endpoint = SessionEndpoint::new(|_, _, _| Ok(()));
        let actor =
            WorkspaceActor::hosted_with_sharing(Arc::clone(&host), sharing.clone()).unwrap();
        assert!(Arc::ptr_eq(&actor.host_link().unwrap(), &host));
        endpoint.set_actor(Arc::clone(&actor));

        let mut state = closed_state();
        endpoint.attach(&mut state);
        state.roots = vec![root.clone()];
        state.connection_roots = Some(vec![root.clone()]);
        let filter = state.client().filter().clone();
        let router = Arc::new(Mutex::new(Router::new(state, filter)));

        let cache_dir = cache.path().to_path_buf();
        let root_for_turn = root.clone();
        actor
            .turn(router, move |router| {
                let state = router.state_mut();
                assert!(state.workspace.host.is_some());
                assert!(state.workspace.sharing.is_some());
                let progress =
                    vlie_lsp_delivery::window::Progress::unreported(state.client().clone());
                state.workspace.indexing = Some(progress.clone());
                let reader = state.workspace.vfs.disk_reader();
                let scanned = scan_sources(
                    vec![root_for_turn],
                    &reader,
                    &cache_dir,
                    Some(&sharing),
                    progress,
                    Instant::now(),
                );
                state.scanned(scanned);
            })
            .unwrap();

        let partition = InternerPartition::new(TenantId::LOCAL, repo_group_id(&root));
        assert_eq!(interner.partition_stats(partition).live_entries, 1);
        assert_eq!(interner.slot_count(partition), 1);
        assert_eq!(
            *publications.lock(),
            vec![(root.clone(), true), (root.clone(), true)]
        );

        // Detaching clears the endpoint's actor reference; dropping the last `Arc`
        // retires the writer thread naturally.
        endpoint.detach();
        assert!(endpoint.attached_actor().is_none());
        drop(actor);
        for _ in 0..200 {
            if publications.lock().len() >= 3 && interner.slot_count(partition) == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        assert_eq!(
            *publications.lock(),
            vec![(root.clone(), true), (root.clone(), true), (root, false)],
            "actor teardown must publish None for every published sibling root"
        );
        assert_eq!(interner.partition_stats(partition).live_entries, 0);
        assert_eq!(
            interner.slot_count(partition),
            0,
            "actor teardown must prune dead weak slots from the ContentInterner"
        );
    })
    .await;
}

/// A `SessionRouter` whose `ServerState` carries an unattached `SessionEndpoint`
/// dispatches `call`, `notify`, and `emit` directly without touching the
/// fallback private actor, and routes turns through the daemon actor once
/// `SessionEndpoint::set_actor` attaches one.
#[tokio::test]
async fn unattached_session_endpoint_dispatches_directly_until_actor_attaches() {
    enum ThreadName {}
    impl Request for ThreadName {
        type Params = Value;
        type Result = String;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/threadName");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum PingNote {}
    impl Notification for PingNote {
        type Params = Value;
        const METHOD: LspNotificationMethod<'static> = LspNotificationMethod::Custom("test/ping");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let endpoint = SessionEndpoint::new(|_, _, _| Ok(()));
    let mut state = closed_state();
    endpoint.attach(&mut state);
    let filter = state.client().filter().clone();
    let notes = Arc::new(AtomicBool::new(false));
    let events = Arc::new(AtomicBool::new(false));
    let notes_cl = Arc::clone(&notes);
    let events_cl = Arc::clone(&events);

    let mut router = Router::new(state, filter);
    router
        .request::<ThreadName, _>(|_, _| {
            let name = std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_owned();
            std::future::ready(Ok(name))
        })
        .notification::<PingNote>(move |_, _| {
            notes_cl.store(true, Ordering::Release);
            ControlFlow::Continue(())
        })
        .event::<u32>(move |_, _| {
            events_cl.store(true, Ordering::Release);
            ControlFlow::Continue(())
        });

    // Retire the unused private actor via its owning `SessionRouter` drop to
    // prove `SessionRouter` ignores it whenever `session_endpoint` is present.
    let unused_private = WorkspaceActor::new().unwrap();
    {
        let tmp = closed_state();
        let f = tmp.client().filter().clone();
        drop(SessionRouter::new(
            Router::new(tmp, f),
            Arc::clone(&unused_private),
        ));
    }
    let mut service = SessionRouter::new(router, unused_private);

    async fn make_event<T: Send + 'static>(val: T) -> async_lsp::AnyEvent {
        struct Catcher(Arc<Mutex<Option<async_lsp::AnyEvent>>>);
        impl tower::Service<async_lsp::AnyRequest> for Catcher {
            type Response = Value;
            type Error = async_lsp::ResponseError;
            type Future = std::future::Ready<Result<Value, async_lsp::ResponseError>>;
            fn poll_ready(
                &mut self,
                _: &mut std::task::Context<'_>,
            ) -> std::task::Poll<Result<(), Self::Error>> {
                std::task::Poll::Ready(Ok(()))
            }
            fn call(&mut self, _: async_lsp::AnyRequest) -> Self::Future {
                std::future::ready(Ok(Value::Null))
            }
        }
        impl async_lsp::LspService for Catcher {
            fn notify(
                &mut self,
                _: async_lsp::AnyNotification,
            ) -> ControlFlow<async_lsp::Result<()>> {
                ControlFlow::Continue(())
            }
            fn emit(&mut self, event: async_lsp::AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
                *self.0.lock() = Some(event);
                ControlFlow::Break(Ok(()))
            }
        }
        let slot = Arc::new(Mutex::new(None));
        let (ml, sock) = async_lsp::MainLoop::new_server(|_| Catcher(Arc::clone(&slot)));
        sock.emit(val).unwrap();
        let _ = ml
            .run_buffered(futures::io::empty(), futures::io::sink())
            .await;
        slot.lock().take().unwrap()
    }

    let req = || {
        serde_json::from_value(json!({"id": 1, "method": "test/threadName", "params": null}))
            .unwrap()
    };
    let direct_thread: String = serde_json::from_value(service.call(req()).await.unwrap()).unwrap();
    assert_ne!(direct_thread, "vlie-workspace");
    let note = serde_json::from_value(json!({"method": "test/ping", "params": null})).unwrap();
    assert!(matches!(service.notify(note), ControlFlow::Continue(())));
    assert!(matches!(
        service.emit(make_event(7u32).await),
        ControlFlow::Continue(())
    ));
    assert!(notes.load(Ordering::Acquire) && events.load(Ordering::Acquire));

    // Attach a shared `WorkspaceActor` -> subsequent requests run on `vlie-workspace`.
    let shared_actor = WorkspaceActor::new().unwrap();
    endpoint.set_actor(Arc::clone(&shared_actor));
    let actor_thread: String = serde_json::from_value(service.call(req()).await.unwrap()).unwrap();
    assert_eq!(actor_thread, "vlie-workspace");
    drop(service);
    endpoint.detach();
    drop(shared_actor);
}

/// Rehoming `SessionEndpoint` to a different `WorkspaceActor` while a request
/// is suspended in `Dispatch::Waiting` for pending file operations rejects the
/// request with `ErrorCode::CONTENT_MODIFIED`.
#[tokio::test]
async fn rehomed_actor_during_waiting_file_operation_returns_content_modified() {
    let endpoint = SessionEndpoint::new(|_, _, _| Ok(()));
    let actor_one = WorkspaceActor::new().unwrap();
    let actor_two = WorkspaceActor::new().unwrap();
    endpoint.set_actor(Arc::clone(&actor_one));

    enum BeginBarrier {}
    impl Notification for BeginBarrier {
        type Params = serde_json::Value;
        const METHOD: LspNotificationMethod<'static> =
            LspNotificationMethod::Custom("test/beginBarrier");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let began = Arc::new(AtomicBool::new(false));
    let began_for_handler = Arc::clone(&began);
    let mut state2 = closed_state();
    endpoint.attach(&mut state2);
    let filter2 = state2.client().filter().clone();
    let mut router2 = Router::new(state2, filter2);
    router2
        .request::<gen_lsp_types::ShutdownRequest, _>(|_, ()| std::future::ready(Ok(())))
        .notification::<BeginBarrier>(move |state, _| {
            state.workspace.membership.begin_file_operations();
            began_for_handler.store(true, Ordering::Release);
            ControlFlow::Continue(())
        });
    let mut service = SessionRouter::new(router2, WorkspaceActor::new().unwrap());

    let begin_note =
        serde_json::from_value(json!({"method": "test/beginBarrier", "params": {}})).unwrap();
    assert!(matches!(
        service.notify(begin_note),
        ControlFlow::Continue(())
    ));
    assert!(
        began.load(Ordering::Acquire),
        "barrier notification must run"
    );
    let req =
        serde_json::from_value(json!({"id": 9, "method": "shutdown", "params": null})).unwrap();
    let waiting_future = service.call(req);

    // Rehome the endpoint to `actor_two` while the request waits on `actor_one`'s barrier,
    // then finish file operations on `actor_one` to wake `wait.ready()`.
    let finish_router = Arc::new(Mutex::new({
        let s = closed_state();
        let f = s.client().filter().clone();
        Router::new(s, f)
    }));
    endpoint.set_actor(Arc::clone(&actor_two));
    actor_one
        .turn(finish_router, |r| {
            vlie_lsp_session::disk_sync::sync_paths(r.state_mut(), std::iter::empty());
        })
        .unwrap();

    let err = waiting_future.await.unwrap_err();
    assert_eq!(err.code, ErrorCode::CONTENT_MODIFIED);
    assert_eq!(
        err.message,
        "workspace changed during file operations; retry the request"
    );

    drop(service);
    endpoint.detach();
    drop(actor_one);
    drop(actor_two);
}

/// `WorkspaceActor::open_buffers()` publishes connection-owned document versions
/// and text across open/change turns, and `SessionRouter::notify` / `emit`
/// return `ControlFlow::Break(Ok(()))` once the writer has closed.
#[tokio::test]
async fn open_buffers_publishes_snapshots_and_closed_writer_breaks_notify_and_emit() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("Snap.java");
    std::fs::write(&file_path, "class Snap {}\n").unwrap();
    let doc_uri = vlie_lsp_session::uri::from_path(&file_path);

    let actor = WorkspaceActor::new().unwrap();
    let state = closed_state();
    let conn_id = state.connection_id;
    let filter = state.client().filter().clone();
    let mut router = Router::new(state, filter);
    vlie_lsp_session::server::register_core(&mut router);
    let mut service = SessionRouter::new(router, Arc::clone(&actor));
    assert!(actor.open_buffers().is_empty());

    let open_note = serde_json::from_value(json!({
        "method": "textDocument/didOpen",
        "params": DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: doc_uri.clone(),
                language_id: gen_lsp_types::LanguageKind::Java,
                version: 3,
                text: "class Snap { int v = 3; }\n".to_owned(),
            }
        }
    }))
    .unwrap();
    assert!(matches!(
        service.notify(open_note),
        ControlFlow::Continue(())
    ));
    let published = actor.open_buffers();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].owner, conn_id);
    assert_eq!(published[0].path, Vfs::canonical_path(&file_path));
    assert_eq!(published[0].version, 3);
    assert_eq!(published[0].text.as_ref(), "class Snap { int v = 3; }\n");

    let change_note = serde_json::from_value(json!({
        "method": "textDocument/didChange",
        "params": DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                text_document_identifier: TextDocumentIdentifier { uri: doc_uri },
                version: 4,
            },
            content_changes: vec![
                TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                    TextDocumentContentChangeWholeDocument {
                        text: "class Snap { int v = 4; }\n".to_owned(),
                    },
                )
            ],
        }
    }))
    .unwrap();
    assert!(matches!(
        service.notify(change_note),
        ControlFlow::Continue(())
    ));
    assert_eq!(actor.open_buffers()[0].version, 4);
    assert_eq!(
        actor.open_buffers()[0].text.as_ref(),
        "class Snap { int v = 4; }\n"
    );

    // Dropping the owning private `SessionRouter` shuts down the actor, clears
    // its published buffer snapshot, and causes subsequent `notify`/`emit` on
    // that closed actor to return `ControlFlow::Break(Ok(()))`.
    drop(service);
    for _ in 0..200 {
        let probe = closed_state();
        let f = probe.client().filter().clone();
        if actor
            .turn(Arc::new(Mutex::new(Router::new(probe, f))), |_| ())
            .is_err()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(actor.open_buffers().is_empty());

    let closed_router = closed_state();
    let closed_filter = closed_router.client().filter().clone();
    let mut service = SessionRouter::new(Router::new(closed_router, closed_filter), actor);

    let post_note = serde_json::from_value(json!({"method": "initialized", "params": {}})).unwrap();
    assert!(matches!(
        service.notify(post_note),
        ControlFlow::Break(Ok(()))
    ));
    struct Catcher(Arc<Mutex<Option<async_lsp::AnyEvent>>>);
    impl tower::Service<async_lsp::AnyRequest> for Catcher {
        type Response = Value;
        type Error = async_lsp::ResponseError;
        type Future = std::future::Ready<Result<Value, async_lsp::ResponseError>>;
        fn poll_ready(
            &mut self,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Result<(), Self::Error>> {
            std::task::Poll::Ready(Ok(()))
        }
        fn call(&mut self, _: async_lsp::AnyRequest) -> Self::Future {
            std::future::ready(Ok(Value::Null))
        }
    }
    impl async_lsp::LspService for Catcher {
        fn notify(&mut self, _: async_lsp::AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
            ControlFlow::Continue(())
        }
        fn emit(&mut self, event: async_lsp::AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
            *self.0.lock() = Some(event);
            ControlFlow::Break(Ok(()))
        }
    }
    let slot = Arc::new(Mutex::new(None));
    let (ml, sock) = async_lsp::MainLoop::new_server(|_| Catcher(Arc::clone(&slot)));
    sock.emit(()).unwrap();
    let _ = ml
        .run_buffered(futures::io::empty(), futures::io::sink())
        .await;
    let ev = slot.lock().take().unwrap();
    assert!(matches!(service.emit(ev), ControlFlow::Break(Ok(()))));
}
