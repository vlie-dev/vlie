// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a process that serves many sessions reads from, and asks of, one of
//! them (`SPC-0755`).

use std::ops::ControlFlow;
use std::sync::Arc;
use vlie_lsp_memory::host_link::{HostLink, Relieve};

use crate::router::Router;
use crate::server::ServerState;

impl ServerState {
    /// Join the process that hosts this session: publish what it may inspect
    /// into `link`, and take its requests on the main loop.
    pub fn join_host(&mut self, link: Arc<HostLink>) {
        link.bind_client(self.client.clone());
        self.workspace.host = Some(link);
    }

    /// Publish the database's last measured memo bytes to the host.
    pub fn publish_memo_bytes(&self, bytes: usize) {
        if let Some(host) = &self.workspace.host {
            host.publish_memo_bytes(bytes);
        }
    }
}

/// Flush the memos a host asked for, unless work would be cancelled by it.
pub fn relieve(state: &mut ServerState) {
    let Some(link) = state.workspace.host.clone() else {
        return;
    };
    if !link.relief_pending() || crate::idle::busy(state) {
        return;
    }
    let flush = |state: &mut ServerState| {
        crate::idle::flush(state);
        vlie_salsa::memo_usage(&mut state.workspace.db).bytes
    };
    let bytes = if let Some((scheduler, _)) = vlie_runtime::scheduler::Scheduler::current() {
        let (pool, _) = scheduler.background();
        let Ok(permit) = pool.try_acquire_owned() else {
            // The host will ask again while its budget is exceeded.
            return;
        };
        let bytes = scheduler.install(vlie_runtime::scheduler::Lane::Background, || {
            let _permit = permit;
            flush(state)
        });
        vlie_runtime::memory::purge();
        scheduler.purge_workers();
        bytes
    } else {
        flush(state)
    };
    link.relieved();
    state.publish_memo_bytes(bytes);
}

/// Register the handler of a host's requests.
pub fn register(router: &mut Router<ServerState>) {
    router.event::<Relieve>(|state, Relieve| {
        relieve(state);
        ControlFlow::Continue(())
    });
}
