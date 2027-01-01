// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Wire tests over the public full-router boundary.

use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp_tests::wire::Wire;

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
mod registration_tests;
mod router_tests;
mod usages_contention;
mod window_tests;
mod workspace_protocol_tests;

fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Wire {
    Wire::serve(move |router| {
        vlie_lsp::register_handlers(router);
        extend(router);
    })
}

/// Serve the full router with an explicit background budget.
fn serve_with_priority(
    priority: &vlie_lsp_scheduling::priority::PriorityLayer,
    extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
) -> Wire {
    Wire::serve_with_priority(priority, move |router| {
        vlie_lsp::register_handlers(router);
        extend(router);
    })
}

/// Serve the full router on the supplied analysis scheduler.
fn serve_with_scheduler(
    scheduler: vlie_runtime::scheduler::Scheduler,
    extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
) -> Wire {
    Wire::serve_with_scheduler(scheduler, move |router| {
        vlie_lsp::register_handlers(router);
        extend(router);
    })
}
