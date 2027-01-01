// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Descriptorless configuration diagnostics delivered as notices.

use crate::router::Router;
use crate::server::ServerState;
use vlie_lsp_delivery::configuration::{ConfigurationNotices, descriptorless_configuration};

/// Notify the client once per active configuration fault without a descriptor.
pub fn configuration_notices(state: &mut ServerState) {
    if state.workspace.db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return;
    }
    crate::executor::spawn_job(
        state,
        "configuration diagnostics",
        vlie_lsp_scheduling::revisions::Reruns::ALWAYS,
        |db| ConfigurationNotices(descriptorless_configuration(db)),
    );
}

fn show_configuration_notices(state: &mut ServerState, notices: ConfigurationNotices) {
    if state.workspace.db.availability() >= vlie_salsa::AvailabilityLevel::FullSemantic {
        state
            .delivery
            .show_configuration_notices(&state.client, notices);
    }
}

pub(super) fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<ConfigurationNotices>(router, show_configuration_notices);
}
