// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release notifications for user-facing language server sessions.

use std::path::PathBuf;

use gen_lsp_types::{MessageType, ShowMessageNotification, ShowMessageParams};

use super::ServerState;
use crate::bridge::Client;

impl ServerState {
    /// Allow background release notices in a user-facing server session.
    pub fn enable_release_notices(&mut self) {
        self.release_notices = true;
    }
}

pub(super) fn start(client: Client, roots: Vec<PathBuf>) {
    let spawned = std::thread::Builder::new()
        .name("release-notice".into())
        .spawn(vlie_runtime::context::carry(move || {
            if roots
                .iter()
                .any(|root| !vlie_sync_dispatch::config::release_online(root, None))
            {
                return;
            }
            vlie_release_check::check_and_notify(|message| {
                client
                    .notify::<ShowMessageNotification>(ShowMessageParams {
                        kind: MessageType::Info,
                        message,
                    })
                    .is_ok()
            });
        }));
    if let Err(error) = spawned {
        tracing::warn!("release notice check could not start: {error}");
    }
}
