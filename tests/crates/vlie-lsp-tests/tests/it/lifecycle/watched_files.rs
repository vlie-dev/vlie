// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Watched-file and multi-view recovery integration tests (`REQ-8800`, `REQ-9906`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::document_sync::{close_doc, open_doc, publish_for, write_java_kotlin_model};
use super::{TestClient, codes, initialize, initialize_with};

/// A module whose compilations `one` and `two` share the root `shared`, and
/// each compile a root of their own, `only_one` and `only_two`.
fn write_shared_model(root_path: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let shared_dir = root_path.join("shared");
    let only_one_dir = root_path.join("only_one");
    let only_two_dir = root_path.join("only_two");
    std::fs::create_dir_all(root_path.join(".vlie")).unwrap();
    std::fs::create_dir_all(&shared_dir).unwrap();
    std::fs::create_dir_all(&only_one_dir).unwrap();
    std::fs::create_dir_all(&only_two_dir).unwrap();

    let model = json!({
        "version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [
                {"path": "shared", "kind": "source", "language": "java"},
                {"path": "only_one", "kind": "source", "language": "java"},
                {"path": "only_two", "kind": "source", "language": "java"}
            ],
            "compilations": [
                {"name": "one", "source_roots": ["shared", "only_one"], "scopes": ["compile"]},
                {"name": "two", "source_roots": ["shared", "only_two"], "scopes": ["compile"]}
            ],
            "dependencies": []
        }]
    });
    std::fs::write(root_path.join(".vlie/project.json"), model.to_string()).unwrap();
    (shared_dir, only_one_dir, only_two_dir)
}

/// The publish for the shared file at `uri` that covers both compilations,
/// so reports the type only compilation `two` can't see. The first publish
/// can reflect a provisional placement: a new file joins the workspace in one
/// compilation at once, and in the other when the discovery that runs off
/// the main loop ends (REQ-9868, REQ-6049), which publishes again when the
/// report changes.
async fn published_in_both(client: &mut TestClient, uri: &str, context: &str) -> Value {
    let mut published = Value::Null;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            published = client.published_for(uri).await;
            let covers_both =
                published["params"]["diagnostics"]
                    .as_array()
                    .is_some_and(|diagnostics| {
                        diagnostics.iter().any(|diagnostic| {
                            diagnostic["message"]
                                .as_str()
                                .is_some_and(|message| message.ends_with("[only in two]"))
                        })
                    });
            if covers_both {
                break;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{context} for {uri}: {published}"));
    published
}

/// REQ-9906, REQ-8799, REQ-8800: deleting and closing a shared source file
/// removes every compilation view, and recreating it restores both the primary
/// and secondary views and their `Workspace::files` membership.
#[tokio::test]
async fn did_close_and_recreate_restores_all_compilation_views() {
    let workspace = tempfile::tempdir().unwrap();
    let root_path = workspace.path();
    let (shared_dir, only_one_dir, only_two_dir) = write_shared_model(root_path);

    let shared = shared_dir.join("Shared.java");
    let shared_text = "class Shared extends OnlyOne {}\n";
    let only_one = only_one_dir.join("OnlyOne.java");
    let use_two = only_two_dir.join("UseTwo.java");
    let use_two_text = "class UseTwo extends Shared {}\n";
    std::fs::write(&shared, shared_text).unwrap();
    std::fs::write(&only_one, "class OnlyOne {}\n").unwrap();
    std::fs::write(&use_two, use_two_text).unwrap();

    let root = vlie_lsp::uri::from_path(root_path).0;
    let shared_uri = vlie_lsp::uri::from_path(&shared).0;
    let use_two_uri = vlie_lsp::uri::from_path(&use_two).0;

    let mut client = initialize(json!({
        "rootUri": root,
        "capabilities": {
            "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}
        }
    }))
    .await;
    client.indexed().await;

    open_doc(&mut client, &shared_uri, "java", shared_text).await;
    let initial_shared = publish_for(&mut client, &shared_uri, "initial shared publish").await;
    assert!(
        initial_shared.to_string().contains("[only in two]"),
        "expected compilation-scoped diagnostic for secondary view: {initial_shared}"
    );

    open_doc(&mut client, &use_two_uri, "java", use_two_text).await;
    let initial_two = publish_for(&mut client, &use_two_uri, "initial UseTwo publish").await;
    assert_eq!(codes(&initial_two), Vec::<String>::new(), "{initial_two}");

    // Delete the shared file and close it: both compilation views must leave Salsa.
    std::fs::remove_file(&shared).unwrap();
    close_doc(&mut client, &shared_uri).await;
    let cleared = publish_for(&mut client, &shared_uri, "cleared shared diagnostics").await;
    assert_eq!(codes(&cleared), Vec::<String>::new(), "{cleared}");

    let syms = client
        .request(
            40,
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": shared_uri}}),
        )
        .await;
    assert!(syms.get("error").is_none(), "unexpected error: {syms}");
    assert_eq!(syms.get("result"), Some(&Value::Null), "{syms}");

    let two_broken = publish_for(&mut client, &use_two_uri, "UseTwo sees Shared deleted").await;
    assert!(
        !codes(&two_broken).is_empty(),
        "secondary compilation should see Shared removed: {two_broken}"
    );

    // Recreate on disk and notify watched-file Created: both views must return.
    std::fs::write(&shared, shared_text).unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": shared_uri, "type": 1}]}),
        )
        .await;
    let two_restored = publish_for(&mut client, &use_two_uri, "UseTwo sees Shared restored").await;
    assert_eq!(
        codes(&two_restored),
        Vec::<String>::new(),
        "secondary compilation view must return to Workspace::files: {two_restored}"
    );

    open_doc(&mut client, &shared_uri, "java", shared_text).await;
    published_in_both(
        &mut client,
        &shared_uri,
        "both compilation views must be restored on recreate",
    )
    .await;
}

/// REQ-8800, REQ-9930: `workspace/didChangeWatchedFiles` applies create,
/// change, delete, and same-bytes recreate events (via both `Created` and
/// `Modified`) for Java and Kotlin with the native fallback watcher disabled.
#[tokio::test]
async fn watched_files_create_modify_delete_and_recreate() {
    let workspace = tempfile::tempdir().unwrap();
    let (java_dir, kt_dir) = write_java_kotlin_model(workspace.path());
    let use_j = java_dir.join("UseJava.java");
    let dep_j = java_dir.join("DepJava.java");
    let use_k = kt_dir.join("UseKt.kt");
    let dep_k = kt_dir.join("DepKt.kt");
    let use_j_text = "class UseJava extends DepJava {}\n";
    let use_k_text = "class UseKt : DepKt()\n";
    let dep_j_text = "class DepJava {}\n";
    let dep_k_text = "open class DepKt\n";
    std::fs::write(&use_j, use_j_text).unwrap();
    std::fs::write(&use_k, use_k_text).unwrap();

    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let use_j_uri = vlie_lsp::uri::from_path(&use_j).0;
    let use_k_uri = vlie_lsp::uri::from_path(&use_k).0;
    let dep_j_uri = vlie_lsp::uri::from_path(&dep_j).0;
    let dep_k_uri = vlie_lsp::uri::from_path(&dep_k).0;

    // Advertise dynamic watched-file registration so the server's native
    // fallback watcher is disabled and only LSP notifications drive updates.
    let mut client = initialize(json!({
        "rootUri": root,
        "capabilities": {
            "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}
        }
    }))
    .await;
    client.indexed().await;
    for (uri, lang, text) in [
        (&use_j_uri, "java", use_j_text),
        (&use_k_uri, "kotlin", use_k_text),
    ] {
        open_doc(&mut client, uri, lang, text).await;
        let first = publish_for(&mut client, uri, "initial publish").await;
        assert!(
            !codes(&first).is_empty(),
            "expected unresolved dep ({lang}): {first}"
        );
    }

    // Create -> Modify -> Restore -> Delete -> Recreate (Created) -> Delete -> Recreate (Modified).
    for (kind, j_body, k_body, expect_clean) in [
        (1, Some(dep_j_text), Some(dep_k_text), true),
        (
            2,
            Some("class OtherJava {}\n"),
            Some("open class OtherKt\n"),
            false,
        ),
        (2, Some(dep_j_text), Some(dep_k_text), true),
        (3, None, None, false),
        (1, Some(dep_j_text), Some(dep_k_text), true),
        (3, None, None, false),
        (2, Some(dep_j_text), Some(dep_k_text), true),
    ] {
        match j_body {
            Some(body) => std::fs::write(&dep_j, body).unwrap(),
            None => std::fs::remove_file(&dep_j).unwrap(),
        }
        match k_body {
            Some(body) => std::fs::write(&dep_k, body).unwrap(),
            None => std::fs::remove_file(&dep_k).unwrap(),
        }
        client
            .notify(
                "workspace/didChangeWatchedFiles",
                json!({
                    "changes": [
                        {"uri": dep_j_uri, "type": kind},
                        {"uri": dep_k_uri, "type": kind}
                    ]
                }),
            )
            .await;
        for uri in [&use_j_uri, &use_k_uri] {
            let msg = publish_for(&mut client, uri, "watched-file update republished").await;
            assert_eq!(
                codes(&msg).is_empty(),
                expect_clean,
                "kind={kind}, expect_clean={expect_clean}, msg={msg}"
            );
        }
    }
}

/// REQ-8800, REQ-8799, SPC-0140: deleting a file, reopening it via `didOpen`,
/// hitting a non-absent disk reload failure on `didClose`, and then receiving
/// a watched deletion removes the file from VFS and Salsa rather than leaving
/// a zombie entry behind, in Java and Kotlin.
///
/// A directory in the file's place fails the reload on every platform and for
/// every user, where file permissions don't stop a privileged one.
#[tokio::test]
async fn delete_reopen_failed_reload_then_watched_delete_removes_file() {
    for (language, extension, use_text, dep_text, unsaved) in [
        (
            "java",
            "java",
            "class Use extends Dep {}\n",
            "class Dep {}\n",
            "class Dep { int unsaved; }\n",
        ),
        (
            "kotlin",
            "kt",
            "class Use : Dep()\n",
            "open class Dep\n",
            "open class Dep { val unsaved = 1 }\n",
        ),
    ] {
        let workspace = tempfile::tempdir().unwrap();
        let (java_dir, kotlin_dir) = write_java_kotlin_model(workspace.path());
        let dir = if language == "java" {
            java_dir
        } else {
            kotlin_dir
        };
        let user = dir.join(format!("Use.{extension}"));
        let dep = dir.join(format!("Dep.{extension}"));
        std::fs::write(&user, use_text).unwrap();
        std::fs::write(&dep, dep_text).unwrap();

        let root = vlie_lsp::uri::from_path(workspace.path()).0;
        let use_uri = vlie_lsp::uri::from_path(&user).0;
        let dep_uri = vlie_lsp::uri::from_path(&dep).0;

        let mut client = initialize(json!({
            "rootUri": root,
            "capabilities": {
                "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}
            }
        }))
        .await;
        client.indexed().await;

        open_doc(&mut client, &use_uri, language, use_text).await;
        let initial = publish_for(&mut client, &use_uri, "initial clean publish").await;
        assert_eq!(codes(&initial), Vec::<String>::new(), "{initial}");

        // 1. Watched delete marks Dep deleted in VFS and removes it from
        // Salsa. The membership discovery it starts ends before the reopen:
        // one that found the file gone while an editor holds it makes the
        // close start another, which retires a path that holds no file.
        std::fs::remove_file(&dep).unwrap();
        client
            .notify(
                "workspace/didChangeWatchedFiles",
                json!({"changes": [{"uri": dep_uri, "type": 3}]}),
            )
            .await;
        let broken = publish_for(&mut client, &use_uri, "Use sees Dep deleted").await;
        assert!(!codes(&broken).is_empty(), "{broken}");
        tokio::time::timeout(
            Duration::from_secs(10),
            client.traced("membership finished"),
        )
        .await
        .expect("the discovery after the deletion ends");

        // 2. Reopen Dep through an overlay, reviving it in Salsa.
        open_doc(&mut client, &dep_uri, language, unsaved).await;
        let revived = publish_for(&mut client, &use_uri, "Use sees Dep revived").await;
        assert_eq!(codes(&revived), Vec::<String>::new(), "{revived}");
        publish_for(&mut client, &dep_uri, "Dep initial publish").await;

        // 3. Close Dep while its path can't be read: the reload fails without
        // deleting Dep from Salsa or marking it deleted in VFS. Only the
        // overlay had the member, so the text kept is the editor's.
        std::fs::create_dir(&dep).unwrap();
        let unreadable = std::fs::read(&dep).unwrap_err().kind();
        assert!(
            !matches!(
                unreadable,
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ),
            "the path must not read as absent: {unreadable:?}"
        );
        close_doc(&mut client, &dep_uri).await;
        publish_for(&mut client, &dep_uri, "Dep cleared diagnostics").await;
        let kept = client
            .request(
                50,
                "textDocument/documentSymbol",
                json!({"textDocument": {"uri": dep_uri}}),
            )
            .await;
        assert!(
            kept["result"].to_string().contains("unsaved"),
            "a failed reload must keep the editor's text in Salsa: {kept}"
        );

        // 4. Free the path and deliver a watched deletion: Dep must leave
        // VFS and Salsa, and Use must report Dep missing again.
        std::fs::remove_dir(&dep).unwrap();
        client
            .notify(
                "workspace/didChangeWatchedFiles",
                json!({"changes": [{"uri": dep_uri, "type": 3}]}),
            )
            .await;
        let gone = publish_for(
            &mut client,
            &use_uri,
            "Use sees Dep deleted after failed reload",
        )
        .await;
        assert!(!codes(&gone).is_empty(), "{gone}");

        let syms = client
            .request(
                51,
                "textDocument/documentSymbol",
                json!({"textDocument": {"uri": dep_uri}}),
            )
            .await;
        assert!(syms.get("error").is_none(), "unexpected error: {syms}");
        assert_eq!(
            syms.get("result"),
            Some(&Value::Null),
            "watched deletion after failed reload must remove Dep from Salsa: {syms}"
        );
    }
}

/// REQ-9906, REQ-8800: a source file first created after indexing in a root
/// two compilations share, reported as created or as an untracked change,
/// belongs to both, so its diagnostics carry the compilation that can't see
/// a type only the other compiles.
#[tokio::test]
async fn a_file_created_after_indexing_in_a_shared_root_joins_every_compilation() {
    let workspace = tempfile::tempdir().unwrap();
    let root_path = workspace.path();
    let (shared_dir, only_one_dir, _) = write_shared_model(root_path);
    std::fs::write(only_one_dir.join("OnlyOne.java"), "class OnlyOne {}\n").unwrap();

    let root = vlie_lsp::uri::from_path(root_path).0;
    let mut client = initialize(json!({
        "rootUri": root,
        "capabilities": {
            "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}
        }
    }))
    .await;
    client.indexed().await;

    for (name, kind) in [("Fresh", 1), ("Later", 2)] {
        let path = shared_dir.join(format!("{name}.java"));
        let text = format!("class {name} extends OnlyOne {{}}\n");
        std::fs::write(&path, &text).unwrap();
        let uri = vlie_lsp::uri::from_path(&path).0;
        client
            .notify(
                "workspace/didChangeWatchedFiles",
                json!({"changes": [{"uri": uri, "type": kind}]}),
            )
            .await;
        open_doc(&mut client, &uri, "java", &text).await;
        let context = format!("{name} (change type {kind}) must be analyzed in both compilations");
        published_in_both(&mut client, &uri, &context).await;
        close_doc(&mut client, &uri).await;
    }
}

/// REQ-8633: files edited, created and deleted on disk while the startup
/// scan is in flight, after it read the workspace, reach the workspace once
/// the scan lands. The server's own watcher runs before the scan walks, the
/// scanner never runs here, and the held scan makes the order certain: a
/// watcher that started after the scan would never see these changes.
#[tokio::test]
async fn changes_made_while_the_startup_scan_runs_apply_after_it_lands() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
    let model = json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "dependencies": []
    }]});
    std::fs::write(
        workspace.path().join(".vlie/project.json"),
        model.to_string(),
    )
    .unwrap();
    let user = workspace.path().join("A.java");
    let dep = workspace.path().join("Dep.java");
    let gone = workspace.path().join("Gone.java");
    let fresh = workspace.path().join("Fresh.java");
    let user_text = "class A {\n  Gone g;\n  Fresh h;\n  void f() { Dep.ok(); }\n}\n";
    std::fs::write(&user, user_text).unwrap();
    std::fs::write(&dep, "class Dep { static void ok() {} }\n").unwrap();
    std::fs::write(&gone, "class Gone {}\n").unwrap();

    let scanner = vlie_test_mocks::lsp_indexing::HeldSourceScanner::new();
    let mut client = initialize_with(
        json!({"rootUri": vlie_lsp::uri::from_path(workspace.path()).0}),
        {
            let scanner = std::sync::Arc::clone(&scanner);
            move |state| {
                state.set_source_scanner(scanner);
                state.set_scan_trigger(vlie_vfs::ScanTrigger::new());
                state.set_disk_debouncer(vlie_vfs::Debouncer::new(
                    std::time::Duration::from_millis(20),
                    50,
                    std::time::Duration::from_millis(100),
                    std::time::Duration::from_millis(200),
                ));
            }
        },
    )
    .await;
    let waiting = std::sync::Arc::clone(&scanner);
    tokio::task::spawn_blocking(move || waiting.wait_until_held())
        .await
        .unwrap();

    // The scan read the three files as they were; now the disk changes.
    std::fs::write(&fresh, "class Fresh {}\n").unwrap();
    std::fs::write(&dep, "class Dep {}\n").unwrap();
    std::fs::remove_file(&gone).unwrap();
    // The debouncer reports within 200 ms.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    scanner.release();
    client.indexed().await;

    let uri = vlie_lsp::uri::from_path(&user).0;
    open_doc(&mut client, &uri, "java", user_text).await;
    let shown = publish_for(&mut client, &uri, "diagnostics after the scan").await;
    let mut lines: Vec<u64> = shown["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["range"]["start"]["line"].as_u64())
        .collect();
    lines.sort_unstable();
    lines.dedup();
    // `Gone` and `Dep.ok` no longer resolve; `Fresh` does.
    assert_eq!(lines, [1, 3], "{shown}");
}
