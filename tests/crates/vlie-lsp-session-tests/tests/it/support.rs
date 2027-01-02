// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared server-state and wire helpers for `vlie-lsp-session` unit tests.

use vlie_lsp_protocol::diagnostics::FileReport;

/// Build a report with `n` empty diagnostics for delivery tests.
pub fn report(n: usize) -> FileReport {
    let items = vec![gen_lsp_types::Diagnostic::default(); n];
    let result_id = vlie_lsp_protocol::diagnostics::result_id(&items);
    FileReport {
        items,
        sources: Vec::new(),
        partial: false,
        result_id,
    }
}

pub mod state {
    use std::sync::Arc;
    use std::time::Duration;

    use parking_lot::Mutex;
    use vlie_lsp_memory::IdleTick;
    use vlie_lsp_protocol::bridge::Client;
    use vlie_lsp_protocol::capabilities::CapabilityFilter;
    use vlie_lsp_session::server::ServerState;
    use vlie_salsa::VlieDatabase;
    use vlie_test_mocks::lsp::Events;

    /// Recorded Salsa query events from an instrumented database.
    pub type Logs = Arc<Mutex<Option<Vec<String>>>>;

    /// Replace `state`'s database with a logged copy of its current inputs.
    pub fn log_queries(state: &mut ServerState) -> Logs {
        let logs: Logs = Arc::new(Mutex::new(Some(Vec::new())));
        vlie_lsp_session::idle::rebuild_into(state, VlieDatabase::with_logs(logs.clone()));
        logs
    }

    /// A client whose transport has ended.
    pub fn closed_client() -> Client {
        Client::closed(Arc::new(CapabilityFilter::new()))
    }

    /// A server whose client is gone, for tests that drive the state alone.
    pub fn closed_state() -> ServerState {
        ServerState::new(closed_client())
    }

    /// How many full parses `logs` recorded since the last call.
    pub fn full_parses(logs: &Logs) -> usize {
        let mut guard = logs.lock();
        let ran = guard.replace(Vec::new()).unwrap();
        ran.iter()
            .filter(|event| event.contains("full_cst("))
            .count()
    }

    /// Whether the idle ticker behind `ticks` still runs, on a paused clock.
    pub async fn tick_again(ticks: &mut Events<IdleTick>) -> bool {
        ticks.within(Duration::from_millis(1)).await;
        !ticks.within(Duration::from_secs(3)).await.is_empty()
    }

    /// How many jobs of `kind` the workspace of `state` has started.
    pub fn jobs_started(state: &ServerState, kind: &'static str) -> u64 {
        const MORE_THAN_A_TEST_STARTS: u64 = 1000;
        (1..MORE_THAN_A_TEST_STARTS)
            .find(|&generation| state.workspace.jobs.is_latest(kind, generation))
            .unwrap_or(0)
    }

    /// Finish the refresh collection window on `state`'s current revision.
    pub fn take_due(state: &mut ServerState) -> Vec<vlie_lsp_delivery::refresh::Feature> {
        let view = vlie_lsp_delivery::refresh::RefreshView {
            db: &state.workspace.db,
            open: &state.open,
            client: &state.client,
            mode: state.delivery.mode(),
        };
        vlie_lsp_delivery::refresh::take_due(&mut state.refresh, &view)
    }
}

pub mod wire {
    use std::future::Future;
    use std::time::Duration;

    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::Value;
    use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
    use vlie_lsp_protocol::router::Router;
    use vlie_lsp_session::server::ServerState;

    pub use vlie_test_mocks::lsp::Wire;
    pub use vlie_test_mocks::scheduling::hold_until_cancelled;

    const PATIENCE: Duration = Duration::from_secs(30);

    /// Test request reporting whether the latest usage collection runs.
    pub enum UsageCollectionRunning {}

    impl Request for UsageCollectionRunning {
        type Params = Value;
        type Result = bool;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/usageCollectionRunning");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// Start a `vlie-lsp-session` runtime at the other end of a [`Wire`],
    /// without linking `vlie-lsp` feature handlers.
    pub trait ServeWire: Sized {
        fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Self;

        fn serve_with_background(
            slots: usize,
            extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
        ) -> Self;

        fn serve_with_scheduler(
            scheduler: vlie_runtime::scheduler::Scheduler,
            extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
        ) -> Self;

        fn with_server<F, Fut>(serve: F) -> Self
        where
            F: FnOnce(tokio::io::DuplexStream) -> Fut + Send + 'static,
            Fut: Future<Output = ()>;

        fn wait_for_usage_collection(&mut self) -> impl Future<Output = ()>;
    }

    impl ServeWire for Wire {
        fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Wire {
            let (jobs, _) = vlie_analysis::resolve_jobs(None, None);
            let scheduler = vlie_lsp_scheduling::priority::scheduler(vlie_analysis::Jobs::pool(
                jobs.threads().min(vlie_analysis::Jobs::auto().threads()),
            ))
            .expect("the test analysis pool starts");
            Self::serve_with_scheduler(scheduler, extend)
        }

        fn serve_with_background(
            slots: usize,
            extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
        ) -> Wire {
            let jobs = slots.max(vlie_analysis::Jobs::auto().threads());
            let scheduler =
                vlie_runtime::scheduler::Scheduler::new(jobs, slots).expect("a test scheduler");
            Self::serve_with_scheduler(scheduler, extend)
        }

        fn serve_with_scheduler(
            scheduler: vlie_runtime::scheduler::Scheduler,
            extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
        ) -> Wire {
            Self::with_server(move |server_io| async move {
                let (server_read, server_write) = tokio::io::split(server_io);
                let _ = vlie_lsp_session::serve_scheduled(
                    futures::io::BufReader::new(server_read.compat()),
                    server_write.compat_write(),
                    &scheduler,
                    move |router| {
                        router.request::<UsageCollectionRunning, _>(|state, _| {
                            std::future::ready(Ok(state.workspace.usages.is_running()))
                        });
                        extend(router);
                    },
                    |state, _| {
                        state.set_workspace_cache_dir(crate::workspace_cache_dir());
                        crate::attach_daemon_session(state);
                    },
                )
                .await;
            })
        }

        fn with_server<F, Fut>(serve: F) -> Wire
        where
            F: FnOnce(tokio::io::DuplexStream) -> Fut + Send + 'static,
            Fut: Future<Output = ()>,
        {
            let (client_io, server_io) = tokio::io::duplex(1 << 20);
            let spawned = std::thread::Builder::new()
                .name("vlie-lsp-session-test".into())
                .stack_size(vlie_runtime::depth::stack_size())
                .spawn(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("a tokio runtime");
                    runtime.block_on(serve(server_io));
                });
            assert!(spawned.is_ok(), "the server thread didn't start");
            Wire::over(client_io)
        }

        async fn wait_for_usage_collection(&mut self) {
            tokio::time::timeout(PATIENCE, async {
                loop {
                    self.send_request(-1, "test/usageCollectionRunning", Value::Null)
                        .await;
                    let response = self.response(-1).await;
                    match response["result"].as_bool() {
                        Some(false) => break,
                        Some(true) => tokio::time::sleep(Duration::from_millis(5)).await,
                        None => panic!("missing usage collection status: {response}"),
                    }
                }
            })
            .await
            .expect("usage collection settled");
        }
    }
}
