// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Full-router wire harness for the feature-handler tests.

use std::ops::{Deref, DerefMut};
use vlie_lsp_tests::wire::ServeWire as _;

use vlie_lsp::bridge::Client;
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_runtime::scheduler::Scheduler;

/// Full-router wrapper over [`vlie_lsp_tests::wire::Wire`] that
/// registers [`vlie_lsp::register_handlers`] in addition to the core runtime.
pub(crate) struct Wire(vlie_lsp_tests::wire::Wire);

impl Wire {
    /// Captures notifications emitted by a standalone [`ServerState`].
    pub(crate) fn capture() -> (Client, Self) {
        let (client, inner) = vlie_lsp_tests::wire::Wire::capture();
        (client, Self(inner))
    }

    /// Serves the full LSP router on a dedicated thread, registering `extend`
    /// after [`vlie_lsp::register_handlers`].
    pub(crate) fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Self {
        Self(vlie_lsp_tests::wire::Wire::serve(move |router| {
            vlie_lsp::register_handlers(router);
            extend(router);
        }))
    }

    /// [`Wire::serve`], running its analysis on `scheduler`.
    pub(crate) fn serve_with_scheduler(
        scheduler: Scheduler,
        extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
    ) -> Self {
        Self(vlie_lsp_tests::wire::Wire::serve_with_scheduler(
            scheduler,
            move |router| {
                vlie_lsp::register_handlers(router);
                extend(router);
            },
        ))
    }
}

impl Deref for Wire {
    type Target = vlie_lsp_tests::wire::Wire;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Wire {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
