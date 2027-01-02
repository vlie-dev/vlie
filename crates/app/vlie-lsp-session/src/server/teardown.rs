// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The end of a session: what `shutdown` still writes, and what the session's
//! end stops.

use gen_lsp_types::ShutdownRequest;
use salsa::Database as _;
use vlie_salsa::VlieDatabase;

use super::ServerState;
use crate::guard::Update;
use vlie_lsp_execution::{Resuming, Snapshots};

/// Ends the session's work with the session, because the process may go on to
/// serve others: syncs and scans stop at their next check, and queries at
/// their next cancellation point.
impl Drop for ServerState {
    fn drop(&mut self) {
        if let Some(endpoint) = &self.session_endpoint {
            endpoint.detach();
        }
        self.window.cancel_progress();
        if self.workspace.db.outstanding_snapshots() == 0 {
            return;
        }
        self.before_db_mutation(Update::Reload);
        let mut db = std::mem::replace(&mut self.workspace.db, VlieDatabase::new());
        // Cancelling waits for the last snapshot to drop, which must not hold
        // up the session's end. A thread that can't start leaves the queries
        // to finish.
        let cancelling = std::thread::Builder::new()
            .name("vlie-lsp-cancel".to_owned())
            .spawn(move || db.trigger_cancellation());
        if let Err(e) = cancelling {
            tracing::debug!("the session's queries weren't cancelled: {e}");
        }
    }
}

impl ServerState {
    /// Persist usage stores on `shutdown` and prevent further background warming.
    pub fn flush_workspace_stores(
        &mut self,
    ) -> impl Future<Output = Result<(), async_lsp::ResponseError>> + Send + 'static + use<> {
        self.shutting_down = true;
        self.workspace.classpath_prefetch.cancel();
        // A server can be shut down after initialize but before initialized.
        // Its new workspace has no indexing job or stores to flush, and a
        // membership wait would never finish. An already started shared
        // workspace still needs its usual flush.
        let flush = self.workspace.started.then(|| {
            crate::executor::run_on_snapshot::<ShutdownRequest, _, _, _>(
                self,
                |state| {
                    let write = vlie_lsp_usage_collection::IndexWrite::new(
                        &state.workspace.usages,
                        &state.workspace.vfs,
                    );
                    Resuming(move |snapshots: &mut Snapshots| write.persist(snapshots))
                },
                vlie_lsp_scheduling::revisions::Reruns::AFTER_MEMBERSHIP,
                None,
            )
        });
        async move {
            if let Some(flush) = flush {
                flush.await
            } else {
                Ok(())
            }
        }
    }
}
