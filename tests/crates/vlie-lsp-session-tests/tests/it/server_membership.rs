// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::support::state::take_due;
use gen_lsp_types::{DidOpenTextDocumentParams, TextDocumentItem, TraceValue};
use serde_json::json;
use tokio::io::AsyncReadExt;
use tokio::sync::oneshot;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use vlie_lsp_delivery::refresh::Feature;
use vlie_lsp_memory::Action;
use vlie_lsp_memory::host_link::HostLink;
use vlie_lsp_protocol::uri;
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::membership::editor_name;
use vlie_lsp_session::server::{ServerState, register_core};
use vlie_salsa::AvailabilityLevel;
use vlie_vfs::Vfs;

use crate::support::state::{closed_state, tick_again};

fn name_of(params: serde_json::Value) -> String {
    editor_name(&serde_json::from_value(params).unwrap()).to_string()
}

fn open_doc(state: &mut ServerState, path: &Path, text: &str) {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(path),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: text.to_owned(),
        },
    });
}

/// Reattaching to a started workspace after its last editor leaves must
/// restore indexing, host relief routing and the idle ticker, even when
/// the new connection brings the identical root set.
#[tokio::test]
async fn watch_coverage_reattaches_orphaned_workspace() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::<HostLink>::default();
    let mut departed = closed_state();
    departed.join_host(host.clone());
    let (mut client_io, server_io) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(server_io);
    let (session, _) = vlie_lsp_session::transport::Session::new(|client| {
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        state.workspace.host = Some(host.clone());
        state
            .window
            .configure(Some(&TraceValue::Messages), false, false);
        state.roots = vec![root.path().to_path_buf()];
        state.connection_roots = Some(state.roots.clone());
        assert!(!state.register_connection());
        state.workspace.started = true;
        state.disconnect_connection();
        let old_generation = state.workspace.watch.generation();
        assert!(state.register_connection());
        assert!(state.workspace.watch.generation() > old_generation);
        host.request_relief();
        let mut router = Router::new(state, filter);
        // No indexing handler is needed: the reload queued its work,
        // and the idle and relief handlers can run against the idle DB.
        vlie_lsp_session::idle::register(&mut router);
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
    let mut received = Vec::new();
    let idle = tokio::time::timeout(Duration::from_secs(10), async {
        let mut buffer = [0; 1024];
        loop {
            let size = client_io.read(&mut buffer).await.unwrap();
            assert!(size > 0);
            received.extend_from_slice(&buffer[..size]);
            if String::from_utf8_lossy(&received).contains("idle memory flushed") {
                break;
            }
        }
    })
    .await;
    assert!(
        !host.relief_pending(),
        "host relief was not routed to the reattached editor"
    );
    assert!(host.memo_bytes().is_some());
    assert!(
        idle.is_ok(),
        "the reattached editor did not receive an idle tick"
    );
    running.abort();
}

/// REQ-4016, SPC-0260: an editor that leaves with the last open document
/// wakes the ticker of the workspace's leader, which a quiet period that ran
/// all its actions had parked, so the analysis of the document is released.
#[tokio::test(start_paused = true)]
async fn an_editor_that_leaves_a_parked_workspace_starts_a_new_quiet_period() {
    let (client, mut ticks, _wire) = vlie_test_mocks::lsp::Wire::capture_events();
    let mut leader = ServerState::new(client);
    leader.register_connection();
    vlie_lsp_session::idle::start(&mut leader);
    assert!(tick_again(&mut ticks).await, "the leader gets the ticks");

    let mut editor = closed_state();
    std::mem::swap(&mut leader.workspace, &mut editor.workspace);
    editor.register_connection();
    open_doc(&mut editor, Path::new("/w/A.java"), "class A {}");
    editor.workspace.idle.complete(Action::Sweep);
    editor.workspace.idle.complete(Action::Measure);
    editor.workspace.idle.park_if_finished();
    assert!(!tick_again(&mut ticks).await, "the ticker is parked");

    editor.disconnect_connection();
    assert!(editor.workspace.overlays.is_empty());
    assert!(tick_again(&mut ticks).await);
    let quiet = Instant::now() + Duration::from_secs(2);
    assert_eq!(editor.workspace.idle.due(quiet, false), Some(Action::Flush));
}

/// `SPC-0755`: the description a refused write shows for a session.
#[test]
fn a_session_is_named_by_its_editor_and_process() {
    for (params, name) in [
        (
            json!({"processId": 42, "clientInfo": {"name": "Neovim"}}),
            "Neovim (process 42)",
        ),
        (
            json!({"processId": null, "clientInfo": {"name": "Neo\u{1b}vim\n"}}),
            "Neovim",
        ),
        (
            json!({"processId": 7, "clientInfo": {"name": "\r\n"}}),
            "an editor (process 7)",
        ),
        (json!({"processId": null}), "an editor"),
    ] {
        let mut params = params;
        params["capabilities"] = json!({});
        assert_eq!(name_of(params.clone()), name, "{params}");
    }
}

/// Multi-connection `register_connection` preserves the first client's root
/// precedence, deduplicates overlapping folders, skips redundant reloads when
/// connection membership is unchanged, triggers a reload when the root union
/// changes on a started workspace, and formats `session_names` per connection.
#[tokio::test]
async fn register_connection_unions_roots_preserves_order_and_reloads_on_union_change() {
    let dir = tempfile::tempdir().unwrap();
    let root_a = dir.path().join("alpha");
    let root_b = dir.path().join("beta");
    std::fs::create_dir(&root_a).unwrap();
    std::fs::create_dir(&root_b).unwrap();

    let host = Arc::<HostLink>::default();
    let mut first = closed_state();
    first.join_host(Arc::clone(&host));
    first.roots = vec![root_a.clone()];
    first.connection_roots = Some(vec![root_a.clone()]);

    // Initial attach before `workspace.started` records membership without reloading.
    assert!(!first.register_connection());
    assert_eq!(first.workspace.clients_generation, 1);
    assert_eq!(first.workspace.root_generation, 1);
    assert_eq!(first.workspace.rebuilds.reloads(), 0);
    assert_eq!(host.roots(), vec![Vfs::canonical_path(&root_a)]);

    // Repeating `register_connection` with identical state is a no-op.
    assert!(!first.register_connection());
    assert_eq!(first.workspace.clients_generation, 1);
    assert_eq!(first.workspace.root_generation, 1);

    first.workspace.started = true;

    // Second connection introduces `root_b` alongside `root_a`: root union
    // grows in `[root_a, root_b]` order and triggers a workspace reload.
    let mut second = closed_state();
    std::mem::swap(&mut first.workspace, &mut second.workspace);
    second.roots = vec![root_b.clone(), root_a.clone()];
    second.connection_roots = Some(vec![root_b.clone(), root_a.clone()]);
    assert!(second.register_connection());
    assert_eq!(second.workspace.clients_generation, 2);
    assert_eq!(second.workspace.root_generation, 2);
    assert_eq!(second.workspace.rebuilds.reloads(), 1);
    assert_eq!(second.roots, vec![root_a.clone(), root_b.clone()]);
    assert_eq!(
        host.roots(),
        vec![Vfs::canonical_path(&root_a), Vfs::canonical_path(&root_b)]
    );

    let names = second.workspace.session_names();
    assert_eq!(names.len(), 2);
    assert!(names[&first.connection_id].ends_with(&format!("on {}", root_a.display())));
    assert!(names[&second.connection_id].ends_with(&format!(
        "on {}, {}",
        root_b.display(),
        root_a.display()
    )));

    // First connection taking a turn sees the new `clients_generation`, syncs
    // its `roots` view to the union, and does not reload again since the union stood.
    std::mem::swap(&mut first.workspace, &mut second.workspace);
    assert!(!first.register_connection());
    assert_eq!(first.roots, vec![root_a.clone(), root_b]);
    assert_eq!(first.workspace.rebuilds.reloads(), 1);

    // Second connection detaching and re-check on first connection shrinks the
    // root union back to `[root_a]` and triggers a reload.
    std::mem::swap(&mut first.workspace, &mut second.workspace);
    second.disconnect_connection();
    std::mem::swap(&mut first.workspace, &mut second.workspace);
    assert!(first.register_connection());
    assert_eq!(first.roots, vec![root_a.clone()]);
    assert_eq!(first.workspace.root_generation, 3);
    assert_eq!(first.workspace.rebuilds.reloads(), 2);
    assert_eq!(host.roots(), vec![Vfs::canonical_path(&root_a)]);
}

/// `disconnect_connection` closes only the departing connection's open
/// overlays, preserving another connection's unsaved overlay on both shared
/// and exclusive documents, and `remap_open_documents` updates open `FileId`s
/// after a workspace reload.
#[tokio::test]
async fn disconnect_connection_closes_owned_overlays_and_remap_updates_reloaded_ids() {
    let dir = tempfile::tempdir().unwrap();
    let shared_path = dir.path().join("Shared.java");
    let peer_only = dir.path().join("PeerOnly.java");
    std::fs::write(&shared_path, "class Shared { int disk; }\n").unwrap();
    std::fs::write(&peer_only, "class PeerOnly { int disk; }\n").unwrap();

    let mut leader = closed_state();
    leader.roots = vec![dir.path().to_path_buf()];
    leader.connection_roots = Some(leader.roots.clone());
    leader.register_connection();

    let mut peer = closed_state();
    std::mem::swap(&mut leader.workspace, &mut peer.workspace);
    peer.roots = vec![dir.path().to_path_buf()];
    peer.connection_roots = Some(peer.roots.clone());
    peer.register_connection();
    open_doc(&mut peer, &peer_only, "class PeerOnly { int peer; }\n");
    open_doc(&mut peer, &shared_path, "class Shared { int peer; }\n");

    std::mem::swap(&mut leader.workspace, &mut peer.workspace);
    open_doc(&mut leader, &shared_path, "class Shared { int leader; }\n");
    std::mem::swap(&mut leader.workspace, &mut peer.workspace);

    let gen_before = peer.workspace.clients_generation;
    peer.disconnect_connection();
    assert!(peer.open.is_empty());
    assert_eq!(peer.synced_clients_generation, None);
    assert_eq!(peer.workspace.clients_generation, gen_before + 1);

    std::mem::swap(&mut leader.workspace, &mut peer.workspace);
    let shared_id = leader.workspace.vfs.lookup(&shared_path).unwrap();
    let peer_id = leader.workspace.vfs.lookup(&peer_only).unwrap();
    assert!(
        leader.workspace.vfs.has_overlay(shared_id),
        "leader's overlay on Shared.java must survive peer disconnect"
    );
    assert_eq!(
        leader.workspace.vfs.content(shared_id).as_ref(),
        "class Shared { int leader; }\n"
    );
    assert!(
        !leader.workspace.vfs.has_overlay(peer_id),
        "peer's exclusive overlay must be removed on disconnect"
    );
    assert_eq!(
        leader.workspace.vfs.content(peer_id).as_ref(),
        "class PeerOnly { int disk; }\n"
    );

    // If a reload happens while `leader.workspace` is lent to another connection,
    // `leader.remap_open_documents()` updates `leader.open` to the new FileId.
    let mut third = closed_state();
    std::mem::swap(&mut leader.workspace, &mut third.workspace);
    third.register_connection();
    third.reload();
    let reloaded_shared_id = third.workspace.vfs.lookup(&shared_path).unwrap();
    assert_ne!(reloaded_shared_id, shared_id);
    std::mem::swap(&mut leader.workspace, &mut third.workspace);

    assert_eq!(leader.open_document(&shared_path).unwrap().file, shared_id);
    leader.remap_open_documents();
    assert_eq!(
        leader.open_document(&shared_path).unwrap().file,
        reloaded_shared_id
    );
    assert_eq!(
        leader.synced_reloads,
        Some(leader.workspace.rebuilds.reloads())
    );
}

/// Disconnecting the current leader elects the lowest remaining `connection_id`
/// as the new leader and emits `RehomeWorkspace` to it; `notify_peers` wakes
/// peer connections only when `availability` or `db_mutations` changed.
#[tokio::test]
async fn leader_handoff_elects_min_connection_id_and_notify_peers_broadcasts_changes() {
    use vlie_lsp_session::session::{SessionRouter, WorkspaceActor};

    let actor = WorkspaceActor::new().unwrap();
    let host = Arc::<HostLink>::default();

    let (io_low, srv_low) = tokio::io::duplex(1 << 16);
    let (r_low, w_low) = tokio::io::split(srv_low);
    let (io_high, srv_high) = tokio::io::duplex(1 << 16);
    let (r_high, w_high) = tokio::io::split(srv_high);

    enum Probe {
        Id(oneshot::Sender<u64>),
        CheckPeer(oneshot::Sender<(u64, bool)>),
    }

    let build_peer = |actor: Arc<WorkspaceActor>| {
        move |client: vlie_lsp_session::bridge::Client| {
            let filter = client.filter().clone();
            filter.set_client(json!({
                "workspace": {"semanticTokens": {"refreshSupport": true}}
            }));
            let mut router = Router::new(ServerState::new(client), filter);
            register_core(&mut router);
            router.event::<Probe>(|state, probe| {
                match probe {
                    Probe::Id(reply) => {
                        let _ = take_due(state);
                        let _ = reply.send(state.connection_id);
                    }
                    Probe::CheckPeer(reply) => {
                        let reloads = state.workspace.rebuilds.reloads();
                        let refreshed = take_due(state).contains(&Feature::SemanticTokens);
                        let _ = reply.send((reloads, refreshed));
                    }
                }
                ControlFlow::Continue(())
            });
            SessionRouter::new(router, actor)
        }
    };

    // Create a closed initial leader first, then `low_peer`, then `high_peer`
    // so `leader_id < low_id < high_id`, and all three share `actor`!
    let mut leader_state = closed_state();
    leader_state.join_host(Arc::clone(&host));
    let leader_filter = leader_state.client().filter().clone();
    let leader_router = Arc::new(parking_lot::Mutex::new(Router::new(
        leader_state,
        leader_filter,
    )));
    let leader_id = actor
        .turn(leader_router.clone(), |router| {
            router.state_mut().workspace.started = true;
            router.state().connection_id
        })
        .unwrap();

    let (sess_low, client_low) =
        vlie_lsp_session::transport::Session::new(build_peer(Arc::clone(&actor)));
    let (sess_high, client_high) =
        vlie_lsp_session::transport::Session::new(build_peer(Arc::clone(&actor)));
    let task_low = tokio::spawn(async move {
        let _ = sess_low
            .run(
                futures::io::BufReader::new(r_low.compat()),
                w_low.compat_write(),
            )
            .await;
    });
    let task_high = tokio::spawn(async move {
        let _ = sess_high
            .run(
                futures::io::BufReader::new(r_high.compat()),
                w_high.compat_write(),
            )
            .await;
    });

    // Attach `high` before `low` so insertion order differs from ID order.
    let (tx_h, rx_h) = oneshot::channel();
    client_high.emit(Probe::Id(tx_h)).unwrap();
    let high_id = rx_h.await.unwrap();

    let (tx_l, rx_l) = oneshot::channel();
    client_low.emit(Probe::Id(tx_l)).unwrap();
    let low_id = rx_l.await.unwrap();
    assert!(leader_id < low_id && low_id < high_id);

    // 1. A turn on `leader_router` that mutates nothing notifies neither peer.
    actor.turn(leader_router.clone(), |_| {}).unwrap();
    let (tx, rx) = oneshot::channel();
    client_low.emit(Probe::CheckPeer(tx)).unwrap();
    assert_eq!(rx.await.unwrap(), (0, false));

    // 2. A turn on `leader_router` that bumps `db_mutations` & `availability`
    //    calls `notify_peers`, queueing `PeerChanged` on both `low` and `high`.
    actor
        .turn(leader_router.clone(), |router| {
            let state = router.state_mut();
            state
                .workspace
                .db
                .set_availability(AvailabilityLevel::FullSemantic);
            state.before_db_mutation(Update::Document);
        })
        .unwrap();
    for peer in [&client_low, &client_high] {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let (tx, rx) = oneshot::channel();
                peer.emit(Probe::CheckPeer(tx)).unwrap();
                if rx.await.unwrap().1 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("peer received PeerChanged refresh");
    }

    // 3. Disconnecting the initial leader elects `min(low_id, high_id) == low_id`,
    //    rebinds `HostLink` to `low`, and emits `RehomeWorkspace` (reloading!).
    actor
        .turn(leader_router, |router| {
            router.state_mut().disconnect_connection();
        })
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (tx, rx) = oneshot::channel();
            client_low.emit(Probe::CheckPeer(tx)).unwrap();
            if rx.await.unwrap().0 >= 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("new leader low_id received RehomeWorkspace and reloaded");

    drop(actor);
    drop((io_low, io_high));
    let _ = (task_low.await, task_high.await);
}

/// Closing a non-leader peer with exclusive workspace folders emits
/// `PeerChanged` to the surviving idle leader, driving its root-shrink reload
/// automatically without any manual `register_connection` call.
#[tokio::test]
async fn idle_leader_reloads_when_nonleader_with_exclusive_root_disconnects() {
    use std::ops::ControlFlow;
    use tokio::sync::oneshot;
    use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
    use vlie_lsp_session::router::Router;
    use vlie_lsp_session::session::{SessionRouter, WorkspaceActor};

    enum InspectLeader {
        State(oneshot::Sender<(Vec<PathBuf>, u64, u64)>),
    }

    let dir = tempfile::tempdir().unwrap();
    let root_a = Vfs::canonical_path(&dir.path().join("a"));
    let root_b = Vfs::canonical_path(&dir.path().join("b"));
    std::fs::create_dir_all(&root_a).unwrap();
    std::fs::create_dir_all(&root_b).unwrap();

    let actor = WorkspaceActor::new().unwrap();
    let endpoint_leader = vlie_lsp_session::session::SessionEndpoint::new(|_, _, _| Ok(()));
    endpoint_leader.set_actor(Arc::clone(&actor));
    let endpoint_peer = vlie_lsp_session::session::SessionEndpoint::new(|_, _, _| Ok(()));
    endpoint_peer.set_actor(Arc::clone(&actor));

    let root_a_init = root_a.clone();
    let ep_leader = Arc::clone(&endpoint_leader);
    let (io_leader, server_leader) = tokio::io::duplex(1 << 14);
    let (r_leader, w_leader) = tokio::io::split(server_leader);
    let (sess_leader, client_leader) = vlie_lsp_session::transport::Session::new({
        let actor = Arc::clone(&actor);
        move |client| {
            let mut state = ServerState::new(client);
            ep_leader.attach(&mut state);
            state.roots = vec![root_a_init.clone()];
            state.connection_roots = Some(vec![root_a_init]);
            state.workspace.started = true;
            let filter = state.client.filter().clone();
            let mut router = Router::new(state, filter);
            vlie_lsp_session::server::register_core(&mut router);
            router.event::<InspectLeader>(|state, InspectLeader::State(tx)| {
                let _ = tx.send((
                    state.roots.clone(),
                    state.workspace.root_generation,
                    state.workspace.rebuilds.reloads(),
                ));
                ControlFlow::Continue(())
            });
            SessionRouter::new(router, actor)
        }
    });
    let task_leader = tokio::spawn(async move {
        let _ = sess_leader
            .run(
                futures::io::BufReader::new(r_leader.compat()),
                w_leader.compat_write(),
            )
            .await;
    });

    // Establish leader on `[root_a]`.
    let (tx, rx) = oneshot::channel();
    client_leader.emit(InspectLeader::State(tx)).unwrap();
    let (roots_initial, gen_initial, reloads_initial) = rx.await.unwrap();
    assert_eq!(roots_initial, vec![root_a.clone()]);

    // Attach a non-leader peer bringing exclusive `root_b` onto the shared actor.
    let mut peer_state = closed_state();
    endpoint_peer.attach(&mut peer_state);
    peer_state.roots = vec![root_b.clone()];
    peer_state.connection_roots = Some(vec![root_b.clone()]);
    let peer_filter = peer_state.client.filter().clone();
    let peer_router = Arc::new(parking_lot::Mutex::new(Router::new(
        peer_state,
        peer_filter,
    )));
    actor.turn(Arc::clone(&peer_router), |_| ()).unwrap();

    // Leader now sees `[root_a, root_b]` (union grew).
    let (tx, rx) = oneshot::channel();
    client_leader.emit(InspectLeader::State(tx)).unwrap();
    let (roots_grown, gen_grown, reloads_grown) = rx.await.unwrap();
    assert_eq!(roots_grown, vec![root_a.clone(), root_b]);
    assert!(gen_grown > gen_initial);
    assert!(reloads_grown > reloads_initial);

    // Disconnect the peer while keeping the leader completely idle (no manual
    // `register_connection` call!). `disconnect_connection` must emit
    // `PeerChanged { level: false }` to the leader, whose transport loop runs a
    // turn that shrinks `roots` back to `[root_a]` and triggers a reload.
    actor
        .turn(peer_router, |router| {
            router.state_mut().disconnect_connection();
        })
        .unwrap();

    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (tx, rx) = oneshot::channel();
            client_leader.emit(InspectLeader::State(tx)).unwrap();
            let (roots_now, gen_now, reloads_now) = rx.await.unwrap();
            if roots_now == vec![root_a.clone()]
                && gen_now > gen_grown
                && reloads_now > reloads_grown
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("idle leader must shrink roots and reload via PeerChanged after peer disconnects");

    endpoint_peer.detach();
    endpoint_leader.detach();
    drop(io_leader);
    drop(actor);
    let _ = task_leader.await;
}
