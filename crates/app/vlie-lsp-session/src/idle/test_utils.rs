// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Query logging probes for LSP tests.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_salsa::VlieDatabase;

use super::rebuild_into;
use crate::server::ServerState;

/// The query events a database with logs recorded.
pub type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// Give `state` a database that logs the queries it runs, with the
/// same inputs, and return its log.
pub fn log_queries(state: &mut ServerState) -> Logs {
    let logs: Logs = Arc::new(Mutex::new(Some(Vec::new())));
    let hook = Arc::clone(&logs);
    rebuild_into(
        state,
        VlieDatabase::with_event_hook(move |event: salsa::Event| {
            if let salsa::EventKind::WillExecute { .. } = event.kind
                && let Some(logs) = hook.lock().as_mut()
            {
                logs.push(format!("Event: {event:?}"));
            }
        }),
    );
    logs
}
