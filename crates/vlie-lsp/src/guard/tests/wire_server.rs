// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Run the server on a test wire with either an explicit budget or a scheduler.

use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};

use crate::router::Router;
use crate::server::ServerState;

use super::{UsageCollectionRunning, Wire};

impl Wire {
    /// A client of the server `serve` runs, on its own thread as
    /// `vlie lsp` runs it, with `extend` registering more handlers on its
    /// router.
    pub(crate) fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Wire {
        let (jobs, _) = vlie_analysis::resolve_jobs(None, None);
        let scheduler = crate::priority::scheduler(vlie_analysis::Jobs::pool(
            jobs.threads().min(vlie_analysis::Jobs::auto().threads()),
        ))
        .unwrap();
        Self::serve_with_scheduler(scheduler, extend)
    }

    /// [`Wire::serve`], with `priority` sizing the background request pool.
    pub(crate) fn serve_with_priority(
        priority: &crate::priority::PriorityLayer,
        extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
    ) -> Wire {
        let slots = priority.budget().slots();
        let jobs = slots.max(vlie_analysis::Jobs::auto().threads());
        let scheduler = vlie_common::scheduler::Scheduler::new(jobs, slots).unwrap();
        Self::serve_with_scheduler(scheduler, extend)
    }

    /// Serve test handlers on the same scheduler used by daemon sessions.
    pub(crate) fn serve_with_scheduler(
        scheduler: vlie_common::scheduler::Scheduler,
        extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
    ) -> Wire {
        Self::serve_on(
            crate::priority::PriorityLayer::shared(&scheduler),
            scheduler,
            extend,
        )
    }

    fn serve_on(
        priority: crate::priority::PriorityLayer,
        scheduler: vlie_common::scheduler::Scheduler,
        extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
    ) -> Wire {
        let (client_io, server_io) = tokio::io::duplex(1 << 20);
        let (server_read, server_write) = tokio::io::split(server_io);
        let spawned = std::thread::Builder::new()
            .stack_size(vlie_common::depth::stack_size())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a test runtime");
                let served = crate::serve_with_priority(
                    futures::io::BufReader::new(server_read.compat()),
                    server_write.compat_write(),
                    priority,
                    move |router, _| {
                        router.request::<UsageCollectionRunning, _>(|state, _| {
                            std::future::ready(Ok(state.workspace.usages.is_running()))
                        });
                        extend(router);
                    },
                    None,
                );
                let _ = runtime.block_on(scheduler.scope(
                    vlie_common::scheduler::Lane::Interactive,
                    vlie_common::context::scope_tasks(served),
                ));
            });
        assert!(spawned.is_ok(), "the server thread didn't start");
        Wire::over(client_io)
    }
}
