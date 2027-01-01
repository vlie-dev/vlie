// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor settings, schema export, and `workspace/configuration` sync.

use gen_lsp_types::{
    ConfigurationItem, ConfigurationParams, ConfigurationRequest, Registration, RegistrationParams,
    RegistrationRequest,
};
use serde_json::Value;

pub use vlie_lsp_proto::settings::{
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

pub(super) fn apply_settings(state: &mut ServerState, settings: EditorSettings) {
    let inlay_hints_changed = state.settings.inlay_hints != settings.inlay_hints;
    state.window.set_telemetry(settings.telemetry);
    state.settings = settings;
    // Of the settings, only the inlay hint kinds change a result the client
    // holds; telemetry and sync change only what later events do (REQ-9864).
    if inlay_hints_changed {
        crate::refresh::request(state, crate::refresh::Cause::InlayHintSettingsChanged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn push_configuration_registers_changes_without_delaying_first_sync() {
        use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};

        enum ConfigurationState {}
        impl Request for ConfigurationState {
            type Params = Value;
            type Result = (bool, bool, u64);
            const METHOD: LspRequestMethod<'static> =
                LspRequestMethod::Custom("test/configurationState");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }

        for (pull, refused) in [(None, false), (Some(false), true)] {
            let workspace = tempfile::tempdir().unwrap();
            let root = workspace.path().canonicalize().unwrap();
            std::fs::write(
                root.join("pom.xml"),
                concat!(
                    "<project><modelVersion>4.0.0</modelVersion><groupId>example</groupId>",
                    "<artifactId>app</artifactId><version>1</version></project>"
                ),
            )
            .unwrap();
            let mut capabilities = json!({"workspace": {
                "didChangeConfiguration": {"dynamicRegistration": true}
            }});
            if let Some(pull) = pull {
                capabilities["workspace"]["configuration"] = json!(pull);
            }
            let mut wire = crate::guard::tests::Wire::serve(|router| {
                router.request::<ConfigurationState, _>(|state, _| {
                    std::future::ready(Ok((
                        state.configuration_registration_pending,
                        state.settings.telemetry,
                        state.configuration_requests,
                    )))
                });
            });
            wire.initialize_with(json!({"processId": null, "rootUri": uri::from_path(&root),
                "capabilities": capabilities, "initializationOptions": {"trusted": true}
            }))
            .await;
            let first_sync = |message: &Value| {
                message["method"] == "window/showMessageRequest"
                    && message["params"]["message"]
                        .as_str()
                        .is_some_and(|text| text.contains("has not been synced"))
            };
            let first = wire
                .until(|message| {
                    first_sync(message) || message["method"] == "client/registerCapability"
                })
                .await;
            let (registration, prompt) = if first_sync(&first) {
                (
                    wire.until(|message| message["method"] == "client/registerCapability")
                        .await,
                    first,
                )
            } else {
                (first, wire.until(first_sync).await)
            };
            assert_eq!(
                registration["params"]["registrations"],
                json!([{
                    "id": "vlie:workspace/didChangeConfiguration",
                    "method": "workspace/didChangeConfiguration"
                }]),
                "pull={pull:?} refused={refused}"
            );
            assert_eq!(
                prompt["params"]["actions"],
                json!([{"title": "Sync"}, {"title": "Not now"}]),
                "pull={pull:?} refused={refused}"
            );
            wire.send(json!({"jsonrpc": "2.0", "id": prompt["id"], "result": null}))
                .await;
            wire.notify(
                "workspace/didChangeConfiguration",
                json!({"settings": {"vlie": {"telemetry": true}}}),
            )
            .await;
            wire.send_request(1, "test/configurationState", Value::Null)
                .await;
            assert_eq!(
                wire.response(1).await["result"],
                json!([true, true, 1]),
                "push settings and first sync must precede registration settlement: {pull:?}/{refused}"
            );
            wire.send(if refused {
                json!({"jsonrpc": "2.0", "id": registration["id"],
                    "error": {"code": -32603, "message": "refused"}})
            } else {
                json!({"jsonrpc": "2.0", "id": registration["id"], "result": null})
            })
            .await;
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    wire.send_request(2, "test/configurationState", Value::Null)
                        .await;
                    let result = wire.response(2).await;
                    if result["result"][0] == false {
                        assert_eq!(
                            result["result"],
                            json!([false, true, 1]),
                            "pull={pull:?} refused={refused}: {result}"
                        );
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("registration settled");
            assert!(
                wire.seen().iter().all(|message| !matches!(
                    message["method"].as_str(),
                    Some("workspace/configuration" | "client/registerCapability")
                )),
                "pull={pull:?} refused={refused}"
            );
        }
    }

    #[tokio::test]
    async fn review_sync_registers_configuration_changes_before_pulling() {
        use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};

        enum Pending {}
        impl Request for Pending {
            type Params = Value;
            type Result = bool;
            const METHOD: LspRequestMethod<'static> =
                LspRequestMethod::Custom("test/configPending");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
        for refused in [false, true] {
            let mut wire = crate::guard::tests::Wire::serve(|router| {
                router.request::<Pending, _>(|state, _| {
                    std::future::ready(Ok(state.configuration_registration_pending))
                });
            });
            wire.initialize_with(json!({
                "processId": null,
                "capabilities": {"workspace": {
                    "configuration": true,
                    "didChangeConfiguration": {"dynamicRegistration": true}
                }}
            }))
            .await;
            let registration = wire
                .until(|message| message["method"] == "client/registerCapability")
                .await;
            assert_eq!(
                registration["params"]["registrations"],
                json!([{
                    "id": "vlie:workspace/didChangeConfiguration",
                    "method": "workspace/didChangeConfiguration"
                }]),
                "refused={refused}"
            );
            wire.notify(
                "workspace/didChangeConfiguration",
                json!({"settings": null}),
            )
            .await;
            wire.send_request(1, "test/configPending", Value::Null)
                .await;
            assert_eq!(wire.response(1).await["result"], true, "refused={refused}");
            assert!(
                wire.seen()
                    .iter()
                    .all(|message| message["method"] != "workspace/configuration"),
                "refused={refused}: pull started before registration settled"
            );
            let reply = if refused {
                json!({"jsonrpc": "2.0", "id": registration["id"],
                    "error": {"code": -32603, "message": "refused"}})
            } else {
                json!({"jsonrpc": "2.0", "id": registration["id"], "result": null})
            };
            wire.send(reply).await;
            let configuration = wire
                .until(|message| message["method"] == "workspace/configuration")
                .await;
            wire.send(json!({"jsonrpc": "2.0", "id": configuration["id"], "result": [null]}))
                .await;
            wire.notify(
                "workspace/didChangeConfiguration",
                json!({"settings": null}),
            )
            .await;
            let next = wire
                .until(|message| message["method"] == "workspace/configuration")
                .await;
            assert_ne!(configuration["id"], next["id"], "refused={refused}");
            assert!(
                wire.seen()
                    .iter()
                    .all(|message| message["method"] != "client/registerCapability"),
                "refused={refused}: configuration registered more than once"
            );
        }
    }

    #[tokio::test]
    async fn review_sync_configuration_requires_one_result_per_item() {
        use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};

        enum Telemetry {}
        impl Request for Telemetry {
            type Params = Value;
            type Result = bool;
            const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/telemetry");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
        let mut wire = crate::guard::tests::Wire::serve(|router| {
            router.request::<Telemetry, _>(|state, _| {
                std::future::ready(Ok(state.settings.telemetry))
            });
        });
        wire.initialize_with(json!({
            "processId": null,
            "capabilities": {"workspace": {"configuration": true}}
        }))
        .await;
        let request = wire
            .until(|message| message["method"] == "workspace/configuration")
            .await;
        assert_eq!(request["params"]["items"].as_array().unwrap().len(), 1);
        wire.send(json!({
            "jsonrpc": "2.0", "id": request["id"], "result": [{"telemetry": true}]
        }))
        .await;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                wire.send_request(1, "test/telemetry", Value::Null).await;
                if wire.response(1).await["result"] == true {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("valid configuration applied");
        for malformed in [json!([]), json!([{"telemetry": false}, null])] {
            wire.notify(
                "workspace/didChangeConfiguration",
                json!({"settings": null}),
            )
            .await;
            let request = wire
                .until(|message| message["method"] == "workspace/configuration")
                .await;
            wire.send(json!({
                "jsonrpc": "2.0", "id": request["id"], "result": malformed
            }))
            .await;
            let logged = wire
                .until(|message| {
                    message["method"] == "window/logMessage"
                        && message["params"]["message"]
                            .as_str()
                            .is_some_and(|text| text.contains("keeping the current settings"))
                })
                .await;
            assert_eq!(logged["params"]["type"], 1);
            wire.send_request(2, "test/telemetry", Value::Null).await;
            assert_eq!(wire.response(2).await["result"], true);
        }
    }

    #[test]
    fn the_first_folder_that_sets_a_key_decides_it() {
        let settings = EditorSettings::from_sections(&[
            json!({"telemetry": null, "sync": "sometimes"}),
            json!({
                "telemetry": true,
                "sync": "automatic",
                "inlayHints": {"parameterNames": false},
            }),
            json!({
                "telemetry": false,
                "inlayHints": {"types": false, "parameterNames": true},
            }),
        ]);
        assert_eq!(
            settings,
            EditorSettings {
                telemetry: true,
                sync: SyncMode::Automatic,
                inlay_hints: vlie_service::inlay_hints::HintKinds {
                    types: false,
                    parameter_names: false,
                    lambda_receivers: true,
                    lambda_returns: true,
                },
                format_on_save: false,
                capture_build_diagnostics: true,
                sync_environment: Default::default(),
            }
        );
        let off = EditorSettings::from_sections(&[json!({"captureBuildDiagnostics": false})]);
        assert!(!off.capture_build_diagnostics);
        let unset = EditorSettings::from_sections(&[]);
        assert_eq!(unset, EditorSettings::default());
        assert!(unset.inlay_hints.types && unset.inlay_hints.parameter_names);
    }

    /// REQ-9951: each table entry drives exactly one field of the settings,
    /// so a field read past the table, or an entry nothing reads, fails, and
    /// the schema lists exactly the table's keys.
    #[test]
    fn the_settings_table_is_what_the_server_reads() {
        let defaults = EditorSettings::default();
        let fields = |s: EditorSettings| {
            [
                json!(s.telemetry),
                json!(match s.sync {
                    SyncMode::Ask => "ask",
                    SyncMode::Automatic => "automatic",
                }),
                json!(s.inlay_hints.types),
                json!(s.inlay_hints.parameter_names),
                json!(s.inlay_hints.lambda_receivers),
                json!(s.inlay_hints.lambda_returns),
                json!(s.format_on_save),
                json!(s.capture_build_diagnostics),
                json!(
                    s.sync_environment
                        .file
                        .map_or_else(String::new, |file| file.display().to_string())
                ),
                json!(s.sync_environment.login_shell),
            ]
        };
        assert_eq!(
            fields(defaults.clone()),
            SETTINGS.map(|setting| setting.default_value()),
            "each field defaults to its entry's default"
        );
        for (n, setting) in SETTINGS.iter().enumerate() {
            let mut section = json!({});
            let mut value = &mut section;
            for key in setting.key.split('.') {
                value = &mut value[key];
            }
            *value = match setting.kind {
                SettingKind::Flag(default) => json!(!default),
                SettingKind::Choice(values) => json!(values[1]),
                SettingKind::Text => json!("sync.env"),
            };
            let changed: Vec<usize> = fields(EditorSettings::from_sections(&[section]))
                .iter()
                .zip(fields(defaults.clone()))
                .enumerate()
                .filter(|(_, (now, before))| **now != *before)
                .map(|(i, _)| i)
                .collect();
            assert_eq!(changed, [n], "{} drives its own field", setting.key);
        }
        let schema = settings_schema();
        let mut keys: Vec<String> = schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        keys.sort();
        let mut expected: Vec<String> =
            SETTINGS.iter().map(|s| format!("vlie.{}", s.key)).collect();
        expected.sort();
        assert_eq!(keys, expected);
        assert_eq!(schema["properties"]["vlie.telemetry"]["default"], false);
        assert_eq!(
            schema["properties"]["vlie.sync"],
            json!({
                "type": "string",
                "enum": ["ask", "automatic"],
                "default": "ask",
                "description": SYNC.description,
            })
        );
    }

    /// REQ-9864: telemetry and sync change no result the client holds, so
    /// they send no refresh; an inlay hint kind does.
    #[tokio::test]
    async fn only_an_inlay_hint_setting_refreshes() {
        let mut state = ServerState::for_test();
        let mut settings = state.settings.clone();
        settings.telemetry = true;
        settings.sync = SyncMode::Automatic;
        apply_settings(&mut state, settings.clone());
        assert!(!state.refresh.is_pending());
        settings.inlay_hints.types = false;
        apply_settings(&mut state, settings);
        assert!(state.refresh.is_pending());
    }
}
