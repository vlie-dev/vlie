// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Run the server on a test wire with either a background budget or a scheduler.

use std::future::Future;
use std::time::Duration;

use serde_json::Value;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_lsp_protocol::router::Router;
use vlie_lsp_session::server::ServerState;

use super::{PATIENCE, UsageCollectionRunning, Wire};

/// Start the server at the other end of a [`Wire`].
pub trait ServeWire: Sized {
    /// A client of the server it runs, on its own thread as `vlie lsp`
    /// runs it, with `extend` registering more handlers on its router.
    fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Self;

    /// [`ServeWire::serve`], with `slots` permits for background requests
    /// and jobs.
    fn serve_with_background(
        slots: usize,
        extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
    ) -> Self;

    /// Serve test handlers on the same scheduler used by daemon sessions.
    fn serve_with_scheduler(
        scheduler: vlie_runtime::scheduler::Scheduler,
        extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
    ) -> Self;

    /// Start a server future on the dedicated test runtime.
    fn with_server<F, Fut>(serve: F) -> Self
    where
        F: FnOnce(tokio::io::DuplexStream) -> Fut + Send + 'static,
        Fut: Future<Output = ()>;

    /// Let index and usage refreshes settle before holding a snapshot.
    fn wait_for_usage_collection(&mut self) -> impl Future<Output = ()>;
}

impl ServeWire for Wire {
    fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Wire {
        let (jobs, _) = vlie_analysis::resolve_jobs(None, None);
        let scheduler = vlie_lsp_scheduling::priority::scheduler(vlie_analysis::Jobs::pool(
            jobs.threads().min(vlie_analysis::Jobs::auto().threads()),
        ))
        .expect("a test scheduler");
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
                |_, _| {},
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
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a test runtime");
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
