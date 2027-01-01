// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use vlie_lsp_session::server::membership::editor_name;
use vlie_lsp_session::server::ServerState;

fn name_of(params: serde_json::Value) -> String {
    editor_name(&serde_json::from_value(params).unwrap()).to_string()
}

/// Reattaching to a started workspace after its last editor leaves must
/// restore indexing, host relief routing and the idle ticker, even when
/// the new connection brings the identical root set.
#[tokio::test]
async fn watch_coverage_reattaches_orphaned_workspace() {
    use std::{sync::Arc, time::Duration};
    use tokio::io::AsyncReadExt;
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

    let root = tempfile::tempdir().unwrap();
    let host = Arc::<vlie_lsp_memory::host_link::HostLink>::default();
    let mut departed = vlie_lsp_tests::state::closed_state();
    departed.join_host(host.clone());
    let (mut client_io, server_io) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(server_io);
    let (session, _) = vlie_lsp_session::transport::Session::new(|client| {
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        state.workspace.host = Some(host.clone());
        state
            .window
            .configure(Some(&gen_lsp_types::TraceValue::Messages), false, false);
        state.roots = vec![root.path().to_path_buf()];
        state.connection_roots = Some(state.roots.clone());
        assert!(!state.register_connection());
        state.workspace.started = true;
        state.disconnect_connection();
        let old_generation = state.workspace.watch.generation();
        assert!(state.register_connection());
        assert!(state.workspace.watch.generation() > old_generation);
        host.request_relief();
        let mut router = vlie_lsp_session::router::Router::new(state, filter);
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
