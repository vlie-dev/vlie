// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::Ordering;

use std::path::PathBuf;
use vlie_lsp_delivery::window::Progress;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::sync::{
    Synced, failed_builds, finish_sync, offer_first_syncs, remove_folder, start_sync,
};
use vlie_lsp_session::window;
use vlie_vfs::Vfs;

#[test]
fn a_delayed_sync_acceptance_cannot_start_after_folder_removal() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let root = PathBuf::from("/w/removed");
    start_sync(&mut state, root);
    assert!(!state.syncs.in_flight());
}

#[tokio::test]
async fn superseded_and_removed_syncs_cancel_running_flag_and_skip_staleness_and_logs() {
    let dir = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(dir.path());
    let (client, mut wire) = vlie_lsp_tests::wire::Wire::capture();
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
    assert_eq!(state.workspace.jobs.started("model freshness"), 0);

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
    assert_eq!(state.workspace.jobs.started("model freshness"), 0);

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

    let (client, mut wire) = vlie_lsp_tests::wire::Wire::capture();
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
    let (client, mut wire) = vlie_lsp_tests::wire::Wire::capture();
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
