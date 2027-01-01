// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Document synchronization and watched-file integration tests (`REQ-8797`–`REQ-8800`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::{TestClient, codes, initialize};

pub(super) fn write_java_kotlin_model(root: &Path) -> (PathBuf, PathBuf) {
    let java_dir = root.join("java");
    let kt_dir = root.join("kotlin");
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::create_dir_all(&java_dir).unwrap();
    std::fs::create_dir_all(&kt_dir).unwrap();
    let model = json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [
            {"path": "java", "kind": "source", "language": "java"},
            {"path": "kotlin", "kind": "source", "language": "kotlin"}
        ],
        "dependencies": []
    }]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    (java_dir, kt_dir)
}

pub(super) async fn open_doc(client: &mut TestClient, uri: &str, lang: &str, text: &str) {
    client
        .notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {"uri": uri, "languageId": lang, "version": 1, "text": text}
            }),
        )
        .await;
}

pub(super) async fn close_doc(client: &mut TestClient, uri: &str) {
    client
        .notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
}

pub(super) async fn publish_for(client: &mut TestClient, uri: &str, context: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(10), client.published_for(uri))
        .await
        .unwrap_or_else(|_| panic!("{context} for {uri}"))
}

/// REQ-8797, REQ-9858, REQ-9930: `didOpen` computes diagnostics immediately in
/// push mode for Java and Kotlin, and never sends `publishDiagnostics` in pull
/// mode on either `didOpen` or `didClose`.
#[tokio::test]
async fn did_open_publishes_and_pull_mode_never_pushes() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, kt_dir) = write_java_kotlin_model(workspace.path());
    let j = java_dir.join("Bad.java");
    let k = kt_dir.join("Bad.kt");
    let j_text = "class Bad { int x = ; }\n";
    let k_text = "fun bad( {}\n";
    std::fs::write(&j, j_text).unwrap();
    std::fs::write(&k, k_text).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let j_uri = vlie_lsp::uri::from_path(&j).0;
    let k_uri = vlie_lsp::uri::from_path(&k).0;

    // Push mode: both Java and Kotlin publish diagnostics on didOpen.
    let mut push = initialize(json!({"rootUri": root})).await;
    push.indexed().await;
    for (uri, lang, text) in [(&j_uri, "java", j_text), (&k_uri, "kotlin", k_text)] {
        open_doc(&mut push, uri, lang, text).await;
        let pub_msg = publish_for(&mut push, uri, "didOpen published diagnostics").await;
        assert!(!codes(&pub_msg).is_empty(), "{pub_msg}");
    }

    // Pull mode: didOpen warms without publishing; didClose also never pushes.
    let mut pull = initialize(json!({
        "rootUri": root,
        "capabilities": {"textDocument": {"diagnostic": {}}}
    }))
    .await;
    pull.indexed().await;
    for (id, uri, lang, text) in [(10, &j_uri, "java", j_text), (11, &k_uri, "kotlin", k_text)] {
        open_doc(&mut pull, uri, lang, text).await;
        let pulled = pull
            .request(
                id,
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        assert!(
            !pulled["result"]["items"].as_array().unwrap().is_empty(),
            "{pulled}"
        );
        close_doc(&mut pull, uri).await;
    }
    pull.request(12, "vlie/metrics", json!(null)).await;
    assert!(
        !pull
            .skipped
            .iter()
            .any(|m| m.get("method") == Some(&json!("textDocument/publishDiagnostics"))),
        "pull mode must never send publishDiagnostics: {:?}",
        pull.skipped
    );
}

/// REQ-8797, REQ-8803, REQ-9923: back-to-back opens that each change the
/// database in push mode publish every open document's diagnostics, because
/// the later write cancels the earlier open's in-flight publish for good.
#[tokio::test]
async fn back_to_back_dirty_opens_publish_every_document() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, _) = write_java_kotlin_model(workspace.path());
    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let texts = [
        ("One.java", "class One { int x = ; }\n"),
        ("Two.java", "class Two { int y = ; }\n"),
    ];
    // `One` is on disk with other text, so opening it with these changes the
    // database; `Two` is not indexed, so opening it creates the file.
    std::fs::write(java_dir.join("One.java"), "class One {}\n").unwrap();

    let mut client = initialize(json!({"rootUri": root})).await;
    client.indexed().await;
    let uris: Vec<String> = texts
        .iter()
        .map(|(name, _)| vlie_lsp::uri::from_path(&java_dir.join(name)).0)
        .collect();
    for (uri, (_, text)) in uris.iter().zip(texts) {
        open_doc(&mut client, uri, "java", text).await;
    }
    for uri in &uris {
        let published = publish_for(&mut client, uri, "no diagnostics published").await;
        assert!(!codes(&published).is_empty(), "{published}");
    }
}

/// REQ-9927, REQ-9857, REQ-9858, REQ-9930: a first `didOpen` that mutates the
/// database (for example adding a previously missing class) sends
/// `workspace/diagnostic/refresh` to a pull client so dependent open files
/// clear their stale diagnostics.
#[tokio::test]
async fn first_did_open_refreshes_dependent_pull_diagnostics() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, kt_dir) = write_java_kotlin_model(workspace.path());
    let use_j = java_dir.join("UseJava.java");
    let dep_j = java_dir.join("DepJava.java");
    let use_k = kt_dir.join("UseKt.kt");
    let dep_k = kt_dir.join("DepKt.kt");
    let use_j_text = "class UseJava extends DepJava {}\n";
    let use_k_text = "class UseKt : DepKt()\n";
    std::fs::write(&use_j, use_j_text).unwrap();
    std::fs::write(&use_k, use_k_text).unwrap();

    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let use_j_uri = vlie_lsp::uri::from_path(&use_j).0;
    let dep_j_uri = vlie_lsp::uri::from_path(&dep_j).0;
    let use_k_uri = vlie_lsp::uri::from_path(&use_k).0;
    let dep_k_uri = vlie_lsp::uri::from_path(&dep_k).0;

    let mut client = initialize(json!({
        "rootUri": root,
        "capabilities": {
            "textDocument": {"diagnostic": {}},
            "workspace": {
                "diagnostics": {"refreshSupport": true},
                "didChangeWatchedFiles": {"dynamicRegistration": true}
            }
        }
    }))
    .await;
    client.indexed().await;
    // Drain the initial refresh sent when indexing finishes.
    tokio::time::timeout(
        Duration::from_secs(10),
        client.server_request("workspace/diagnostic/refresh"),
    )
    .await
    .expect("initial indexing diagnostic refresh");

    for (id_before, id_after, use_uri, dep_uri, lang, use_text, dep_text) in [
        (
            10,
            11,
            &use_j_uri,
            &dep_j_uri,
            "java",
            use_j_text,
            "class DepJava {}\n",
        ),
        (
            12,
            13,
            &use_k_uri,
            &dep_k_uri,
            "kotlin",
            use_k_text,
            "open class DepKt\n",
        ),
    ] {
        open_doc(&mut client, use_uri, lang, use_text).await;
        let before = client
            .request(
                id_before,
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": use_uri}}),
            )
            .await;
        assert!(
            !before["result"]["items"].as_array().unwrap().is_empty(),
            "expected unresolved dependency diagnostic ({lang}): {before}"
        );
        let prev_id = before["result"]["resultId"].as_str().unwrap().to_owned();

        // First didOpen of the missing dependency mutates the database.
        open_doc(&mut client, dep_uri, lang, dep_text).await;
        tokio::time::timeout(
            Duration::from_secs(10),
            client.server_request("workspace/diagnostic/refresh"),
        )
        .await
        .unwrap_or_else(|_| panic!("first didOpen must request diagnostic refresh ({lang})"));

        let after = client
            .request(
                id_after,
                "textDocument/diagnostic",
                json!({
                    "textDocument": {"uri": use_uri},
                    "previousResultId": prev_id
                }),
            )
            .await;
        assert_eq!(after["result"]["kind"], json!("full"), "{after}");
        assert!(
            after["result"]["items"].as_array().unwrap().is_empty(),
            "dependent file should clear error after first didOpen ({lang}): {after}"
        );
    }

    assert!(
        !client
            .skipped
            .iter()
            .any(|m| m.get("method") == Some(&json!("textDocument/publishDiagnostics"))),
        "pull mode must never push diagnostics: {:?}",
        client.skipped
    );
}

/// REQ-8798, REQ-9930: multiple changes in one `didChange` apply sequentially
/// in the coordinates left by earlier changes, for both Java and Kotlin.
#[tokio::test]
async fn did_change_applies_multiple_edits_in_order() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, kt_dir) = write_java_kotlin_model(workspace.path());
    let j = java_dir.join("Edit.java");
    let k = kt_dir.join("Edit.kt");
    let j_init = "class Edit {\n    int a;\n}\n";
    let k_init = "class Edit {\n    val a = 1\n}\n";
    std::fs::write(&j, j_init).unwrap();
    std::fs::write(&k, k_init).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let j_uri = vlie_lsp::uri::from_path(&j).0;
    let k_uri = vlie_lsp::uri::from_path(&k).0;

    let mut client = initialize(json!({
        "rootUri": root,
        "capabilities": {
            "textDocument": {"documentSymbol": {"hierarchicalDocumentSymbolSupport": true}}
        }
    }))
    .await;
    client.indexed().await;
    for (id, uri, lang, init, first_line, second_line) in [
        (
            20,
            &j_uri,
            "java",
            j_init,
            "    int first;\n",
            "    int second;\n",
        ),
        (
            21,
            &k_uri,
            "kotlin",
            k_init,
            "    val first = 1\n",
            "    val second = 2\n",
        ),
    ] {
        open_doc(&mut client, uri, lang, init).await;
        // Change 1 inserts a new line at line 1, shifting the original line 1
        // down to line 2; change 2 inserts at line 3 (after the shifted line 2).
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [
                        {
                            "range": {
                                "start": {"line": 1, "character": 0},
                                "end": {"line": 1, "character": 0}
                            },
                            "text": first_line
                        },
                        {
                            "range": {
                                "start": {"line": 3, "character": 0},
                                "end": {"line": 3, "character": 0}
                            },
                            "text": second_line
                        }
                    ]
                }),
            )
            .await;
        let symbols = client
            .request(
                id,
                "textDocument/documentSymbol",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        // Both edits land inside `Edit`'s body: a second edit applied in the
        // coordinates before the first would fall after the closing brace.
        let edit = symbols["result"]
            .as_array()
            .and_then(|all| all.iter().find(|symbol| symbol["name"] == "Edit"))
            .unwrap_or_else(|| panic!("no Edit symbol ({lang}): {symbols}"));
        let members = edit["children"].to_string();
        assert!(
            members.contains("first") && members.contains("second"),
            "ordered multi-change edits missing from Edit's children ({lang}): {symbols}"
        );
    }
}

/// REQ-8799, REQ-9930: `didClose` keeps edits saved to disk instead of
/// reverting to stale pre-open text, and clears published diagnostics.
#[tokio::test]
async fn did_close_preserves_saved_edits_from_disk() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, kt_dir) = write_java_kotlin_model(workspace.path());
    let saved_j = java_dir.join("Saved.java");
    let saved_k = kt_dir.join("SavedKt.kt");
    std::fs::write(&saved_j, "class Saved { int oldField; }\n").unwrap();
    std::fs::write(&saved_k, "class SavedKt { val oldProp = 1 }\n").unwrap();

    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let mut client = initialize(json!({"rootUri": root})).await;
    client.indexed().await;

    for (id, path, lang, initial, saved, expected) in [
        (
            30,
            &saved_j,
            "java",
            "class Saved { int oldField; }\n",
            "class Saved { int savedField; }\n",
            "savedField",
        ),
        (
            31,
            &saved_k,
            "kotlin",
            "class SavedKt { val oldProp = 1 }\n",
            "class SavedKt { val savedProp = 2 }\n",
            "savedProp",
        ),
    ] {
        let uri = vlie_lsp::uri::from_path(path).0;
        open_doc(&mut client, &uri, lang, initial).await;
        publish_for(&mut client, &uri, "initial publish").await;
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [{"text": saved}]
                }),
            )
            .await;
        std::fs::write(path, saved).unwrap();
        client
            .notify(
                "textDocument/didSave",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        close_doc(&mut client, &uri).await;
        let cleared = publish_for(&mut client, &uri, "cleared diagnostics").await;
        assert_eq!(codes(&cleared), Vec::<String>::new(), "{cleared}");
        let syms = client
            .request(
                id,
                "textDocument/documentSymbol",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        assert!(syms["result"].to_string().contains(expected), "{syms}");
    }
}

/// REQ-8799, REQ-9930: `didClose` reverts unsaved edits to on-disk content
/// and clears published diagnostics for Java and Kotlin.
#[tokio::test]
async fn did_close_reverts_unsaved_edits_to_disk() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, kt_dir) = write_java_kotlin_model(workspace.path());
    let unsaved_j = java_dir.join("Unsaved.java");
    let unsaved_k = kt_dir.join("UnsavedKt.kt");
    std::fs::write(&unsaved_j, "class Unsaved { int diskField; }\n").unwrap();
    std::fs::write(&unsaved_k, "class UnsavedKt { val diskProp = 1 }\n").unwrap();

    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let mut client = initialize(json!({"rootUri": root})).await;
    client.indexed().await;

    for (id, path, lang, initial, unsaved, kept, dropped) in [
        (
            32,
            &unsaved_j,
            "java",
            "class Unsaved { int diskField; }\n",
            "class Unsaved { int unsavedField; }\n",
            "diskField",
            "unsavedField",
        ),
        (
            33,
            &unsaved_k,
            "kotlin",
            "class UnsavedKt { val diskProp = 1 }\n",
            "class UnsavedKt { val unsavedProp = 2 }\n",
            "diskProp",
            "unsavedProp",
        ),
    ] {
        let uri = vlie_lsp::uri::from_path(path).0;
        open_doc(&mut client, &uri, lang, initial).await;
        publish_for(&mut client, &uri, "initial publish").await;
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [{"text": unsaved}]
                }),
            )
            .await;
        close_doc(&mut client, &uri).await;
        let cleared = publish_for(&mut client, &uri, "cleared diagnostics").await;
        assert_eq!(codes(&cleared), Vec::<String>::new(), "{cleared}");
        let syms = client
            .request(
                id,
                "textDocument/documentSymbol",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        let text = syms["result"].to_string();
        assert!(text.contains(kept) && !text.contains(dropped), "{syms}");
    }
}

/// REQ-8799: `didClose` reloads disk changes written externally while open,
/// even when no `didSave` notification was sent.
#[tokio::test]
async fn did_close_reloads_externally_modified_disk_text() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, _) = write_java_kotlin_model(workspace.path());
    let external_j = java_dir.join("External.java");
    let before = "class External { int beforeExternal; }\n";
    let after = "class External { int afterExternal; }\n";
    std::fs::write(&external_j, before).unwrap();

    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let mut client = initialize(json!({"rootUri": root})).await;
    client.indexed().await;

    let external_uri = vlie_lsp::uri::from_path(&external_j).0;
    open_doc(&mut client, &external_uri, "java", before).await;
    publish_for(&mut client, &external_uri, "initial publish").await;
    std::fs::write(&external_j, after).unwrap();
    close_doc(&mut client, &external_uri).await;
    let cleared = publish_for(&mut client, &external_uri, "cleared diagnostics").await;
    assert_eq!(codes(&cleared), Vec::<String>::new(), "{cleared}");
    let syms = client
        .request(
            34,
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": external_uri}}),
        )
        .await;
    let text = syms["result"].to_string();
    assert!(
        text.contains("afterExternal") && !text.contains("beforeExternal"),
        "didClose should reload externally modified disk text: {syms}"
    );
}

/// REQ-8799, REQ-9930: closing a file deleted on disk removes it from Salsa
/// (requiring an explicit `null` result and no error) and clears diagnostics.
#[tokio::test]
async fn did_close_removes_deleted_files_from_salsa() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, kt_dir) = write_java_kotlin_model(workspace.path());
    let deleted_j = java_dir.join("Gone.java");
    let deleted_k = kt_dir.join("GoneKt.kt");
    std::fs::write(&deleted_j, "class Gone { int temp; }\n").unwrap();
    std::fs::write(&deleted_k, "class GoneKt { val temp = 1 }\n").unwrap();

    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let mut client = initialize(json!({"rootUri": root})).await;
    client.indexed().await;

    for (id, path, lang, initial) in [
        (35, &deleted_j, "java", "class Gone { int temp; }\n"),
        (36, &deleted_k, "kotlin", "class GoneKt { val temp = 1 }\n"),
    ] {
        let gone_uri = vlie_lsp::uri::from_path(path).0;
        open_doc(&mut client, &gone_uri, lang, initial).await;
        publish_for(&mut client, &gone_uri, "initial publish").await;
        std::fs::remove_file(path).unwrap();
        close_doc(&mut client, &gone_uri).await;
        let cleared = publish_for(&mut client, &gone_uri, "cleared diagnostics").await;
        assert_eq!(codes(&cleared), Vec::<String>::new(), "{cleared}");
        let syms = client
            .request(
                id,
                "textDocument/documentSymbol",
                json!({"textDocument": {"uri": gone_uri}}),
            )
            .await;
        assert!(syms.get("error").is_none(), "unexpected error: {syms}");
        assert_eq!(
            syms.get("result"),
            Some(&Value::Null),
            "deleted {lang} file should leave Salsa: {syms}"
        );
    }
}

/// REQ-9856, REQ-9930: a new file opened before the initial scan finishes and
/// saved to disk after discovery while still open is reconciled into
/// `Workspace::files` and reported by `workspace/diagnostic`.
#[tokio::test]
async fn open_document_saved_after_discovery_appears_in_workspace_diagnostics() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, kt_dir) = write_java_kotlin_model(workspace.path());
    std::fs::write(java_dir.join("Existing.java"), "class Existing {}\n").unwrap();
    let new_j = java_dir.join("Missed.java");
    let new_k = kt_dir.join("MissedKt.kt");
    let new_j_text = "class Missed { int broken = ; }\n";
    let new_k_text = "fun broken( {}\n";
    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let new_j_uri = vlie_lsp::uri::from_path(&new_j).0;
    let new_k_uri = vlie_lsp::uri::from_path(&new_k).0;

    let mut client = initialize(json!({
        "rootUri": root,
        "capabilities": {
            "textDocument": {"diagnostic": {}},
            "window": {"workDoneProgress": true},
            "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}
        }
    }))
    .await;
    // Hold indexing before discovery starts so didOpen runs while no
    // Workspace exists yet.
    client
        .withheld
        .push("window/workDoneProgress/create".to_owned());
    let create = tokio::time::timeout(
        Duration::from_secs(10),
        client.server_request("window/workDoneProgress/create"),
    )
    .await
    .expect("indexing progress create request");

    open_doc(&mut client, &new_j_uri, "java", new_j_text).await;
    open_doc(&mut client, &new_k_uri, "kotlin", new_k_text).await;
    client.request(10, "vlie/metrics", json!(null)).await;

    // Release indexing and wait until discovery finishes (reported before
    // reading files and scanning the classpath).
    client.answer(&create, Value::Null).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let progress = client.notification("$/progress").await;
            let message = progress["params"]["value"]["message"]
                .as_str()
                .unwrap_or_default();
            if message.starts_with("Indexing: ") {
                return;
            }
        }
    })
    .await
    .expect("discovery progress report");

    // Save both newly opened files after discovery while still open.
    std::fs::write(&new_j, new_j_text).unwrap();
    std::fs::write(&new_k, new_k_text).unwrap();
    for uri in [&new_j_uri, &new_k_uri] {
        client
            .notify(
                "textDocument/didSave",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
    }

    client.indexed().await;

    let report = client
        .request(11, "workspace/diagnostic", json!({"previousResultIds": []}))
        .await;
    let items = report["result"]["items"].as_array().unwrap();
    for (uri, lang) in [(&new_j_uri, "java"), (&new_k_uri, "kotlin")] {
        let entry = items
            .iter()
            .find(|item| item["uri"] == json!(uri))
            .unwrap_or_else(|| {
                panic!("opened file missing from workspace/diagnostic ({lang}): {report}")
            });
        assert!(
            !entry["items"].as_array().unwrap().is_empty(),
            "expected syntax diagnostic for {lang} file in workspace/diagnostic: {entry}"
        );
    }
}
