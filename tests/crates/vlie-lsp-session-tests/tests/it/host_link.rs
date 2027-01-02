// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gen_lsp_types::{DidOpenTextDocumentParams, TextDocumentItem};
use tokio::sync::oneshot;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_lsp_memory::Action;
use vlie_lsp_memory::host_link::HostLink;
use vlie_lsp_session::host_link::relieve;
use vlie_lsp_session::idle::tick;
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::{ServerState, register_core};
use vlie_lsp_session::uri;
use vlie_vfs::Vfs;

use crate::support::state::{closed_state, full_parses, log_queries};

#[tokio::test]
async fn host_relief_waits_for_background_admission() {
    use vlie_runtime::scheduler::{Lane, Scheduler};

    let scheduler = Scheduler::new(2, 1).unwrap();
    let _entered = scheduler.enter(Lane::Interactive);
    let permit = scheduler.background().0.try_acquire_owned().unwrap();
    let mut state = closed_state();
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
    let mut state = closed_state();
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

/// `publish_memo_bytes` is a safe no-op without a host link, publishes explicit
/// byte measurements after `join_host`, and updates automatically when the
/// idle `Action::Measure` tier inspects the Salsa database.
#[tokio::test]
async fn join_host_and_memo_byte_publication_track_explicit_and_idle_measurements() {
    let mut state = closed_state();
    // Safe no-op before joining a host.
    state.publish_memo_bytes(1024);
    assert!(state.workspace.host.is_none());

    let link = Arc::<HostLink>::default();
    state.join_host(Arc::clone(&link));
    assert_eq!(link.memo_bytes(), None);

    state.publish_memo_bytes(8192);
    assert_eq!(link.memo_bytes(), Some(8192));

    // Open and analyze a file, clear open markers so closed-file tiers run,
    // then advance through `Flush` and `Measure`.
    let path = Path::new("/host/A.java");
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(path),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: "class A { int x = 1; }\n".to_owned(),
        },
    });
    state.open.clear();
    state.workspace.overlays = Default::default();
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();

    let start = Instant::now();
    state.workspace.idle.active(start);
    state.publish_memo_bytes(0);
    assert_eq!(link.memo_bytes(), Some(0));

    let after_measure = start + Duration::from_secs(300);
    assert_eq!(tick(&mut state, after_measure), Some(Action::Flush));
    assert_eq!(tick(&mut state, after_measure), Some(Action::Measure));
    let measured = link.memo_bytes().unwrap();
    assert!(
        measured > 0,
        "Action::Measure must publish nonzero database memo bytes to HostLink"
    );
}

/// Over a live session router, `link.request_relief()` triggers a soft flush on
/// the bound leader connection (evicting bounded LRU memos down to one entry
/// and clearing retained diagnostics), deduplicates further requests while the
/// budget remains exceeded, and flushes again once `budget_held()` resets it.
#[tokio::test]
async fn relief_request_triggers_soft_flush_on_leader_and_deduplicates_until_budget_held() {
    enum Probe {
        SeedAndWarm(oneshot::Sender<usize>),
        CheckAfterRelief(oneshot::Sender<(bool, usize)>),
    }

    let link = Arc::<HostLink>::default();
    let link_for_server = Arc::clone(&link);
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp_session::transport::Session::new(move |client| {
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        state.join_host(link_for_server);
        let paths = [
            ("/host/One.java", "class One { int f() { return 1; } }\n"),
            ("/host/Two.java", "class Two { int f() { return 2; } }\n"),
            (
                "/host/Three.java",
                "class Three { int f() { return 3; } }\n",
            ),
        ];
        let mut files = Vec::new();
        for (p, text) in paths {
            state.did_open(DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri: uri::from_path(Path::new(p)),
                    language_id: gen_lsp_types::LanguageKind::Java,
                    version: 1,
                    text: text.to_owned(),
                },
            });
            files.push(state.open_document(Path::new(p)).unwrap().file);
        }
        let logs = log_queries(&mut state);
        let mut router = Router::new(state, filter);
        vlie_lsp_session::idle::register(&mut router);
        router.event::<Probe>(move |state, probe| {
            match probe {
                Probe::SeedAndWarm(reply) => {
                    for &file in &files {
                        let source = state.workspace.db.lookup_file(file).unwrap();
                        let _ = vlie_analysis::all_diagnostics(&state.workspace.db, source);
                    }
                    let parsed = full_parses(&logs);
                    let level = state.workspace.db.availability();
                    let report = vlie_analysis::UnitReport {
                        unit: state.workspace.db.lookup_file(files[0]).unwrap(),
                        diagnostics: Arc::from([]),
                        elapsed: Duration::ZERO,
                        partial: false,
                        capped: false,
                    };
                    let (id, prepared) =
                        vlie_ide_diagnostic_reports::DiagnosticCache::prepare_report(
                            &state.workspace.db,
                            &report,
                        );
                    state
                        .workspace
                        .diagnostics
                        .lock()
                        .insert_prepared(id, prepared, level);
                    let _ = reply.send(parsed);
                }
                Probe::CheckAfterRelief(reply) => {
                    let cache_empty = state.workspace.diagnostics.lock().is_empty();
                    for &file in &files {
                        let source = state.workspace.db.lookup_file(file).unwrap();
                        let _ = vlie_analysis::all_diagnostics(&state.workspace.db, source);
                    }
                    let reparsed = full_parses(&logs);
                    let _ = reply.send((cache_empty, reparsed));
                }
            }
            ControlFlow::Continue(())
        });
        router
    });
    let running = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(read.compat()),
                write.compat_write(),
            )
            .await;
    });

    // Wait for initial open publish jobs to finish before warming.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (warm_tx, warm_rx) = oneshot::channel();
    client.emit(Probe::SeedAndWarm(warm_tx)).unwrap();
    assert_eq!(warm_rx.await.unwrap(), 3);

    link.request_relief();
    tokio::time::timeout(Duration::from_secs(10), async {
        while link.relief_pending() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("leader relieved host memory pressure");
    assert!(link.memo_bytes().is_some());

    let (check_tx, check_rx) = oneshot::channel();
    client.emit(Probe::CheckAfterRelief(check_tx)).unwrap();
    let (cache_empty, reparsed) = check_rx.await.unwrap();
    assert!(cache_empty, "soft flush must clear DiagnosticCache");
    assert_eq!(reparsed, 2, "soft flush keeps 1 LRU memo and reparses 2");

    // Repeated relief request before `budget_held()` is ignored (`Relief::Given`).
    link.request_relief();
    assert!(!link.relief_pending());

    // Once the host's budget holds again, a subsequent spike requests a new flush.
    link.budget_held();
    link.request_relief();
    tokio::time::timeout(Duration::from_secs(10), async {
        while link.relief_pending() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("second relief cycle completed after budget_held");

    drop(client_io);
    let _ = running.await;
}

/// Non-leader peers publish the union of workspace roots into `HostLink`
/// without stealing `Relieve` routing from the leader, and disconnecting the
/// leader hands `HostLink` relief routing over to the surviving peer.
#[tokio::test]
async fn non_leader_preserves_leader_routing_and_disconnect_hands_off_host_link() {
    let dir = tempfile::tempdir().unwrap();
    let root_a = dir.path().join("a");
    let root_b = dir.path().join("b");
    std::fs::create_dir(&root_a).unwrap();
    std::fs::create_dir(&root_b).unwrap();

    let link = Arc::<HostLink>::default();

    // Start two live connections that share one `WorkspaceData`:
    // Connection 1 is the initial leader on `root_a`; Connection 2 is a peer on `root_b`.
    let (io1, srv1) = tokio::io::duplex(1 << 16);
    let (r1, w1) = tokio::io::split(srv1);
    let (io2, srv2) = tokio::io::duplex(1 << 16);
    let (r2, w2) = tokio::io::split(srv2);

    let shared = Arc::new(parking_lot::Mutex::new(Some(
        vlie_lsp_session::server::WorkspaceData::default(),
    )));

    enum Turn {
        InitLeader(Arc<HostLink>, std::path::PathBuf, oneshot::Sender<u64>),
        AttachPeer(std::path::PathBuf, oneshot::Sender<u64>),
        DisconnectLeader(oneshot::Sender<()>),
        TakeWorkspace(oneshot::Sender<()>),
        ParkWorkspace(oneshot::Sender<()>),
    }

    let make_service =
        |slot: Arc<parking_lot::Mutex<Option<vlie_lsp_session::server::WorkspaceData>>>| {
            move |client: vlie_lsp_session::bridge::Client| {
                let filter = client.filter().clone();
                let mut router = Router::new(ServerState::new(client), filter);
                register_core(&mut router);
                router.event::<Turn>(move |state, turn| {
                    match turn {
                        Turn::InitLeader(host, root, reply) => {
                            state.workspace = slot.lock().take().unwrap();
                            state.join_host(host);
                            state.roots = vec![root];
                            state.connection_roots = Some(state.roots.clone());
                            state.register_connection();
                            state.workspace.started = true;
                            let id = state.connection_id;
                            *slot.lock() = Some(std::mem::take(&mut state.workspace));
                            let _ = reply.send(id);
                        }
                        Turn::AttachPeer(root, reply) => {
                            state.workspace = slot.lock().take().unwrap();
                            state.roots = vec![root];
                            state.connection_roots = Some(state.roots.clone());
                            // Register peer before marking started=true would reload, or with
                            // started=false during attach so no background disk scan races the swap.
                            state.workspace.started = false;
                            state.register_connection();
                            state.workspace.started = true;
                            let id = state.connection_id;
                            *slot.lock() = Some(std::mem::take(&mut state.workspace));
                            let _ = reply.send(id);
                        }
                        Turn::TakeWorkspace(reply) => {
                            state.workspace = slot.lock().take().unwrap();
                            let _ = reply.send(());
                        }
                        Turn::ParkWorkspace(reply) => {
                            *slot.lock() = Some(std::mem::take(&mut state.workspace));
                            let _ = reply.send(());
                        }
                        Turn::DisconnectLeader(reply) => {
                            state.disconnect_connection();
                            *slot.lock() = Some(std::mem::take(&mut state.workspace));
                            let _ = reply.send(());
                        }
                    }
                    ControlFlow::Continue(())
                });
                router
            }
        };

    let (sess1, client1) = vlie_lsp_session::transport::Session::new(make_service(shared.clone()));
    let (sess2, client2) = vlie_lsp_session::transport::Session::new(make_service(shared.clone()));
    let task1 = tokio::spawn(async move {
        let _ = sess1
            .run(futures::io::BufReader::new(r1.compat()), w1.compat_write())
            .await;
    });
    let task2 = tokio::spawn(async move {
        let _ = sess2
            .run(futures::io::BufReader::new(r2.compat()), w2.compat_write())
            .await;
    });

    let (tx, rx) = oneshot::channel();
    client1
        .emit(Turn::InitLeader(Arc::clone(&link), root_a.clone(), tx))
        .unwrap();
    let leader_id = rx.await.unwrap();
    assert_eq!(link.roots(), vec![Vfs::canonical_path(&root_a)]);

    let (tx, rx) = oneshot::channel();
    client2.emit(Turn::AttachPeer(root_b.clone(), tx)).unwrap();
    let peer_id = rx.await.unwrap();
    assert_ne!(leader_id, peer_id);
    assert_eq!(
        link.roots(),
        vec![Vfs::canonical_path(&root_a), Vfs::canonical_path(&root_b)]
    );

    // Give Connection 1 (still leader!) the workspace and verify `request_relief`
    // routes to Connection 1, not Connection 2.
    let (tx, rx) = oneshot::channel();
    client1.emit(Turn::TakeWorkspace(tx)).unwrap();
    rx.await.unwrap();
    link.request_relief();
    tokio::time::timeout(Duration::from_secs(10), async {
        while link.relief_pending() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("relief still routed to original leader after peer attached");

    // Disconnect Connection 1 -> leadership and `HostLink` rebind to Connection 2!
    link.budget_held();
    let (tx, rx) = oneshot::channel();
    client1.emit(Turn::DisconnectLeader(tx)).unwrap();
    rx.await.unwrap();
    drop(io1);
    let _ = task1.await;

    let (tx, rx) = oneshot::channel();
    client2.emit(Turn::TakeWorkspace(tx)).unwrap();
    rx.await.unwrap();
    // Settle any reload indexing state so `!busy(state)` holds on Connection 2.
    link.request_relief();
    tokio::time::timeout(Duration::from_secs(10), async {
        while link.relief_pending() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("relief handed off and completed on surviving peer leader");
    assert!(link.memo_bytes().is_some());

    let (tx, rx) = oneshot::channel();
    client2.emit(Turn::ParkWorkspace(tx)).unwrap();
    rx.await.unwrap();
    drop(io2);
    let _ = task2.await;
}
