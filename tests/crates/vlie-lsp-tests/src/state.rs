// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Construct a server state for tests that drive it without a wire.

use std::sync::Arc;

use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_session::server::ServerState;

/// A client whose transport has ended.
pub fn closed_client() -> Client {
    Client::closed(Arc::new(CapabilityFilter::new()))
}

/// A server whose client is gone, for tests that drive the state alone.
pub fn closed_state() -> ServerState {
    ServerState::new(closed_client())
}

/// How many full parses `logs` recorded since the last call. Salsa's
/// memory report counts an evicted memo as a memo, because eviction
/// drops the value and keeps the dependencies, so a recomputed parse is
/// what shows the value went. The log is the test's own database's,
/// so a test running beside it parses nothing into it.
pub fn full_parses(logs: &vlie_lsp_session::idle::test_utils::Logs) -> usize {
    let mut guard = logs.lock();
    let ran = guard.replace(Vec::new()).unwrap();
    ran.iter()
        .filter(|event| event.contains("full_cst("))
        .count()
}
