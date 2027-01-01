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
