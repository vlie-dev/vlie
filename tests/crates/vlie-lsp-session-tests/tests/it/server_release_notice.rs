// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release notice opt-in, offline suppression, formatting, and one-time
//! delivery tests for language server sessions.

use std::ops::ControlFlow;
use std::path::Path;

use async_lsp::LspService as _;
use gen_lsp_types::{MessageType, ShowMessageNotification, ShowMessageParams};
use serde_json::json;
use tower::Service as _;
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::{ServerState, register_core};
use vlie_lsp_session::{uri, window};
use vlie_release_check::check_with;
use vlie_release_check::release::permitted;
use vlie_test_mocks::lsp::Wire;
use vlie_test_mocks::{FakeClock, MockReleaseTransport};

const DAY_SECS: u64 = 86_400;

/// Release notices are disabled on `ServerState` by default, and when enabled
/// via `enable_release_notices()`, any workspace folder configured with
/// `[sync] offline = true` suppresses background release checks during
/// `initialized` while consuming the one-shot flag.
#[tokio::test]
async fn release_notices_are_disabled_by_default_and_suppressed_by_offline_workspace() {
    // 1. Default session: `enable_release_notices` not called -> no notice on `initialized`.
    let default_root = tempfile::tempdir().unwrap();
    let (client, mut default_wire) = Wire::capture();
    let state = ServerState::new(client);
    let filter = state.client().filter().clone();
    let mut router = Router::new(state, filter);
    register_core(&mut router);

    let init_req = serde_json::from_value(json!({
        "id": 1,
        "method": "initialize",
        "params": {
            "processId": null,
            "rootUri": uri::from_path(default_root.path()),
            "capabilities": {}
        }
    }))
    .unwrap();
    router.call(init_req).await.unwrap();
    let initialized =
        serde_json::from_value(json!({"method": "initialized", "params": {}})).unwrap();
    assert!(matches!(
        router.notify(initialized),
        ControlFlow::Continue(())
    ));
    window::log_info(router.state().client(), "sentinel-default");
    loop {
        let msg = default_wire.next().await;
        if msg["method"] == "window/logMessage" && msg["params"]["message"] == "sentinel-default" {
            break;
        }
        assert_ne!(
            msg["method"], "window/showMessage",
            "release notice must stay off by default: {msg}"
        );
    }

    // 2. Enabled session over a multi-root workspace where one root sets
    //    `[sync] offline = true`: `release_online` is false so the background
    //    worker exits before touching network or user state.
    let online_root = tempfile::tempdir().unwrap();
    let offline_root = tempfile::tempdir().unwrap();
    std::fs::write(
        offline_root.path().join(".vlie.toml"),
        "[sync]\noffline = true\n",
    )
    .unwrap();
    assert!(vlie_sync_dispatch::config::release_online(
        online_root.path(),
        None
    ));
    assert!(!vlie_sync_dispatch::config::release_online(
        offline_root.path(),
        None
    ));

    let (client2, mut offline_wire) = Wire::capture();
    let mut state2 = ServerState::new(client2);
    state2.enable_release_notices();
    let filter2 = state2.client().filter().clone();
    let mut router2 = Router::new(state2, filter2);
    register_core(&mut router2);

    let init_req2 = serde_json::from_value(json!({
        "id": 1,
        "method": "initialize",
        "params": {
            "processId": null,
            "workspaceFolders": [
                {"uri": uri::from_path(online_root.path()), "name": "online"},
                {"uri": uri::from_path(offline_root.path()), "name": "offline"}
            ],
            "capabilities": {}
        }
    }))
    .unwrap();
    router2.call(init_req2).await.unwrap();
    let initialized2 =
        serde_json::from_value(json!({"method": "initialized", "params": {}})).unwrap();
    assert!(matches!(
        router2.notify(initialized2),
        ControlFlow::Continue(())
    ));
    // Give the background `release-notice` thread time to evaluate `release_online` and exit.
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    window::log_info(router2.state().client(), "sentinel-offline");
    loop {
        let msg = offline_wire.next().await;
        if msg["method"] == "window/logMessage" && msg["params"]["message"] == "sentinel-offline" {
            break;
        }
        assert_ne!(
            msg["method"], "window/showMessage",
            "offline workspace must suppress release notice: {msg}"
        );
    }
}

/// Environment and user configuration opt-outs unconditionally block release
/// checks before any transport lookup.
#[test]
fn release_notice_environment_and_user_config_opt_outs() {
    assert!(permitted(|_| false, || Some(None)));
    assert!(permitted(|_| false, || Some(Some(true))));
    assert!(!permitted(|_| false, || Some(Some(false))));
    assert!(!permitted(|_| false, || None));
    for var in ["CI", "VLIE_NO_RELEASE_CHECK", "VLIE_BUNDLED_SERVER"] {
        assert!(
            !permitted(|k| k == var, || Some(Some(true))),
            "{var} must disable release notices"
        );
    }
}

/// Delivering release notices over the LSP `Client` (`ShowMessageNotification`
/// with `MessageType::Info`) formats installer-specific upgrade commands,
/// caches the feed for 24 hours (`FakeClock`), delivers at most once per
/// version, and retries delivery if the transport initially closed.
#[tokio::test]
async fn release_notice_formatting_daily_cache_and_one_time_lsp_delivery() {
    let feed = serde_json::to_vec(&json!([
        {"tag_name": "v9.9.9", "draft": true, "prerelease": false},
        {"tag_name": "nightly-20270101", "draft": false, "prerelease": true},
        {"tag_name": "v2.3.0+build1", "draft": false, "prerelease": false},
        {"tag_name": "v2.1.0", "draft": false, "prerelease": false},
        {"tag_name": "v2.2.0", "draft": false, "prerelease": false},
        {"tag_name": "v2.4.0-rc", "draft": false, "prerelease": true}
    ]))
    .unwrap();

    // Verify installer-specific upgrade instructions across executable locations.
    for (exe, expected_cmd) in [
        ("/home/dev/.cargo/bin/vlied", "cargo install --locked"),
        ("/opt/homebrew/bin/vlied", "brew upgrade vlie"),
        (
            "/home/dev/.local/bin/vlied",
            "install.sh | sh -s -- --version 2.2.0",
        ),
        (
            "/usr/local/bin/vlied",
            "Install both binaries from https://github.com/vlie-dev/vlie/releases/tag/v2.2.0",
        ),
    ] {
        let state_dir = tempfile::tempdir().unwrap();
        let transport = MockReleaseTransport::new(Some(feed.clone()));
        let clock = FakeClock::new(10 * DAY_SECS);
        let (client, mut wire) = Wire::capture();
        check_with(
            state_dir.path(),
            &transport,
            &clock,
            &"1.5.0".parse().unwrap(),
            Path::new(exe),
            |message| {
                client
                    .notify::<ShowMessageNotification>(ShowMessageParams {
                        kind: MessageType::Info,
                        message,
                    })
                    .is_ok()
            },
        )
        .unwrap();
        let shown = wire.next().await;
        assert_eq!(shown["method"], "window/showMessage");
        assert_eq!(shown["params"]["type"], 3);
        let text = shown["params"]["message"].as_str().unwrap();
        assert!(text.starts_with("Vlie 2.2.0 is available."), "{text}");
        assert!(text.contains(expected_cmd), "{exe}: {text}");
        assert_eq!(transport.recorded_urls().len(), 1);
    }

    // One-time delivery, failed-client retry, daily cache window, and preview channel.
    let dir = tempfile::tempdir().unwrap();
    let transport = MockReleaseTransport::new(Some(feed));
    let clock = FakeClock::new(DAY_SECS);
    let closed = crate::support::state::closed_client();

    // 1. Closed client fails `notify` (`false`), so `notified_stable` is not saved yet,
    //    while the feed lookup itself IS cached for the day.
    check_with(
        dir.path(),
        &transport,
        &clock,
        &"1.0.0".parse().unwrap(),
        Path::new("/usr/bin/vlied"),
        |message| {
            closed
                .notify::<ShowMessageNotification>(ShowMessageParams {
                    kind: MessageType::Info,
                    message,
                })
                .is_ok()
        },
    )
    .unwrap();
    assert_eq!(transport.recorded_urls().len(), 1);

    // 2. Next session 60s later reuses the cached daily result (0 new HTTP calls)
    //    and delivers the notice once over a live `Client`.
    clock.advance(60);
    let (client, mut wire) = Wire::capture();
    for _ in 0..2 {
        check_with(
            dir.path(),
            &transport,
            &clock,
            &"1.0.0".parse().unwrap(),
            Path::new("/usr/bin/vlied"),
            |message| {
                client
                    .notify::<ShowMessageNotification>(ShowMessageParams {
                        kind: MessageType::Info,
                        message,
                    })
                    .is_ok()
            },
        )
        .unwrap();
    }
    assert_eq!(transport.recorded_urls().len(), 1);

    // 3. Even after advancing past 24 hours (`DAY_SECS`), re-fetching the same
    //    `v2.2.0` release does NOT notify a second time; a preview binary checks
    //    its own `notified_preview` slot and notifies `2.4.0-rc` once.
    clock.advance(DAY_SECS);
    check_with(
        dir.path(),
        &transport,
        &clock,
        &"1.0.0".parse().unwrap(),
        Path::new("/usr/bin/vlied"),
        |_| panic!("same stable version must not notify twice"),
    )
    .unwrap();
    assert_eq!(transport.recorded_urls().len(), 2);

    check_with(
        dir.path(),
        &transport,
        &clock,
        &"2.0.0-alpha".parse().unwrap(),
        Path::new("/usr/bin/vlied"),
        |message| {
            client
                .notify::<ShowMessageNotification>(ShowMessageParams {
                    kind: MessageType::Info,
                    message,
                })
                .is_ok()
        },
    )
    .unwrap();

    window::log_info(&client, "done");
    let first = wire.next().await;
    let second = wire.next().await;
    let third = wire.next().await;
    assert!(
        first["params"]["message"]
            .as_str()
            .unwrap()
            .contains("2.2.0")
    );
    assert!(
        second["params"]["message"]
            .as_str()
            .unwrap()
            .contains("2.4.0-rc")
    );
    assert_eq!(third["params"]["message"], "done");
}
