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
    let _ = std::thread::Builder::new()
        .name("release-notice".into())
        .spawn(move || {
            if roots
                .iter()
                .any(|root| !vlie_project::config::release_online(root, None))
            {
                return;
            }
            vlie_config::release::check_and_notify(|message| {
                client
                    .notify::<ShowMessageNotification>(ShowMessageParams {
                        kind: MessageType::Info,
                        message,
                    })
                    .is_ok()
            });
        });
}
