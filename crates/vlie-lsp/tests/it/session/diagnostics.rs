// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Push and workspace pulls over the session transport.

use serde_json::json;

use super::{ActionSession, start};

const PUBLISH: &str = "textDocument/publishDiagnostics";

#[tokio::test]
async fn cross_file_edits_recheck_closed_files_after_open_files() {
    for (language, user, dependency) in [
        (
            "java",
            ("User.java", "class User { Missing field; }"),
            "Dependency.java",
        ),
        (
            "kotlin",
            ("User.kt", "class User(val field: Missing)"),
            "Dependency.kt",
        ),
    ] {
        let session =
            ActionSession::open_as(language, &[(dependency, "class Other {}")], user, json!({}))
                .await;
        let mut client = session.client;
        client
            .notify(
                "textDocument/didClose",
                json!({"textDocument": {"uri": session.uri}}),
            )
            .await;
        let clear = client.notification(PUBLISH).await;
        assert_eq!(clear["params"]["uri"], session.uri);
        assert!(clear["params"]["version"].is_null());
        assert_eq!(clear["params"]["diagnostics"], json!([]));

        let uri = vlie_lsp::uri::from_path(&session._workspace.path().join(dependency)).0;
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri, "languageId": language, "version": 1, "text": "class Other {}"
                }}),
            )
            .await;
        let open = client.notification(PUBLISH).await;
        assert_eq!(open["params"]["uri"], uri);
        assert_eq!(open["params"]["version"], 1);
        let closed = client.notification(PUBLISH).await;
        assert_eq!(closed["params"]["uri"], session.uri);
        assert!(closed["params"]["version"].is_null());
        assert_eq!(closed["params"]["diagnostics"], session.shown);

        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [{"text": "class Missing {}"}]
                }),
            )
            .await;
        // The open file stays clean, so the very next publish clears the closed file.
        let fixed = client.notification(PUBLISH).await;
        assert_eq!(fixed["params"]["uri"], session.uri);
        assert!(fixed["params"]["version"].is_null());
        assert_eq!(
            fixed["params"]["diagnostics"],
            json!([]),
            "{language}: {fixed}"
        );
    }
}

#[tokio::test]
async fn workspace_pull_streams_open_views_first_and_descriptors_last() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    let model = json!({"version": 2, "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "compilations": [
            {"name": "main", "source_roots": ["."], "scopes": ["compile"]},
            {"name": "test", "source_roots": ["."], "scopes": ["test"]}
        ],
        "dependencies": [],
        "compiler": {"java_compiler_args": ["-encoding", "UNSUPPORTED"]}
    }]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    for i in 0..65 {
        std::fs::write(
            root.join(format!("A{i}.java")),
            format!("class A{i} {{ Missing field; }}"),
        )
        .unwrap();
    }
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "rootUri": vlie_lsp::uri::from_path(root).0,
                "capabilities": {"textDocument": {"diagnostic": {}}}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    for i in [3, 5] {
        client.notify("textDocument/didOpen", json!({"textDocument": {
            "uri": vlie_lsp::uri::from_path(&root.join(format!("A{i}.java"))).0,
            "languageId": "java", "version": 7, "text": format!("class A{i} {{ Missing field; }}")
        }})).await;
    }
    // The opens' own writes may cancel a pull after it streamed a chunk. Each
    // attempt has its own token, so only the answered one's chunks are read.
    let mut id = 2;
    let (response, token) = loop {
        let token = format!("batch-{id}");
        client.send(&json!({
            "jsonrpc": "2.0", "id": id, "method": "workspace/diagnostic",
            "params": {"previousResultIds": [], "partialResultToken": token}
        }));
        let response = client.response(id).await;
        if !super::interrupted(&response) {
            break (response, token);
        }
        id += 1;
    };
    assert_eq!(response["result"]["items"], json!([]), "{response}");
    // A client drops a partial result that comes after the response.
    let streamed = client
        .skipped
        .iter()
        .filter(|m| m["method"] == "$/progress" && m["params"]["token"] == token.as_str())
        .count();
    assert_eq!(streamed, 2);
    let mut reports = Vec::new();
    for length in [64, 2] {
        let progress = loop {
            let progress = client.notification("$/progress").await;
            if progress["params"]["token"] == token.as_str() {
                break progress;
            }
        };
        let items = progress["params"]["value"]["items"].as_array().unwrap();
        assert_eq!(items.len(), length);
        reports.extend_from_slice(items);
    }
    for (report, suffix) in reports.iter().zip(["/A5.java", "/A3.java"]) {
        assert!(
            report["uri"].as_str().unwrap().ends_with(suffix),
            "{report}"
        );
        assert_eq!(report["version"], 7);
    }
    for report in &reports[..65] {
        assert_eq!(report["items"].as_array().unwrap().len(), 1, "{report}");
    }
    assert!(
        reports[65]["uri"]
            .as_str()
            .unwrap()
            .ends_with("/.vlie/project.json")
    );
    assert_eq!(reports[65]["items"][0]["code"], "J33001");
    let previous: Vec<_> = reports
        .iter()
        .map(|r| json!({"uri": r["uri"], "value": r["resultId"]}))
        .collect();
    let next = client
        .request(
            id + 1,
            "workspace/diagnostic",
            json!({"previousResultIds": previous}),
        )
        .await;
    let items = next["result"]["items"].as_array().unwrap();
    assert_eq!(items.len(), reports.len());
    for (item, report) in items.iter().zip(reports) {
        assert_eq!(item["uri"], report["uri"]);
        assert_eq!(item["kind"], "unchanged");
    }
}
