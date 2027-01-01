// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Adapter for remaining inline tests of this session crate instance.

use std::ops::{Deref, DerefMut};

use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_lsp_tests::wire::{UsageCollectionRunning, Wire as SharedWire};

use crate::bridge::Client;
use crate::router::Router;
use crate::server::ServerState;

pub(crate) struct Wire(SharedWire);

impl Wire {
    pub(crate) fn capture() -> (Client, Self) {
        let (client, wire) = SharedWire::capture();
        (client, Self(wire))
    }

    pub(crate) fn serve(extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static) -> Self {
        let (jobs, _) = vlie_analysis::resolve_jobs(None, None);
        let scheduler = vlie_lsp_scheduling::priority::scheduler(vlie_analysis::Jobs::pool(
            jobs.threads().min(vlie_analysis::Jobs::auto().threads()),
        ))
        .expect("a test scheduler");
        Self::serve_with_scheduler(scheduler, extend)
    }

    pub(crate) fn serve_with_scheduler(
        scheduler: vlie_runtime::scheduler::Scheduler,
        extend: impl FnOnce(&mut Router<ServerState>) + Send + 'static,
    ) -> Self {
        Self(SharedWire::with_server(move |server_io| async move {
            let (server_read, server_write) = tokio::io::split(server_io);
            let _ = crate::serve_scheduled(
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
        }))
    }
}

impl Deref for Wire {
    type Target = SharedWire;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Wire {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
