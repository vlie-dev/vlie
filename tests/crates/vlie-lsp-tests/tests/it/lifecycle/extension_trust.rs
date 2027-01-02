// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace trust changes affect processor diagnostics in a running server.

use std::fs;
use std::time::Duration;

use serde_json::json;

use super::{codes, initialize_with_trust_dir};

const SOURCE_TEXT: &str =
    "package p; @interface Gen {} @Gen class Good { int value() { return generated(); } }";

fn processor_workspace(root: &std::path::Path) -> String {
    let extension = root.join(".vlie/extensions/own");
    fs::create_dir_all(&extension).unwrap();
    fs::create_dir_all(root.join("p")).unwrap();
    let model = json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "dependencies": []
    }]});
    fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let source = root.join("p/Good.java");
    fs::write(&source, SOURCE_TEXT).unwrap();
    fs::write(
        extension.join("vlie-extension.toml"),
        r#"[extension]
id = "own"
version = "1.0.0"
api = ">=1.5, <2.0"
kinds = ["plugin"]
[plugin]
entry = "main.star"
[enable]
always = true
"#,
    )
    .unwrap();
    fs::write(
        extension.join("main.star"),
        r#"PLUGIN = plugin(annotations = ["p.Gen"], members = lambda cls: [method("generated", primitive_type("int"))])"#,
    )
    .unwrap();

    vlie_lsp::uri::from_path(&source).0
}

#[tokio::test]
async fn granting_and_revoking_trust_republishes_processor_diagnostics() {
    let workspace = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let uri = processor_workspace(root);
    let mut client = initialize_with_trust_dir(
        json!({"rootUri": vlie_lsp::uri::from_path(root).0, "capabilities": {"window": {"showMessage": {}}}}),
        Some(config.path().to_path_buf()),
    )
    .await;
    client.indexed().await;
    let notice = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let message = client.notification("window/showMessage").await;
            if message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains("Workspace extensions skipped"))
            {
                return message;
            }
        }
    })
    .await
    .expect("untrusted extension notice");
    assert!(
        notice["params"]["message"]
            .as_str()
            .unwrap()
            .contains("own")
    );

    client.notify(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": SOURCE_TEXT}}),
    ).await;
    let initial = client.published_for(&uri).await;
    assert_eq!(codes(&initial), ["J06005"], "{initial}");

    vlie_sync_dispatch::trust_workspace_in(root, Some(config.path())).unwrap();
    let granted = tokio::time::timeout(Duration::from_secs(10), client.published_for(&uri))
        .await
        .expect("grant republishes diagnostics");
    assert!(codes(&granted).is_empty(), "{granted}");

    vlie_sync_dispatch::revoke_workspace_in(root, Some(config.path())).unwrap();
    let revoked = tokio::time::timeout(Duration::from_secs(10), client.published_for(&uri))
        .await
        .expect("revocation republishes diagnostics");
    assert_eq!(codes(&revoked), ["J06005"], "{revoked}");
    // Granting trust cleared the `extension-trust` condition (REQ-9823), so a
    // subsequent revocation displays the skipped-extensions notice again.
    let renotified = client.skipped.iter().any(|message| {
        message["method"] == "window/showMessage"
            && message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains("Workspace extensions skipped"))
    });
    if !renotified {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let message = client.notification("window/showMessage").await;
                if message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.contains("Workspace extensions skipped"))
                {
                    return;
                }
            }
        })
        .await
        .expect("revocation must re-show skipped-extensions notice after trust was granted");
    }
}

#[tokio::test]
async fn explicit_editor_trust_overrides_the_user_list_for_processors() {
    for trusted in [true, false] {
        let workspace = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let root = workspace.path();
        let uri = processor_workspace(root);
        if !trusted {
            vlie_sync_dispatch::trust_workspace_in(root, Some(config.path())).unwrap();
        }
        let mut client = initialize_with_trust_dir(
            json!({"rootUri": vlie_lsp::uri::from_path(root).0, "initializationOptions": {"trusted": trusted}, "capabilities": {"window": {"showMessage": {}}}}),
            Some(config.path().to_path_buf()),
        ).await;
        client.indexed().await;
        client.notify("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": SOURCE_TEXT}})).await;
        let published = client.published_for(&uri).await;
        if trusted {
            assert!(codes(&published).is_empty(), "{published}");
        } else {
            assert_eq!(codes(&published), ["J06005"], "{published}");
            let notice = tokio::time::timeout(
                Duration::from_secs(10),
                client.notification("window/showMessage"),
            )
            .await
            .unwrap();
            let text = notice["params"]["message"].as_str().unwrap();
            assert!(
                text.contains("Grant workspace trust in your editor"),
                "{notice}"
            );
            assert!(!text.contains("trust --grant"), "{notice}");
        }
    }
}
