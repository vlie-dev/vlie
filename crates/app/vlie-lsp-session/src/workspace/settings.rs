// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor settings, schema export, and `workspace/configuration` sync.

use gen_lsp_types::{
    ConfigurationItem, ConfigurationParams, ConfigurationRequest, Registration, RegistrationParams,
    RegistrationRequest,
};
use serde_json::Value;

pub use vlie_lsp_protocol::settings::{
    EditorSettings, SETTINGS, Setting, SettingKind, SyncMode, settings_schema,
};

use crate::server::ServerState;
use crate::uri;

/// The answer to [`request_configuration`].
pub(super) struct SettingsArrived {
    /// Which request this answers. A folder or settings change makes a new
    /// request, and only the answer to the latest one counts.
    pub(super) request: u64,
    /// Each folder's `vlie` section from `workspace/configuration`, or
    /// `None` when the client gives none.
    pub(super) sections: Option<Vec<Value>>,
}

/// The initial configuration-change registration has settled, successfully
/// or otherwise. For a pull client, configuration pulls can now start.
pub(super) struct ConfigurationRegistered;

fn register_configuration_changes(state: &mut ServerState) {
    state.configuration_registration_pending = true;
    let client = state.client.clone();
    vlie_runtime::context::spawn(async move {
        let registration = Registration {
            id: "vlie:workspace/didChangeConfiguration".to_owned(),
            method: "workspace/didChangeConfiguration".to_owned(),
            register_options: None,
        };
        let reply = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            client.request::<RegistrationRequest>(RegistrationParams {
                registrations: vec![registration],
            }),
        )
        .await;
        match reply {
            Ok(Ok(())) => {}
            Ok(Err(error)) => crate::window::log_error(
                &client,
                format!("configuration change registration was refused: {error}"),
            ),
            Err(_) => {
                crate::window::log_error(&client, "configuration change registration timed out");
            }
        }
        let _ = client.emit(ConfigurationRegistered);
    });
}

/// Ask the client for the `vlie` settings of each folder (REQ-9863).
pub fn request_configuration(state: &mut ServerState) {
    state.configuration_requests += 1;
    let request = state.configuration_requests;
    // Notification registration and configuration pull are independent
    // client capabilities. The first request starts registration even
    // for a client that pushes settings.
    if request == 1
        && state
            .client
            .filter()
            .negotiated()
            .configuration_registration
    {
        register_configuration_changes(state);
    }
    if !state.client.filter().negotiated().configuration {
        // A push client has no configuration response to wait for. Offer
        // first syncs while the registration is still outstanding.
        let _ = state.client.emit(SettingsArrived {
            request,
            sections: None,
        });
        return;
    }
    if state.configuration_registration_pending {
        return;
    }
    let items: Vec<ConfigurationItem> = if state.roots.is_empty() {
        vec![ConfigurationItem {
            scope_uri: None,
            section: Some("vlie".to_owned()),
        }]
    } else {
        state
            .roots
            .iter()
            .map(|root| ConfigurationItem {
                scope_uri: Some(uri::from_path(root)),
                section: Some("vlie".to_owned()),
            })
            .collect()
    };
    let client = state.client.clone();
    vlie_runtime::context::spawn(async move {
        let expected = items.len();
        let sections = client
            .request::<ConfigurationRequest>(ConfigurationParams { items })
            .await
            .inspect_err(|e| tracing::warn!("the client sent no configuration: {e}"))
            .ok()
            .filter(|sections| {
                if sections.len() == expected {
                    return true;
                }
                crate::window::log_error(
                    &client,
                    format!(
                        "workspace/configuration returned {} sections for {expected} items; \
                         keeping the current settings",
                        sections.len()
                    ),
                );
                false
            });
        let _ = client.emit(SettingsArrived { request, sections });
    });
}

/// Install the editor settings and invalidate changed feature results.
pub fn apply_settings(state: &mut ServerState, settings: EditorSettings) {
    let inlay_hints_changed = state.settings.inlay_hints != settings.inlay_hints;
    state.window.set_telemetry(settings.telemetry);
    state.settings = settings;
    // Of the settings, only the inlay hint kinds change a result the client
    // holds; telemetry and sync change only what later events do (REQ-9864).
    if inlay_hints_changed {
        crate::refresh::request(
            state,
            vlie_lsp_delivery::refresh::Cause::InlayHintSettingsChanged,
        );
    }
}
