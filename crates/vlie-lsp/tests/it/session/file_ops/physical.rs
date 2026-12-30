// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Protocol regressions for physical move plans and compilation views.

use super::*;

/// REQ-9865, REQ-9866, REQ-9867: file operations use the compilation's
/// name rules and coalesce overlapping requests against the same snapshot.
#[tokio::test]
async fn file_ops_plan_overlaps_and_language_packages() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    seed_workspace(root, false);
    let sibling = "src/main/java/com/acmeExtra/Sibling.java";
    std::fs::create_dir_all(root.join(sibling).parent().unwrap()).unwrap();
    std::fs::write(
        root.join(sibling),
        "package com.acmeExtra; class Sibling {}",
    )
    .unwrap();
    let root_uri = vlie_lsp::uri::from_path(root).0;
    let uri = |relative: &str| vlie_lsp::uri::from_path(&root.join(relative)).0;
    let (mut client, handle) = start();
    let init = client
        .request(
            1,
            "initialize",
            json!({
                "rootUri": root_uri,
                "capabilities": {"workspace": {"workspaceEdit": {
                    "documentChanges": true, "resourceOperations": ["create"]
                }}}
            }),
        )
        .await;
    assert!(init.get("error").is_none(), "{init}");
    client.notify("initialized", json!({})).await;

    let created = client
        .request(
            2,
            "workspace/willCreateFiles",
            json!({"files": [
                {"uri": uri("src/main/java/class/Bad.java")},
                {"uri": uri("src/main/java/_/Bad.java")},
                {"uri": uri("src/main/java/record/record.java")},
                {"uri": uri("src/main/kotlin/when/with space/New.kt")},
                {"uri": uri("src/main/kotlin/a.b/Bad.kt")}
            ]}),
        )
        .await;
    let changes = created["result"]["documentChanges"].as_array().unwrap();
    assert_eq!(changes.len(), 4, "{created}");
    assert_eq!(changes[1]["edits"][0]["newText"], "package record;\n");
    assert_eq!(
        changes[3]["edits"][0]["newText"],
        "package `when`.`with space`\n"
    );

    let java = uri("src/main/java/com/acme/MoveMe.java");
    let kotlin = uri("src/main/kotlin/com/acme/KtMoveMe.kt");
    let new_java = uri("src/main/java/record/MoveMe.java");
    let new_kotlin = uri("src/main/kotlin/when/KtMoveMe.kt");
    let moved = client
        .request(
            3,
            "workspace/willRenameFiles",
            json!({"files": [
                {"oldUri": uri("src/main/java/com/acme"), "newUri": uri("src/main/java/record")},
                {"oldUri": java, "newUri": new_java},
                {"oldUri": uri("src/main/kotlin/com/acme"), "newUri": uri("src/main/kotlin/when")},
                {"oldUri": kotlin, "newUri": new_kotlin}
            ]}),
        )
        .await;
    let changes = moved["result"]["documentChanges"].as_array().unwrap();
    for (file, spelling) in [(&java, "record"), (&kotlin, "`when`")] {
        let matching: Vec<_> = changes
            .iter()
            .filter(|change| change["textDocument"]["uri"] == *file)
            .collect();
        assert_eq!(matching.len(), 1, "{moved}");
        assert!(
            matching[0]["edits"]
                .as_array()
                .unwrap()
                .iter()
                .any(|edit| edit["newText"] == spelling),
            "{moved}"
        );
    }
    assert!(
        !changes
            .iter()
            .any(|change| change["textDocument"]["uri"] == uri(sibling)),
        "{moved}"
    );
    let conflict = client
        .request(
            4,
            "workspace/willRenameFiles",
            json!({"files": [
                {"oldUri": java, "newUri": new_java},
                {"oldUri": java, "newUri": uri("src/main/java/other/MoveMe.java")}
            ]}),
        )
        .await;
    assert_eq!(conflict.get("result"), Some(&Value::Null), "{conflict}");
    let invalid = client
        .request(
            5,
            "workspace/willRenameFiles",
            json!({"files": [
                {"oldUri": java, "newUri": uri("src/main/java/class/MoveMe.java")}
            ]}),
        )
        .await;
    assert_eq!(invalid.get("result"), Some(&Value::Null), "{invalid}");
    let nested_conflict = client
        .request(
            6,
            "workspace/willRenameFiles",
            json!({"files": [
                {"oldUri": uri("src/main/java/com/acme"), "newUri": uri("src/main/java/record")},
                {"oldUri": java, "newUri": uri("src/main/java/other/MoveMe.java")}
            ]}),
        )
        .await;
    assert_eq!(
        nested_conflict.get("result"),
        Some(&Value::Null),
        "{nested_conflict}"
    );
    let collision = client
        .request(
            7,
            "workspace/willRenameFiles",
            json!({"files": [
                {"oldUri": java, "newUri": new_java},
                {"oldUri": uri("src/main/java/com/acme/RenameMe.java"), "newUri": new_java}
            ]}),
        )
        .await;
    assert_eq!(collision.get("result"), Some(&Value::Null), "{collision}");
    let shutdown = client.request(99, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none(), "{shutdown}");
    client.notify("exit", Value::Null).await;
    assert_eq!(handle.await.unwrap(), 0);
}

/// REQ-9865, REQ-9866, REQ-9867, REQ-8761: both Java 8 compilation
/// views accept the underscore package and share an editor document.
#[tokio::test]
async fn file_ops_java8_shared_compilations() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    seed_workspace(root, false);
    let secondary_path = "src/secondary/java/com/acme/OnlyTwo.java";
    std::fs::create_dir_all(root.join(secondary_path).parent().unwrap()).unwrap();
    std::fs::write(
        root.join(secondary_path),
        "package com.acme; class OnlyTwo { MoveMe value; }",
    )
    .unwrap();
    let model_path = root.join(".vlie/project.json");
    let mut model: Value = serde_json::from_slice(&std::fs::read(&model_path).unwrap()).unwrap();
    model["modules"][0]["compiler"]["java_release"] = json!(8);
    model["modules"][0]["source_roots"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "path": "src/secondary/java", "kind": "main", "language": "java"
        }));
    model["modules"][0]["compilations"] = json!([
        {"name": "one", "source_roots": ["src/main/java", "src/main/kotlin"], "scopes": ["compile"], "java_release": 8},
        {"name": "two", "source_roots": ["src/main/java", "src/main/kotlin", "src/secondary/java"], "scopes": ["compile"], "java_release": 8}
    ]);
    std::fs::write(model_path, model.to_string()).unwrap();
    let uri = |relative: &str| vlie_lsp::uri::from_path(&root.join(relative)).0;
    let (mut client, handle) = start();
    let init = client
        .request(
            1,
            "initialize",
            json!({
                "rootUri": vlie_lsp::uri::from_path(root).0,
                "capabilities": {"workspace": {"workspaceEdit": {
                    "documentChanges": true, "resourceOperations": ["create"]
                }}}
            }),
        )
        .await;
    assert!(init.get("error").is_none(), "{init}");
    client.notify("initialized", json!({})).await;
    let created = client
        .request(
            2,
            "workspace/willCreateFiles",
            json!({"files": [
                {"uri": uri("src/main/java/_/record.java")}
            ]}),
        )
        .await;
    assert_eq!(
        created["result"]["documentChanges"][1]["edits"][0]["newText"],
        "package _;\n\npublic class record {\n}\n",
        "{created}"
    );
    let relative = "src/main/java/com/acme/MoveMe.java";
    let old = uri(relative);
    let text = std::fs::read_to_string(root.join(relative)).unwrap();
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": old, "text": text, "languageId": "java", "version": 7
            }}),
        )
        .await;
    let moved = client
        .request(
            3,
            "workspace/willRenameFiles",
            json!({"files": [
                {"oldUri": old, "newUri": uri("src/main/java/_/MoveMe.java")}
            ]}),
        )
        .await;
    let changes = moved["result"]["documentChanges"].as_array().unwrap();
    let matching: Vec<_> = changes
        .iter()
        .filter(|change| change["textDocument"]["uri"] == old)
        .collect();
    assert_eq!(matching.len(), 1, "{moved}");
    assert_eq!(matching[0]["textDocument"]["version"], 7);
    assert!(
        matching[0]["edits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edit| edit["newText"] == "_"),
        "{moved}"
    );
    let consumers: Vec<_> = changes
        .iter()
        .filter(|change| change["textDocument"]["uri"] == uri(secondary_path))
        .collect();
    assert_eq!(consumers.len(), 1, "{moved}");
    assert!(
        consumers[0]["edits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edit| edit["newText"]
                .as_str()
                .is_some_and(|text| text.contains("import _.MoveMe;"))),
        "{moved}"
    );
    let shutdown = client.request(99, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none(), "{shutdown}");
    client.notify("exit", Value::Null).await;
    assert_eq!(handle.await.unwrap(), 0);
}
