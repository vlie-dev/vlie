// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Send the negotiated registrations at each session availability level.

use crate::server::ServerState;
use gen_lsp_types::{RegistrationParams, RegistrationRequest};

/// Register with the client every feature whose level the server reached.
pub fn level_reached(state: &mut ServerState) {
    let level = state.workspace.db.availability();
    let registrations = state.registrations.due(level);
    if registrations.is_empty() {
        return;
    }
    let client = state.client.clone();
    vlie_runtime::context::spawn(async move {
        if let Err(e) = client
            .request::<RegistrationRequest>(RegistrationParams { registrations })
            .await
        {
            tracing::warn!("the client refused a registration: {e}");
        }
    });
}
