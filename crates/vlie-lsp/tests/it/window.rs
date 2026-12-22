// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The window features a client may or may not declare, through a whole
//! session: showing a document, showing a message and cancelling a sync's
//! progress (SPC-0264).

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use serde_json::{Value, json};

use crate::session::{TestClient, deadline, start};

/// A session on a workspace holding `files`, initialized with
/// `capabilities` and indexed.
async fn session(
    files: &[(&str, &str)],
    capabilities: Value,
    trusted: bool,
) -> (TestClient, tempfile::TempDir) {
    let workspace = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = workspace.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    client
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
    client.notify("initialized", json!({})).await;
    (client, workspace)
}

const POM: (&str, &str) = ("pom.xml", "<project/>\n");

/// REQ-9825: a client that declares `window.showDocument` is asked to open
/// the build file, and the command answers `null`.
#[tokio::test]
async fn open_build_file_asks_a_capable_client_to_show_it() {
    let capabilities = json!({"window": {"showDocument": {"support": true}}});
    let (mut client, workspace) = session(&[POM], capabilities, false).await;
    let ran = client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.openBuildFile", "arguments": []}),
        )
        .await;
    assert_eq!(ran["result"], Value::Null, "{ran}");
    let shown = client.server_request("window/showDocument").await;
    let pom = vlie_lsp::uri::from_path(&workspace.path().join("pom.xml"));
    assert_eq!(shown["params"]["uri"], json!(pom.0), "{shown}");
}

/// REQ-9825: a client without `window.showDocument` gets the build file's
/// location as the command's result, and no request it can't answer.
#[tokio::test]
async fn open_build_file_answers_a_minimal_client_with_the_location() {
    let (mut client, workspace) = session(&[POM], json!({}), false).await;
    let ran = client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.openBuildFile", "arguments": []}),
        )
        .await;
    let pom = vlie_lsp::uri::from_path(&workspace.path().join("pom.xml"));
    assert_eq!(ran["result"]["uri"], json!(pom.0), "{ran}");
    assert!(
        client
            .skipped
            .iter()
            .all(|m| m["method"] != "window/showDocument"),
        "{:?}",
        client.skipped
    );
}

/// The message about a malformed `.vlie.toml`, and the method it came by:
/// `window/showMessage` when the client takes one, else the log message.
async fn config_warning(capabilities: Value) -> (String, String) {
    let shown = capabilities["window"]["showMessage"].is_object();
    let config = (".vlie.toml", "[lint\n");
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
    let (method, _) = config_warning(capable).await;
    assert_eq!(method, "window/showMessage");
    let (method, text) = config_warning(json!({})).await;
    assert_eq!(method, "window/logMessage", "{text}");
}

/// REQ-9826: a sync reports cancellable progress, and a sync the client
/// cancels ends as cancelled, changing nothing and logging no failure.
#[tokio::test]
async fn a_cancelled_sync_ends_its_progress_as_cancelled() {
    let capabilities = json!({"window": {"workDoneProgress": true}});
    let (mut client, _workspace) = session(&[], capabilities, true).await;
    // Indexing's progress, created and ended already, is no sync's.
    client.skipped.clear();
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
    let create = client
        .server_request("window/workDoneProgress/create")
        .await;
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
    assert!(
        client.skipped.iter().all(|m| !m["params"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("sync") && text.contains("failed"))),
        "{:?}",
        client.skipped
    );
}
