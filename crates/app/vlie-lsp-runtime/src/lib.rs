// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language server runtime: [`server::ServerState`], workspace session actor,
//! snapshot executor, diagnostics push delivery, file watching, and workspace
//! synchronization.

#[cfg(test)]
use vlie_test_support as _;

pub mod delivery;
pub mod disk_sync;
pub mod document;
pub mod executor;
pub mod guard;
pub mod host_link;
pub mod idle;
pub mod poison;
pub mod priority;
pub mod refresh;
pub mod registration;
pub mod server;
pub mod session;
pub mod staleness;
pub mod sync;
pub mod usages;
pub mod watch;
pub mod window;
pub mod workspace;

#[cfg(test)]
mod diagnostics_tests;
#[cfg(test)]
mod edits_tests;
#[cfg(test)]
mod working_set_tests;

pub use host_link::HostLink;
pub use vlie_lsp_proto::{
    ServerError, bridge, cancellation, capabilities, concurrency, convert, diagnostics, edits,
    lifecycle, logging, panic_message, partial, position, protocol, recency, resolve, router,
    transport, uri,
};

use std::sync::Arc;

use async_lsp::client_monitor::ClientProcessMonitorLayer;
use async_lsp::panic::CatchUnwindLayer;
use async_lsp::tracing::TracingLayer;
use futures::{AsyncBufRead, AsyncWrite};
use tower::ServiceBuilder;

use crate::bridge::Client;
use crate::cancellation::SalsaCancellationLayer;
use crate::concurrency::ConcurrencyLayer;
use crate::lifecycle::{ExitStatus, LifecycleLayer};
use crate::partial::PartialResultsLayer;
use crate::priority::PriorityLayer;
use crate::router::Router;
use crate::server::ServerState;
use crate::transport::Session;

/// Builds a router with the core lifecycle and runtime handlers registered,
/// plus any extra feature handlers supplied by `register_extra`.
pub fn router_with(
    client: Client,
    register_extra: impl FnOnce(&mut Router<ServerState>),
) -> Router<ServerState> {
    let filter = client.filter().clone();
    let mut router = Router::new(ServerState::new(client), filter);
    server::register_core(&mut router);
    register_extra(&mut router);
    router
}

/// Serves one session with an explicit `priority` layer and `extend` hook.
///
/// # Errors
/// Returns an error when the transport or session runtime fails.
pub async fn serve_with_priority(
    input: impl AsyncBufRead + Unpin,
    output: impl AsyncWrite + Unpin,
    priority: PriorityLayer,
    extend: impl FnOnce(&mut Router<ServerState>, &Arc<session::WorkspaceActor>),
) -> Result<i32, ServerError> {
    logging::log_panics();
    let exit = ExitStatus::default();
    let lifecycle = LifecycleLayer::new(exit.clone());
    let private = session::WorkspaceActor::new()?;
    let (session, _) = Session::new(|client| {
        ServiceBuilder::new()
            .layer(TracingLayer::default())
            .layer(lifecycle)
            .layer(ClientProcessMonitorLayer::new(client.socket().clone()))
            .layer(PartialResultsLayer::new(client.clone()))
            .layer(CatchUnwindLayer::default())
            .layer(ConcurrencyLayer::new(&client))
            .layer(SalsaCancellationLayer::new(client.clone()))
            .layer(priority.clone())
            .service({
                let mut router = router_with(client, |_| {});
                router.state_mut().background = Some(priority.budget());
                extend(&mut router, &private);
                session::SessionRouter::new(router, private)
            })
    });
    session.run(input, output).await?;
    Ok(exit.code())
}

/// Serves one session scheduled on `scheduler` with `register_extra` registering
/// stateless feature handlers and `configure` customizing the initial state.
///
/// # Errors
/// Returns an error when the transport or session runtime fails.
pub async fn serve_scheduled(
    input: impl AsyncBufRead + Unpin,
    output: impl AsyncWrite + Unpin,
    scheduler: &vlie_runtime::scheduler::Scheduler,
    register_extra: impl FnOnce(&mut Router<ServerState>),
    configure: impl FnOnce(&mut ServerState, &Arc<session::WorkspaceActor>),
) -> Result<i32, ServerError> {
    scheduler
        .scope(
            vlie_runtime::scheduler::Lane::Interactive,
            vlie_runtime::context::scope_tasks(serve_with_priority(
                input,
                output,
                PriorityLayer::shared(scheduler),
                |router, writer| {
                    register_extra(router);
                    configure(router.state_mut(), writer);
                },
            )),
        )
        .await
}
