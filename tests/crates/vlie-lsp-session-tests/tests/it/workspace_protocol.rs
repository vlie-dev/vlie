// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use async_lsp::LspService as _;
use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use serde_json::{Value, json};
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_lsp_session::router::Router;
use vlie_lsp_session::session::{FoldersRefused, SessionEndpoint, WorkspaceActor};
use vlie_lsp_session::uri;
use vlie_lsp_session::workspace::{SyncMode, register};
use vlie_vfs::Vfs;

use crate::support::wire::{ServeWire as _, Wire};

#[tokio::test]
async fn did_change_workspace_folders_adds_deduplicates_reloads_and_rolls_back_refused_roots() {
    enum InspectFolders {}
    impl Request for InspectFolders {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/inspectProtocolFolders");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let first = Vfs::canonical_path(&dir.path().join("first"));
    let second = Vfs::canonical_path(&dir.path().join("second"));
    let forbidden = Vfs::canonical_path(&dir.path().join("forbidden"));
    for folder in [&first, &second, &forbidden] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(second.join("pom.xml"), "<project/>").unwrap();

    let blocked = forbidden.clone();
    let actor = WorkspaceActor::new().unwrap();
    let mut wire = Wire::serve(move |router| {
        let actor_for_ep = actor.clone();
        let endpoint = SessionEndpoint::new(move |ep, added, _| {
            if ep.attached_actor().is_none() {
                ep.set_actor(actor_for_ep.clone());
            }
            if added.contains(&blocked) {
                return Err(FoldersRefused {
                    folders: vec![blocked.clone()],
                });
            }
            Ok(())
        });
        endpoint.set_actor(actor);
        endpoint.attach(router.state_mut());
        router.request::<InspectFolders, _>(|state, _| {
            let roots: Vec<String> = state
                .roots
                .iter()
                .filter_map(|p| p.file_name()?.to_str().map(str::to_owned))
                .collect();
            std::future::ready(Ok(json!({
                "roots": roots,
                "folder_generation": state.folder_generation,
                "reloads": state.workspace.rebuilds.reloads(),
                "offers": state.syncs.first_offer_count(),
                "config_requests": state.configuration_requests,
            })))
        });
    });

    wire.initialize_ready(json!({
        "workspaceFolders": [{"uri": uri::from_path(&first).0, "name": "first"}],
        "capabilities": {"window": {"showMessage": {}}},
        "initializationOptions": {"trusted": true},
        "trace": "messages",
    }))
    .await;

    wire.send_request(1, "test/inspectProtocolFolders", Value::Null)
        .await;
    let initial = wire.response(1).await["result"].clone();
    assert_eq!(initial["roots"], json!(["first"]));

    // Duplicates and already-attached roots deduplicate while bumping generation and offering sync.
    wire.notify(
        "workspace/didChangeWorkspaceFolders",
        json!({"event": {"added": [
            {"uri": uri::from_path(&second).0, "name": "second"},
            {"uri": uri::from_path(&second).0, "name": "second-dup"},
            {"uri": uri::from_path(&first).0, "name": "first-dup"},
        ], "removed": []}}),
    )
    .await;
    let prompt = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    assert!(
        prompt["params"]["message"]
            .as_str()
            .unwrap()
            .contains("second")
    );
    wire.send(json!({"jsonrpc": "2.0", "id": prompt["id"], "result": null}))
        .await;

    wire.send_request(2, "test/inspectProtocolFolders", Value::Null)
        .await;
    let added = wire.response(2).await["result"].clone();
    assert_eq!(added["roots"], json!(["first", "second"]));
    assert_eq!(added["folder_generation"], 1);
    assert_eq!(added["offers"], 1);
    assert!(added["reloads"].as_u64().unwrap() > initial["reloads"].as_u64().unwrap());

    // An empty folder notification preserves folder_generation and still reloads.
    let empty_change = json!({"event": {"added": [], "removed": []}});
    wire.notify("workspace/didChangeWorkspaceFolders", empty_change)
        .await;
    wire.send_request(3, "test/inspectProtocolFolders", Value::Null)
        .await;
    let empty_event = wire.response(3).await["result"].clone();
    assert_eq!(empty_event["folder_generation"], 1);
    assert!(empty_event["reloads"].as_u64().unwrap() > added["reloads"].as_u64().unwrap());

    // A folder refused by the daemon endpoint rolls back `roots` and shows a warning.
    wire.notify(
        "workspace/didChangeWorkspaceFolders",
        json!({"event": {
            "added": [{"uri": uri::from_path(&forbidden).0, "name": "forbidden"}],
            "removed": [],
        }}),
    )
    .await;
    let warning = wire
        .until(|m| m["method"] == "window/showMessage" && m["params"]["type"] == 2)
        .await;
    assert!(
        warning["params"]["message"]
            .as_str()
            .unwrap()
            .contains("already analyzes")
    );
    wire.send_request(4, "test/inspectProtocolFolders", Value::Null)
        .await;
    assert_eq!(
        wire.response(4).await["result"]["roots"],
        json!(["first", "second"])
    );

    // Removing `second` drops it cleanly and requests configuration again.
    wire.notify(
        "workspace/didChangeWorkspaceFolders",
        json!({"event": {
            "added": [],
            "removed": [{"uri": uri::from_path(&second).0, "name": "second"}],
        }}),
    )
    .await;
    wire.send_request(5, "test/inspectProtocolFolders", Value::Null)
        .await;
    let after_remove = wire.response(5).await["result"].clone();
    assert_eq!(after_remove["roots"], json!(["first"]));
    assert!(
        after_remove["config_requests"].as_u64().unwrap()
            > empty_event["config_requests"].as_u64().unwrap()
    );
}

#[tokio::test]
async fn did_change_watched_files_dispatches_sources_configs_models_builds_and_directories() {
    enum InspectWatched {}
    impl Request for InspectWatched {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/inspectProtocolWatched");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(dir.path());
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    let (app_java, pkg_dir) = (root.join("App.java"), root.join("pkg"));
    let dir_kt = pkg_dir.join("InDir.kt");
    let (config_toml, model_json, gradle_kts) = (
        root.join(".vlie.toml"),
        root.join(".vlie/project.json"),
        root.join("build.gradle.kts"),
    );

    let (java_path, kt_path) = (app_java.clone(), dir_kt.clone());
    let mut wire = Wire::serve(move |router| {
        router.request::<InspectWatched, _>(move |state, _| {
            let text_of = |path: &Path| {
                state
                    .workspace
                    .vfs
                    .lookup(path)
                    .and_then(|id| state.workspace.db.lookup_file(id))
                    .map(|sf| sf.content(&state.workspace.db).to_string())
            };
            let unused_import_error =
                state
                    .workspace
                    .db
                    .diagnostics_configs()
                    .first()
                    .and_then(|(_, cfg)| {
                        let kind = DiagnosticKind::UnusedImport;
                        cfg.resolve_severity(&state.workspace.db, kind, kind.default_severity())
                    })
                    == Some(Severity::Error);
            std::future::ready(Ok(json!({
                "java": text_of(&java_path),
                "kt": text_of(&kt_path),
                "unused_error": unused_import_error,
                "build_checks": state.workspace.build_prompts.counts().started,
            })))
        });
    });

    wire.initialize_ready(json!({
        "rootUri": uri::from_path(&root).0,
        "capabilities": {},
        "initializationOptions": {"trusted": true},
        "trace": "messages",
    }))
    .await;

    std::fs::write(&app_java, "class App {}\n").unwrap();
    std::fs::write(&config_toml, "[lint.rules]\nJ50001 = \"error\"\n").unwrap();
    std::fs::write(&model_json, r#"{"version": 3, "modules": []}"#).unwrap();
    wire.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [
            {"uri": uri::from_path(&app_java).0, "type": 1},
            {"uri": uri::from_path(&app_java).0, "type": 99},
            {"uri": uri::from_path(&config_toml).0, "type": 1},
            {"uri": uri::from_path(&model_json).0, "type": 2},
        ]}),
    )
    .await;
    wire.send_request(1, "test/inspectProtocolWatched", Value::Null)
        .await;
    let first = wire.response(1).await["result"].clone();
    assert_eq!(first["java"], "class App {}\n");
    assert_eq!(first["unused_error"], true);
    assert_eq!(first["build_checks"], 0);

    std::fs::write(&app_java, "class App { int x; }\n").unwrap();
    wire.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [{"uri": uri::from_path(&app_java).0, "type": 2}]}),
    )
    .await;
    wire.send_request(2, "test/inspectProtocolWatched", Value::Null)
        .await;
    assert_eq!(
        wire.response(2).await["result"]["java"],
        "class App { int x; }\n"
    );

    std::fs::remove_file(&app_java).unwrap();
    std::fs::create_dir_all(&pkg_dir).unwrap();
    std::fs::write(&dir_kt, "class InDir\n").unwrap();
    std::fs::write(&gradle_kts, "plugins {}\n").unwrap();
    wire.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [
            {"uri": uri::from_path(&app_java).0, "type": 3},
            {"uri": uri::from_path(&pkg_dir).0, "type": 1},
            {"uri": uri::from_path(&gradle_kts).0, "type": 1},
        ]}),
    )
    .await;
    let build_prompt = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    assert_eq!(
        build_prompt["params"]["message"],
        "build.gradle.kts changed. Sync the project model?"
    );
    wire.send(json!({"jsonrpc": "2.0", "id": build_prompt["id"], "result": null}))
        .await;

    let mut id = 3;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        id += 1;
        wire.send_request(id, "test/inspectProtocolWatched", Value::Null)
            .await;
        let res = &wire.response(id).await["result"];
        if res["java"].is_null() && res["kt"] == "class InDir\n" {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "created directory rescan timed out"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    std::fs::remove_dir_all(&pkg_dir).unwrap();
    wire.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [{"uri": uri::from_path(&pkg_dir).0, "type": 3}]}),
    )
    .await;
    id += 1;
    wire.send_request(id, "test/inspectProtocolWatched", Value::Null)
        .await;
    assert!(wire.response(id).await["result"]["kt"].is_null());
}

#[test]
fn register_installs_workspace_configuration_and_folder_notifications_directly() {
    let state = crate::support::state::closed_state();
    let filter = state.client().filter().clone();
    let mut router = Router::new(state, filter);
    register(&mut router);

    let notify_cfg = serde_json::from_value(json!({
        "method": "workspace/didChangeConfiguration",
        "params": {"settings": {"vlie": {"sync": "automatic", "telemetry": true}}},
    }))
    .unwrap();
    assert!(router.notify(notify_cfg).is_continue());
    assert_eq!(router.state().settings.sync, SyncMode::Automatic);
    assert!(router.state().settings.telemetry);
}
