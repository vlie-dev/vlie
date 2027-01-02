// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use gen_lsp_types::{
    LspNotificationMethod, LspRequestMethod, MessageDirection, Notification, Request,
};
use serde_json::{Value, json};
use vlie_lsp_delivery::window::Progress;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::sync::{
    Synced, failed_builds, finish_sync, offer_first_syncs, remove_folder, request, start_sync,
};
use vlie_lsp_session::window::{self, SyncAccepted};
use vlie_lsp_session::workspace::SyncMode;
use vlie_vfs::Vfs;

use crate::support::wire::{ServeWire as _, Wire};

#[test]
fn a_delayed_sync_acceptance_cannot_start_after_folder_removal() {
    let mut state = crate::support::state::closed_state();
    let root = PathBuf::from("/w/removed");
    start_sync(&mut state, root);
    assert!(!state.syncs.in_flight());
}

#[tokio::test]
async fn superseded_and_removed_syncs_cancel_running_flag_and_skip_staleness_and_logs() {
    let dir = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(dir.path());
    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut state = ServerState::new(client);
    state.roots.push(root.clone());

    let first = state.syncs.start(&root);
    let first_progress = Progress::unreported(state.client.clone());
    let first_cancel = first_progress.cancel_flag();
    assert!(
        state
            .syncs
            .attach_cancel(&root, first, first_cancel.clone())
    );

    // Superseding flips the running cancel flag immediately.
    let second = state.syncs.start(&root);
    assert!(first_cancel.load(Ordering::Acquire));

    let second_progress = Progress::unreported(state.client.clone());
    let second_cancel = second_progress.cancel_flag();
    assert!(
        state
            .syncs
            .attach_cancel(&root, second, second_cancel.clone())
    );

    // Superseded completion logs nothing, sends no status, and starts no staleness check.
    finish_sync(
        &mut state,
        Synced {
            root: root.clone(),
            generation: first,
            result: Err(std::io::Error::other("superseded boom").into()),
            incomplete: None,
            capture: Some("superseded uncaptured".into()),
            capture_off: true,
            progress: first_progress,
        },
    );
    assert_eq!(
        crate::support::state::jobs_started(&state, "model freshness"),
        0
    );

    // Removing the folder flips the running cancel flag immediately.
    remove_folder(&mut state, &root);
    state.roots.retain(|folder| folder != &root);
    assert!(second_cancel.load(Ordering::Acquire));

    // Removed completion logs nothing, sends no status, and starts no staleness check.
    finish_sync(
        &mut state,
        Synced {
            root,
            generation: second,
            result: Err(std::io::Error::other("removed boom").into()),
            incomplete: None,
            capture: Some("removed uncaptured".into()),
            capture_off: true,
            progress: second_progress,
        },
    );
    assert_eq!(
        crate::support::state::jobs_started(&state, "model freshness"),
        0
    );

    window::log_info(&state.client, "sync-test-sentinel");
    let sentinel = wire
        .until(|message| {
            let method = message["method"].as_str().unwrap_or_default();
            assert_ne!(
                method, "vlie/syncStatus",
                "superseded/removed sync must not emit syncStatus: {message}"
            );
            if method == "window/logMessage" {
                let text = message["params"]["message"].as_str().unwrap_or_default();
                if text == "sync-test-sentinel" {
                    return true;
                }
                panic!("unexpected log message for superseded/removed sync: {text}");
            }
            false
        })
        .await;
    assert_eq!(sentinel["params"]["message"], "sync-test-sentinel");
}

#[cfg(unix)]
#[tokio::test]
async fn offered_deduplicates_canonical_symlink_aliases() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::write(real.join("pom.xml"), "<project/>").unwrap();
    let alias = dir.path().join("alias");
    std::os::unix::fs::symlink(&real, &alias).unwrap();

    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut state = ServerState::new(client);
    state.roots = vec![real.clone()];
    state.syncs.queue_first_syncs([real]);
    offer_first_syncs(&mut state);
    let first_prompt = wire
        .until(|message| message["method"] == "window/showMessageRequest")
        .await;
    assert!(
        first_prompt["params"]["message"]
            .as_str()
            .unwrap()
            .contains("has not been synced")
    );

    assert_eq!(state.syncs.first_offer_count(), 1);

    // Re-adding the same folder through a symlink alias must not re-offer.
    state.roots = vec![alias.clone()];
    state.syncs.queue_first_syncs([alias]);
    offer_first_syncs(&mut state);

    assert_eq!(state.syncs.first_offer_count(), 1);

    window::log_info(&state.client, "offer-sentinel");
    let sentinel = wire
        .until(|message| {
            assert_ne!(
                message["method"], "window/showMessageRequest",
                "symlink alias must not trigger a second first-sync prompt: {message}"
            );
            message["method"] == "window/logMessage"
                && message["params"]["message"] == "offer-sentinel"
        })
        .await;
    assert_eq!(sentinel["params"]["message"], "offer-sentinel");
}

#[tokio::test]
async fn accepted_sync_trust_refusal_logs_remedy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let config_dir = tempfile::tempdir().unwrap();
    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut state = ServerState::new(client);
    state.roots = vec![root.clone()];
    state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientUntrusted;

    start_sync(&mut state, root.clone());
    let client_log = wire
        .until(|message| message["method"] == "window/logMessage")
        .await;
    let client_text = client_log["params"]["message"].as_str().unwrap();
    assert!(
        client_text.contains("refused:")
            && client_text.contains("trust the folder in your editor, then sync again"),
        "missing client-untrusted remedy in: {client_text}"
    );

    state.client_trust = vlie_sync_dispatch::TrustPolicy::UserList;
    state.set_trust_config_dir(Some(config_dir.path().to_path_buf()));
    start_sync(&mut state, root.clone());
    let user_log = wire
        .until(|message| message["method"] == "window/logMessage")
        .await;
    let user_text = user_log["params"]["message"].as_str().unwrap();
    let expected_remedy = vlie_sync_dispatch::trust_grant_remedy(&root);
    assert!(
        user_text.contains("refused:") && user_text.contains(&expected_remedy),
        "missing user-list remedy `{expected_remedy}` in: {user_text}"
    );
}

/// REQ-8698: a model with a failed build is reported with each failed
/// build's path and the first line of its error, and a complete one with
/// nothing.
#[test]
fn an_incomplete_sync_names_its_failed_builds() {
    let mut config: vlie_sync_dispatch::ProjectConfig =
        serde_json::from_str(r#"{"version": 2, "modules": []}"#).unwrap();
    assert_eq!(failed_builds(&config), None);
    config.failed_builds = vec![
        vlie_sync_dispatch::FailedBuild {
            path: ".".into(),
            error: "* What went wrong:\nDeprecated Gradle features".into(),
            unresolved_only: false,
            downloads: Vec::new(),
        },
        vlie_sync_dispatch::FailedBuild {
            path: "plugin".into(),
            error: "Gradle failed: boom".into(),
            unresolved_only: false,
            downloads: Vec::new(),
        },
    ];
    assert_eq!(
        failed_builds(&config).as_deref(),
        Some(".: * What went wrong:\nDeprecated Gradle features\nplugin: Gradle failed: boom")
    );
}

#[tokio::test]
async fn offer_first_syncs_respects_descriptors_existing_models_trust_and_sync_mode() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain");
    let synced = dir.path().join("synced");
    let maven = dir.path().join("maven");
    let gradle = dir.path().join("gradle");
    for folder in [&plain, &synced, &maven, &gradle] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::create_dir_all(synced.join(".vlie")).unwrap();
    std::fs::write(synced.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(
        synced.join(".vlie/project.json"),
        r#"{"version": 3, "modules": []}"#,
    )
    .unwrap();
    std::fs::write(maven.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(gradle.join("build.gradle.kts"), "").unwrap();

    // SyncMode::Ask prompts for unsynced Maven and Gradle folders only.
    let (client, mut wire) = Wire::capture();
    let mut ask_state = ServerState::new(client);
    ask_state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientTrusted;
    ask_state.settings.sync = SyncMode::Ask;
    ask_state.roots = vec![plain.clone(), synced.clone(), maven.clone(), gradle.clone()];
    ask_state.syncs.queue_first_syncs(ask_state.roots.clone());
    offer_first_syncs(&mut ask_state);
    assert_eq!(ask_state.syncs.first_offer_count(), 2);
    let first_ask = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    let second_ask = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    let messages = [
        first_ask["params"]["message"].as_str().unwrap(),
        second_ask["params"]["message"].as_str().unwrap(),
    ];
    assert!(messages.iter().any(|text| text.contains("maven")));
    assert!(messages.iter().any(|text| text.contains("gradle")));

    // SyncMode::Automatic on an untrusted workspace still prompts rather than auto-starting.
    let (client, mut untrusted_wire) = Wire::capture();
    let mut untrusted_state = ServerState::new(client);
    untrusted_state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientUntrusted;
    untrusted_state.settings.sync = SyncMode::Automatic;
    untrusted_state.roots = vec![maven.clone()];
    untrusted_state.syncs.queue_first_syncs([maven.clone()]);
    offer_first_syncs(&mut untrusted_state);
    let untrusted_prompt = untrusted_wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    assert!(
        untrusted_prompt["params"]["message"]
            .as_str()
            .unwrap()
            .contains("has not been synced")
    );

    // SyncMode::Automatic on a trusted workspace emits SyncAccepted directly without prompting.
    let (client, mut accepted, mut auto_wire) = Wire::capture_events::<SyncAccepted>();
    let mut auto_state = ServerState::new(client);
    auto_state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientTrusted;
    auto_state.settings.sync = SyncMode::Automatic;
    auto_state.roots = vec![plain, synced, maven.clone(), gradle.clone()];
    auto_state.syncs.queue_first_syncs(auto_state.roots.clone());
    offer_first_syncs(&mut auto_state);
    let started: Vec<PathBuf> = accepted
        .within(Duration::from_millis(25))
        .await
        .into_iter()
        .map(|SyncAccepted(root)| root)
        .collect();
    assert_eq!(started, vec![maven, gradle]);
    window::log_info(&auto_state.client, "auto-done");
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
async fn trust_revocation_or_published_model_between_prompt_and_acceptance_skips_build() {
    enum Drive {}
    impl Notification for Drive {
        type Params = Value;
        const METHOD: LspNotificationMethod<'static> =
            LspNotificationMethod::Custom("test/driveSync");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum Inspect {}
    impl Request for Inspect {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/inspectSyncState");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let trust_dir = tempfile::tempdir().unwrap();
    let revoked = Vfs::canonical_path(&dir.path().join("revoked"));
    let published = Vfs::canonical_path(&dir.path().join("published"));
    for root in [&revoked, &published] {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
        vlie_sync_dispatch::trust_workspace_in(root, Some(trust_dir.path())).unwrap();
    }
    let trust_config = trust_dir.path().to_path_buf();
    let mut wire = Wire::serve(move |router| {
        router.state_mut().set_trust_config_dir(Some(trust_config));
        router
            .notification::<Drive>(|state, params| {
                if let Some(raw) = params["request"].as_str() {
                    request(state, PathBuf::from(raw));
                }
                ControlFlow::Continue(())
            })
            .request::<Inspect, _>(|state, _| {
                std::future::ready(Ok(json!({
                    "in_flight": state.syncs.in_flight(),
                    "jobs": crate::support::state::jobs_started(state, "project sync"),
                })))
            });
    });

    wire.initialize_with(json!({
        "processId": null,
        "trace": "messages",
        "workspaceFolders": [
            {"uri": vlie_lsp_session::uri::from_path(&revoked).0, "name": "revoked"},
            {"uri": vlie_lsp_session::uri::from_path(&published).0, "name": "published"},
        ],
        "capabilities": {},
    }))
    .await;

    let first_prompt = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    let second_prompt = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    let (revoked_prompt, published_prompt) = if first_prompt["params"]["message"]
        .as_str()
        .unwrap()
        .contains("revoked")
    {
        (first_prompt, second_prompt)
    } else {
        (second_prompt, first_prompt)
    };

    // Revoke trust before the user clicks "Sync" on the first prompt.
    vlie_sync_dispatch::revoke_workspace_in(&revoked, Some(trust_dir.path())).unwrap();
    wire.send(json!({
        "jsonrpc": "2.0",
        "id": revoked_prompt["id"],
        "result": {"title": "Sync"},
    }))
    .await;
    let refusal = wire
        .until(|m| {
            m["method"] == "window/logMessage"
                && m["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.contains("refused:"))
        })
        .await;
    assert_eq!(refusal["params"]["type"], 1);

    // Publish `.vlie/project.json` externally before the user clicks "Sync" on the second prompt.
    std::fs::create_dir_all(published.join(".vlie")).unwrap();
    std::fs::write(
        published.join(".vlie/project.json"),
        r#"{"version": 3, "modules": []}"#,
    )
    .unwrap();
    wire.send(json!({
        "jsonrpc": "2.0",
        "id": published_prompt["id"],
        "result": {"title": "Sync"},
    }))
    .await;
    wire.until(|m| {
        m["method"] == "$/logTrace"
            && m["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains("is no longer needed"))
    })
    .await;

    // Direct `sync::request` on the untrusted folder also refuses without starting a build.
    wire.notify(
        "test/driveSync",
        json!({"request": revoked.to_str().unwrap()}),
    )
    .await;
    wire.until(|m| {
        m["method"] == "window/logMessage"
            && m["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains("refused:"))
    })
    .await;

    wire.send_request(1, "test/inspectSyncState", Value::Null)
        .await;
    let inspected = wire.response(1).await;
    assert_eq!(inspected["result"]["in_flight"], false);
    assert_eq!(inspected["result"]["jobs"], 0);
}

#[tokio::test]
async fn superseded_and_removed_progress_tokens_end_cancelled_without_spawning_builds() {
    enum Action {}
    impl Notification for Action {
        type Params = Value;
        const METHOD: LspNotificationMethod<'static> =
            LspNotificationMethod::Custom("test/progressSyncAction");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum Jobs {}
    impl Request for Jobs {
        type Params = Value;
        type Result = u64;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/projectSyncJobs");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(dir.path());
    let target = root.clone();
    let mut wire = Wire::serve(move |router| {
        router
            .notification::<Action>(move |state, action| {
                match action.as_str() {
                    Some("start") => start_sync(state, target.clone()),
                    Some("remove") => {
                        remove_folder(state, &target);
                        state.roots.retain(|folder| folder != &target);
                    }
                    _ => {}
                }
                ControlFlow::Continue(())
            })
            .request::<Jobs, _>(|state, _| {
                std::future::ready(Ok(crate::support::state::jobs_started(
                    state,
                    "project sync",
                )))
            });
    });

    wire.initialize_ready(json!({
        "rootUri": vlie_lsp_session::uri::from_path(&root).0,
        "capabilities": {"window": {"workDoneProgress": true}},
        "initializationOptions": {"trusted": true},
        "trace": "messages",
    }))
    .await;
    wire.forget_seen();

    // Start two syncs before answering the first `workDoneProgress/create`: the second
    // supersedes the first generation while both progress requests are still outstanding.
    wire.notify("test/progressSyncAction", json!("start")).await;
    let create_first = wire
        .until(|m| m["method"] == "window/workDoneProgress/create")
        .await;
    let first_token = create_first["params"]["token"].as_str().unwrap().to_owned();

    wire.notify("test/progressSyncAction", json!("start")).await;
    let create_second = wire
        .until(|m| m["method"] == "window/workDoneProgress/create")
        .await;
    let second_token = create_second["params"]["token"]
        .as_str()
        .unwrap()
        .to_owned();

    // Answering the superseded token ends its progress as "Cancelled" without starting a build.
    wire.send(json!({"jsonrpc": "2.0", "id": create_first["id"], "result": null}))
        .await;
    let first_end = wire
        .until(|m| {
            m["method"] == "$/progress"
                && m["params"]["token"] == first_token
                && m["params"]["value"]["kind"] == "end"
        })
        .await;
    assert_eq!(first_end["params"]["value"]["message"], "Cancelled");

    // Remove the folder before answering the second `workDoneProgress/create`: it too ends
    // as "Cancelled" without spawning a build job.
    wire.notify("test/progressSyncAction", json!("remove"))
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": create_second["id"], "result": null}))
        .await;
    let second_end = wire
        .until(|m| {
            m["method"] == "$/progress"
                && m["params"]["token"] == second_token
                && m["params"]["value"]["kind"] == "end"
        })
        .await;
    assert_eq!(second_end["params"]["value"]["message"], "Cancelled");

    wire.send_request(1, "test/projectSyncJobs", Value::Null)
        .await;
    assert_eq!(wire.response(1).await["result"], 0);
}

#[tokio::test]
async fn multi_folder_sync_reports_every_status_and_reloads_once_when_last_folder_ends() {
    let dir = tempfile::tempdir().unwrap();
    let first = Vfs::canonical_path(&dir.path().join("first"));
    let second = Vfs::canonical_path(&dir.path().join("second"));
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();

    let (client, mut wire) = Wire::capture();
    let mut state = ServerState::new(client);
    state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientTrusted;
    state.roots = vec![first.clone(), second.clone()];
    let state_client = state.client.clone();
    let first_uri = vlie_lsp_session::uri::from_path(&first).0;
    let second_uri = vlie_lsp_session::uri::from_path(&second).0;

    // Wave 1: cancelled + failed across two folders emits both statuses without reloading.
    let g1 = state.syncs.start(&first);
    let g2 = state.syncs.start(&second);
    finish_sync(
        &mut state,
        Synced {
            root: first.clone(),
            generation: g1,
            result: Err(vlie_sync_dispatch::SyncError::Cancelled),
            incomplete: None,
            capture: None,
            capture_off: false,
            progress: Progress::unreported(state_client.clone()),
        },
    );
    assert_eq!(state.workspace.rebuilds.reloads(), 0);
    let cancelled_status = wire.until(|m| m["method"] == "vlie/syncStatus").await;
    assert_eq!(
        cancelled_status["params"],
        json!({"folderUri": first_uri, "status": "cancelled"})
    );

    finish_sync(
        &mut state,
        Synced {
            root: second.clone(),
            generation: g2,
            result: Err(std::io::Error::other("daemon exited").into()),
            incomplete: None,
            capture: None,
            capture_off: false,
            progress: Progress::unreported(state_client.clone()),
        },
    );
    assert_eq!(
        state.workspace.rebuilds.reloads(),
        0,
        "when every folder fails or cancels, the published model did not change"
    );
    let failed_status = wire.until(|m| m["method"] == "vlie/syncStatus").await;
    assert_eq!(
        failed_status["params"],
        json!({"folderUri": second_uri, "status": "failed"})
    );

    // Wave 2: first folder completes with an incomplete model while second is still running;
    // reload waits until the second folder finishes, then runs once.
    let g3 = state.syncs.start(&first);
    let g4 = state.syncs.start(&second);
    finish_sync(
        &mut state,
        Synced {
            root: first.clone(),
            generation: g3,
            result: Ok(()),
            incomplete: Some("app: unresolved dependency".into()),
            capture: None,
            capture_off: false,
            progress: Progress::unreported(state_client.clone()),
        },
    );
    assert_eq!(
        state.workspace.rebuilds.reloads(),
        0,
        "must wait for the remaining folder before reloading"
    );
    let incomplete_status = wire.until(|m| m["method"] == "vlie/syncStatus").await;
    assert_eq!(
        incomplete_status["params"],
        json!({"folderUri": first_uri, "status": "incomplete"})
    );

    finish_sync(
        &mut state,
        Synced {
            root: second,
            generation: g4,
            result: Ok(()),
            incomplete: None,
            capture: Some("javac ran in an external worker".into()),
            capture_off: true,
            progress: Progress::unreported(state_client),
        },
    );
    assert_eq!(
        state.workspace.rebuilds.reloads(),
        1,
        "multi-folder sync must reload the workspace once when the last folder finishes"
    );
    let succeeded_status = wire.until(|m| m["method"] == "vlie/syncStatus").await;
    assert_eq!(
        succeeded_status["params"],
        json!({"folderUri": second_uri, "status": "succeeded"})
    );
    assert!(wire.seen().iter().any(|m| {
        m["method"] == "window/logMessage"
            && m["params"]["type"] == 2
            && m["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains("javac ran in an external worker"))
    }));
    assert!(wire.seen().iter().any(|m| {
        m["method"] == "window/logMessage"
            && m["params"]["type"] == 3
            && m["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains("capture is off"))
    }));
}
