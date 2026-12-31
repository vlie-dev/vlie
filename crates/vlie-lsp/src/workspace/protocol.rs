// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Register workspace folders, settings, file-operation and watch messages.

use std::ops::ControlFlow;
use std::path::PathBuf;

use gen_lsp_types::{
    DeleteFilesParams, DidChangeConfigurationNotification, DidChangeWatchedFilesNotification,
    DidChangeWorkspaceFoldersNotification, DidCreateFilesNotification, DidDeleteFilesNotification,
    DidRenameFilesNotification, FileChangeType, RenameFilesParams, Uri, WillCreateFilesRequest,
    WillDeleteFilesRequest, WillRenameFilesRequest,
};
use serde_json::Value;
use vlie_vfs::{ChangeKind, Vfs};

use crate::router::Router;
use crate::server::ServerState;
use crate::uri;

use super::file_ops::{
    SeedFinished, file_moves, moved_files_edit, seed_created_files, tell_refused_move, will_create,
};
use super::settings::{ConfigurationRegistered, SettingsArrived, apply_settings};
use super::{EditorSettings, file_operations_changed, files_changed, request_configuration};

fn path_of(uri: &Uri) -> Option<PathBuf> {
    uri::to_path(uri)
}

/// Register the workspace handlers.
pub fn register(router: &mut Router<ServerState>) {
    router
        .notification::<DidChangeWorkspaceFoldersNotification>(|state, params| {
            let removed: Vec<PathBuf> = params
                .event
                .removed
                .iter()
                .filter_map(|f| path_of(&f.uri))
                .collect();
            let mut local = state
                .connection_roots
                .clone()
                .unwrap_or_else(|| state.roots.clone());
            if !removed.is_empty() || !params.event.added.is_empty() {
                state.folder_generation += 1;
            }
            local.retain(|root| !removed.contains(root));
            for root in &removed {
                crate::sync::remove_folder(state, root);
            }
            let kept = local.len();
            for folder in &params.event.added {
                if let Some(path) = path_of(&folder.uri)
                    && !local.contains(&path)
                {
                    local.push(path);
                }
            }
            state.connection_roots = Some(local.clone());
            state.roots = local;
            if let Err(refused) = state.publish_roots() {
                // The folders it had stay, without the ones asked for.
                state.roots.truncate(kept);
                state.connection_roots = Some(state.roots.clone());
                crate::window::show_warning(&state.client, refused.to_string());
                if let Err(refused) = state.publish_roots() {
                    tracing::warn!("{refused}");
                }
            } else {
                let added = state.roots[kept..].to_vec();
                state.syncs.queue_first_syncs(added);
            }
            // An empty folder notification also requests a reload
            // (including newly available source attachments).
            if !state.register_connection() {
                state.reload();
            }
            request_configuration(state);
            ControlFlow::Continue(())
        })
        .notification::<DidChangeConfigurationNotification>(|state, params| {
            if state.client.filter().negotiated().configuration {
                request_configuration(state);
            } else {
                let section = params.settings.get("vlie").cloned().unwrap_or(Value::Null);
                apply_settings(state, EditorSettings::from_sections(&[section]));
            }
            ControlFlow::Continue(())
        })
        .event::<ConfigurationRegistered>(|state, _| {
            state.configuration_registration_pending = false;
            if state.client.filter().negotiated().configuration {
                request_configuration(state);
            }
            ControlFlow::Continue(())
        })
        .event::<SettingsArrived>(|state, SettingsArrived { request, sections }| {
            // An answer to an earlier request may describe other folders,
            // and the latest one is still to come.
            if request != state.configuration_requests {
                return ControlFlow::Continue(());
            }
            if let Some(sections) = sections {
                apply_settings(state, EditorSettings::from_sections(&sections));
            }
            // Whether a first sync starts at once depends on `vlie.sync`.
            crate::sync::offer_first_syncs(state);
            ControlFlow::Continue(())
        })
        .event::<SeedFinished>(|state, SeedFinished(paths)| {
            state.file_ops.finish_did_create(&paths);
            ControlFlow::Continue(())
        })
        .notification::<DidCreateFilesNotification>(|state, params| {
            let uris: Vec<Uri> = params.files.into_iter().map(|file| file.uri).collect();
            file_operations_changed(
                state,
                uris.iter()
                    .filter_map(|uri| path_of(uri).map(|path| (path, ChangeKind::Created))),
            );
            seed_created_files(state, &uris);
            ControlFlow::Continue(())
        })
        .notification::<DidDeleteFilesNotification>(|state, params: DeleteFilesParams| {
            let paths: Vec<_> = params
                .files
                .iter()
                .filter_map(|file| path_of(&file.uri))
                .collect();
            for path in &paths {
                state.file_ops.clear_deleted(&Vfs::canonical_path(path));
            }
            file_operations_changed(
                state,
                paths.into_iter().map(|path| (path, ChangeKind::Deleted)),
            );
            ControlFlow::Continue(())
        })
        .notification::<DidRenameFilesNotification>(|state, params: RenameFilesParams| {
            let changes: Vec<_> = params
                .files
                .iter()
                .filter_map(|file| {
                    Some([
                        (path_of(&file.old_uri)?, ChangeKind::Deleted),
                        (path_of(&file.new_uri)?, ChangeKind::Created),
                    ])
                })
                .flatten()
                .collect();
            for (path, kind) in &changes {
                if *kind == ChangeKind::Deleted {
                    state.file_ops.clear_deleted(&Vfs::canonical_path(path));
                }
            }
            file_operations_changed(state, changes);
            ControlFlow::Continue(())
        })
        .notification::<DidChangeWatchedFilesNotification>(|state, params| {
            let changes = params.changes.into_iter().filter_map(|change| {
                let kind = match change.kind {
                    FileChangeType::Created => ChangeKind::Created,
                    FileChangeType::Deleted => ChangeKind::Deleted,
                    FileChangeType::Changed => ChangeKind::Modified,
                    _ => return None,
                };
                path_of(&change.uri).map(|path| (path, kind))
            });
            files_changed(state, changes);
            ControlFlow::Continue(())
        })
        .request::<WillCreateFilesRequest, _>(|state, params| {
            std::future::ready(Ok(will_create(state, params)))
        })
        // A renamed or moved file renames its type or changes its package
        // (REQ-9865, REQ-9866); an edit that can't be made whole is none,
        // and the move goes ahead, so the user is told why. The client
        // applies the edit once, as the file moves, so a change during the
        // run runs it again, and a failure answers an error instead of an
        // empty edit. Each run reads the moved files and the edit context
        // from the workspace as it stands then, so a run after a reload names
        // the files by their new ids, once the workspace is indexed again.
        .request::<WillRenameFilesRequest, _>(|state, params| {
            let client = state.client.clone();
            let answer = crate::executor::on_snapshot_to_completion::<
                WillRenameFilesRequest,
                _,
                _,
                _,
            >(state, move |state: &ServerState| {
                let moves = file_moves(state, &params).unwrap_or_default();
                let cx = crate::edits::EditContext::of(state);
                let configs = state.format_configs.clone();
                move |db: &vlie_salsa::VlieDatabase| moved_files_edit(db, &moves, &cx, &configs)
            });
            async move {
                // Only the last run's refusal is told, once.
                Ok(answer.await?.unwrap_or_else(|reason| {
                    tell_refused_move(&client, &reason);
                    None
                }))
            }
        })
        // Deleting a file needs no edit of other files (REQ-9869).
        .request::<WillDeleteFilesRequest, _>(|_, _| std::future::ready(Ok(None)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::Path;

    #[tokio::test]
    async fn review_sync_unknown_watch_kind_does_not_change_the_document() {
        use async_lsp::LspService;
        let dir = tempfile::tempdir().unwrap();
        let java = dir.path().join("A.java");
        let kotlin = dir.path().join("B.kt");
        for (path, text) in [(&java, "class A {}"), (&kotlin, "class B")] {
            std::fs::write(path, text).unwrap();
        }
        let mut state = ServerState::for_test();
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            dir.path(),
        );
        let filter = state.client().filter().clone();
        let mut router = Router::new(state, filter);
        register(&mut router);
        for path in [&java, &kotlin] {
            std::fs::write(path, "class Changed {}").unwrap();
        }
        let change = |kind| {
            serde_json::from_value(json!({
                "method": "workspace/didChangeWatchedFiles",
                "params": {"changes": [
                    {"uri": uri::from_path(&java), "type": kind},
                    {"uri": uri::from_path(&kotlin), "type": kind}
                ]}
            }))
            .unwrap()
        };
        let _ = router.notify(change(99));
        let state = router.state();
        for (path, expected) in [(&java, "class A {}"), (&kotlin, "class B")] {
            let file = state.workspace.vfs.lookup(path).unwrap();
            assert_eq!(
                state
                    .workspace
                    .db
                    .lookup_file(file)
                    .unwrap()
                    .content(&state.workspace.db)
                    .as_ref(),
                expected
            );
        }
        let _ = router.notify(change(2));
        let state = router.state();
        for path in [&java, &kotlin] {
            let file = state.workspace.vfs.lookup(path).unwrap();
            assert_eq!(
                state
                    .workspace
                    .db
                    .lookup_file(file)
                    .unwrap()
                    .content(&state.workspace.db)
                    .as_ref(),
                "class Changed {}"
            );
        }
    }

    /// File operations use the same validated, batched pipeline as
    /// watcher notifications, even before a watcher reports the paths.
    #[tokio::test]
    async fn file_operations_share_disk_validation() {
        use async_lsp::LspService;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let a = root.join("A.java");
        let b = root.join("B.java");
        let c = root.join("C.java");
        let kt = root.join("K.kt");
        std::fs::write(&a, "class A {}").unwrap();
        std::fs::write(&b, "class B {}").unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![root.to_path_buf()];
        state.workspace.vfs = Vfs::new().with_max_file_size(32);
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root,
        );
        let filter = state.client().filter().clone();
        let mut router = Router::new(state, filter);
        register(&mut router);
        let uri = |path: &Path| uri::from_path(path);
        std::fs::rename(&b, &c).unwrap();
        std::fs::rename(&a, &b).unwrap();
        let before = router.state().workspace.internal_changes;
        let renamed = serde_json::from_value(json!({
            "method": "workspace/didRenameFiles",
            "params": {"files": [
                {"oldUri": uri(&b), "newUri": uri(&c)},
                {"oldUri": uri(&a), "newUri": uri(&b)}
            ]}
        }))
        .unwrap();
        let _ = router.notify(renamed);
        let state = router.state();
        assert_eq!(state.workspace.internal_changes, before + 1);
        for (path, text) in [(&b, "class A {}"), (&c, "class B {}")] {
            let file = state.workspace.vfs.lookup(path).unwrap();
            let input = state.workspace.db.lookup_file(file).unwrap();
            assert_eq!(input.content(&state.workspace.db).as_ref(), text);
        }
        // Both languages obey the reader's size limit, including paths
        // named directly by the editor rather than by a watch.
        std::fs::write(&a, " ".repeat(64)).unwrap();
        std::fs::write(&kt, " ".repeat(64)).unwrap();
        let created = serde_json::from_value(json!({
            "method": "workspace/didCreateFiles",
            "params": {"files": [{"uri": uri(&a)}, {"uri": uri(&kt)}]}
        }))
        .unwrap();
        let _ = router.notify(created);
        let vfs = &router.state().workspace.vfs;
        assert!(vfs.lookup(&a).is_none_or(|file| vfs.is_deleted(file)));
        assert!(vfs.lookup(&kt).is_none());
    }
}

#[cfg(test)]
mod protocol_tests {
    //! Workspace and synchronization contracts on the actual LSP wire.

    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request, Uri};
    use serde_json::{Value, json};

    use crate::guard::tests::Wire;
    use crate::uri;

    // A read-only writer fence, exposing state reached through actual messages.
    enum Inspect {}
    impl Request for Inspect {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/syncInspect");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    fn serve() -> Wire {
        Wire::serve(|router| {
            router.request::<Inspect, _>(|state, params| {
                let document = params.as_str().map(Uri::from).and_then(|uri| uri::to_path(&uri));
                let open = document.as_ref().and_then(|path| state.open.get(path));
                let file = document.as_ref().and_then(|path| state.workspace.vfs.lookup(path));
                let source = file.and_then(|id| state.workspace.db.lookup_file(id));
                std::future::ready(Ok(json!({
                    "open": open.is_some(), "version": open.map(|doc| doc.version),
                    "interned": file.is_some(),
                    "text": source.map(|file| file.content(&state.workspace.db).to_string()),
                    "language": source.map(|file| format!("{:?}", file.language(&state.workspace.db))),
                    "roots": state.roots.iter().map(|root| uri::from_path(root)).collect::<Vec<_>>(),
                    "telemetry": state.settings.telemetry,
                    "formatOnSave": state.settings.format_on_save,
                })))
            });
        })
    }

    async fn request(wire: &mut Wire, id: i64, method: &str, params: Value) -> Value {
        wire.send_request(id, method, params).await;
        wire.response(id).await
    }

    async fn initialize(wire: &mut Wire, params: Value) -> Value {
        let reply = request(wire, 0, "initialize", params).await;
        assert!(reply.get("error").is_none(), "{reply}");
        wire.notify("initialized", json!({})).await;
        reply["result"]["capabilities"].clone()
    }

    async fn indexed(wire: &mut Wire) {
        wire.until(|message| {
            message["method"] == "$/logTrace"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("indexed "))
        })
        .await;
    }

    async fn inspect(wire: &mut Wire, uri: Option<&Uri>) -> Value {
        request(wire, -7, "test/syncInspect", json!(uri)).await["result"].clone()
    }

    #[tokio::test]
    async fn review_protocol_document_sync_versions_range_length_save_and_notebook_refusal() {
        let root = tempfile::tempdir().unwrap();
        let java = root.path().join("A.java");
        let kotlin = root.path().join("B.kt");
        std::fs::write(&java, "class DiskJava {}").unwrap();
        std::fs::write(&kotlin, "class DiskKotlin").unwrap();
        let mut wire = serve();
        let capabilities = initialize(&mut wire, json!({
            "processId":null,"rootUri":uri::from_path(root.path()),"trace":"messages",
            "capabilities":{"textDocument":{"synchronization":{"dynamicRegistration":true,
                "willSave":true,"willSaveWaitUntil":true,"didSave":true},"diagnostic":{}},
                "notebookDocument":{"synchronization":{"dynamicRegistration":true,"executionSummarySupport":true}}}
        })).await;
        assert_eq!(
            capabilities["textDocumentSync"],
            json!({
                "openClose":true,"change":2,"willSave":true,"willSaveWaitUntil":true,"save":true
            })
        );
        assert!(capabilities.get("notebookDocumentSync").is_none());
        indexed(&mut wire).await;
        wire.wait_for_usage_collection().await;
        for (id, path, language, expected_language, disk) in [
            (1, &java, "java", "Java", "class DiskJava {}"),
            (2, &kotlin, "kotlin", "Kotlin", "class DiskKotlin"),
        ] {
            let uri = uri::from_path(path);
            assert_eq!(inspect(&mut wire, Some(&uri)).await["text"], disk);
            wire.notify(
                "textDocument/didOpen",
                json!({"textDocument":{
                    "uri":uri,"languageId":language,"version":5,"text":"class A {}"
                }}),
            )
            .await;
            let opened = inspect(&mut wire, Some(&uri)).await;
            assert_eq!(opened["text"], "class A {}");
            assert_eq!(opened["version"], 5);
            assert_eq!(opened["language"], expected_language);
            // Deprecated rangeLength is not authoritative. The negotiated
            // range says to replace A only, even when it conflicts with length.
            wire.notify("textDocument/didChange", json!({"textDocument":{"uri":uri,"version":6},
                "contentChanges":[{"range":{"start":{"line":0,"character":6},"end":{"line":0,"character":7}},
                "rangeLength":999,"text":"B"}]})).await;
            let changed = inspect(&mut wire, Some(&uri)).await;
            assert_eq!(changed["version"], 6);
            assert_eq!(changed["text"], "class B {}");
            wire.notify(
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":7},
                "contentChanges":[{"text":"class C {}"}]}),
            )
            .await;
            // All save reasons are valid and independent of the stored text.
            for reason in [1, 2, 3] {
                wire.notify(
                    "textDocument/willSave",
                    json!({"textDocument":{"uri":uri},"reason":reason}),
                )
                .await;
            }
            let before_save = request(
                &mut wire,
                id,
                "textDocument/willSaveWaitUntil",
                json!({
                    "textDocument":{"uri":uri},"reason":3
                }),
            )
            .await;
            assert!(before_save.get("result").is_some());
            assert!(before_save["result"].is_null());
            wire.notify(
                "textDocument/didSave",
                json!({"textDocument":{"uri":uri},"text":"class Ignored {}"}),
            )
            .await;
            let saved = inspect(&mut wire, Some(&uri)).await;
            assert_eq!(saved["version"], 7);
            assert_eq!(saved["text"], "class C {}");
            wire.notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}))
                .await;
            let closed = inspect(&mut wire, Some(&uri)).await;
            assert_eq!(closed["open"], false);
            assert_eq!(closed["text"], disk);
        }

        // Notebook support is optional and intentionally unoffered (#746).
        // Even a well-formed unsolicited cell lifecycle adds no source overlay.
        let notebook = uri::from_path(&root.path().join("N.ipynb"));
        let cell = uri::from_path(&root.path().join("Cell.kt"));
        wire.notify("notebookDocument/didOpen", json!({"notebookDocument":{
            "uri":notebook,"notebookType":"jupyter-notebook","version":1,"metadata":{"title":"N"},
            "cells":[{"kind":2,"document":cell,"metadata":{"a":1},"executionSummary":{"executionOrder":1,"success":true}}]
        },"cellTextDocuments":[{"uri":cell,"languageId":"kotlin","version":1,"text":"class Cell"}]})).await;
        assert_eq!(inspect(&mut wire, Some(&cell)).await["interned"], false);
        wire.notify("notebookDocument/didChange", json!({"notebookDocument":{"uri":notebook,"version":2},
            "change":{"metadata":{"title":"Modified"},"cells":{"textContent":[{"document":{"uri":cell,"version":2},
                "changes":[{"text":"class Modified"}]}],"data":[{"kind":2,"document":cell,"metadata":{"updated":true}}]}}})).await;
        wire.notify(
            "notebookDocument/didSave",
            json!({"notebookDocument":{"uri":notebook}}),
        )
        .await;
        wire.notify(
            "notebookDocument/didClose",
            json!({"notebookDocument":{"uri":notebook},"cellTextDocuments":[{"uri":cell}]}),
        )
        .await;
        assert_eq!(inspect(&mut wire, Some(&cell)).await["interned"], false);
        assert!(
            wire.seen()
                .iter()
                .all(|message| message["method"] != "client/registerCapability")
        );
    }

    #[tokio::test]
    async fn review_protocol_workspace_configuration_scope_folder_order_and_null() {
        let root_a = tempfile::tempdir().unwrap();
        let root_b = tempfile::tempdir().unwrap();
        let root_c = tempfile::tempdir().unwrap();
        let a = uri::from_path(root_a.path());
        let b = uri::from_path(root_b.path());
        let c = uri::from_path(root_c.path());
        let mut wire = serve();
        let capabilities = initialize(&mut wire, json!({
            "processId":null,"trace":"messages","workspaceFolders":[{"uri":a,"name":"alpha"},{"uri":b,"name":"beta"}],
            "capabilities":{"workspace":{"configuration":true,"workspaceFolders":true}}
        })).await;
        assert_eq!(
            capabilities["workspace"]["workspaceFolders"],
            json!({"supported":true,"changeNotifications":true})
        );
        let first = wire
            .until(|m| m["method"] == "workspace/configuration")
            .await;
        assert_eq!(
            first["params"]["items"],
            json!([{"scopeUri":a,"section":"vlie"},{"scopeUri":b,"section":"vlie"}])
        );
        wire.send(json!({"jsonrpc":"2.0","id":first["id"],"result":[null,{"telemetry":true,"formatOnSave":true}]})).await;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let state = inspect(&mut wire, None).await;
                if state["telemetry"] == true && state["formatOnSave"] == true {
                    assert_eq!(state["roots"], json!([a, b]));
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("scope B applies where A returned null");
        wire.notify("workspace/didChangeWorkspaceFolders", json!({"event":{
            "removed":[{"uri":a,"name":"unrelated display name"}],"added":[{"uri":c,"name":"gamma"}]
        }})).await;
        let second = wire
            .until(|m| m["method"] == "workspace/configuration")
            .await;
        assert_eq!(
            second["params"]["items"],
            json!([{"scopeUri":b,"section":"vlie"},{"scopeUri":c,"section":"vlie"}])
        );
        wire.send(json!({"jsonrpc":"2.0","id":second["id"],"result":[{"telemetry":false},{"telemetry":true,"formatOnSave":false}]})).await;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let state = inspect(&mut wire, None).await;
                if state["telemetry"] == false && state["formatOnSave"] == false {
                    assert_eq!(state["roots"], json!([b, c]));
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("first setting wins in current folder order");
        assert!(
            wire.seen()
                .iter()
                .all(|m| m["method"] != "workspace/workspaceFolders")
        );

        let mut legacy = serve();
        initialize(&mut legacy, json!({"processId":null,"capabilities":{}})).await;
        legacy
            .notify(
                "workspace/didChangeConfiguration",
                json!({"settings":{"vlie":{"telemetry":true,"formatOnSave":true}}}),
            )
            .await;
        let state = inspect(&mut legacy, None).await;
        assert_eq!(state["telemetry"], true);
        assert_eq!(state["formatOnSave"], true);
        assert!(
            legacy
                .seen()
                .iter()
                .all(|m| m["method"] != "workspace/configuration")
        );
    }

    #[tokio::test]
    async fn review_protocol_watch_registration_relative_and_global_patterns() {
        let root = tempfile::tempdir().unwrap();
        let root_uri = uri::from_path(root.path());
        for relative in [false, true] {
            let mut wire = serve();
            initialize(&mut wire,json!({
                "processId":null,"rootUri":root_uri,"trace":"messages",
                "capabilities":{"workspace":{"didChangeWatchedFiles":{"dynamicRegistration":true,"relativePatternSupport":relative}}}
            })).await;
            let request = wire
                .until(|m| {
                    m["method"] == "client/registerCapability"
                        && m["params"]["registrations"]
                            .as_array()
                            .is_some_and(|items| {
                                items
                                    .iter()
                                    .any(|r| r["method"] == "workspace/didChangeWatchedFiles")
                            })
                })
                .await;
            let registration = request["params"]["registrations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["method"] == "workspace/didChangeWatchedFiles")
                .unwrap();
            assert_eq!(registration["id"], "vlie:watched-files");
            let watchers = registration["registerOptions"]["watchers"]
                .as_array()
                .unwrap();
            for pattern in [
                "**/*.{java,kt,kts}",
                "**/.vlie.toml",
                "**/.vlie/project.json",
            ] {
                let expected = if relative {
                    json!({"baseUri":root_uri,"pattern":pattern})
                } else {
                    json!(pattern)
                };
                let watcher = watchers
                    .iter()
                    .find(|w| w["globPattern"] == expected)
                    .unwrap_or_else(|| panic!("missing {expected}: {watchers:?}"));
                assert!(watcher.get("kind").is_none(), "default all change kinds");
            }
            wire.send(json!({"jsonrpc":"2.0","id":request["id"],"result":null}))
                .await;
        }
    }

    #[tokio::test]
    async fn review_protocol_file_operation_filters_and_unsupported_will_create() {
        for (apply_edit, document_changes, resource_create, fallback) in [
            (true, true, true, false),
            (false, false, true, false),
            (false, true, false, false),
            (false, true, true, true),
        ] {
            let root = tempfile::tempdir().unwrap();
            // A modeled source root gives willCreate its package and source level.
            let src = root.path().join("src");
            std::fs::create_dir(&src).unwrap();
            std::fs::create_dir(root.path().join(".vlie")).unwrap();
            std::fs::write(root.path().join(".vlie/project.json"), json!({"version":2,
                "model_features":vlie_project::MODEL_FEATURES,"build_files":{},"modules":[{
                    "id":":app","path":".","source_roots":[{"path":"src","kind":"source","language":"java"}],"dependencies":[]
                }]}).to_string()).unwrap();
            let path = src.join("New.java");
            let uri = uri::from_path(&path);
            let mut wire = serve();
            let capabilities = initialize(&mut wire,json!({"processId":null,"rootUri":uri::from_path(root.path()),"trace":"messages",
                "capabilities":{"workspace":{"fileOperations":{"didCreate":true,"didRename":true,"didDelete":true,
                    "willCreate":true,"willRename":true,"willDelete":true},"applyEdit":apply_edit,
                    "workspaceEdit":{"documentChanges":document_changes,"resourceOperations":if resource_create {vec!["create"]} else {vec![]}}}}
            })).await;
            let operations = &capabilities["workspace"]["fileOperations"];
            let filters = json!([{"pattern":{"glob":"**/*.{java,kt,kts}","matches":"file"}},{"pattern":{"glob":"**/*","matches":"folder"}}]);
            for operation in [
                "didCreate",
                "didRename",
                "didDelete",
                "willRename",
                "willDelete",
            ] {
                assert_eq!(operations[operation], json!({"filters":filters}));
            }
            assert_eq!(operations.get("willCreate").is_some(), fallback);
            if fallback {
                assert_eq!(
                    operations["willCreate"],
                    json!({"filters":[{"pattern":{"glob":"**/*.{java,kt,kts}","matches":"file"}}]})
                );
            }
            indexed(&mut wire).await;
            let deletion = request(
                &mut wire,
                1,
                "workspace/willDeleteFiles",
                json!({"files":[{"uri":uri}]}),
            )
            .await;
            assert_eq!(deletion.get("result"), Some(&Value::Null));
            let creation = request(
                &mut wire,
                2,
                "workspace/willCreateFiles",
                json!({"files":[{"uri":uri}]}),
            )
            .await;
            if fallback {
                let expected_range =
                    json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}});
                let edit = &creation["result"];
                assert!(edit.get("changes").is_none());
                assert!(edit.get("changeAnnotations").is_none());
                let changes = edit["documentChanges"]
                    .as_array()
                    .expect("fallback workspace edit");
                assert_eq!(changes.len(), 2);
                assert_eq!(
                    changes[0],
                    json!({"kind":"create","uri":uri,"options":{"ignoreIfExists":true}})
                );
                assert_eq!(
                    changes[1]["textDocument"],
                    json!({"uri":uri,"version":null})
                );
                assert_eq!(changes[1]["edits"][0]["range"], expected_range);
                assert!(
                    changes[1]["edits"][0]["newText"]
                        .as_str()
                        .unwrap()
                        .contains("class New")
                );
                assert_eq!(
                    request(
                        &mut wire,
                        3,
                        "workspace/willCreateFiles",
                        json!({"files":[{"uri":uri}]})
                    )
                    .await["result"],
                    Value::Null
                );
            } else {
                assert_eq!(creation.get("result"), Some(&Value::Null));
            }
            if apply_edit {
                std::fs::write(&path, "").unwrap();
                wire.notify("workspace/didCreateFiles", json!({"files":[{"uri":uri}]}))
                    .await;
                let apply = wire.until(|m| m["method"] == "workspace/applyEdit").await;
                assert_eq!(apply["params"]["label"], "Initialize new file");
                assert!(apply["params"].get("metadata").is_none());
                let edit = &apply["params"]["edit"];
                assert!(edit.get("changes").is_none());
                assert!(edit.get("changeAnnotations").is_none());
                let changes = edit["documentChanges"].as_array().unwrap();
                assert_eq!(changes.len(), 1);
                assert_eq!(
                    changes[0]["textDocument"],
                    json!({"uri":uri,"version":null})
                );
                assert_eq!(
                    changes[0]["edits"][0]["range"],
                    json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}})
                );
                assert!(
                    changes[0]["edits"][0]["newText"]
                        .as_str()
                        .unwrap()
                        .contains("class New")
                );
                wire.send(json!({"jsonrpc":"2.0","id":apply["id"],"result":{
                    "applied":false,"failureReason":"refused","failedChange":0
                }}))
                .await;
                let next_path = src.join("Next.java");
                std::fs::write(&next_path, "").unwrap();
                let next_uri = uri::from_path(&next_path);
                wire.notify(
                    "workspace/didCreateFiles",
                    json!({"files":[{"uri":next_uri}]}),
                )
                .await;
                let next = wire.until(|m| m["method"] == "workspace/applyEdit").await;
                assert_eq!(
                    next["params"]["edit"]["documentChanges"][0]["textDocument"]["uri"],
                    json!(next_uri)
                );
                wire.send(json!({"jsonrpc":"2.0","id":next["id"],"result":{"applied":true}}))
                    .await;
            }
        }
    }
}
