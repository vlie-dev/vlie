// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use gen_lsp_types::{
    LspNotificationMethod, LspRequestMethod, MessageDirection, Notification, Request,
};
use serde_json::{Value, json};
use vlie_lsp_build_state::staleness::Folder;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::staleness::{changed, refresh};
use vlie_sync_dispatch::BuildInputs;
use vlie_test_mocks::lsp_indexing::HeldSourceScanner;
use vlie_test_mocks::lsp_ports::HeldModelCheck;

use crate::support::wire::{ServeWire as _, Wire};

/// What the server shows of its verdicts while a test holds a check.
enum Inspect {}
impl Request for Inspect {
    type Params = Value;
    type Result = Value;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/inspect");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// Start a check of every folder that waits to be released, or apply the
/// change named by the parameter. A notification, as what starts a check
/// in the server is no request.
enum Change {}
impl Notification for Change {
    type Params = Value;
    const METHOD: LspNotificationMethod<'static> = LspNotificationMethod::Custom("test/change");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

type Release = std::sync::mpsc::Sender<()>;

/// Hold every check that runs once it has read the disk, and send the
/// test what releases it.
fn hold(state: &mut ServerState) -> std::sync::mpsc::Receiver<Release> {
    let checker = Arc::new(HeldModelCheck::new());
    let running = checker.hold();
    state.set_model_check(checker);
    running
}

/// What the server shows of its freshness checks, folders by name.
#[derive(Debug, Default, serde::Deserialize)]
struct Shown {
    /// The folders that have a verdict.
    folders: Vec<String>,
    /// The folders whose model carries the stale-model diagnostic.
    stale: Vec<String>,
    #[serde(default)]
    snapshots: u64,
}

fn folder_name(root: &Path) -> Option<String> {
    root.file_name()?.to_str().map(str::to_owned)
}

async fn inspect(wire: &mut Wire, id: &mut i64) -> Shown {
    *id += 1;
    wire.send_request(*id, "test/inspect", Value::Null).await;
    serde_json::from_value(wire.response(*id).await["result"].clone()).unwrap()
}

/// Wait until the folders named `expected`, and no others, have a verdict
/// and a diagnostic, releasing each check that `running` holds.
async fn settle(
    wire: &mut Wire,
    id: &mut i64,
    mut running: Option<&mut std::sync::mpsc::Receiver<Release>>,
    expected: &[&str],
    change: &str,
) {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        while let Some(release) = running.as_mut().and_then(|held| held.try_recv().ok()) {
            release.send(()).unwrap();
        }
        let shown = inspect(wire, id).await;
        if shown.folders == expected && shown.stale == expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{change}: waiting for {expected:?}, the server shows {shown:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// REQ-1305, REQ-1132: a running freshness check holds no snapshot, and
/// its verdict is dropped when a folder of it is removed or the folder,
/// trust or watch generation changes. The folders still open are checked
/// again.
#[tokio::test]
async fn a_running_check_is_dropped_once_its_origin_changes() {
    for change in ["remove", "folders", "untrust", "watch"] {
        let dir = tempfile::tempdir().unwrap();
        let folders = ["kept", "gone"].map(|name| {
            let root = dir.path().join(name);
            std::fs::create_dir_all(root.join(".vlie")).unwrap();
            std::fs::write(
                root.join(".vlie/project.json"),
                r#"{"version": 3, "build_system": "gradle", "modules": []}"#,
            )
            .unwrap();
            json!({"uri": vlie_lsp_session::uri::from_path(&root).0, "name": name})
        });
        let (armed, arming) = tokio::sync::oneshot::channel();
        let armed = parking_lot::Mutex::new(Some(armed));
        // Holds the scan of the reload a removal starts, which would
        // otherwise start a check of its own.
        let scanner = HeldSourceScanner::new();
        let held_scanner = Arc::clone(&scanner);
        // Room for the held scan and a check beside it.
        let scheduler = vlie_runtime::scheduler::Scheduler::new(4, 3).unwrap();
        let (budget, _) = scheduler.background();
        let mut wire = Wire::serve_with_scheduler(scheduler, move |router| {
            router
                .notification::<Change>(move |state, change| {
                    match change.as_str() {
                        Some("check") => {
                            let running = hold(state);
                            let _ = armed.lock().take().unwrap().send(running);
                            state.workspace.staleness.retain_roots(&[]);
                            vlie_lsp_session::delivery::staleness_changed(state, BTreeSet::new());
                            refresh(state, state.roots.clone());
                        }
                        Some("hold scan") => state.set_source_scanner(Arc::clone(&held_scanner)
                            as Arc<dyn vlie_lsp_workspace_indexing::SourceScanner>),
                        Some("folders") => state.folder_generation += 1,
                        Some("untrust") => {
                            state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientUntrusted;
                        }
                        _ => state.workspace.watch.invalidate(),
                    }
                    ControlFlow::Continue(())
                })
                .request::<Inspect, _>(|state, _| {
                    let mut folders: Vec<_> = state
                        .workspace
                        .staleness
                        .folders()
                        .filter_map(|(root, _)| folder_name(root))
                        .collect();
                    folders.sort();
                    let stale: Vec<_> = state
                        .delivery
                        .stale
                        .iter()
                        .filter_map(|model| folder_name(model.parent()?.parent()?))
                        .collect();
                    std::future::ready(Ok(json!({
                        "folders": folders,
                        "stale": stale,
                        "snapshots": state.workspace.db.outstanding_snapshots(),
                    })))
                });
        });
        wire.initialize_ready(json!({
            "workspaceFolders": folders,
            "capabilities": {},
            "initializationOptions": {"trusted": true},
            "trace": "messages"
        }))
        .await;
        wire.wait_for_usage_collection().await;
        let mut id = 1;
        let both = ["gone", "kept"];
        settle(&mut wire, &mut id, None, &both, change).await;

        // Clearing the stale anchors also starts configuration diagnostics
        // and schedules push delivery. Reserve two background permits so
        // when the freshness check takes the last one, no unrelated
        // diagnostic job can be holding a snapshot.
        let reserved = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            budget.acquire_many_owned(2),
        )
        .await
        .expect("background permits become available")
        .unwrap();
        wire.notify("test/change", json!("check")).await;
        let mut running = arming.await.unwrap();
        let first = next(&mut running, change).await;
        let shown = inspect(&mut wire, &mut id).await;
        assert_eq!(shown.snapshots, 0, "{change}: {shown:?}");
        assert!(shown.folders.is_empty(), "{change}: {shown:?}");
        // The later removal must be able to scan while the check is held.
        drop(reserved);
        if change == "remove" {
            wire.notify("test/change", json!("hold scan")).await;
            wire.notify(
                "workspace/didChangeWorkspaceFolders",
                json!({"event": {"added": [], "removed": [folders[1]]}}),
            )
            .await;
        } else {
            wire.notify("test/change", json!(change)).await;
        }
        let shown = inspect(&mut wire, &mut id).await;
        assert!(shown.folders.is_empty(), "{change}: {shown:?}");
        first.send(()).unwrap();
        // Only refusing the first check starts this one, a removal's
        // reload being held, and it is held before it delivers.
        let second = next(&mut running, change).await;
        let shown = inspect(&mut wire, &mut id).await;
        assert!(shown.folders.is_empty(), "{change}: {shown:?}");
        assert!(shown.stale.is_empty(), "{change}: {shown:?}");
        second.send(()).unwrap();
        scanner.release();
        // An untrusted folder keeps its diagnostic, a removed one has none.
        let open: &[&str] = if change == "remove" { &["kept"] } else { &both };
        settle(&mut wire, &mut id, Some(&mut running), open, change).await;
    }
}

/// The release of the next check to be held.
async fn next(running: &mut std::sync::mpsc::Receiver<Release>, change: &str) -> Release {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        if let Ok(release) = running.try_recv() {
            return release;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{change}: no check runs"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

#[test]
fn refresh_with_empty_roots_starts_no_check() {
    let mut state = crate::support::state::closed_state();
    let checker = Arc::new(HeldModelCheck::new());
    state.set_model_check(checker.clone());

    refresh(&mut state, Vec::new());

    assert_eq!(state.workspace.staleness.started(), 0);
    assert_eq!(checker.call_count(), 0);
    assert!(state.workspace.staleness.folders().next().is_none());
}

#[tokio::test]
async fn non_content_modified_failure_keeps_verdict_and_shutdown_skips_refused_retry() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("app");
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    let checker = Arc::new(HeldModelCheck::new());
    let checker_for_router = checker.clone();
    let mut wire = Wire::serve(move |router| {
        router.state_mut().set_model_check(checker_for_router);
        router
            .notification::<Change>(move |state, action| {
                match action.as_str() {
                    Some("refresh") => refresh(state, state.roots.clone()),
                    Some("shutting_down") => state.shutting_down = true,
                    _ => {}
                }
                ControlFlow::Continue(())
            })
            .request::<Inspect, _>(|state, _| {
                let folders: Vec<_> = state
                    .workspace
                    .staleness
                    .folders()
                    .filter_map(|(folder, _)| folder_name(folder))
                    .collect();
                let stale: Vec<_> = state
                    .delivery
                    .stale
                    .iter()
                    .filter_map(|model| folder_name(model.parent()?.parent()?))
                    .collect();
                std::future::ready(Ok(json!({
                    "folders": folders,
                    "stale": stale,
                    "started": state.workspace.staleness.started(),
                })))
            });
    });
    wire.initialize_ready(json!({
        "rootUri": vlie_lsp_session::uri::from_path(&root).0,
        "capabilities": {},
        "initializationOptions": {"trusted": true},
        "trace": "messages",
    }))
    .await;
    let mut id = 1;
    settle(&mut wire, &mut id, None, &["app"], "initial").await;

    // A worker failure other than CONTENT_MODIFIED logs an error and keeps the installed verdict.
    checker.set_panic_next(true);
    wire.notify("test/change", json!("refresh")).await;
    let logged = wire
        .until(|message| {
            message["method"] == "window/logMessage"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.contains("the model freshness check failed:"))
        })
        .await;
    assert_eq!(logged["params"]["type"], 1);
    id += 1;
    wire.send_request(id, "test/inspect", Value::Null).await;
    let after_error = wire.response(id).await;
    assert_eq!(after_error["result"]["folders"], json!(["app"]));
    assert_eq!(after_error["result"]["stale"], json!(["app"]));

    // A check refused because `shutting_down` flipped while it ran must not schedule a retry.
    checker.set_panic_next(false);
    let mut running = checker.hold();
    wire.notify("test/change", json!("refresh")).await;
    let held = next(&mut running, "shutdown-check").await;
    id += 1;
    wire.send_request(id, "test/inspect", Value::Null).await;
    let started_before = wire.response(id).await["result"]["started"]
        .as_u64()
        .unwrap();
    wire.notify("test/change", json!("shutting_down")).await;
    checker.clear_hold();
    held.send(()).unwrap();
    for _ in 0..3 {
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        id += 1;
        wire.send_request(id, "test/inspect", Value::Null).await;
        let current = wire.response(id).await["result"]["started"]
            .as_u64()
            .unwrap();
        assert_eq!(
            current, started_before,
            "shutting_down must prevent check_refused from starting another check"
        );
    }
}

fn folder_with_inputs(root: &Path, extra_files: &[&Path]) -> Folder {
    let mut inputs = BuildInputs::default().with_build_tree(root.to_path_buf(), false);
    for &file in extra_files {
        inputs = inputs.with_file(file.to_path_buf());
    }
    Folder::new(root.to_path_buf(), Vec::new(), Arc::new(inputs))
}

#[tokio::test]
async fn changed_refreshes_shared_external_input_owners_and_rewatches_new_external_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let base = vlie_vfs::Vfs::canonical_path(dir.path());
    let shared_dir = base.join("shared");
    let extra_dir = base.join("extra");
    std::fs::create_dir_all(&shared_dir).unwrap();
    std::fs::create_dir_all(&extra_dir).unwrap();
    let shared_script = shared_dir.join("common.gradle");
    let extra_script = extra_dir.join("new.gradle");

    let first = base.join("first");
    let second = base.join("second");
    let third = base.join("third");
    for folder in [&first, &second, &third] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let third_build = third.join("build.gradle");

    let checker = Arc::new(HeldModelCheck::new());
    checker.set_verdict(&first, folder_with_inputs(&first, &[&shared_script]));
    checker.set_verdict(&second, folder_with_inputs(&second, &[&shared_script]));
    checker.set_verdict(&third, folder_with_inputs(&third, &[&third_build]));
    let checker_for_router = checker.clone();
    let mut wire = Wire::serve(move |router| {
        router.state_mut().set_model_check(checker_for_router);
        router
            .notification::<Change>(move |state, path| {
                if let Some(raw) = path.as_str() {
                    changed(state, [Path::new(raw)]);
                }
                ControlFlow::Continue(())
            })
            .request::<Inspect, _>(|state, _| {
                let covered: Vec<String> = state
                    .roots
                    .iter()
                    .filter(|root| state.workspace.staleness.inputs(root).is_some())
                    .filter_map(|root| folder_name(root))
                    .collect();
                let third_has_extra = state
                    .roots
                    .iter()
                    .find(|root| folder_name(root).as_deref() == Some("third"))
                    .and_then(|root| state.workspace.staleness.inputs(root))
                    .is_some_and(|inputs| {
                        inputs
                            .files()
                            .any(|file| file.ends_with("extra/new.gradle"))
                    });
                std::future::ready(Ok(json!({
                    "covered": covered.len(),
                    "started": state.workspace.staleness.started(),
                    "third_has_extra": third_has_extra,
                })))
            });
    });

    let folders: Vec<_> = [("first", &first), ("second", &second), ("third", &third)]
        .into_iter()
        .map(|(name, path)| json!({"uri": vlie_lsp_session::uri::from_path(path).0, "name": name}))
        .collect();
    wire.initialize_ready(json!({
        "workspaceFolders": folders,
        "capabilities": {},
        "initializationOptions": {"trusted": true},
        "trace": "messages",
    }))
    .await;

    // Initial discovery finds `../shared/common.gradle`, which triggers `watch_inputs` once
    // (generation 1 -> generation 2 across all 3 folders).
    let mut id = 1;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        id += 1;
        wire.send_request(id, "test/inspect", Value::Null).await;
        let state_json = wire.response(id).await;
        if state_json["result"]["covered"] == 3
            && checker.count_for(&first) >= 2
            && checker.count_for(&second) >= 2
            && checker.count_for(&third) >= 2
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "initial checks did not settle"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    let before_first = checker.count_for(&first);
    let before_second = checker.count_for(&second);
    let before_third = checker.count_for(&third);
    wire.notify("test/change", json!(shared_script.to_str().unwrap()))
        .await;
    loop {
        if checker.count_for(&first) == before_first + 1
            && checker.count_for(&second) == before_second + 1
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "shared external check did not finish"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        checker.count_for(&third),
        before_third,
        "unrelated folder must not be refreshed when a shared external input changes"
    );

    // Adding a previously unwatched external build input to `third` causes `watch_inputs`
    // in `install_checked` to return true and schedule an immediate re-refresh of all roots.
    id += 1;
    wire.send_request(id, "test/inspect", Value::Null).await;
    let started_before_extra = wire.response(id).await["result"]["started"]
        .as_u64()
        .unwrap();
    let first_before_extra = checker.count_for(&first);
    let third_before_extra = checker.count_for(&third);
    checker.set_verdict(
        &third,
        folder_with_inputs(&third, &[&third_build, &extra_script]),
    );
    wire.notify("test/change", json!(third_build.to_str().unwrap()))
        .await;
    loop {
        id += 1;
        wire.send_request(id, "test/inspect", Value::Null).await;
        let result = &wire.response(id).await["result"];
        if result["third_has_extra"] == true
            && result["started"].as_u64().unwrap() >= started_before_extra + 2
            && checker.count_for(&first) > first_before_extra
            && checker.count_for(&third) >= third_before_extra + 2
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "new external input re-refresh timed out"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}
