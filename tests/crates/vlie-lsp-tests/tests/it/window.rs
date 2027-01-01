// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The window features a client may or may not declare, through a whole
//! session: showing a document, showing a message, cancelling a sync's
//! progress and offering a folder its first sync (SPC-0264).

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::session::{TestClient, deadline, start, start_with_trust_dir};

/// A session on a workspace holding `files`, initialized with
/// `capabilities` and indexed.
async fn session(
    files: &[(&str, &str)],
    capabilities: Value,
    trusted: bool,
) -> (TestClient, tempfile::TempDir) {
    let workspace = tempfile::tempdir().unwrap();
    let client = session_in(&workspace, files, capabilities, json!(trusted), None).await;
    (client, workspace)
}

async fn session_in(
    workspace: &tempfile::TempDir,
    files: &[(&str, &str)],
    capabilities: Value,
    trusted: Value,
    trust_dir: Option<std::path::PathBuf>,
) -> TestClient {
    for (path, text) in files {
        let path = workspace.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start_with_trust_dir(trust_dir);
    let initialized = client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": root.0,
                "capabilities": capabilities,
                "initializationOptions": {"trusted": trusted},
            }),
        )
        .await;
    assert_eq!(
        initialized["result"]["capabilities"]["experimental"]["vlie"]["notifications"],
        json!(["vlie/syncStatus"])
    );
    client.notify("initialized", json!({})).await;
    if vlie_project::needs_first_sync(workspace.path()) {
        // These sessions exercise explicit sync commands. Dismiss the initial
        // offer before withholding or inspecting a failure prompt.
        let offer = client.server_request(PROMPT).await;
        assert!(asks_about(&offer, workspace.path()), "{offer}");
    }
    client
}

const POM: (&str, &str) = ("pom.xml", "<project/>\n");

async fn sync_workspace(client: &mut TestClient, id: i64) {
    let answer = client
        .request(
            id,
            "workspace/executeCommand",
            json!({"command": "vlie.sync"}),
        )
        .await;
    assert_eq!(answer.get("result"), Some(&Value::Null), "{answer}");
}

async fn assert_sync_status(client: &mut TestClient, folder: &str, status: &str) {
    let notice = client.notification("vlie/syncStatus").await;
    assert_eq!(
        notice["params"],
        json!({"folderUri": folder, "status": status}),
        "{:?}",
        client.skipped
    );
}

const FAILURE_PROMPT: &str = "window/showMessageRequest";
const CREATE_PROGRESS: &str = "window/workDoneProgress/create";

/// Fail a sync and collect its first notice and outcome.
async fn fail_sync(client: &mut TestClient, id: i64, folder: &str) -> Value {
    sync_workspace(client, id).await;
    let notice = client.server_request(FAILURE_PROMPT).await;
    assert_eq!(notice["params"]["type"], 1, "{notice}");
    assert_sync_status(client, folder, "failed").await;
    notice
}

/// Observe subsequent messages as well as messages already received.
async fn assert_no_message(client: &mut TestClient, predicate: impl Fn(&Value) -> bool) {
    assert!(client.skipped.iter().all(|message| !predicate(message)));
    let unexpected = tokio::time::timeout(std::time::Duration::from_millis(300), async {
        loop {
            let message = client.receive().await;
            if predicate(&message) {
                break message;
            }
        }
    })
    .await;
    assert!(unexpected.is_err(), "{unexpected:?}");
}

fn sync_started(message: &Value) -> bool {
    message["method"] == "$/logTrace"
        && message["params"]["message"]
            .as_str()
            .is_some_and(|text| text.starts_with("project sync of ") && text.ends_with(" started"))
}

/// A guarded retry must never reach the sync-start trace.
async fn assert_no_retry_started(client: &mut TestClient) {
    assert_no_message(client, sync_started).await;
}

#[tokio::test]
async fn retry_ignores_a_removed_folder_and_a_new_failure_after_reopening_is_shown() {
    let (mut client, workspace) = session(&[], json!({}), true).await;
    let folder = vlie_lsp::uri::from_path(workspace.path());
    let entry = json!({"uri": folder.0, "name": "project"});
    client.withheld.push(FAILURE_PROMPT.to_owned());
    let notice = fail_sync(&mut client, 2, &folder.0).await;
    client
        .notify(
            "workspace/didChangeWorkspaceFolders",
            json!({"event": {"added": [], "removed": [entry]}}),
        )
        .await;
    client.indexed().await;
    client.skipped.clear();
    client.answer(&notice, &json!({"title": "Retry"}));
    assert_no_retry_started(&mut client).await;

    client
        .notify(
            "workspace/didChangeWorkspaceFolders",
            json!({"event": {"added": [entry], "removed": []}}),
        )
        .await;
    client.indexed().await;
    assert_ne!(
        fail_sync(&mut client, 3, &folder.0).await["id"],
        notice["id"]
    );
}

#[tokio::test]
async fn a_sync_finishing_after_folder_removal_ends_progress_without_a_notice() {
    let (mut client, workspace) =
        session(&[], json!({"window": {"workDoneProgress": true}}), true).await;
    let folder = vlie_lsp::uri::from_path(workspace.path());
    client.skipped.clear();
    client.withheld.push(CREATE_PROGRESS.to_owned());
    sync_workspace(&mut client, 2).await;
    let create = client.server_request(CREATE_PROGRESS).await;
    client.withheld.clear();

    client
        .notify(
            "workspace/didChangeWorkspaceFolders",
            json!({"event": {"added": [], "removed": [{"uri": folder.0, "name": "project"}]}}),
        )
        .await;
    client.indexed().await;
    client.answer(&create, &Value::Null);

    let deadline = deadline();
    loop {
        let progress = client.notification_by("$/progress", deadline).await;
        if progress["params"]["token"] == create["params"]["token"]
            && progress["params"]["value"]["kind"] == "end"
        {
            assert_eq!(progress["params"]["value"]["message"], "Cancelled");
            break;
        }
    }
    // Both notices would follow the end of progress if the folder were open.
    // The superseded progress never reaches the build's start either.
    assert_no_message(&mut client, |message| {
        sync_started(message)
            || matches!(
                message["method"].as_str(),
                Some(FAILURE_PROMPT | "vlie/syncStatus")
            )
    })
    .await;
}

/// A later sync of the same workspace also invalidates a held progress
/// reply. Replying to it must end only that sync's progress.
#[tokio::test]
async fn a_superseded_sync_ends_progress_without_starting_its_build() {
    let (mut client, workspace) =
        session(&[], json!({"window": {"workDoneProgress": true}}), true).await;
    let folder = vlie_lsp::uri::from_path(workspace.path());
    client.skipped.clear();
    client.withheld.push(CREATE_PROGRESS.to_owned());
    sync_workspace(&mut client, 2).await;
    let earlier = client.server_request(CREATE_PROGRESS).await;
    sync_workspace(&mut client, 3).await;
    let latest = client.server_request(CREATE_PROGRESS).await;
    client.answer(&earlier, &Value::Null);

    let deadline = deadline();
    loop {
        let progress = client.notification_by("$/progress", deadline).await;
        if progress["params"]["token"] == earlier["params"]["token"]
            && progress["params"]["value"]["kind"] == "end"
        {
            assert_eq!(progress["params"]["value"]["message"], "Cancelled");
            break;
        }
    }
    assert_no_message(&mut client, |message| {
        sync_started(message)
            || matches!(
                message["method"].as_str(),
                Some(FAILURE_PROMPT | "vlie/syncStatus")
            )
    })
    .await;

    // The latest progress can still start and report its build. This empty
    // workspace has no build descriptor, so its genuine outcome is Failed.
    client.answer(&latest, &Value::Null);
    let (_, end) = sync_progress(&mut client).await;
    assert_eq!(end, "Failed");
    assert_sync_status(&mut client, &folder.0, "failed").await;
}

/// A build-file prompt takes its trust decision again when the user answers,
/// since the folder may have become untrusted in the meantime (REQ-9824).
#[tokio::test]
async fn an_accepted_build_change_does_not_sync_after_trust_revocation() {
    let workspace = tempfile::tempdir().unwrap();
    let trust = tempfile::tempdir().unwrap();
    let root = workspace.path();
    vlie_project::trust_workspace_in(root, Some(trust.path())).unwrap();
    let mut client = session_in(
        &workspace,
        &[],
        json!({"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}),
        Value::Null,
        Some(trust.path().to_path_buf()),
    )
    .await;
    client.withheld.push(PROMPT.to_owned());
    let marker = never_synced_maven(root);
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{
                "uri": vlie_lsp::uri::from_path(&root.join("pom.xml")).0,
                "type": 1,
            }]}),
        )
        .await;
    let asked = client.server_request(PROMPT).await;
    assert_eq!(
        asked["params"]["message"],
        "pom.xml changed. Sync the project model?"
    );
    assert!(vlie_project::revoke_workspace_in(root, Some(trust.path())).unwrap());
    client.skipped.clear();
    client.answer(&asked, &json!({"title": "Sync"}));

    let refused = format!("project sync of {} refused:", root.display());
    let deadline = deadline();
    loop {
        let log = client.notification_by("window/logMessage", deadline).await;
        if log["params"]["message"]
            .as_str()
            .is_some_and(|text| text.starts_with(&refused))
        {
            assert_eq!(log["params"]["type"], 1, "{log}");
            break;
        }
    }
    assert_no_retry_started(&mut client).await;
    assert!(!marker.exists(), "a build ran after trust was revoked");
}

#[tokio::test]
async fn retry_refuses_a_folder_whose_trust_was_revoked() {
    let workspace = tempfile::tempdir().unwrap();
    let trust = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let folder = vlie_lsp::uri::from_path(root);
    vlie_project::trust_workspace_in(root, Some(trust.path())).unwrap();
    let mut client = session_in(
        &workspace,
        &[],
        json!({}),
        Value::Null,
        Some(trust.path().to_path_buf()),
    )
    .await;
    client.withheld.push(FAILURE_PROMPT.to_owned());
    let notice = fail_sync(&mut client, 2, &folder.0).await;
    assert!(vlie_project::revoke_workspace_in(root, Some(trust.path())).unwrap());
    client.skipped.clear();
    client.answer(&notice, &json!({"title": "Retry"}));
    let log = client.notification("window/logMessage").await;
    assert_eq!(log["params"]["type"], 1, "{log}");
    assert!(
        log["params"]["message"]
            .as_str()
            .unwrap()
            .starts_with(&format!("project sync of {} refused:", root.display())),
        "{log}"
    );
    assert_no_retry_started(&mut client).await;
}

/// REQ-0757: trust revoked after a sync was accepted refuses it where it
/// runs, and the log and the notice still say how to grant trust.
#[tokio::test]
async fn a_sync_refused_after_it_was_accepted_names_the_remedy() {
    let workspace = tempfile::Builder::new()
        .prefix("vlie ws ")
        .tempdir()
        .unwrap();
    let trust = tempfile::tempdir().unwrap();
    let root = workspace.path();
    vlie_project::trust_workspace_in(root, Some(trust.path())).unwrap();
    let mut client = session_in(
        &workspace,
        &[POM],
        json!({"window": {"workDoneProgress": true}}),
        Value::Null,
        Some(trust.path().to_path_buf()),
    )
    .await;
    client.skipped.clear();
    client.withheld.push(CREATE_PROGRESS.to_owned());
    client.withheld.push(FAILURE_PROMPT.to_owned());
    sync_workspace(&mut client, 2).await;
    let progress = client.server_request(CREATE_PROGRESS).await;
    assert!(vlie_project::revoke_workspace_in(root, Some(trust.path())).unwrap());
    client.answer(&progress, &Value::Null);

    let reason = format!(
        "this workspace isn't trusted, so its Maven build won't run; to trust it, pass this \
         directory to 'vlie trust --grant': {}",
        root.display()
    );
    let log = loop {
        let log = client.notification("window/logMessage").await;
        if log["params"]["type"] == 1 {
            break log;
        }
    };
    assert_eq!(
        log["params"]["message"],
        format!("project sync of {} failed: {reason}", root.display()),
        "{log}"
    );
    let notice = client.server_request(FAILURE_PROMPT).await;
    assert_eq!(notice["params"]["message"], reason, "{notice}");
}

#[tokio::test]
async fn a_rejected_sync_prompt_falls_back_to_an_error_notice() {
    let (mut client, workspace) = session(&[], json!({}), true).await;
    let folder = vlie_lsp::uri::from_path(workspace.path());
    client.withheld.push(FAILURE_PROMPT.to_owned());
    let notice = fail_sync(&mut client, 2, &folder.0).await;
    client.send(&json!({
        "jsonrpc": "2.0", "id": notice["id"],
        "error": {"code": -32601, "message": "Method not found"},
    }));
    let fallback = client.notification("window/showMessage").await;
    assert_eq!(
        fallback["params"],
        json!({ "type": 1, "message": notice["params"]["message"] })
    );
}

/// REQ-9822 and REQ-9823: a missing Maven is logged, shown with actions, and
/// retried on request. The same failure is shown once.
#[tokio::test]
async fn a_missing_maven_is_shown_once_and_can_be_retried() {
    const CHILD: &str = "VLIE_TEST_MISSING_MAVEN";
    if std::env::var_os(CHILD).is_none() {
        // Make Maven unavailable without changing PATH for the other tests.
        let empty = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "window::a_missing_maven_is_shown_once_and_can_be_retried",
            ])
            .current_dir(empty.path())
            .env("PATH", empty.path())
            .env(CHILD, "1")
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && output.contains("1 passed"),
            "{output}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }

    let (mut client, workspace) = session(&[POM], json!({}), true).await;
    let folder = vlie_lsp::uri::from_path(workspace.path());
    let error = vlie_project::SyncError::NoMaven.to_string();
    let request = "window/showMessageRequest";
    client.withheld.push(request.to_owned());
    sync_workspace(&mut client, 2).await;
    let shown = client.server_request(request).await;
    assert_eq!(
        shown["params"],
        json!({
            "type": 1, "message": error, "actions": [{"title": "Show Log"}, {"title": "Retry"}]
        })
    );
    assert_sync_status(&mut client, &folder.0, "failed").await;

    client.answer(&shown, &json!({"title": "Retry"}));
    assert_sync_status(&mut client, &folder.0, "failed").await;
    // Drain through an answer after the retry has completed.
    client
        .request(3, "workspace/symbol", json!({"query": ""}))
        .await;
    let errors = client.skipped.iter().filter(|message| {
        message["method"] == "window/logMessage"
            && message["params"]["type"] == 1
            && message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.ends_with(&error))
    });
    assert_eq!(errors.count(), 2);
    assert!(
        client
            .skipped
            .iter()
            .all(|message| message["method"] != request)
    );
}

/// REQ-9823: an incomplete model names the failed builds in a warning and
/// still reports a published model. A subsequent complete sync clears it.
#[cfg(unix)]
#[tokio::test]
async fn an_incomplete_sync_warns_once_about_the_failed_builds() {
    let model = concat!(
        r#"{"version":2,"build_system":"gradle","modules":[{"id":":app","path":".","#,
        r#""source_roots":[{"path":"src/main/java","kind":"source","#,
        r#""language":"java","generated":false}]}]}"#,
    );
    let incomplete = model.replace(
        "\"modules\"",
        r#""failed_builds":[{"path":"tools","error":"generation failed"}],"modules""#,
    );
    let script = format!(
        "#!/bin/sh\n\
         case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
         mkdir -p .vlie\n\
         printf '%s' '{incomplete}' > .vlie/sync-output.json\n"
    );
    let files = [
        ("build.gradle.kts", "plugins { java }\n"),
        ("src/main/java/A.java", "class A {}\n"),
    ];
    let (mut client, workspace) =
        session(&files, json!({"window": {"showMessage": {}}}), true).await;
    let wrapper = workspace.path().join("gradlew");
    vlie_test_support::write_executable(&wrapper, &script).unwrap();
    let folder = vlie_lsp::uri::from_path(workspace.path());
    client
        .notify(
            "workspace/didChangeConfiguration",
            json!({"settings":{"vlie":{"captureBuildDiagnostics": false}}}),
        )
        .await;
    let broken = "#!/bin/sh\nexit 1\n";
    vlie_test_support::write_executable(&wrapper, broken).unwrap();
    client.withheld.push(FAILURE_PROMPT.to_owned());
    let first_failure = fail_sync(&mut client, 2, &folder.0).await;

    vlie_test_support::write_executable(&wrapper, &script).unwrap();
    sync_workspace(&mut client, 3).await;
    assert_sync_status(&mut client, &folder.0, "incomplete").await;
    let warning = client.notification("window/showMessage").await;
    assert_eq!(warning["params"]["type"], 2);
    assert!(
        warning["params"]["message"]
            .as_str()
            .unwrap()
            .contains("tools: generation failed"),
        "{warning}"
    );

    sync_workspace(&mut client, 4).await;
    assert_sync_status(&mut client, &folder.0, "incomplete").await;
    assert!(
        client
            .skipped
            .iter()
            .all(|message| message["method"] != "window/showMessage")
    );

    vlie_test_support::write_executable(&wrapper, broken).unwrap();
    let second_failure = fail_sync(&mut client, 5, &folder.0).await;
    assert_ne!(first_failure["id"], second_failure["id"]);
    client.skipped.clear();
    client.answer(&first_failure, &json!({"title": "Retry"}));
    assert_no_retry_started(&mut client).await;

    vlie_test_support::write_executable(&wrapper, script.replace(&incomplete, model)).unwrap();
    sync_workspace(&mut client, 6).await;
    assert_sync_status(&mut client, &folder.0, "succeeded").await;
    vlie_test_support::write_executable(&wrapper, &script).unwrap();
    sync_workspace(&mut client, 7).await;
    assert_sync_status(&mut client, &folder.0, "incomplete").await;
    assert_eq!(
        client.notification("window/showMessage").await["params"],
        warning["params"]
    );

    let mut minimal = session_in(&workspace, &[], json!({}), json!(true), None).await;
    minimal
        .notify(
            "workspace/didChangeConfiguration",
            json!({"settings":{"vlie":{"captureBuildDiagnostics": false}}}),
        )
        .await;
    sync_workspace(&mut minimal, 2).await;
    assert_sync_status(&mut minimal, &folder.0, "incomplete").await;
    assert!(minimal.skipped.iter().any(|message| {
        message["method"] == "window/logMessage" && message["params"] == warning["params"]
    }));
    assert!(
        minimal
            .skipped
            .iter()
            .all(|message| message["method"] != "window/showMessage")
    );
}

/// REQ-9825: a client that declares `window.showDocument` is asked to open
/// the build file, and the command answers `null`.
#[tokio::test]
async fn open_build_file_asks_a_capable_client_to_show_it() {
    let capabilities = json!({"window": {"showDocument": {"support": true}}});
    let (mut client, workspace) = session(&[POM], capabilities, false).await;
    let document = vlie_lsp::uri::from_path(&workspace.path().join("src/A.kt"));
    let ran = client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.openBuildFile", "arguments": [document.0]}),
        )
        .await;
    assert_eq!(ran["result"], Value::Null, "{ran}");
    let shown = client.server_request("window/showDocument").await;
    let pom = vlie_lsp::uri::from_path(&workspace.path().join("pom.xml"));
    assert_eq!(shown["params"]["uri"], json!(pom.0), "{shown}");
}

/// Start a command session with an explicitly attached daemon actor when
/// supplied. Initialization and following requests are ordered on each wire.
async fn build_file_session(
    root: &Path,
    capabilities: Value,
    actor: Option<std::sync::Arc<vlie_lsp::session::WorkspaceActor>>,
) -> TestClient {
    let (mut client, _server) = crate::session::start_configured(None, move |state| {
        if let Some(actor) = actor {
            let endpoint = vlie_lsp::session::SessionEndpoint::new(move |endpoint, _, _| {
                endpoint.set_actor(actor.clone());
                Ok(())
            });
            endpoint.attach(state);
        }
    });
    let initialized = client
        .request(
            1,
            "initialize",
            json!({
                "rootUri": vlie_lsp::uri::from_path(root).0,
                "capabilities": capabilities,
                "initializationOptions": {"trusted": false},
                "trace": "off"
            }),
        )
        .await;
    assert!(initialized.get("result").is_some(), "{initialized}");
    client.notify("initialized", json!({})).await;
    client
}

/// REQ-9825: every descriptor wins over all lower-priority descriptors,
/// in both standalone and explicitly attached daemon sessions. A minimal
/// client gets the location without a window/showDocument request.
#[tokio::test]
async fn open_build_file_answers_a_minimal_client_with_the_location() {
    use vlie_lsp::session::WorkspaceActor;

    for actor in [None, Some(WorkspaceActor::new().unwrap())] {
        let workspace = tempfile::tempdir().unwrap();
        let mut client = build_file_session(workspace.path(), json!({}), actor).await;
        for (index, name) in [
            "BUILD",
            "BUILD.bazel",
            "WORKSPACE",
            "WORKSPACE.bazel",
            "MODULE.bazel",
            "settings.gradle",
            "settings.gradle.kts",
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
        ]
        .into_iter()
        .enumerate()
        {
            let path = workspace.path().join(name);
            std::fs::write(&path, "").unwrap();
            let ran = client
                .request(
                    2 + i64::try_from(index).unwrap(),
                    "workspace/executeCommand",
                    json!({"command": "vlie.openBuildFile", "arguments": []}),
                )
                .await;
            assert_eq!(
                ran["result"]["uri"],
                json!(vlie_lsp::uri::from_path(&path).0),
                "{name}: {ran}"
            );
        }
        assert!(
            client
                .skipped
                .iter()
                .all(|m| m["method"] != "window/showDocument"),
            "{:?}",
            client.skipped
        );
    }
}

/// REQ-9825: a folder without a build file fails the command. A directory
/// named like a descriptor is none, whatever the case of its name.
#[tokio::test]
async fn open_build_file_fails_in_a_folder_without_one() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::create_dir(workspace.path().join("workspace")).unwrap();
    std::fs::create_dir(workspace.path().join("pom.xml")).unwrap();
    let mut client = build_file_session(workspace.path(), json!({}), None).await;
    let ran = client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.openBuildFile", "arguments": []}),
        )
        .await;
    assert_eq!(
        ran["error"]["code"],
        json!(async_lsp::ErrorCode::REQUEST_FAILED.0),
        "{ran}"
    );
}

/// REQ-9825: a disk result's editor effect and response belong to its
/// originating connection even when two editors share a workspace actor.
#[tokio::test]
async fn open_build_file_delivers_to_its_own_shared_connection() {
    use vlie_lsp::session::WorkspaceActor;

    let workspace = tempfile::tempdir().unwrap();
    let outer = workspace.path();
    let inner = outer.join("inner");
    std::fs::create_dir(&inner).unwrap();
    let actor = WorkspaceActor::new().unwrap();
    let capabilities = json!({"window": {"showDocument": {"support": true}}});
    let mut first = build_file_session(outer, capabilities.clone(), Some(actor.clone())).await;
    let mut second = build_file_session(&inner, capabilities, Some(actor)).await;
    // Both connections are attached before submitting work.
    assert!(
        second
            .request(2, "vlie/metrics", Value::Null)
            .await
            .get("result")
            .is_some()
    );
    assert!(
        first
            .request(2, "vlie/metrics", Value::Null)
            .await
            .get("result")
            .is_some()
    );
    let pom = outer.join("pom.xml");
    let gradle = inner.join("build.gradle.kts");
    std::fs::write(&pom, "").unwrap();
    std::fs::write(&gradle, "").unwrap();
    let command = |document: &Path| {
        json!({
            "command": "vlie.openBuildFile",
            "arguments": [vlie_lsp::uri::from_path(document).0]
        })
    };
    let (outer_result, inner_result) = tokio::join!(
        first.request(
            3,
            "workspace/executeCommand",
            command(&outer.join("A.java"))
        ),
        second.request(4, "workspace/executeCommand", command(&inner.join("B.kt")))
    );
    assert_eq!(
        outer_result.get("result"),
        Some(&Value::Null),
        "{outer_result}"
    );
    assert_eq!(
        inner_result.get("result"),
        Some(&Value::Null),
        "{inner_result}"
    );
    let shown = first.server_request("window/showDocument").await;
    assert_eq!(
        shown["params"]["uri"],
        json!(vlie_lsp::uri::from_path(&pom).0)
    );
    let shown = second.server_request("window/showDocument").await;
    assert_eq!(
        shown["params"]["uri"],
        json!(vlie_lsp::uri::from_path(&gradle).0)
    );
    assert!(
        first
            .skipped
            .iter()
            .all(|m| m.get("method").is_some() || m["id"] != 4)
    );
    assert!(
        second
            .skipped
            .iter()
            .all(|m| m.get("method").is_some() || m["id"] != 3)
    );
}

/// The message about a malformed `.vlie.toml`, and the method it came by:
/// `window/showMessage` when the client takes one, else the log message.
async fn config_warning(capabilities: Value, content: &str) -> (String, String) {
    let shown = capabilities["window"]["showMessage"].is_object();
    let config = (".vlie.toml", content);
    let (mut client, _workspace) = session(&[config], capabilities, false).await;
    let warning = |message: &Value| {
        // A shown notice is logged too, which the popup doesn't replace.
        (message["method"] == "window/showMessage" || !shown)
            && message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains(".vlie.toml"))
    };
    let deadline = deadline();
    let message = match client.skipped.iter().position(warning) {
        Some(index) => client.skipped.remove(index),
        None => loop {
            let message = client.receive_by(deadline, "the .vlie.toml warning").await;
            if warning(&message) {
                break message;
            }
            client.skipped.push(message);
        },
    };
    let method = message["method"].as_str().unwrap().to_owned();
    let text = message["params"]["message"].as_str().unwrap().to_owned();
    (method, text)
}

/// REQ-9823: a condition is shown to a client that declares
/// `window.showMessage`, and logged as a warning to one that doesn't.
#[tokio::test]
async fn a_condition_is_shown_or_logged_as_the_client_declares() {
    let capable = json!({"window": {"showMessage": {}}});
    let (method, _) = config_warning(capable, "[lint\n").await;
    assert_eq!(method, "window/showMessage");
    let (method, text) = config_warning(json!({}), "[lint\n").await;
    assert_eq!(method, "window/logMessage", "{text}");
}

#[tokio::test]
async fn compiler_config_warning_names_the_invalid_key() {
    for (content, key) in [
        (
            "[compiler.java]\nargs = ['-classpath']",
            "compiler.java.args",
        ),
        (
            "[compiler.kotlin]\nwerror = 'yes'",
            "compiler.kotlin.werror",
        ),
        (
            "[compiler.java]\ndoclint = [\n  'all',\n  1,\n]",
            "compiler.java.doclint",
        ),
        (
            "[compiler.kotlin]\nargs = [\n  '-Wextra',\n  false,\n]",
            "compiler.kotlin.args",
        ),
    ] {
        let (method, text) = config_warning(json!({"window": {"showMessage": {}}}), content).await;
        assert_eq!(method, "window/showMessage", "{content}");
        assert!(
            text.contains("ignores") && text.contains(&format!("invalid {key}:")),
            "{content}: {text}"
        );
    }
}

/// REQ-9826: a sync reports cancellable progress, and a sync the client
/// cancels ends as cancelled, changing nothing and logging no failure.
#[tokio::test]
async fn cancelling_a_sync_preserves_an_existing_failure_notice() {
    let capabilities = json!({"window": {"workDoneProgress": true}});
    let (mut client, workspace) = session(&[], capabilities, true).await;
    let folder = vlie_lsp::uri::from_path(workspace.path());
    fail_sync(&mut client, 2, &folder.0).await;
    // The initial failure has arrived. Cancel the next sync before work begins.
    client.skipped.clear();
    client.withheld.push(CREATE_PROGRESS.to_owned());
    client
        .request(
            3,
            "workspace/executeCommand",
            json!({"command": "vlie.sync", "arguments": []}),
        )
        .await;
    let create = client.server_request(CREATE_PROGRESS).await;
    let token = create["params"]["token"].clone();
    client
        .notify("window/workDoneProgress/cancel", json!({"token": token}))
        .await;
    client.answer(&create, &Value::Null);
    let deadline = deadline();
    let mut values = Vec::new();
    while values
        .last()
        .is_none_or(|value: &Value| value["kind"] != "end")
    {
        let progress = client.notification_by("$/progress", deadline).await;
        if progress["params"]["token"] == token {
            values.push(progress["params"]["value"].clone());
        }
    }
    assert_eq!(values[0]["kind"], "begin", "{values:?}");
    assert_eq!(values[0]["cancellable"], true, "{values:?}");
    assert_eq!(values.last().unwrap()["message"], "Cancelled", "{values:?}");
    assert_sync_status(&mut client, &folder.0, "cancelled").await;
    assert!(
        client.skipped.iter().all(|m| !m["params"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("sync") && text.contains("failed"))),
        "{:?}",
        client.skipped
    );
    client.withheld.retain(|method| method != CREATE_PROGRESS);
    sync_workspace(&mut client, 4).await;
    assert_sync_status(&mut client, &folder.0, "failed").await;
    assert_no_message(&mut client, |message| message["method"] == FAILURE_PROMPT).await;
}

const PROMPT: &str = "window/showMessageRequest";

/// Lay a Maven project that was never synced under `root`, whose wrapper
/// leaves the returned marker and fails.
fn never_synced_maven(root: &Path) -> PathBuf {
    std::fs::write(root.join("pom.xml"), "<project/>\n").unwrap();
    #[cfg(unix)]
    {
        let wrapper = root.join("mvnw");
        vlie_test_support::write_executable(&wrapper, "#!/bin/sh\necho ran > ran.marker\nexit 1\n")
            .unwrap();
    }
    #[cfg(windows)]
    vlie_test_support::write_executable(
        root.join("mvnw.cmd"),
        "@echo ran > ran.marker\r\nexit /b 1\r\n",
    )
    .unwrap();
    root.join("ran.marker")
}

/// A session on `root` that leaves the server's questions unanswered and
/// answers `workspace/configuration` with `sync`, when it names a value.
async fn first_open(root: &Path, trusted: bool, sync: Option<&str>) -> TestClient {
    let (mut client, _server) = start();
    client.withheld.push(PROMPT.to_owned());
    let mut capabilities = json!({"window": {"workDoneProgress": true}});
    if let Some(sync) = sync {
        capabilities["workspace"] = json!({"configuration": true});
        client.answers.push((
            "workspace/configuration".to_owned(),
            json!([{"sync": sync}]),
        ));
    }
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": vlie_lsp::uri::from_path(root).0,
                "capabilities": capabilities,
                "initializationOptions": {"trusted": trusted},
                "trace": "messages",
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client
}

/// The title the sync's progress begins with and the message it ends with.
async fn sync_progress(client: &mut TestClient) -> (String, String) {
    let deadline = deadline();
    let (token, title) = loop {
        let progress = client.notification_by("$/progress", deadline).await;
        let value = &progress["params"]["value"];
        if let Some(title) = value["title"].as_str()
            && title.starts_with("Syncing")
        {
            break (progress["params"]["token"].clone(), title.to_owned());
        }
    };
    loop {
        let progress = client.notification_by("$/progress", deadline).await;
        let value = &progress["params"]["value"];
        if progress["params"]["token"] == token && value["kind"] == "end" {
            return (title, value["message"].as_str().unwrap().to_owned());
        }
    }
}

fn asks_about(request: &Value, root: &Path) -> bool {
    request["params"]["message"]
        == format!(
            "{} has not been synced; its dependencies are unknown.",
            root.display()
        )
}

/// REQ-9953: opening a never-synced Maven folder asks whether to sync it,
/// and accepting starts the sync job with its progress.
#[tokio::test]
async fn a_never_synced_folder_is_offered_a_sync() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let marker = never_synced_maven(root);
    let mut client = first_open(root, true, None).await;

    let asked = client.server_request(PROMPT).await;
    assert!(asks_about(&asked, root), "{asked}");
    assert_eq!(
        asked["params"]["actions"],
        json!([{"title": "Sync"}, {"title": "Not now"}]),
    );
    assert!(!marker.exists(), "the server must wait for the answer");

    client.answer(&asked, &json!({"title": "Sync"}));
    let (title, end) = sync_progress(&mut client).await;
    assert_eq!(title, format!("Syncing {}", root.display()));
    assert_eq!(end, "Failed");
    assert!(marker.is_file(), "accepting runs the build tool");
}

/// REQ-9953: with `vlie.sync` set to `"automatic"`, a trusted never-synced
/// folder syncs with no question.
#[tokio::test]
async fn a_trusted_automatic_folder_syncs_without_asking() {
    let workspace = tempfile::tempdir().unwrap();
    let marker = never_synced_maven(workspace.path());
    let mut client = first_open(workspace.path(), true, Some("automatic")).await;

    let (_, end) = sync_progress(&mut client).await;
    assert_eq!(end, "Failed");
    assert!(marker.is_file());
    assert!(
        client
            .skipped
            .iter()
            .all(|m| !asks_about(m, workspace.path())),
        "{:?}",
        client.skipped
    );
    let failure = client.server_request(PROMPT).await;
    assert_eq!(failure["params"]["type"], 1, "{failure}");
    assert_sync_status(
        &mut client,
        &vlie_lsp::uri::from_path(workspace.path()).0,
        "failed",
    )
    .await;
}

/// REQ-9953, REQ-0756: an untrusted folder is asked about even under
/// `"automatic"`, and accepting is refused as `vlie.sync` refuses it.
#[tokio::test]
async fn an_untrusted_folder_is_asked_and_its_sync_refused() {
    let workspace = tempfile::tempdir().unwrap();
    let marker = never_synced_maven(workspace.path());
    let mut client = first_open(workspace.path(), false, Some("automatic")).await;

    let asked = client.server_request(PROMPT).await;
    client.answer(&asked, &json!({"title": "Sync"}));
    let deadline = deadline();
    loop {
        let logged = client.notification_by("window/logMessage", deadline).await;
        if logged["params"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("this workspace isn't trusted"))
        {
            break;
        }
    }
    assert!(!marker.exists());
}

/// REQ-9953: a synced folder is not asked about, a folder added later is,
/// and "Not now" holds for the session when a folder is added again.
#[tokio::test]
async fn an_added_folder_is_offered_once_a_session() {
    let synced = tempfile::tempdir().unwrap();
    never_synced_maven(synced.path());
    std::fs::create_dir(synced.path().join(".vlie")).unwrap();
    std::fs::write(
        synced.path().join(".vlie/project.json"),
        json!({"version": 2, "model_features": vlie_project::MODEL_FEATURES,
            "build_files": vlie_project::collect_build_file_hashes(synced.path(), None), "modules": []}).to_string(),
    )
    .unwrap();
    let first = tempfile::tempdir().unwrap();
    let marker = never_synced_maven(first.path());
    let second = tempfile::tempdir().unwrap();
    never_synced_maven(second.path());
    let folder = |root: &Path| json!({"uri": vlie_lsp::uri::from_path(root).0, "name": "w"});
    let changed = |added: &[&Path], removed: &[&Path]| {
        json!({"event": {
            "added": added.iter().map(|root| folder(root)).collect::<Vec<_>>(),
            "removed": removed.iter().map(|root| folder(root)).collect::<Vec<_>>(),
        }})
    };

    let mut client = first_open(synced.path(), true, None).await;
    let notify = "workspace/didChangeWorkspaceFolders";
    client.notify(notify, changed(&[first.path()], &[])).await;
    let asked = client.server_request(PROMPT).await;
    assert!(asks_about(&asked, first.path()), "{asked}");
    client.answer(&asked, &json!({"title": "Not now"}));

    client.notify(notify, changed(&[], &[first.path()])).await;
    client
        .notify(notify, changed(&[first.path(), second.path()], &[]))
        .await;
    let asked = client.server_request(PROMPT).await;
    assert!(asks_about(&asked, second.path()), "{asked}");
    assert!(
        client.skipped.iter().all(|m| m["method"] != PROMPT),
        "{:?}",
        client.skipped
    );
    assert!(!marker.exists());
}

const CONFIGURATION: &str = "workspace/configuration";

/// A session on a folder with nothing to sync, then that folder replaced by
/// a never-synced Maven one while both configuration requests are open.
/// Returns the client, the folders, and the earlier and the current request.
async fn replaced_folder() -> (TestClient, [tempfile::TempDir; 2], Value, Value) {
    let old = tempfile::tempdir().unwrap();
    let new = tempfile::tempdir().unwrap();
    never_synced_maven(new.path());
    let (mut client, _server) = start();
    client.withheld.push(PROMPT.to_owned());
    client.withheld.push(CONFIGURATION.to_owned());
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": vlie_lsp::uri::from_path(old.path()).0,
                "capabilities": {
                    "window": {"workDoneProgress": true},
                    "workspace": {"configuration": true},
                },
                "initializationOptions": {"trusted": true},
                "trace": "messages",
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    let earlier = client.server_request(CONFIGURATION).await;
    let folder = |root: &Path| json!({"uri": vlie_lsp::uri::from_path(root).0, "name": "w"});
    client
        .notify(
            "workspace/didChangeWorkspaceFolders",
            json!({"event": {"added": [folder(new.path())], "removed": [folder(old.path())]}}),
        )
        .await;
    let current = client.server_request(CONFIGURATION).await;
    (client, [old, new], earlier, current)
}

/// Answer a configuration request so both folders' sections say `sync`.
fn configure(client: &TestClient, request: &Value, sync: &str) {
    client.answer(request, &json!([{"sync": sync}]));
}

/// Wait for the server to have taken every message sent before this.
async fn settled(client: &mut TestClient) {
    client
        .request(90, "workspace/symbol", json!({"query": ""}))
        .await;
}

fn saw(client: &TestClient, method: &str) -> bool {
    client.skipped.iter().any(|m| m["method"] == method)
}

fn began_sync(message: &Value) -> bool {
    message["params"]["value"]["title"]
        .as_str()
        .is_some_and(|title| title.starts_with("Syncing"))
}

/// REQ-9953: an earlier request's `"automatic"` starts no build for a folder
/// whose own settings say `"ask"`, whichever answer arrives first.
#[tokio::test]
async fn only_the_current_answer_can_ask_about_a_folder() {
    for stale_first in [true, false] {
        let (mut client, [_old, new], earlier, current) = replaced_folder().await;
        if stale_first {
            configure(&client, &earlier, "automatic");
            settled(&mut client).await;
            configure(&client, &current, "ask");
        } else {
            configure(&client, &current, "ask");
            settled(&mut client).await;
            configure(&client, &earlier, "automatic");
        }
        let asked = client.server_request(PROMPT).await;
        assert!(asks_about(&asked, new.path()), "{asked}");
        settled(&mut client).await;
        assert!(!client.skipped.iter().any(began_sync), "{stale_first}");
        assert!(!new.path().join("ran.marker").exists(), "{stale_first}");
    }
}

/// REQ-9953: an earlier request's `"ask"` neither asks about a folder whose
/// own settings say `"automatic"` nor uses up its offer.
#[tokio::test]
async fn only_the_current_answer_can_sync_a_folder() {
    for stale_first in [true, false] {
        let (mut client, [_old, new], earlier, current) = replaced_folder().await;
        if stale_first {
            configure(&client, &earlier, "ask");
            settled(&mut client).await;
            configure(&client, &current, "automatic");
        } else {
            configure(&client, &current, "automatic");
            settled(&mut client).await;
            configure(&client, &earlier, "ask");
        }
        sync_progress(&mut client).await;
        assert!(
            client.skipped.iter().all(|m| !asks_about(m, new.path())),
            "{:?}",
            client.skipped
        );
        let failure = client.server_request(PROMPT).await;
        assert_eq!(failure["params"]["type"], 1, "{failure}");
    }
}

/// REQ-9953: when the current request fails, the settings in force decide,
/// which a late earlier answer never changed.
#[tokio::test]
async fn a_failed_current_request_offers_with_the_settings_in_force() {
    let (mut client, [_old, new], earlier, current) = replaced_folder().await;
    configure(&client, &earlier, "automatic");
    settled(&mut client).await;
    assert!(!saw(&client, PROMPT), "{:?}", client.skipped);
    client.fail(&current);
    let asked = client.server_request(PROMPT).await;
    assert!(asks_about(&asked, new.path()), "{asked}");
}

/// The trace that an accepted first sync was dropped.
async fn first_sync_dropped(client: &mut TestClient) {
    let deadline = deadline();
    loop {
        let traced = client.notification_by("$/logTrace", deadline).await;
        if traced["params"]["message"]
            .as_str()
            .is_some_and(|m| m.ends_with("is no longer needed"))
        {
            return;
        }
    }
}

/// REQ-9953: accepting the offer after another sync published the model
/// starts no second build.
#[tokio::test]
async fn an_accepted_offer_is_dropped_once_the_folder_is_synced() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let marker = never_synced_maven(root);
    let mut client = first_open(root, true, None).await;
    let asked = client.server_request(PROMPT).await;
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        json!({"version": 2, "model_features": vlie_project::MODEL_FEATURES,
            "build_files": vlie_project::collect_build_file_hashes(root, None), "modules": []})
        .to_string(),
    )
    .unwrap();

    client.answer(&asked, &json!({"title": "Sync"}));
    first_sync_dropped(&mut client).await;
    assert!(!marker.exists());
}

/// REQ-9953: accepting the offer while `vlie.sync` runs on the folder starts
/// no second build.
#[tokio::test]
async fn an_accepted_offer_is_dropped_while_the_folder_syncs() {
    let workspace = tempfile::tempdir().unwrap();
    never_synced_maven(workspace.path());
    let mut client = first_open(workspace.path(), true, None).await;
    let asked = client.server_request(PROMPT).await;
    client.indexed().await;
    // Indexing's progress is no sync's.
    client.skipped.clear();
    // The sync waits for its progress token, so it stays in flight.
    client
        .withheld
        .push("window/workDoneProgress/create".to_owned());
    client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.sync", "arguments": []}),
        )
        .await;
    let syncing = client
        .server_request("window/workDoneProgress/create")
        .await;

    client.answer(&asked, &json!({"title": "Sync"}));
    first_sync_dropped(&mut client).await;
    settled(&mut client).await;
    assert!(
        client
            .skipped
            .iter()
            .filter(|m| m["method"] == "window/workDoneProgress/create")
            .all(|m| m["params"]["token"] == syncing["params"]["token"]),
        "{:?}",
        client.skipped
    );
}

/// REQ-9823: folders sharing a malformed ancestor report one notice for
/// that file; a successful load clears its condition.
#[tokio::test]
async fn a_shared_malformed_configuration_is_shown_once() {
    let workspace = tempfile::tempdir().unwrap();
    let config = workspace.path().join(".vlie.toml");
    std::fs::write(&config, "[lint\n").unwrap();
    let mut folders = Vec::new();
    for name in ["a", "b"] {
        let root = workspace.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        folders.push(json!({"uri": vlie_lsp::uri::from_path(&root).0, "name": name}));
    }
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "trace": "messages", "workspaceFolders": folders,
                "capabilities": {"window": {"showMessage": {}},
                    "textDocument": {"diagnostic": {}}, "workspace": {
                        "didChangeWatchedFiles": {"dynamicRegistration": true}
                    }}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client.indexed().await;
    let notices = |client: &TestClient| {
        client
            .skipped
            .iter()
            .filter(|message| {
                message["method"] == "window/showMessage"
                    && message["params"]["message"]
                        .as_str()
                        .is_some_and(|text| text.contains(".vlie.toml"))
            })
            .count()
    };
    assert_eq!(notices(&client), 1);
    for (id, text) in [(2, "[lint]\nenabled = true\n"), (3, "[lint\n")] {
        client.skipped.clear();
        std::fs::write(&config, text).unwrap();
        client
            .notify(
                "workspace/didChangeWatchedFiles",
                json!({"changes": [{
                    "uri": vlie_lsp::uri::from_path(&config).0, "type": 2
                }]}),
            )
            .await;
        client
            .request(id, "workspace/diagnostic", json!({"previousResultIds": []}))
            .await;
        assert_eq!(notices(&client), usize::from(id == 3));
    }
}

#[tokio::test]
async fn a_declined_show_document_reports_the_failure() {
    let caps = json!({"window": {"showDocument": {"support": true}}});
    let (mut client, _workspace) = session(&[POM], caps, false).await;
    client.withheld.push("window/showDocument".to_owned());
    let response = client
        .request(
            2,
            "workspace/executeCommand",
            json!({
                "command": "vlie.openBuildFile", "arguments": []
            }),
        )
        .await;
    assert_eq!(response["result"], Value::Null);
    let request = client.server_request("window/showDocument").await;
    client.answer(&request, &json!({"success": false}));
    loop {
        let notice = client.notification("window/logMessage").await;
        if notice["params"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("didn't show a document"))
        {
            assert_eq!(notice["params"]["type"], 2);
            break;
        }
    }
}
