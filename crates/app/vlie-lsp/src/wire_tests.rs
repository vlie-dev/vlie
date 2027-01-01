// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Full-router wire harness and protocol/runtime tests exercising stateless LSP
//! feature handlers alongside `vlie-lsp-runtime`.

use std::ops::{Deref, DerefMut};

use crate::bridge::Client;
use crate::priority::PriorityLayer;
use crate::router::Router;
use crate::server::ServerState;

/// Full-router wrapper over [`vlie_lsp_runtime::guard::tests::Wire`] that
/// registers [`crate::register_handlers`] in addition to the core runtime.
pub(crate) struct Wire(vlie_lsp_runtime::guard::tests::Wire);

impl Wire {
    /// Attach to a server pipe assembled by the test.
    pub(crate) fn over(client_io: tokio::io::DuplexStream) -> Self {
        Self(vlie_lsp_runtime::guard::tests::Wire::over(client_io))
    }

    /// Captures notifications emitted by a standalone [`ServerState`].
    pub(crate) fn capture() -> (Client, Self) {
        let (client, inner) = vlie_lsp_runtime::guard::tests::Wire::capture();
        (client, Self(inner))
    }

    /// Serves the full LSP router on a dedicated thread, registering `extend`
    /// after [`crate::register_handlers`].
    pub(crate) fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Self {
        Self(vlie_lsp_runtime::guard::tests::Wire::serve(move |router| {
            crate::register_handlers(router);
            extend(router);
        }))
    }

    /// [`Wire::serve`] with an explicit background request budget.
    pub(crate) fn serve_with_priority(
        priority: &PriorityLayer,
        extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
    ) -> Self {
        Self(vlie_lsp_runtime::guard::tests::Wire::serve_with_priority(
            priority,
            move |router| {
                crate::register_handlers(router);
                extend(router);
            },
        ))
    }

    /// [`Wire::serve`] on a caller-supplied scheduler.
    pub(crate) fn serve_with_scheduler(
        scheduler: vlie_runtime::scheduler::Scheduler,
        extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
    ) -> Self {
        Self(vlie_lsp_runtime::guard::tests::Wire::serve_with_scheduler(
            scheduler,
            move |router| {
                crate::register_handlers(router);
                extend(router);
            },
        ))
    }
}

impl Deref for Wire {
    type Target = vlie_lsp_runtime::guard::tests::Wire;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Wire {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

mod bridge_tests;
mod cancellation_tests;
mod concurrency_tests;
mod delivery_batch_tests;
mod delivery_scope_tests;
mod document_tests;
mod lifecycle_tests;
mod partial_tests;
mod poison_tests;
mod priority_tests;
mod reference_retries;
mod router_tests;
mod usages_contention;
