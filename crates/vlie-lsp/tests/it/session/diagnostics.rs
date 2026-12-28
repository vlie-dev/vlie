// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Push and workspace pulls over the session transport.

use serde_json::{Value, json};

use super::{ActionSession, TestClient, deadline, start};

const PUBLISH: &str = "textDocument/publishDiagnostics";

/// Source reports retain their ordering even when a pending platform
/// advisory is published independently on the project descriptor.
async fn next_source_publish(client: &mut TestClient, descriptor: &str) -> Value {
    let until = deadline();
    loop {
        let published = client.notification_by(PUBLISH, until).await;
        if published["params"]["uri"] != descriptor {
            return published;
        }
        assert!(published["params"]["version"].is_null(), "{published}");
        let diagnostics = published["params"]["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{published}");
        assert_eq!(diagnostics[0]["code"], "J33062", "{published}");
        assert_eq!(diagnostics[0]["severity"], 2, "{published}");
    }
}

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
        let descriptor =
            vlie_lsp::uri::from_path(&session._workspace.path().join(".vlie/project.json")).0;
        let mut client = session.client;
        client
            .notify(
                "textDocument/didClose",
                json!({"textDocument": {"uri": session.uri}}),
            )
            .await;
        let clear = next_source_publish(&mut client, &descriptor).await;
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
        let open = next_source_publish(&mut client, &descriptor).await;
        assert_eq!(open["params"]["uri"], uri);
        assert_eq!(open["params"]["version"], 1);
        let closed = next_source_publish(&mut client, &descriptor).await;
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
        // The open file stays clean, so the next source publish clears the closed file.
        let fixed = next_source_publish(&mut client, &descriptor).await;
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
    let (response, batches) = client
        .streamed(2, "workspace/diagnostic", json!({"previousResultIds": []}))
        .await;
    assert_eq!(response["result"]["items"], json!([]), "{response}");
    let batches: Vec<&Vec<Value>> = batches
        .iter()
        .filter_map(|batch| batch["items"].as_array())
        .collect();
    let lengths: Vec<usize> = batches.iter().map(|batch| batch.len()).collect();
    assert_eq!(lengths, [64, 2]);
    let reports: Vec<Value> = batches.into_iter().flatten().cloned().collect();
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
            3,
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

/// REQ-9907: in pull mode, workspace pulls and descriptor pulls report
/// compilation diagnostics only for working-set modules, including when
/// modules share a descriptor path.
#[tokio::test]
async fn descriptor_diagnostics_respect_working_set_in_pull_mode() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::create_dir_all(root.join("core/src")).unwrap();
    std::fs::create_dir_all(root.join("web/src")).unwrap();
    std::fs::write(root.join("core/pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join("web/pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join("core/src/Core.java"), "class Core {}\n").unwrap();
    std::fs::write(root.join("web/src/Web.java"), "class Web {}\n").unwrap();
    let model = json!({
        "version": 2,
        "build_system": "maven",
        "working_set": [":core"],
        "modules": [
            {
                "id": ":core",
                "path": "core",
                "source_roots": [{"path": "core/src", "kind": "source", "language": "java"}],
                "dependencies": [],
                "compiler": {"java_compiler_args": ["-encoding", "BAD_CORE"]}
            },
            {
                "id": ":web",
                "path": "web",
                "source_roots": [{"path": "web/src", "kind": "source", "language": "java"}],
                "dependencies": [],
                "compiler": {"java_compiler_args": ["-encoding", "BAD_WEB"]}
            }
        ]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": vlie_lsp::uri::from_path(root).0,
                "capabilities": {"textDocument": {"diagnostic": {}}}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;

    let core_pom = vlie_lsp::uri::from_path(&root.join("core/pom.xml")).0;
    let web_pom = vlie_lsp::uri::from_path(&root.join("web/pom.xml")).0;

    // Workspace pull reports only `:core`'s descriptor error.
    let pulled = client
        .request(2, "workspace/diagnostic", json!({"previousResultIds": []}))
        .await;
    let items = pulled["result"]["items"].as_array().unwrap();
    let j33001: Vec<_> = items
        .iter()
        .filter(|report| {
            report["items"]
                .as_array()
                .is_some_and(|ds| ds.iter().any(|d| d["code"] == "J33001"))
        })
        .collect();
    assert_eq!(j33001.len(), 1, "{pulled}");
    assert_eq!(j33001[0]["uri"], core_pom, "{pulled}");

    // Document pull on the included descriptor reports J33001; on the excluded
    // descriptor it reports empty.
    let core_doc = client
        .request(
            3,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": core_pom}}),
        )
        .await;
    assert!(
        core_doc["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "J33001"),
        "{core_doc}"
    );
    let web_doc = client
        .request(
            4,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": web_pom}}),
        )
        .await;
    assert_eq!(web_doc["result"]["items"], json!([]), "{web_doc}");

    // Shared descriptor path: remove per-module `pom.xml` so both modules share
    // `.vlie/project.json`, reload, and verify only `:core`'s `BAD_CORE` is
    // reported across workspace pull and descriptor pull.
    std::fs::remove_file(root.join("core/pom.xml")).unwrap();
    std::fs::remove_file(root.join("web/pom.xml")).unwrap();
    client
        .request(
            5,
            "workspace/executeCommand",
            json!({"command": "vlie.restart"}),
        )
        .await;
    client.indexed().await;
    let shared_uri = vlie_lsp::uri::from_path(&root.join(".vlie/project.json")).0;
    let shared_pull = client
        .request(6, "workspace/diagnostic", json!({"previousResultIds": []}))
        .await;
    let shared_items: Vec<_> = shared_pull["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|report| report["uri"] == shared_uri)
        .flat_map(|report| report["items"].as_array().into_iter().flatten())
        .filter(|d| d["code"] == "J33001")
        .collect();
    assert_eq!(shared_items.len(), 1, "{shared_pull}");
    assert!(
        shared_items[0]["message"]
            .as_str()
            .unwrap()
            .contains("BAD_CORE"),
        "{shared_pull}"
    );
    let shared_doc = client
        .request(
            7,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": shared_uri}}),
        )
        .await;
    let shared_doc_j33001: Vec<_> = shared_doc["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "J33001")
        .collect();
    assert_eq!(shared_doc_j33001.len(), 1, "{shared_doc}");
    assert!(
        shared_doc_j33001[0]["message"]
            .as_str()
            .unwrap()
            .contains("BAD_CORE"),
        "{shared_doc}"
    );
}

/// REQ-9907: in push mode, descriptor diagnostics are published only for
/// working-set modules, and reloading after removing a module from the working
/// set clears its retired descriptor publication without clearing live
/// descriptor reports during an incomplete index.
#[tokio::test]
async fn push_mode_clears_retired_descriptor_diagnostics_on_working_set_reload() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::create_dir_all(root.join("core/src")).unwrap();
    std::fs::create_dir_all(root.join("web/src")).unwrap();
    std::fs::write(root.join("core/pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join("web/pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join("core/src/Core.java"), "class Core {}\n").unwrap();
    std::fs::write(root.join("web/src/Web.java"), "class Web {}\n").unwrap();

    let write_model = |working_set: &[&str]| {
        let model = json!({
            "version": 2,
            "build_system": "maven",
            "working_set": working_set,
            "modules": [
                {
                    "id": ":core",
                    "path": "core",
                    "source_roots": [{"path": "core/src", "kind": "source", "language": "java"}],
                    "dependencies": [],
                    "compiler": {"java_compiler_args": ["-encoding", "BAD_CORE"]}
                },
                {
                    "id": ":web",
                    "path": "web",
                    "source_roots": [{"path": "web/src", "kind": "source", "language": "java"}],
                    "dependencies": [],
                    "compiler": {"java_compiler_args": ["-encoding", "BAD_WEB"]}
                }
            ]
        });
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    };

    write_model(&[":core", ":web"]);
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": vlie_lsp::uri::from_path(root).0,
                "capabilities": {}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;

    let core_pom = vlie_lsp::uri::from_path(&root.join("core/pom.xml")).0;
    let web_pom = vlie_lsp::uri::from_path(&root.join("web/pom.xml")).0;

    // Wait until both descriptors have published their J33001 error.
    let until = deadline();
    let mut saw_core = false;
    let mut saw_web = false;
    while !saw_core || !saw_web {
        let note = client.notification_by(PUBLISH, until).await;
        let uri = note["params"]["uri"].as_str().unwrap_or("");
        let has_err = note["params"]["diagnostics"]
            .as_array()
            .is_some_and(|ds| ds.iter().any(|d| d["code"] == "J33001"));
        if uri == core_pom && has_err {
            saw_core = true;
        } else if uri == web_pom && has_err {
            saw_web = true;
        }
    }

    // Remove `:web` from the working set and reload.
    write_model(&[":core"]);
    client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.restart"}),
        )
        .await;

    // Wait until push clears the retired `:web` descriptor publication, and
    // verify `:core` is never transiently cleared before or after `FullSemantic`.
    let until = deadline();
    loop {
        let note = client.notification_by(PUBLISH, until).await;
        let uri = note["params"]["uri"].as_str().unwrap_or("");
        if uri == core_pom {
            assert!(
                note["params"]["diagnostics"]
                    .as_array()
                    .is_some_and(|ds| ds.iter().any(|d| d["code"] == "J33001")),
                "live :core descriptor must not be cleared on reload: {note}"
            );
        } else if uri == web_pom {
            assert_eq!(note["params"]["diagnostics"], json!([]), "{note}");
            break;
        }
    }

    // Confirm settled FullSemantic state: `:core` retains `BAD_CORE`, `:web` is empty.
    let core_doc = client
        .request(
            3,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": core_pom}}),
        )
        .await;
    assert!(
        core_doc["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "J33001"),
        "settled :core descriptor must retain J33001: {core_doc}"
    );
    let web_doc = client
        .request(
            4,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": web_pom}}),
        )
        .await;
    assert_eq!(web_doc["result"]["items"], json!([]), "{web_doc}");
}

/// REQ-9907: two workspace folders declaring the same module ID (`:app`) keep
/// independent compiler options, build descriptors, and working-set filtering
/// across pull and push in both workspace-folder installation orders.
#[tokio::test]
async fn multi_root_duplicate_module_ids_keep_independent_descriptor_diagnostics() {
    for reverse_order in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root_a = tmp.path().join("root-a");
        let root_b = tmp.path().join("root-b");
        for root in [&root_a, &root_b] {
            std::fs::create_dir_all(root.join(".vlie")).unwrap();
            std::fs::create_dir_all(root.join("app/src")).unwrap();
            std::fs::write(root.join("app/pom.xml"), "<project/>").unwrap();
            std::fs::write(root.join("app/src/App.java"), "class App {}\n").unwrap();
        }
        std::fs::create_dir_all(root_b.join("core/src")).unwrap();
        std::fs::write(root_b.join("core/src/Core.java"), "class Core {}\n").unwrap();

        let model_a = json!({
            "version": 2,
            "build_system": "maven",
            "working_set": [":app"],
            "modules": [{
                "id": ":app",
                "path": "app",
                "source_roots": [{"path": "app/src", "kind": "source", "language": "java"}],
                "dependencies": [],
                "compiler": {"java_compiler_args": ["-encoding", "BAD_ROOT_A"]}
            }]
        });
        let model_b = json!({
            "version": 2,
            "build_system": "maven",
            "working_set": [":core"],
            "modules": [
                {
                    "id": ":app",
                    "path": "app",
                    "source_roots": [{"path": "app/src", "kind": "source", "language": "java"}],
                    "dependencies": [],
                    "compiler": {"java_compiler_args": ["-encoding", "BAD_ROOT_B"]}
                },
                {
                    "id": ":core",
                    "path": "core",
                    "source_roots": [{"path": "core/src", "kind": "source", "language": "java"}],
                    "dependencies": []
                }
            ]
        });
        std::fs::write(root_a.join(".vlie/project.json"), model_a.to_string()).unwrap();
        std::fs::write(root_b.join(".vlie/project.json"), model_b.to_string()).unwrap();

        let folders = if reverse_order {
            json!([
                {"uri": vlie_lsp::uri::from_path(&root_b).0, "name": "root-b"},
                {"uri": vlie_lsp::uri::from_path(&root_a).0, "name": "root-a"}
            ])
        } else {
            json!([
                {"uri": vlie_lsp::uri::from_path(&root_a).0, "name": "root-a"},
                {"uri": vlie_lsp::uri::from_path(&root_b).0, "name": "root-b"}
            ])
        };

        let a_pom = vlie_lsp::uri::from_path(&root_a.join("app/pom.xml")).0;
        let b_pom = vlie_lsp::uri::from_path(&root_b.join("app/pom.xml")).0;

        // Pull mode: workspace pull and descriptor pull.
        let (mut client, _server) = start();
        client
            .request(
                1,
                "initialize",
                json!({
                    "processId": null,
                    "trace": "messages",
                    "workspaceFolders": folders,
                    "capabilities": {"textDocument": {"diagnostic": {}}}
                }),
            )
            .await;
        client.notify("initialized", json!({})).await;
        client.indexed().await;

        let pulled = client
            .request(2, "workspace/diagnostic", json!({"previousResultIds": []}))
            .await;
        let j33001: Vec<_> = pulled["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|report| {
                report["items"]
                    .as_array()
                    .is_some_and(|ds| ds.iter().any(|d| d["code"] == "J33001"))
            })
            .collect();
        assert_eq!(j33001.len(), 1, "reverse_order={reverse_order}: {pulled}");
        assert_eq!(
            j33001[0]["uri"], a_pom,
            "reverse_order={reverse_order}: {pulled}"
        );
        assert!(
            j33001[0]["items"][0]["message"]
                .as_str()
                .unwrap()
                .contains("BAD_ROOT_A"),
            "reverse_order={reverse_order}: {pulled}"
        );

        let b_doc = client
            .request(
                3,
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": b_pom}}),
            )
            .await;
        assert_eq!(
            b_doc["result"]["items"],
            json!([]),
            "reverse_order={reverse_order}: {b_doc}"
        );

        // Push mode: only `root_a/app/pom.xml` publishes J33001.
        let (mut push_client, _push_server) = start();
        push_client
            .request(
                1,
                "initialize",
                json!({
                    "processId": null,
                    "workspaceFolders": folders,
                    "capabilities": {}
                }),
            )
            .await;
        push_client.notify("initialized", json!({})).await;
        let until = deadline();
        loop {
            let note = push_client.notification_by(PUBLISH, until).await;
            let uri = note["params"]["uri"].as_str().unwrap_or("");
            assert_ne!(
                uri, b_pom,
                "reverse_order={reverse_order}: excluded root_b descriptor must not publish: {note}"
            );
            if uri == a_pom {
                assert!(
                    note["params"]["diagnostics"]
                        .as_array()
                        .is_some_and(|ds| ds.iter().any(|d| {
                            d["code"] == "J33001"
                                && d["message"]
                                    .as_str()
                                    .is_some_and(|m| m.contains("BAD_ROOT_A"))
                        })),
                    "reverse_order={reverse_order}: {note}"
                );
                break;
            }
        }
    }
}
