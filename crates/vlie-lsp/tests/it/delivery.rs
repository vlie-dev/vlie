// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic delivery through a whole session: the `.vlie.toml` lint
//! configuration and the fields a published diagnostic carries.

use serde_json::{Value, json};

use crate::session::{TestClient, deadline, session_on};

/// The diagnostics of the first publish for `uri` that `wanted` accepts.
async fn published_until(
    client: &mut TestClient,
    uri: &str,
    wanted: impl Fn(&[Value]) -> bool,
) -> Vec<Value> {
    let deadline = deadline();
    loop {
        let published = client
            .notification_by("textDocument/publishDiagnostics", deadline)
            .await;
        if published["params"]["uri"] != json!(uri) {
            continue;
        }
        let diagnostics = published["params"]["diagnostics"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if wanted(&diagnostics) {
            return diagnostics;
        }
    }
}

/// A source with a redundant cast, which `-Xlint:cast` reports and javac
/// leaves off by default.
const REDUNDANT_CAST: &str = "class A { int f(int x) { return (int) x; } }\n";

/// REQ-9950: a `.vlie.toml` rule that turns on a check javac leaves off
/// reaches the server's analysis, so the editor shows it, with its tag and
/// documentation link for a client that declares them.
#[tokio::test]
async fn a_vlie_toml_rule_turns_an_off_by_default_check_on() {
    let config = (".vlie.toml", "[lint.rules]\n\"J29002\" = \"warning\"\n");
    let capabilities = json!({"textDocument": {"publishDiagnostics": {
        "tagSupport": {"valueSet": [1, 2]},
        "codeDescriptionSupport": true
    }}});
    let (mut client, _workspace, uris) =
        session_on(&[("A.java", REDUNDANT_CAST), config], capabilities).await;
    let shown = published_until(&mut client, &uris[0], |all| {
        all.iter().any(|d| d["code"] == "J29002")
    })
    .await;
    let cast = shown.iter().find(|d| d["code"] == "J29002").unwrap();
    assert_eq!(cast["tags"], json!([1]), "{cast}");
    assert_eq!(
        cast["codeDescription"]["href"], "https://vlie.dev/diagnostics/J29002",
        "{cast}"
    );
}

/// REQ-9950: a `.vlie.toml` rule set to `off` keeps a check the default
/// configuration runs from reaching the editor, and a client that declares
/// no tags or documentation links gets neither.
#[tokio::test]
async fn a_vlie_toml_rule_turns_a_check_off() {
    let source = ("A.java", "import java.util.List;\nclass A {}\n");
    let (mut client, _workspace, uris) = session_on(&[source], json!({})).await;
    let shown = published_until(&mut client, &uris[0], |all| !all.is_empty()).await;
    let unused = shown.iter().find(|d| d["code"] == "J50001").unwrap();
    assert!(
        unused.get("tags").is_none() && unused.get("codeDescription").is_none(),
        "{unused}"
    );

    let config = (".vlie.toml", "[lint.rules]\n\"J50001\" = \"off\"\n");
    let (mut client, _workspace, uris) = session_on(&[source, config], json!({})).await;
    // The document opens once indexing applied the configuration, so its
    // first publish is the configured one.
    let shown = published_until(&mut client, &uris[0], |_| true).await;
    assert!(shown.iter().all(|d| d["code"] != "J50001"), "{shown:?}");
}

/// REQ-9944, REQ-9950: each folder selects its own levels, including a
/// nested folder, and reloading one folder leaves the others' reports intact.
#[tokio::test]
async fn workspace_folders_have_independent_diagnostic_levels() {
    let workspace = tempfile::tempdir().unwrap();
    let mut folders = Vec::new();
    let mut documents = Vec::new();
    for (folder, level, class) in [
        ("a", "warning", "A"),
        ("b", "off", "B"),
        ("a/nested", "information", "C"),
    ] {
        let root = workspace.path().join(folder);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join(".vlie.toml"),
            format!("[lint.rules]\nJ50001 = \"{level}\"\nK12012 = \"{level}\"\n"),
        )
        .unwrap();
        folders.push(json!({"uri": vlie_lsp::uri::from_path(&root).0, "name": folder}));
        for (name, text, code) in [
            (
                format!("{class}.java"),
                format!("import java.util.List;\nclass {class} {{}}\n"),
                "J50001",
            ),
            (
                format!("{class}.kt"),
                format!("fun f{class}(a: String??) {{}}\n"),
                "K12012",
            ),
        ] {
            let path = root.join(name);
            std::fs::write(&path, text).unwrap();
            documents.push((vlie_lsp::uri::from_path(&path).0, code));
        }
    }
    let (mut client, _server) = crate::session::start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "workspaceFolders": folders, "trace": "messages",
                "capabilities": {"textDocument": {"diagnostic": {}},
                                 "workspace": {"diagnostics": {"refreshSupport": true}}}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client.indexed().await;
    for (round, expected) in [
        [Some(2), None, Some(3)],
        [Some(2), Some(1), Some(3)],
        [Some(2), Some(1), Some(2)],
        [Some(4), Some(1), Some(4)],
    ]
    .into_iter()
    .enumerate()
    {
        let changed = match round {
            1 => Some(("b/.vlie.toml", Some("error"))),
            2 => Some(("a/nested/.vlie.toml", None)),
            3 => Some(("a/.vlie.toml", Some("hint"))),
            _ => None,
        };
        if let Some((name, level)) = changed {
            let config = workspace.path().join(name);
            let kind = if let Some(level) = level {
                std::fs::write(
                    &config,
                    format!("[lint.rules]\nJ50001 = \"{level}\"\nK12012 = \"{level}\"\n"),
                )
                .unwrap();
                2
            } else {
                std::fs::remove_file(&config).unwrap();
                3
            };
            client
                .notify(
                    "workspace/didChangeWatchedFiles",
                    json!({"changes": [{
                        "uri": vlie_lsp::uri::from_path(&config).0, "type": kind
                    }]}),
                )
                .await;
        }
        for (index, (uri, code)) in documents.iter().enumerate() {
            let result = client
                .request(
                    2 + (round * documents.len() + index) as i64,
                    "textDocument/diagnostic",
                    json!({"textDocument": {"uri": uri}}),
                )
                .await;
            let items = result["result"]["items"]
                .as_array()
                .unwrap_or_else(|| panic!("{result}"));
            let severity = items
                .iter()
                .find(|item| item["code"] == *code)
                .and_then(|item| item["severity"].as_i64());
            assert_eq!(severity, expected[index / 2], "{uri}: {items:?}");
        }
        let result = client
            .request(
                100 + round as i64,
                "workspace/diagnostic",
                json!({"previousResultIds": []}),
            )
            .await;
        let reports = result["result"]["items"]
            .as_array()
            .unwrap_or_else(|| panic!("{result}"));
        for (index, (uri, code)) in documents.iter().enumerate() {
            let severity = reports
                .iter()
                .find(|report| report["uri"] == *uri)
                .and_then(|report| report["items"].as_array())
                .and_then(|items| items.iter().find(|item| item["code"] == *code))
                .and_then(|item| item["severity"].as_i64());
            assert_eq!(
                severity,
                expected[index / 2],
                "workspace report for {uri}: {reports:?}"
            );
        }
    }
}

/// REQ-9944: push batches resolve levels independently for open files.
#[tokio::test]
async fn push_batches_use_each_workspace_folders_levels() {
    let workspace = tempfile::tempdir().unwrap();
    let mut folders = Vec::new();
    let mut documents = Vec::new();
    for (name, severity, class) in [("first", "warning", "A"), ("second", "information", "B")] {
        let root = workspace.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join(".vlie.toml"),
            format!("[lint.rules]\nJ50001 = \"{severity}\"\n"),
        )
        .unwrap();
        let text = format!("import java.util.List;\nclass {class} {{}}\n");
        let file = root.join(format!("{class}.java"));
        std::fs::write(&file, &text).unwrap();
        folders.push(json!({"uri": vlie_lsp::uri::from_path(&root).0, "name": name}));
        documents.push((vlie_lsp::uri::from_path(&file).0, text));
    }
    let (mut client, _server) = crate::session::start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "trace": "messages", "workspaceFolders": folders,
                "capabilities": {}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client.indexed().await;
    for ((uri, text), severity) in documents.iter().zip([2, 3]) {
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri, "languageId": "java", "version": 1, "text": text
                }}),
            )
            .await;
        let reports = published_until(&mut client, uri, |all| {
            all.iter().any(|d| d["code"] == "J50001")
        })
        .await;
        assert_eq!(
            reports.iter().find(|d| d["code"] == "J50001").unwrap()["severity"],
            severity
        );
    }
    let config = workspace.path().join("second/.vlie.toml");
    std::fs::write(&config, "[lint.rules]\nJ50001 = \"off\"\n").unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": vlie_lsp::uri::from_path(&config).0, "type": 2}]}),
        )
        .await;
    let published = client
        .notification_by("textDocument/publishDiagnostics", deadline())
        .await;
    assert_eq!(published["params"]["uri"], documents[1].0);
    assert_eq!(published["params"]["diagnostics"], json!([]));
}

/// REQ-9950: removing a folder config exposes its ancestor. Both watcher
/// modes keep that ancestor covered through removal, recreation and shadowing.
#[tokio::test]
async fn ancestor_configuration_watch_survives_replacement() {
    use std::time::Duration;

    for registers in [true, false] {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("app");
        std::fs::create_dir_all(&root).unwrap();
        let ancestor = workspace.path().join(".vlie.toml");
        let local = root.join(".vlie.toml");
        let write_config = |path: &std::path::Path, level: &str| {
            std::fs::write(path, format!("[lint.rules]\nJ50001 = \"{level}\"\n")).unwrap();
        };
        write_config(&ancestor, "warning");
        write_config(&local, "hint");
        let file = root.join("A.java");
        let text = "import java.util.List;\nclass A {}\n";
        std::fs::write(&file, text).unwrap();
        let uri = vlie_lsp::uri::from_path(&file).0;
        let capabilities = if registers {
            json!({"workspace": {"didChangeWatchedFiles": {
                "dynamicRegistration": true, "relativePatternSupport": true
            }}})
        } else {
            json!({})
        };
        let (mut client, _server) = crate::session::start();
        client
            .request(
                1,
                "initialize",
                json!({
                    "processId": null, "rootUri": vlie_lsp::uri::from_path(&root).0,
                    "capabilities": capabilities
                }),
            )
            .await;
        client.notify("initialized", json!({})).await;
        let ancestor_pattern = json!({
            "baseUri": vlie_lsp::uri::from_path(&workspace.path().canonicalize().unwrap()).0,
            "pattern": ".vlie.toml"
        });
        if registers {
            let initial = client.server_request("client/registerCapability").await;
            let watchers = initial["params"]["registrations"][0]["registerOptions"]["watchers"]
                .as_array()
                .unwrap();
            assert!(
                watchers
                    .iter()
                    .all(|w| w["globPattern"] != ancestor_pattern)
            );
        }
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri, "languageId": "java", "version": 1, "text": text
                }}),
            )
            .await;
        published_until(&mut client, &uri, |all| {
            all.iter()
                .any(|d| d["code"] == "J50001" && d["severity"] == 4)
        })
        .await;

        for (index, (path, level, expected)) in [
            (&local, None, 2),
            (&ancestor, None, 3),
            (&ancestor, Some("error"), 1),
            (&local, Some("hint"), 4),
            (&local, None, 1),
        ]
        .into_iter()
        .enumerate()
        {
            let kind = if let Some(level) = level {
                write_config(path, level);
                1
            } else {
                std::fs::remove_file(path).unwrap();
                3
            };
            if registers {
                client
                    .notify(
                        "workspace/didChangeWatchedFiles",
                        json!({"changes": [{
                            "uri": vlie_lsp::uri::from_path(path).0, "type": kind
                        }]}),
                    )
                    .await;
                if index == 0 {
                    let updated = client.server_request("client/registerCapability").await;
                    let watchers =
                        updated["params"]["registrations"][0]["registerOptions"]["watchers"]
                            .as_array()
                            .unwrap();
                    assert!(
                        watchers
                            .iter()
                            .any(|w| w["globPattern"] == ancestor_pattern)
                    );
                }
            }
            published_until(&mut client, &uri, |all| {
                all.iter()
                    .any(|d| d["code"] == "J50001" && d["severity"] == expected)
            })
            .await;
        }
        if registers {
            assert!(
                tokio::time::timeout(
                    Duration::from_secs(2),
                    client.server_request("client/registerCapability")
                )
                .await
                .is_err(),
                "the ancestor coverage was unnecessarily replaced"
            );
        }
    }
}

/// REQ-9944: compilation reports use the folder of their build descriptor
/// when resolving the level of a configurable compilation warning.
#[tokio::test]
async fn build_descriptors_have_independent_diagnostic_levels() {
    let workspace = tempfile::tempdir().unwrap();
    let mut folders = Vec::new();
    let mut descriptors = Vec::new();
    for (name, level, class) in [("first", "information", "A"), ("second", "error", "B")] {
        let root = workspace.path().join(name);
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(
            root.join(".vlie.toml"),
            format!("[lint.rules]\nJ33005 = \"{level}\"\n"),
        )
        .unwrap();
        std::fs::write(
            root.join(format!("{class}.java")),
            format!("class {class} {{}}\n"),
        )
        .unwrap();
        let model = json!({"version": vlie_project::sync::PROJECT_CONFIG_VERSION, "modules": [{
            "id": format!(":{name}"), "path": ".",
            "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
            "dependencies": [],
            "compiler": {"java_release": 8, "java_compiler_args": ["--release", "8"]}
        }]});
        let descriptor = root.join(".vlie/project.json");
        std::fs::write(&descriptor, model.to_string()).unwrap();
        descriptors.push(vlie_lsp::uri::from_path(&descriptor.canonicalize().unwrap()).0);
        folders.push(json!({"uri": vlie_lsp::uri::from_path(&root).0, "name": name}));
    }
    let (mut client, _server) = crate::session::start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "trace": "messages", "workspaceFolders": folders,
                "capabilities": {"textDocument": {"diagnostic": {}}}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client.indexed().await;
    let severity = |items: &Value| {
        items
            .as_array()
            .unwrap()
            .iter()
            .find(|diagnostic| diagnostic["code"] == "J33005")
            .unwrap_or_else(|| panic!("missing compilation warning in {items}"))["severity"]
            .as_i64()
            .unwrap()
    };
    for (index, (descriptor, level)) in descriptors.iter().zip([3, 1]).enumerate() {
        let result = client
            .request(
                2 + index as i64,
                "textDocument/diagnostic",
                json!({
                    "textDocument": {"uri": descriptor}
                }),
            )
            .await;
        assert_eq!(severity(&result["result"]["items"]), level);
    }
    let result = client
        .request(4, "workspace/diagnostic", json!({"previousResultIds": []}))
        .await;
    let reports = result["result"]["items"].as_array().unwrap();
    for (descriptor, level) in descriptors.iter().zip([3, 1]) {
        let report = reports
            .iter()
            .find(|report| report["uri"] == *descriptor)
            .unwrap_or_else(|| panic!("missing report for {descriptor}: {reports:?}"));
        assert_eq!(severity(&report["items"]), level);
    }
}
