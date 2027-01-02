// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use vlie_lsp_build_state::observations::{Observation, Outcome, read_observation};
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::window::SyncAccepted;
use vlie_lsp_session::window::build_sync::{candidate, install, replay};
use vlie_lsp_session::workspace::SyncMode;
use vlie_sync_dispatch::{BuildInput, BuildInputs, build_input_path, hash_build_input};

use crate::support::wire::ServeWire as _;

fn discover(root: &Path) -> Arc<BuildInputs> {
    Arc::new(vlie_sync_dispatch::check_model(root, None).1)
}

fn observation(
    root: &Path,
    path: &Path,
    membership: &Arc<BuildInputs>,
    input: BuildInput,
) -> Observation {
    Observation {
        reported: path.to_path_buf(),
        physical: build_input_path(path),
        root: root.to_path_buf(),
        membership: Some(membership.clone()),
        outcome: Outcome::Read(input),
    }
}

#[tokio::test]
async fn build_prompt_directory_and_failed_read_logging() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let package = root.join("buildSrc/src/main/java/package");
    std::fs::create_dir_all(&package).unwrap();
    let path = package.join("Plugin.java");
    std::fs::write(&path, "class Plugin {}\n").unwrap();
    let live = discover(root);
    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut state = ServerState::new(client);
    state.roots = vec![root.to_path_buf()];
    state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientTrusted;
    let roots = [(root.to_path_buf(), Some(live.clone()))];
    assert!(
        read_observation(
            &roots,
            |root| state.folder_trust_probe().is_trusted(root),
            state.client_trust,
            package
        )
        .is_none()
    );
    let check = state.workspace.build_prompts.start(
        state.connection_id,
        vec![path.clone()],
        state.roots.clone(),
        state.workspace.watch.generation(),
    );
    let unreadable = Observation {
        membership: None,
        ..observation(root, &path, &live, BuildInput::Unreadable)
    };
    install(&mut state, check, vec![unreadable]);
    let warning = wire
        .until(|message| message["method"] == "window/logMessage")
        .await;
    assert_eq!(warning["params"]["type"], 2);
    assert!(
        warning["params"]["message"]
            .as_str()
            .unwrap()
            .contains("could not read build input")
    );
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let special = read_observation(
        &roots,
        |root| state.folder_trust_probe().is_trusted(root),
        state.client_trust,
        path.clone(),
    )
    .unwrap();
    assert!(matches!(
        special.outcome,
        Outcome::Read(BuildInput::NotRegular)
    ));
    let check = state.workspace.build_prompts.start(
        state.connection_id,
        vec![path],
        state.roots.clone(),
        state.workspace.watch.generation(),
    );
    install(&mut state, check, vec![special]);
    let warning = wire
        .until(|message| message["method"] == "window/logMessage")
        .await;
    assert_eq!(warning["params"]["type"], 2);
    assert!(
        warning["params"]["message"]
            .as_str()
            .unwrap()
            .contains("is not a regular file")
    );
    vlie_lsp_session::window::log_info(&state.client, "done");
    wire.until(|m| m["params"]["message"] == "done").await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "window/showMessageRequest"),
        "failed reads must emit no sync prompt: {:?}",
        wire.seen()
    );
}

/// Use the real disconnect and register paths with independent editors
/// sharing the same workspace data. A surviving report can deliver
/// immediately, or re-enter disk admission after a subsequent reload.
#[tokio::test]
async fn build_prompt_disconnect_preserves_surviving_connection_checks() {
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("kept");
    let departed = dir.path().join("departed");
    std::fs::create_dir(&kept).unwrap();
    std::fs::create_dir(&departed).unwrap();
    let path = kept.join("pom.xml");
    let departed_path = departed.join("pom.xml");
    std::fs::write(&path, "<project/>").unwrap();
    std::fs::write(&departed_path, "<project/>").unwrap();
    let mut b = crate::support::state::closed_state();
    b.roots = vec![kept.clone()];
    b.connection_roots = Some(b.roots.clone());
    b.register_connection();
    let mut a = crate::support::state::closed_state();
    a.roots = vec![departed.clone()];
    a.connection_roots = Some(a.roots.clone());
    std::mem::swap(&mut a.workspace, &mut b.workspace);
    a.register_connection();
    std::mem::swap(&mut a.workspace, &mut b.workspace);
    b.register_connection();
    let live = discover(&kept);
    let departed_live = discover(&departed);
    let old_generation = b.workspace.watch.generation();
    let check = b.workspace.build_prompts.start(
        b.connection_id,
        vec![path.clone(), departed_path.clone()],
        b.roots.clone(),
        old_generation,
    );
    std::mem::swap(&mut a.workspace, &mut b.workspace);
    a.disconnect_connection();
    std::mem::swap(&mut a.workspace, &mut b.workspace);
    let reading = Observation {
        membership: None,
        ..observation(&kept, &path, &live, hash_build_input(&path))
    };
    let retired = observation(
        &departed,
        &departed_path,
        &departed_live,
        hash_build_input(&departed_path),
    );
    assert!(b.workspace.build_prompts.accepts(check, &reading));
    assert!(!b.workspace.build_prompts.accepts(check, &retired));
    // The next writer turn may reload the database and watch generation
    // for the shrunken root union. The report remains scoped to B.
    b.workspace.started = true;
    assert!(b.register_connection());
    assert!(!b.workspace.build_prompts.accepts(check, &reading));
    b.workspace.build_prompts.abandon(check, old_generation);
    let (_, replay_roots) = b
        .workspace
        .build_prompts
        .resume(check, b.connection_id, b.workspace.watch.generation())
        .unwrap();
    assert_eq!(replay_roots.as_slice(), std::slice::from_ref(&kept));
    // An abandoned outcome from the old attempt cannot clear the new.
    b.workspace.build_prompts.abandon(check, old_generation);
    let (client, mut wire) = crate::support::wire::Wire::capture();
    b.client = client;
    install(&mut b, check, vec![reading, retired]);
    let prompt = wire
        .until(|message| message["method"] == "window/showMessageRequest")
        .await;
    assert_eq!(
        prompt["params"]["message"],
        "pom.xml changed. Sync the project model?"
    );
    vlie_lsp_session::window::log_info(&b.client, "done");
    wire.until(|m| m["params"]["message"] == "done").await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "window/showMessageRequest"),
        "departed folder must emit no second prompt: {:?}",
        wire.seen()
    );
    assert_eq!(b.workspace.build_prompts.counts().observations, 1);
}

async fn inspect_until(
    wire: &mut crate::support::wire::Wire,
    id: &mut i64,
    method: &str,
    ready: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            *id += 1;
            wire.send_request(*id, method, serde_json::Value::Null)
                .await;
            let result = wire.response(*id).await["result"].clone();
            if ready(&result) {
                return result;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("build observations and discovery settled")
}

/// The effective user configuration participates in freshness discovery
/// but every edit follows configuration dispatch in both sync modes.
#[tokio::test]
async fn build_prompt_user_configuration_uses_config_dispatch() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};
    const CHILD: &str = "VLIE_TEST_BUILD_PROMPT_CONFIG_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let home = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "window_build_sync::build_prompt_user_configuration_uses_config_dispatch",
            ])
            .env(CHILD, "1")
            .env("XDG_CONFIG_HOME", home.path())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    enum Inspect {}
    impl Request for Inspect {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/inspectConfigPrompt");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    let user = vlie_sync_dispatch::config::user_config_path().unwrap();
    std::fs::create_dir_all(user.parent().unwrap()).unwrap();
    std::fs::write(&user, "[format]\nindent_width = 2\n").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let physical = build_input_path(&user);
    let mut wire = crate::support::wire::Wire::serve(move |router| {
        router.request::<Inspect, _>(move |state, _| {
            let root = &state.roots[0];
            let width = state.workspace.project_configs.first().map(|(_, config)| {
                config
                    .format
                    .resolve(
                        vlie_core::Language::Java,
                        &root.join("A.java"),
                        Default::default(),
                    )
                    .indent_width
            });
            let member = state
                .workspace
                .staleness
                .inputs(root)
                .is_some_and(|inputs| inputs.contains_file(&physical));
            std::future::ready(Ok(json!({
                "member": member,
                "checks": state.workspace.build_prompts.counts().started,
                "sync_in_flight": state.syncs.in_flight(),
                "width": width,
                "automatic": state.settings.sync == SyncMode::Automatic,
            })))
        });
    });
    wire.initialize_ready(
        json!({"rootUri": vlie_lsp_session::uri::from_path(dir.path()).0,
        "capabilities": {}, "initializationOptions": {"trusted": true}, "trace": "messages"}),
    )
    .await;
    let mut id = 0;
    let initial = inspect_until(&mut wire, &mut id, "test/inspectConfigPrompt", |result| {
        result["member"] == true
    })
    .await;
    for (mode, width) in [("ask", 4), ("automatic", 6)] {
        wire.notify(
            "workspace/didChangeConfiguration",
            json!({"settings": {"vlie": {"sync": mode}}}),
        )
        .await;
        std::fs::write(&user, format!("[format]\nindent_width = {width}\n")).unwrap();
        wire.notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": vlie_lsp_session::uri::from_path(&user).0, "type": 2}]}),
        )
        .await;
        let changed = inspect_until(&mut wire, &mut id, "test/inspectConfigPrompt", |result| {
            result["width"] == width && result["automatic"] == (mode == "automatic")
        })
        .await;
        assert_eq!(changed["checks"], initial["checks"]);
        assert_eq!(changed["sync_in_flight"], false);
        assert!(
            !wire
                .seen()
                .iter()
                .any(|m| m["method"] == "window/showMessageRequest"),
            "user config edits must not emit sync prompts: {:?}",
            wire.seen()
        );
    }
}

/// The real watched-file notification can queue its hash behind disk
/// admission while an interactive request continues on the writer.
#[tokio::test]
async fn build_prompt_watcher_uses_disk_admission_without_a_snapshot() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};

    enum Hold {}
    impl Request for Hold {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/holdBuildDisk");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum Inspect {}
    impl Request for Inspect {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/inspectBuildPrompt");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("build.gradle.kts");
    let physical = build_input_path(&path);
    let (entered, wait) = tokio::sync::oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel::<()>();
    let held = parking_lot::Mutex::new(Some((entered, blocked)));
    let scheduler = vlie_runtime::scheduler::Scheduler::new(1, 1).unwrap();
    let mut wire = crate::support::wire::Wire::serve_with_scheduler(scheduler, move |router| {
        router
            .request::<Hold, _>(move |state, _| {
                let (entered, blocked) = held.lock().take().unwrap();
                vlie_lsp_session::executor::on_disk(
                    state,
                    &state.roots,
                    move || {
                        entered.send(()).unwrap();
                        blocked.recv().unwrap();
                    },
                    |_, ()| Ok(Value::Null),
                )
            })
            .request::<Inspect, _>(move |state, _| {
                let member = state
                    .roots
                    .first()
                    .and_then(|root| state.workspace.staleness.inputs(root))
                    .is_some_and(|inputs| inputs.contains_file(&physical));
                std::future::ready(Ok(json!({
                    "pending": state.workspace.build_prompts.counts().pending,
                    "asked": state.workspace.build_prompts.counts().observations,
                    "snapshots": state.workspace.db.outstanding_snapshots(),
                    "watch_generation": state.workspace.watch.generation(),
                    "checks": state.workspace.build_prompts.counts().started,
                    "member": member,
                })))
            });
    });
    wire.initialize_ready(json!({
        "rootUri": vlie_lsp_session::uri::from_path(dir.path()).0,
        "capabilities": {},
        "initializationOptions": {"trusted": true},
        "trace": "messages"
    }))
    .await;
    wire.wait_for_usage_collection().await;
    wire.send_request(1, "test/holdBuildDisk", Value::Null)
        .await;
    tokio::time::timeout(std::time::Duration::from_secs(10), wait)
        .await
        .unwrap()
        .unwrap();
    std::fs::write(&path, [0xff]).unwrap();
    wire.notify(
        "workspace/didChangeWatchedFiles",
        json!({
            "changes": [{"uri": vlie_lsp_session::uri::from_path(&path).0, "type": 1}]
        }),
    )
    .await;
    wire.send_request(2, "test/inspectBuildPrompt", Value::Null)
        .await;
    let held = wire.response(2).await;
    assert!(held["result"]["pending"].as_u64().unwrap() > 0);
    assert_eq!(held["result"]["asked"], 0);
    assert_eq!(held["result"]["snapshots"], 0);
    // A live report must also survive a watch generation restart. The
    // old scheduled hash cannot deliver; indexing admits a fresh check.
    wire.notify(
        "workspace/didChangeWorkspaceFolders",
        json!({
            "event": {"added": [], "removed": []}
        }),
    )
    .await;
    wire.send_request(3, "test/inspectBuildPrompt", Value::Null)
        .await;
    let restarted = wire.response(3).await;
    assert_eq!(restarted["result"]["asked"], 0);
    assert!(
        restarted["result"]["watch_generation"].as_u64()
            > held["result"]["watch_generation"].as_u64()
    );
    release.send(()).unwrap();
    let prompt = wire
        .until(|message| {
            message["method"] == "window/showMessageRequest"
                && message["params"]["message"]
                    == "build.gradle.kts changed. Sync the project model?"
        })
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": prompt["id"], "result": null}))
        .await;
    // The held disk request has no watch-generation dependency, unlike
    // the build notification, so its response still succeeds.
    assert_eq!(wire.response(1).await["result"], Value::Null);
    let mut id = 3;
    let initial = inspect_until(&mut wire, &mut id, "test/inspectBuildPrompt", |result| {
        result["pending"] == 0 && result["member"] == true
    })
    .await;
    assert_eq!(initial["asked"], 1);
    wire.forget_seen();
    wire.notify(
        "workspace/didChangeWatchedFiles",
        json!({
            "changes": [{"uri": vlie_lsp_session::uri::from_path(&path).0, "type": 2}]
        }),
    )
    .await;
    let duplicate = inspect_until(&mut wire, &mut id, "test/inspectBuildPrompt", |result| {
        result["pending"] == 0 && result["checks"].as_u64() > initial["checks"].as_u64()
    })
    .await;
    assert_eq!(duplicate["asked"], 1);
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "window/showMessageRequest"),
        "duplicate content must emit no second prompt: {:?}",
        wire.seen()
    );
    std::fs::remove_file(&path).unwrap();
    wire.notify(
        "workspace/didChangeWatchedFiles",
        json!({
            "changes": [{"uri": vlie_lsp_session::uri::from_path(&path).0, "type": 3}]
        }),
    )
    .await;
    let deletion_prompt = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": deletion_prompt["id"], "result": null}))
        .await;
    let deletion = inspect_until(&mut wire, &mut id, "test/inspectBuildPrompt", |result| {
        result["pending"] == 0 && result["member"] == false
    })
    .await;
    assert_eq!(deletion["asked"], 0);
    std::fs::write(&path, [0xff]).unwrap();
    wire.notify(
        "workspace/didChangeWatchedFiles",
        json!({
            "changes": [{"uri": vlie_lsp_session::uri::from_path(&path).0, "type": 1}]
        }),
    )
    .await;
    let recreation_prompt = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": recreation_prompt["id"], "result": null}))
        .await;
    let recreation = inspect_until(&mut wire, &mut id, "test/inspectBuildPrompt", |result| {
        result["pending"] == 0 && result["member"] == true && result["asked"] == 1
    })
    .await;
    assert_eq!(recreation["asked"], 1);
    wire.notify(
        "workspace/didChangeWorkspaceFolders",
        json!({
            "event": {"added": [], "removed": [{
                "uri": vlie_lsp_session::uri::from_path(dir.path()).0, "name": "workspace"
            }]}
        }),
    )
    .await;
    id += 1;
    wire.send_request(id, "test/inspectBuildPrompt", Value::Null)
        .await;
    let removed = wire.response(id).await;
    assert_eq!(removed["result"]["asked"], 0);
    assert_eq!(removed["result"]["pending"], 0);
}

#[test]
fn candidate_admits_conventional_build_files_and_discovered_staleness_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let base = vlie_vfs::Vfs::canonical_path(dir.path());
    let root = base.join("app");
    let shared = base.join("shared");
    std::fs::create_dir_all(root.join("src/main/java")).unwrap();
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::create_dir_all(&shared).unwrap();

    let ext_script = shared.join("common.custom");
    let local_script = root.join("scripts/local.custom");
    let unrelated_script = shared.join("unrelated.custom");
    std::fs::write(&ext_script, "ext.a = 1\n").unwrap();
    std::fs::write(&local_script, "ext.b = 2\n").unwrap();
    std::fs::write(&unrelated_script, "ext.c = 3\n").unwrap();
    std::fs::write(
        root.join("build.gradle"),
        "apply from: '../shared/common.custom'\napply from: 'scripts/local.custom'\n",
    )
    .unwrap();

    let mut state = crate::support::state::closed_state();
    state.roots = vec![root.clone()];

    // Before staleness discovery installs inputs, only conventional build names match.
    assert!(candidate(&state, &root.join("pom.xml")));
    assert!(candidate(&state, &root.join("build.gradle.kts")));
    assert!(candidate(&state, &root.join("buildSrc/src/Plugin.kt")));
    assert!(!candidate(&state, &root.join("src/main/java/App.java")));
    assert!(!candidate(&state, &ext_script));
    assert!(!candidate(&state, &local_script));

    // Once staleness discovery installs the folder's BuildInputs, applied custom scripts match.
    let generation = state.workspace.staleness.start(&state.roots);
    let (checked_root, folder) = vlie_lsp_build_state::staleness::check(root);
    state.workspace.staleness.install(
        checked_root,
        generation,
        folder,
        &mut state.workspace.build_prompts,
    );
    assert!(candidate(&state, &ext_script));
    assert!(candidate(&state, &local_script));
    assert!(!candidate(&state, &unrelated_script));
}

#[tokio::test]
async fn untrusted_refusal_logs_error_without_prompt_and_automatic_mode_emits_sync_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let root = vlie_vfs::Vfs::canonical_path(dir.path());
    let pom = root.join("pom.xml");
    std::fs::write(&pom, "<project/>").unwrap();
    let live = discover(&root);

    // Untrusted `Outcome::Refused` logs an error without prompting or recording an observation.
    let (client, mut refused_wire) = crate::support::wire::Wire::capture();
    let mut untrusted = ServerState::new(client);
    untrusted.roots = vec![root.clone()];
    untrusted.client_trust = vlie_sync_dispatch::TrustPolicy::ClientUntrusted;
    let memberships = [(root.clone(), Some(live.clone()))];
    let obs = read_observation(
        &memberships,
        |folder| untrusted.folder_trust_probe().is_trusted(folder),
        untrusted.client_trust,
        pom.clone(),
    )
    .unwrap();
    assert!(matches!(obs.outcome, Outcome::Refused(_)));
    let check = untrusted.workspace.build_prompts.start(
        untrusted.connection_id,
        vec![pom.clone()],
        untrusted.roots.clone(),
        untrusted.workspace.watch.generation(),
    );
    install(&mut untrusted, check, vec![obs]);
    let error_log = refused_wire
        .until(|m| m["method"] == "window/logMessage")
        .await;
    assert_eq!(error_log["params"]["type"], 1);
    assert!(
        error_log["params"]["message"]
            .as_str()
            .unwrap()
            .contains("refused:")
    );
    assert_eq!(untrusted.workspace.build_prompts.counts().observations, 0);
    vlie_lsp_session::window::log_info(&untrusted.client, "refused-done");
    refused_wire
        .until(|m| m["params"]["message"] == "refused-done")
        .await;
    assert!(
        !refused_wire
            .seen()
            .iter()
            .any(|m| m["method"] == "window/showMessageRequest")
    );

    // Trusted `SyncMode::Automatic` emits `SyncAccepted` once per distinct digest without prompts.
    let (auto_client, mut accepted, mut auto_wire) =
        crate::support::wire::Wire::capture_events::<SyncAccepted>();
    let mut automatic = ServerState::new(auto_client);
    automatic.roots = vec![root.clone()];
    automatic.client_trust = vlie_sync_dispatch::TrustPolicy::ClientTrusted;
    automatic.settings.sync = SyncMode::Automatic;
    std::fs::write(
        &pom,
        "<project><modelVersion>4.0.0</modelVersion></project>",
    )
    .unwrap();
    let digest = hash_build_input(&pom);
    let check_one = automatic.workspace.build_prompts.start(
        automatic.connection_id,
        vec![pom.clone()],
        automatic.roots.clone(),
        automatic.workspace.watch.generation(),
    );
    let first_obs = Observation {
        membership: None,
        ..observation(&root, &pom, &live, digest.clone())
    };
    install(&mut automatic, check_one, vec![first_obs]);
    let events = accepted.within(Duration::from_millis(20)).await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, root);

    let check_two = automatic.workspace.build_prompts.start(
        automatic.connection_id,
        vec![pom.clone()],
        automatic.roots.clone(),
        automatic.workspace.watch.generation(),
    );
    let repeat_obs = Observation {
        membership: None,
        ..observation(&root, &pom, &live, digest)
    };
    install(&mut automatic, check_two, vec![repeat_obs]);
    assert!(accepted.within(Duration::from_millis(20)).await.is_empty());
    vlie_lsp_session::window::log_info(&automatic.client, "auto-done");
    auto_wire
        .until(|m| m["params"]["message"] == "auto-done")
        .await;
    assert!(
        !auto_wire
            .seen()
            .iter()
            .any(|m| m["method"] == "window/showMessageRequest")
    );
}

#[tokio::test]
async fn replay_resumes_connected_origin_and_finishes_departed_or_closed_connections() {
    use gen_lsp_types::{
        LspNotificationMethod, LspRequestMethod, MessageDirection, Notification, Request,
    };
    use serde_json::{Value, json};

    enum TriggerReplay {}
    impl Notification for TriggerReplay {
        type Params = Value;
        const METHOD: LspNotificationMethod<'static> =
            LspNotificationMethod::Custom("test/triggerBuildReplay");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum PendingCount {}
    impl Request for PendingCount {
        type Params = Value;
        type Result = usize;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/buildPendingCount");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = vlie_vfs::Vfs::canonical_path(dir.path());
    let target = root.join("pom.xml");
    std::fs::write(&target, "<project/>").unwrap();

    let mut wire = crate::support::wire::Wire::serve(move |router| {
        router
            .notification::<TriggerReplay>(move |state, _| {
                let mut closed_peer = crate::support::state::closed_state();
                closed_peer.roots = state.roots.clone();
                closed_peer.connection_roots = Some(closed_peer.roots.clone());
                std::mem::swap(&mut state.workspace, &mut closed_peer.workspace);
                closed_peer.register_connection();
                std::mem::swap(&mut state.workspace, &mut closed_peer.workspace);

                let generation = state.workspace.watch.generation();
                let roots = state.roots.clone();
                for owner in [state.connection_id, closed_peer.connection_id, u64::MAX] {
                    state.workspace.build_prompts.start(
                        owner,
                        vec![target.clone()],
                        roots.clone(),
                        generation,
                    );
                }
                assert_eq!(state.workspace.build_prompts.counts().pending, 3);
                state.workspace.watch.invalidate();
                state.workspace.build_prompts.pause();
                replay(state);
                assert_eq!(state.workspace.build_prompts.counts().pending, 1);
                ControlFlow::Continue(())
            })
            .request::<PendingCount, _>(|state, _| {
                std::future::ready(Ok(state.workspace.build_prompts.counts().pending))
            });
    });

    wire.initialize_ready(json!({
        "rootUri": vlie_lsp_session::uri::from_path(&root).0,
        "capabilities": {},
        "initializationOptions": {"trusted": true},
        "trace": "messages",
    }))
    .await;

    wire.notify("test/triggerBuildReplay", Value::Null).await;
    let prompt = wire
        .until(|m| {
            m["method"] == "window/showMessageRequest"
                && m["params"]["message"] == "pom.xml changed. Sync the project model?"
        })
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": prompt["id"], "result": null}))
        .await;
    wire.send_request(1, "test/buildPendingCount", Value::Null)
        .await;
    assert_eq!(wire.response(1).await["result"], 0);
}
