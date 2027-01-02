// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_lsp_session::uri;
use vlie_lsp_session::workspace::{SyncMode, apply_settings};

use crate::support::wire::{ServeWire as _, Wire};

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
        let mut wire = crate::support::wire::Wire::serve(|router| {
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
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/configPending");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    for refused in [false, true] {
        let mut wire = crate::support::wire::Wire::serve(|router| {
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
    let mut wire = crate::support::wire::Wire::serve(|router| {
        router.request::<Telemetry, _>(|state, _| std::future::ready(Ok(state.settings.telemetry)));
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

/// REQ-9864: telemetry and sync change no result the client holds, so
/// they send no refresh; an inlay hint kind does.
#[tokio::test]
async fn only_an_inlay_hint_setting_refreshes() {
    let mut state = crate::support::state::closed_state();
    let mut settings = state.settings.clone();
    settings.telemetry = true;
    settings.sync = SyncMode::Automatic;
    apply_settings(&mut state, settings.clone());
    assert_eq!(crate::support::state::take_due(&mut state), []);
    settings.inlay_hints.types = false;
    apply_settings(&mut state, settings);
    assert_eq!(
        crate::support::state::take_due(&mut state),
        [vlie_lsp_delivery::refresh::Feature::InlayHints]
    );
}

/// Late, rejected, or section-count-mismatched `workspace/configuration`
/// replies arriving across workspace folder additions and removals cannot
/// overwrite newer folder settings or block first-sync offers once the
/// current generation answers.
#[tokio::test]
async fn late_and_rejected_configuration_replies_across_folder_changes_preserve_settings() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};

    enum CurrentSettings {}
    impl Request for CurrentSettings {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/currentFolderSettings");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    let third = dir.path().join("third");
    for folder in [&first, &second, &third] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(second.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(third.join("pom.xml"), "<project/>").unwrap();

    let mut wire = Wire::serve(|router| {
        router.request::<CurrentSettings, _>(|state, _| {
            std::future::ready(Ok(json!({
                "requests": state.configuration_requests,
                "telemetry": state.settings.telemetry,
                "automatic": state.settings.sync == SyncMode::Automatic,
                "hint_types": state.settings.inlay_hints.types,
                "format_on_save": state.settings.format_on_save,
                "offers": state.syncs.first_offer_count(),
                "roots": state.roots.len(),
            })))
        });
    });

    wire.initialize_with(json!({
        "processId": null,
        "workspaceFolders": [{"uri": uri::from_path(&first).0, "name": "first"}],
        "capabilities": {"workspace": {"configuration": true, "workspaceFolders": true}},
        "initializationOptions": {"trusted": false},
    }))
    .await;

    // Request #1 (1 folder) arrives; hold it unanswered while adding `second` (unsynced Maven).
    let req1 = wire
        .until(|m| m["method"] == "workspace/configuration")
        .await;
    assert_eq!(req1["params"]["items"].as_array().unwrap().len(), 1);

    wire.notify(
        "workspace/didChangeWorkspaceFolders",
        json!({"event": {
            "added": [{"uri": uri::from_path(&second).0, "name": "second"}],
            "removed": [],
        }}),
    )
    .await;
    let req2 = wire
        .until(|m| m["method"] == "workspace/configuration")
        .await;
    assert_eq!(req2["params"]["items"].as_array().unwrap().len(), 2);

    // A late reply to req1 while req2 is outstanding must neither apply settings nor offer sync.
    wire.send(json!({
        "jsonrpc": "2.0",
        "id": req1["id"],
        "result": [{"telemetry": true, "sync": "automatic", "inlayHints": {"types": false}}],
    }))
    .await;
    wire.send_request(1, "test/currentFolderSettings", Value::Null)
        .await;
    let after_stale_first = wire.response(1).await["result"].clone();
    assert_eq!(after_stale_first["telemetry"], false);
    assert_eq!(after_stale_first["automatic"], false);
    assert_eq!(after_stale_first["hint_types"], true);
    assert_eq!(
        after_stale_first["offers"], 0,
        "stale configuration generation must not trigger first-sync offers prematurely"
    );

    // Answer req2 (current 2-folder generation): settings apply and `second` gets its sync offer.
    wire.send(json!({
        "jsonrpc": "2.0",
        "id": req2["id"],
        "result": [
            {"telemetry": true, "formatOnSave": true},
            {"sync": "automatic", "inlayHints": {"types": false}},
        ],
    }))
    .await;
    let second_prompt = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": second_prompt["id"], "result": null}))
        .await;
    wire.send_request(2, "test/currentFolderSettings", Value::Null)
        .await;
    let applied = wire.response(2).await["result"].clone();
    assert_eq!(applied["telemetry"], true);
    assert_eq!(applied["automatic"], true);
    assert_eq!(applied["hint_types"], false);
    assert_eq!(applied["format_on_save"], true);
    assert_eq!(applied["offers"], 1);

    // Remove `second` (-> req3 for 1 folder), then immediately add `third` (-> req4 for 2 folders)
    // before req3 answers, so req3 is stale and req4 is current.
    wire.notify(
        "workspace/didChangeWorkspaceFolders",
        json!({"event": {
            "added": [],
            "removed": [{"uri": uri::from_path(&second).0, "name": "second"}],
        }}),
    )
    .await;
    let req3 = wire
        .until(|m| m["method"] == "workspace/configuration")
        .await;
    assert_eq!(req3["params"]["items"].as_array().unwrap().len(), 1);

    wire.notify(
        "workspace/didChangeWorkspaceFolders",
        json!({"event": {
            "added": [{"uri": uri::from_path(&third).0, "name": "third"}],
            "removed": [],
        }}),
    )
    .await;
    let req4 = wire
        .until(|m| m["method"] == "workspace/configuration")
        .await;
    assert_eq!(req4["params"]["items"].as_array().unwrap().len(), 2);

    // Client rejects req4 with a JSON-RPC error: current settings stay intact, AND first-sync
    // offer for `third` still proceeds so a client error never wedges newly added folders.
    wire.send(json!({
        "jsonrpc": "2.0",
        "id": req4["id"],
        "error": {"code": -32603, "message": "configuration store unavailable"},
    }))
    .await;
    let third_prompt = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    assert!(
        third_prompt["params"]["message"]
            .as_str()
            .unwrap()
            .contains("third")
    );
    wire.send(json!({"jsonrpc": "2.0", "id": third_prompt["id"], "result": null}))
        .await;

    // Now req3 arrives late with valid 1-folder settings trying to flip everything back: ignored!
    wire.send(json!({
        "jsonrpc": "2.0",
        "id": req3["id"],
        "result": [{"telemetry": false, "sync": "ask", "inlayHints": {"types": true}}],
    }))
    .await;

    // Remove `third` (-> req5 for 1 folder) and reply with an outdated 2-folder array:
    // mismatched section count logs an error and preserves the existing settings!
    wire.notify(
        "workspace/didChangeWorkspaceFolders",
        json!({"event": {
            "added": [],
            "removed": [{"uri": uri::from_path(&third).0, "name": "third"}],
        }}),
    )
    .await;
    let req5 = wire
        .until(|m| m["method"] == "workspace/configuration")
        .await;
    assert_eq!(req5["params"]["items"].as_array().unwrap().len(), 1);
    wire.send(json!({
        "jsonrpc": "2.0",
        "id": req5["id"],
        "result": [{"telemetry": false}, {"telemetry": false}],
    }))
    .await;
    let mismatch_log = wire
        .until(|m| {
            m["method"] == "window/logMessage"
                && m["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.contains("returned 2 sections for 1 items"))
        })
        .await;
    assert_eq!(mismatch_log["params"]["type"], 1);

    wire.send_request(3, "test/currentFolderSettings", Value::Null)
        .await;
    let preserved = wire.response(3).await["result"].clone();
    assert_eq!(preserved["roots"], 1);
    assert_eq!(preserved["telemetry"], true);
    assert_eq!(preserved["automatic"], true);
    assert_eq!(preserved["hint_types"], false);
    assert_eq!(preserved["format_on_save"], true);
}

#[tokio::test]
async fn push_did_change_configuration_payload_fallback_works_without_pull_capability() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};

    enum InspectPushSettings {}
    impl Request for InspectPushSettings {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/inspectPushSettings");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let mut wire = Wire::serve(|router| {
        router.request::<InspectPushSettings, _>(|state, _| {
            std::future::ready(Ok(json!({
                "telemetry": state.settings.telemetry,
                "automatic": state.settings.sync == SyncMode::Automatic,
                "capture": state.settings.capture_build_diagnostics,
                "format_on_save": state.settings.format_on_save,
                "types": state.settings.inlay_hints.types,
                "params": state.settings.inlay_hints.parameter_names,
                "env_file": state.settings.sync_environment.file,
            })))
        });
    });

    wire.initialize_with(json!({
        "processId": null,
        "capabilities": {},
    }))
    .await;

    wire.notify(
        "workspace/didChangeConfiguration",
        json!({"settings": {"vlie": {
            "telemetry": true,
            "sync": "automatic",
            "captureBuildDiagnostics": false,
            "formatOnSave": true,
            "syncEnvironmentFile": ".env.sync",
            "inlayHints": {"types": false, "parameterNames": false},
        }}}),
    )
    .await;
    wire.send_request(1, "test/inspectPushSettings", Value::Null)
        .await;
    assert_eq!(
        wire.response(1).await["result"],
        json!({
            "telemetry": true,
            "automatic": true,
            "capture": false,
            "format_on_save": true,
            "types": false,
            "params": false,
            "env_file": ".env.sync",
        })
    );

    // Payload missing a `"vlie"` key (or null payload) falls back cleanly to schema defaults
    // without issuing any `workspace/configuration` pull request.
    wire.notify(
        "workspace/didChangeConfiguration",
        json!({"settings": {"unrelated": {"enabled": true}}}),
    )
    .await;
    wire.send_request(2, "test/inspectPushSettings", Value::Null)
        .await;
    assert_eq!(
        wire.response(2).await["result"],
        json!({
            "telemetry": false,
            "automatic": false,
            "capture": true,
            "format_on_save": false,
            "types": true,
            "params": true,
            "env_file": null,
        })
    );
    assert!(
        wire.seen()
            .iter()
            .all(|m| m["method"] != "workspace/configuration")
    );
}
