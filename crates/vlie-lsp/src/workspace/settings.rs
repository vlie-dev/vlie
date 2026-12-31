// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor settings, schema export, and `workspace/configuration` sync.

use gen_lsp_types::{
    ConfigurationItem, ConfigurationParams, ConfigurationRequest, Registration, RegistrationParams,
    RegistrationRequest,
};
use serde_json::{Value, json};

use crate::server::ServerState;
use crate::uri;

/// How a build-file change reaches the project model.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SyncMode {
    /// Ask the user first (REQ-9824).
    #[default]
    Ask,
    /// Sync at once, which the user opts into (REQ-9824).
    Automatic,
}

/// The editor settings the server reads, from the `vlie` section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorSettings {
    /// `vlie.telemetry`: whether telemetry events are sent.
    pub telemetry: bool,
    /// `vlie.sync`: `"ask"` or `"automatic"`.
    pub sync: SyncMode,
    /// The `vlie.inlayHints.*` kinds of inlay hint shown, each on unless set
    /// to `false` (REQ-9937).
    pub inlay_hints: vlie_service::inlay_hints::HintKinds,
    /// `vlie.formatOnSave` enables whole-document edits before a save (REQ-9831).
    pub format_on_save: bool,
    /// `vlie.captureBuildDiagnostics`: whether a project sync captures the
    /// diagnostics the build's own javac reports (REQ-6951).
    pub capture_build_diagnostics: bool,
    /// `vlie.syncEnvironmentFile` and `vlie.syncLoginShell`: where a project
    /// sync takes more of its environment from.
    pub sync_environment: vlie_project::EnvironmentImport,
}

impl Default for EditorSettings {
    fn default() -> Self {
        EditorSettings::from_sections(&[])
    }
}

impl EditorSettings {
    /// The settings `sections` hold, one `vlie` section per folder in
    /// folder order; the first folder that sets a key decides it. Each field
    /// is read through its entry in [`SETTINGS`], so the schema the server
    /// publishes lists what it reads (REQ-9951).
    pub fn from_sections(sections: &[Value]) -> EditorSettings {
        EditorSettings {
            telemetry: TELEMETRY.flag(sections),
            sync: match SYNC.choice(sections) {
                "automatic" => SyncMode::Automatic,
                _ => SyncMode::Ask,
            },
            inlay_hints: vlie_service::inlay_hints::HintKinds {
                types: INLAY_HINT_TYPES.flag(sections),
                parameter_names: INLAY_HINT_PARAMETER_NAMES.flag(sections),
                lambda_receivers: INLAY_HINT_LAMBDA_RECEIVERS.flag(sections),
                lambda_returns: INLAY_HINT_LAMBDA_RETURNS.flag(sections),
            },
            format_on_save: FORMAT_ON_SAVE.flag(sections),
            capture_build_diagnostics: CAPTURE_BUILD_DIAGNOSTICS.flag(sections),
            sync_environment: vlie_project::EnvironmentImport {
                file: SYNC_ENVIRONMENT_FILE.text(sections).map(Into::into),
                login_shell: SYNC_LOGIN_SHELL.flag(sections),
            },
        }
    }
}

/// One editor setting the server reads: its key under the `vlie` section,
/// dotted where it nests, the values it takes with its default, and what it
/// does.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// The key under the `vlie` section, such as `inlayHints.types`.
    pub key: &'static str,
    /// The values the setting takes, and its default.
    pub kind: SettingKind,
    /// What the setting does, as a settings screen shows it.
    pub description: &'static str,
}

/// The values a [`Setting`] takes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SettingKind {
    /// A boolean, with its default.
    Flag(bool),
    /// One of `values`, with the default first.
    Choice(&'static [&'static str]),
    /// Free text, empty by default.
    Text,
}

impl Setting {
    /// The value the first folder in `sections` that sets the key gives it.
    fn value<'v>(
        &self,
        sections: &'v [Value],
        valid: impl Fn(&Value) -> bool,
    ) -> Option<&'v Value> {
        sections.iter().find_map(|section| {
            self.key
                .split('.')
                .try_fold(section, |value, key| value.get(key))
                .filter(|value| valid(value))
        })
    }

    /// A flag's value, or its default; a value of another type is ignored.
    fn flag(&self, sections: &[Value]) -> bool {
        let SettingKind::Flag(default) = self.kind else {
            return false;
        };
        self.value(sections, Value::is_boolean)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }

    /// A choice's value, or its default; a value it doesn't list is ignored.
    fn choice(&self, sections: &[Value]) -> &'static str {
        let SettingKind::Choice(values) = self.kind else {
            return "";
        };
        let listed = |v: &Value| v.as_str().is_some_and(|v| values.contains(&v));
        self.value(sections, listed)
            .and_then(Value::as_str)
            .and_then(|v| values.iter().find(|listed| **listed == v).copied())
            .unwrap_or(values[0])
    }

    /// A text's value, or `None` while it is unset or empty.
    fn text<'v>(&self, sections: &'v [Value]) -> Option<&'v str> {
        self.value(sections, Value::is_string)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
    }

    /// The setting's default, as JSON.
    fn default_value(&self) -> Value {
        match self.kind {
            SettingKind::Flag(default) => json!(default),
            SettingKind::Choice(values) => json!(values[0]),
            SettingKind::Text => json!(""),
        }
    }
}

const TELEMETRY: Setting = Setting {
    key: "telemetry",
    kind: SettingKind::Flag(false),
    description: concat!(
        "Send the editor telemetry events, such as how many files indexing read ",
        "and how long it took.",
    ),
};

const SYNC: Setting = Setting {
    key: "sync",
    kind: SettingKind::Choice(&["ask", "automatic"]),
    description: concat!(
        "When a build file changes, or a Maven or Gradle folder that was never synced ",
        "opens or is added: \"ask\" asks before running the build tool to sync the ",
        "project model, and \"automatic\" syncs at once. Set \"automatic\" only for a ",
        "workspace you trust, because a sync runs its build.",
    ),
};

const INLAY_HINT_TYPES: Setting = Setting {
    key: "inlayHints.types",
    kind: SettingKind::Flag(true),
    description: "Show the inferred type of a declaration that writes none, as an inlay hint.",
};

const INLAY_HINT_PARAMETER_NAMES: Setting = Setting {
    key: "inlayHints.parameterNames",
    kind: SettingKind::Flag(true),
    description: "Show the parameter name before a literal or null argument, as an inlay hint.",
};

const INLAY_HINT_LAMBDA_RECEIVERS: Setting = Setting {
    key: "inlayHints.lambdaReceivers",
    kind: SettingKind::Flag(true),
    description: "Show what `this` is in a Kotlin lambda with a receiver, as an inlay hint.",
};

const INLAY_HINT_LAMBDA_RETURNS: Setting = Setting {
    key: "inlayHints.lambdaReturns",
    kind: SettingKind::Flag(true),
    description: concat!(
        "Show the label of a Kotlin lambda before the last expression, its value, ",
        "as an inlay hint.",
    ),
};

const FORMAT_ON_SAVE: Setting = Setting {
    key: "formatOnSave",
    kind: SettingKind::Flag(false),
    description: "Format the document automatically before saving via textDocument/willSaveWaitUntil.",
};

const CAPTURE_BUILD_DIAGNOSTICS: Setting = Setting {
    key: "captureBuildDiagnostics",
    kind: SettingKind::Flag(true),
    description: concat!(
        "Capture the diagnostics the build's own javac reports, such as an annotation ",
        "processor's messages, when a project sync compiles. Turn it off to sync the ",
        "project model with no capture; the sync then compiles as the build defines it ",
        "and reports no compiler diagnostics.",
    ),
};

const SYNC_ENVIRONMENT_FILE: Setting = Setting {
    key: "syncEnvironmentFile",
    kind: SettingKind::Text,
    description: concat!(
        "A file of NAME=value lines that a project sync adds to the editor's environment, ",
        "such as proxy settings or JAVA_HOME. A relative path starts at the workspace ",
        "root. Only the variables that pass to a build tool take effect.",
    ),
};

const SYNC_LOGIN_SHELL: Setting = Setting {
    key: "syncLoginShell",
    kind: SettingKind::Flag(false),
    description: concat!(
        "Add the environment of your login shell to a project sync, for an editor started ",
        "from the desktop, which doesn't have it. Not available on Windows.",
    ),
};

/// Every editor setting the server reads (REQ-9951).
pub const SETTINGS: [Setting; 10] = [
    TELEMETRY,
    SYNC,
    INLAY_HINT_TYPES,
    INLAY_HINT_PARAMETER_NAMES,
    INLAY_HINT_LAMBDA_RECEIVERS,
    INLAY_HINT_LAMBDA_RETURNS,
    FORMAT_ON_SAVE,
    CAPTURE_BUILD_DIAGNOSTICS,
    SYNC_ENVIRONMENT_FILE,
    SYNC_LOGIN_SHELL,
];

/// The editor settings as a JSON Schema document, draft 2020-12, keyed by
/// the dotted names an editor's settings declaration uses, such as
/// `vlie.inlayHints.types` (REQ-9952).
pub fn settings_schema() -> Value {
    let properties: serde_json::Map<String, Value> = SETTINGS
        .iter()
        .map(|setting| {
            let mut property = match setting.kind {
                SettingKind::Flag(_) => json!({"type": "boolean"}),
                SettingKind::Choice(values) => json!({"type": "string", "enum": values}),
                SettingKind::Text => json!({"type": "string"}),
            };
            property["default"] = setting.default_value();
            property["description"] = json!(setting.description);
            (format!("vlie.{}", setting.key), property)
        })
        .collect();
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Vlie editor settings",
        "type": "object",
        "properties": properties,
    })
}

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
    vlie_common::context::spawn(async move {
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
    vlie_common::context::spawn(async move {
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
