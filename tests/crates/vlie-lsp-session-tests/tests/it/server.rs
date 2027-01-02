// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
use std::sync::Arc;

use crate::support::state::take_due;
use async_lsp::LspService as _;
use gen_lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, InitializeResult,
    TextDocumentContentChangeEvent, TextDocumentIdentifier, TextDocumentItem,
};
use tower::Service as _;
use vlie_lsp_delivery::refresh::Feature;
use vlie_lsp_protocol::{router::Router, uri};
use vlie_lsp_session::refresh::document_changed;
use vlie_lsp_session::server::{ServerState, edit_context, register_core};
use vlie_vfs::Vfs;

use crate::support::state::closed_state;

fn open(state: &mut ServerState, path: &Path, text: &str) {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(path),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: text.to_owned(),
        },
    });
}

fn core_router(state: ServerState) -> Router<ServerState> {
    let filter = state.client.filter().clone();
    let mut router = Router::new(state, filter);
    register_core(&mut router);
    router
}

async fn initialize(
    router: &mut Router<ServerState>,
    params: serde_json::Value,
) -> InitializeResult {
    let request = serde_json::from_value(
        serde_json::json!({"id": 1, "method": "initialize", "params": params}),
    )
    .unwrap();
    serde_json::from_value(router.call(request).await.unwrap()).unwrap()
}

/// REQ-3681: each advertised option is applied by the initialization handler.
#[tokio::test]
async fn initialization_options_match_the_handler() {
    use serde_json::json;
    use vlie_sync_dispatch::TrustPolicy;

    let root = tempfile::tempdir().unwrap();
    for (input, jobs, telemetry, trust) in [
        (json!({}), None, false, TrustPolicy::UserList),
        (
            json!({"jobs": 3, "telemetry": true, "trusted": true}),
            Some(3),
            true,
            TrustPolicy::ClientTrusted,
        ),
        (
            json!({"jobs": 1, "telemetry": false, "trusted": false}),
            Some(1),
            false,
            TrustPolicy::ClientUntrusted,
        ),
        (
            json!({"jobs": "invalid", "telemetry": 1, "trusted": "true", "unknown": true}),
            None,
            false,
            TrustPolicy::UserList,
        ),
        (
            json!({"jobs": -1, "telemetry": true, "trusted": false}),
            None,
            true,
            TrustPolicy::ClientUntrusted,
        ),
        (json!({"jobs": 0}), Some(0), false, TrustPolicy::UserList),
        (json!(null), None, false, TrustPolicy::UserList),
    ] {
        let params = json!({
            "processId": null, "rootUri": null, "capabilities": {},
            "initializationOptions": input,
        });
        let mut state = closed_state();
        state.set_trust_config_dir(Some(root.path().join("config")));
        let mut router = core_router(state);
        let result = initialize(&mut router, params).await;
        let state = router.state();
        let experimental = result.capabilities.experimental.unwrap();
        assert_eq!(
            experimental["vlie"]["protocol"],
            json!(vlie_lsp_protocol::protocol::EDITOR_PROTOCOL)
        );
        assert_eq!(
            experimental["vlie"]["initializationOptions"],
            json!(["jobs", "telemetry", "trusted"])
        );
        assert_eq!(state.requested_jobs, jobs);
        if let Some(jobs) = jobs {
            let expected = if jobs == 0 {
                vlie_analysis::Jobs::auto()
            } else {
                vlie_analysis::Jobs::pool(jobs)
            };
            // The pool is fixed; this is the session's diagnostic job limit.
            assert_eq!(vlie_lsp_session::delivery::analysis_jobs(state), expected);
        }
        assert_eq!(state.window.telemetry_enabled(), telemetry);
        assert_eq!(state.client_trust, trust);
        assert_eq!(
            state.is_folder_trusted(root.path()),
            trust == TrustPolicy::ClientTrusted
        );
    }
}

/// REQ-9817: a reload gives the files new ids, so it counts as an
/// internal change, and it forgets the declaration hashes kept under
/// the old ids.
#[tokio::test]
async fn a_reload_is_an_internal_change_that_forgets_old_file_ids() {
    let mut state = closed_state();
    state.client.filter().set_client(serde_json::json!({
        "workspace": {"semanticTokens": {"refreshSupport": true}}
    }));
    let path = Path::new("/w/A.java");
    open(&mut state, path, "class A {}\n");
    // Whether an edit that leaves the declarations alone refreshes what
    // reads them, as it does when no hash of them is kept.
    let refreshes = |state: &mut ServerState, text: &str| {
        let _ = take_due(state);
        let file = state.open_document(path).unwrap().file;
        vlie_salsa::apply_vfs_changes(
            &mut state.workspace.db,
            &[vlie_salsa::VfsChange::modify(
                file,
                text.into(),
                salsa::Durability::LOW,
            )],
        );
        document_changed(state, file);
        take_due(state).contains(&Feature::SemanticTokens)
    };
    assert!(!refreshes(&mut state, "class A { }\n"));
    let before = state.workspace.internal_changes;
    state.reload();
    assert!(state.workspace.internal_changes > before);
    assert!(refreshes(&mut state, "class A {  }\n"));
}

/// REQ-8796: a full-text change to the text the document already has,
/// or one ranged change replacing a slice with the text it holds,
/// writes nothing, so 17 live snapshots record no breach and aren't
/// waited on, and no reparse base is recorded.
#[tokio::test]
async fn the_same_text_again_records_no_breach() {
    let mut state = closed_state();
    let path = Path::new("/w/A.java");
    open(&mut state, path, "class A {}\n");
    let held: Vec<_> = (0..=vlie_lsp_scheduling::snapshots::MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    let whole = TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
        gen_lsp_types::TextDocumentContentChangeWholeDocument {
            text: "class A {}\n".to_owned(),
        },
    );
    let slice = gen_lsp_types::Range::new(
        gen_lsp_types::Position::new(0, 6),
        gen_lsp_types::Position::new(0, 7),
    );
    let ranged = TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
        gen_lsp_types::TextDocumentContentChangePartial::new(slice, None, "A".to_owned()),
    );
    for (version, change) in [(2, whole), (3, ranged)] {
        state.did_change(DidChangeTextDocumentParams {
            text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                text_document_identifier: TextDocumentIdentifier {
                    uri: uri::from_path(path),
                },
                version,
            },
            content_changes: vec![change],
        });
    }
    // A write would have waited on the held snapshots for good, so the
    // changes returning shows they wrote nothing.
    let source = state
        .source_file(state.open_document(path).unwrap().file)
        .unwrap();
    assert!(
        source.reparse_base(&state.workspace.db).is_none(),
        "the same slice recorded a reparse base"
    );
    assert_eq!(source.content(&state.workspace.db).as_ref(), "class A {}\n");
    let next = state.workspace.snapshots.breach(std::time::Instant::now());
    assert_eq!(next.breaches_in_window, 1, "the same text breached");
    drop(held);
}

/// REQ-1007: cold indexing and background usage collection leave unopened
/// Java and Kotlin bodies unparsed, including when writing the cold store.
#[tokio::test(flavor = "multi_thread")]
async fn background_usage_collection_runs_no_full_parses() {
    use tokio::sync::oneshot;
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
    use vlie_salsa::Db;

    use crate::support::state::{full_parses, log_queries};
    use crate::support::wire::Wire;
    struct Check(oneshot::Sender<Option<usize>>);

    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("A.java"),
        "class A { int f() { return 1; } }",
    )
    .unwrap();
    std::fs::write(root.path().join("K.kt"), "class K { fun f() = 1 }").unwrap();
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp_protocol::transport::Session::new(|client| {
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        let logs = log_queries(&mut state);
        let mut router = Router::new(state, filter);
        register_core(&mut router);
        router.event::<Check>(move |state, Check(answer)| {
            let result = state.workspace.db.completion_stats().map(|_| {
                assert_eq!(
                    state
                        .workspace
                        .db
                        .workspace()
                        .unwrap()
                        .files(&state.workspace.db)
                        .len(),
                    2
                );
                full_parses(&logs)
            });
            let _ = answer.send(result);
            ControlFlow::Continue(())
        });
        router
    });
    let task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    let mut wire = Wire::over(client_io);
    wire.send_request(
        1,
        "initialize",
        serde_json::json!({
            "rootUri": uri::from_path(root.path()).0,
            "capabilities": {},
        }),
    )
    .await;
    let initialized = wire.response(1).await;
    assert!(initialized.get("result").is_some(), "{initialized}");
    wire.notify("initialized", serde_json::json!({})).await;
    let parsed = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let (answer, received) = oneshot::channel();
            client.emit(Check(answer)).unwrap();
            if let Some(parsed) = received.await.unwrap() {
                break parsed;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("background collection finished");
    assert_eq!(parsed, 0, "background collection parsed unopened files");
    drop(wire);
    task.abort();
}

/// REQ-9959: a process that serves other sessions goes on after this one's
/// end, so the queries it left running are cancelled.
#[test]
fn the_end_of_a_session_cancels_its_queries() {
    let state = closed_state();
    let query = state.snapshot();
    drop(state);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    // AssertUnwindSafe: the snapshot is dropped by the unwind.
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        while std::time::Instant::now() < deadline {
            salsa::Database::unwind_if_revision_cancelled(&query);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }));
    let cancelled = ended.expect_err("the query ran on");
    assert!(cancelled.is::<salsa::Cancelled>());
}

/// `UriMapper::uri_in` maps database logical paths back under the client's
/// workspace folder spelling, preferring the deepest match and this
/// connection's own spelling on ties, and `to_workspace_edit` maps not-yet-
/// existing `CreateFile` targets and their initial text edits through the same
/// mapper.
#[test]
fn uri_mapper_maps_database_logical_paths_under_client_roots() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    let inner = real.join("inner");
    let src = inner.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let outer_file = real.join("Outer.java");
    let inner_file = src.join("App.java");
    std::fs::write(&outer_file, "class Outer {}\n").unwrap();
    std::fs::write(&inner_file, "class App {}\n").unwrap();

    #[cfg(unix)]
    let (client_outer, client_inner) = {
        let outer_link = dir.path().join("outer-alias");
        let inner_link = dir.path().join("inner-alias");
        std::os::unix::fs::symlink(&real, &outer_link).unwrap();
        std::os::unix::fs::symlink(&inner, &inner_link).unwrap();
        (outer_link, inner_link)
    };
    #[cfg(windows)]
    let (client_outer, client_inner) = {
        let lower_ordinary = |p: &Path| {
            let canonical = p.canonicalize().unwrap();
            let text = canonical.to_string_lossy();
            let stripped = text.strip_prefix(r"\\?\").unwrap_or(&text);
            let mut chars = stripped.chars();
            let drive = chars.next().unwrap().to_ascii_lowercase();
            PathBuf::from(format!("{drive}{}", chars.as_str()))
        };
        (lower_ordinary(&real), lower_ordinary(&inner))
    };

    let mut state = closed_state();
    // Connection roots list an outer folder and a deeper aliased folder, while
    // shared workspace roots list the canonical/other spelling first on ties.
    state.connection_roots = Some(vec![client_outer.clone(), client_inner.clone()]);
    state.roots = vec![real, inner.clone()];
    state.client.filter().set_client(serde_json::json!({
        "workspace": {
            "workspaceEdit": {
                "documentChanges": true,
                "resourceOperations": ["create", "rename", "delete"]
            }
        }
    }));

    let outer_id = state
        .workspace
        .vfs
        .intern_file(&outer_file, vlie_vfs::FileLanguage::Java);
    let inner_id = state
        .workspace
        .vfs
        .intern_file(&inner_file, vlie_vfs::FileLanguage::Java);
    vlie_salsa::apply_vfs_changes(
        &mut state.workspace.db,
        &[
            vlie_salsa::VfsChange::create(
                outer_id,
                Arc::from("class Outer {}\n"),
                vlie_core::Language::Java,
                vlie_core::logical_path(state.workspace.vfs.file_path(outer_id)),
                salsa::Durability::MEDIUM,
            ),
            vlie_salsa::VfsChange::create(
                inner_id,
                Arc::from("class App {}\n"),
                vlie_core::Language::Java,
                vlie_core::logical_path(state.workspace.vfs.file_path(inner_id)),
                salsa::Durability::MEDIUM,
            ),
        ],
    );

    let mapper = state.uri_mapper();
    // Outer file chooses `connection_roots` spelling over `state.roots` on tie.
    let mut locations =
        vlie_lsp_protocol::convert::Converter::new(&state.workspace.db, &mapper, state.encoding);
    assert_eq!(
        locations.file(outer_id).unwrap().0,
        uri::from_path(&client_outer.join("Outer.java"))
    );
    // Inner file chooses the deepest matching root (`client_inner`), not `client_outer`.
    assert_eq!(
        locations.file(inner_id).unwrap().0,
        uri::from_path(&client_inner.join("src").join("App.java"))
    );

    // A not-yet-existing `CreateFile` target and its paired initial text edit
    // both map through `UriMapper::path_uri` under the deepest client root.
    let absent_canonical = Vfs::canonical_path(&inner).join("src").join("Created.java");
    let absent_logical = vlie_core::logical_path(&absent_canonical);
    let mut tx = vlie_ide_edit::transaction::RefactoringTransaction::new("create");
    tx.creates
        .push((absent_logical.to_string(), "class Created {}\n".to_owned()));
    let cx = edit_context(&state);
    let edit = vlie_lsp_session::edits::to_workspace_edit(&state.workspace.db, &tx, &cx).unwrap();
    let expected_uri = uri::from_path(&client_inner.join("src").join("Created.java"));
    let changes = edit.document_changes.expect("documentChanges");
    assert_eq!(changes.len(), 2);
    match &changes[0] {
        gen_lsp_types::DocumentChange::CreateFile(create) => {
            assert_eq!(create.uri, expected_uri);
        }
        other => panic!("expected CreateFile, got {other:?}"),
    }
    match &changes[1] {
        gen_lsp_types::DocumentChange::TextDocumentEdit(text_edit) => {
            assert_eq!(
                text_edit.text_document.text_document_identifier.uri,
                expected_uri
            );
        }
        other => panic!("expected TextDocumentEdit, got {other:?}"),
    }
}

#[tokio::test]
async fn explicit_workspace_folder_selection_takes_precedence_over_legacy_roots() {
    use serde_json::json;

    let root = tempfile::tempdir().unwrap();
    let uri = uri::from_path(root.path());
    for folders in [json!([]), serde_json::Value::Null] {
        let params = json!({
            "processId": null, "capabilities": {},
            "rootUri": uri, "workspaceFolders": folders
        });
        let mut router = core_router(closed_state());
        initialize(&mut router, params).await;
        assert!(router.state().roots.is_empty());
    }
    let params = json!({
        "processId": null, "capabilities": {}, "rootPath": root.path()
    });
    let mut router = core_router(closed_state());
    initialize(&mut router, params).await;
    assert_eq!(router.state().roots, vec![root.path().to_path_buf()]);
}

/// Reloading and tearing down an LSP `ServerState` releases workspace store
/// leases, persisted `ReaderLease` handles on `SourceFile`s, and the session's
/// library cache lease so idle environments retire cleanly.
#[tokio::test]
async fn reload_and_teardown_retire_workspace_persisted_reader_and_library_leases() {
    use vlie_salsa::Db as _;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("workspace");
    let ws_store_dir = tmp.path().join("ws-store");
    let lib_cache_dir = tmp.path().join("lib-cache");
    std::fs::create_dir_all(root.join("src")).unwrap();
    let source_path = root.join("src/A.java");
    std::fs::write(&source_path, "class A {}\n").unwrap();

    let mut state = closed_state();
    let ws_store = vlie_item_tree::persist::CheckoutStore::from_lease(
        vlie_store::Store::open_lease(&ws_store_dir, vlie_store::LeaseKind::Worktree).unwrap(),
        &root,
    );
    let ws_weak = Arc::downgrade(ws_store.shared());
    open(&mut state, &source_path, "class A {}\n");
    let file_id = state.workspace.vfs.lookup(&source_path).unwrap();
    let source = state.workspace.db.lookup_file(file_id).unwrap();
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let _ = vlie_item_tree::persist::persist(&state.workspace.db, &ws_store, &[source], &indexes);
    let presence =
        vlie_item_tree::persist::probe(&state.workspace.db, &ws_store, &[source], &indexes);
    vlie_item_tree::persist::attach(&mut state.workspace.db, &ws_store, &[source], &presence);
    state
        .workspace
        .usages
        .add_store(&root, ws_store, vec![file_id]);

    let lib_lease = vlie_library_index::open_stub_cache_at(&lib_cache_dir).unwrap();
    let lib_weak = Arc::downgrade(lib_lease.store());
    state
        .workspace
        .db
        .set_library_cache_lease(Some(Arc::new(lib_lease)));

    assert!(ws_weak.upgrade().is_some());
    assert!(lib_weak.upgrade().is_some());
    assert!(vlie_store::Store::live_reader(&ws_store_dir).is_some());
    assert!(vlie_store::Store::live_reader(&lib_cache_dir).is_some());

    // Reloading replaces the database and clears workspace usages, retiring
    // both persisted ReaderLeases, the CheckoutStore lease, and the library lease.
    state.reload();
    assert!(
        lib_weak.upgrade().is_none(),
        "reload must retire the previous library cache lease"
    );
    assert!(
        ws_weak.upgrade().is_none(),
        "reload must retire the previous workspace store and persisted reader leases"
    );
    assert!(vlie_store::Store::live_reader(&lib_cache_dir).is_none());
    assert!(vlie_store::Store::live_reader(&ws_store_dir).is_none());

    // Re-attach a fresh library lease and verify teardown/drop retires it.
    let lib_lease2 = vlie_library_index::open_stub_cache_at(&lib_cache_dir).unwrap();
    let lib_weak2 = Arc::downgrade(lib_lease2.store());
    state
        .workspace
        .db
        .set_library_cache_lease(Some(Arc::new(lib_lease2)));
    assert!(lib_weak2.upgrade().is_some());
    let mut router = core_router(state);
    drop(
        router.call(
            serde_json::from_value(
                serde_json::json!({"id": 2, "method": "shutdown", "params": null}),
            )
            .unwrap(),
        ),
    );
    drop(router);
    assert!(
        lib_weak2.upgrade().is_none(),
        "dropping ServerState must retire the library cache store"
    );
    assert!(vlie_store::Store::live_reader(&lib_cache_dir).is_none());
}

/// `FolderTrustProbe::is_trusted` evaluates `ClientTrusted`, `ClientUntrusted`,
/// and `UserList` against an isolated `trust_config_dir` without touching the
/// user's global configuration directory.
#[test]
fn folder_trust_probe_evaluates_client_policies_and_isolated_user_list() {
    use vlie_sync_dispatch::{TrustPolicy, revoke_workspace_in, trust_workspace_in};

    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let config_dir = tmp.path().join("trust-cfg");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();

    let mut state = closed_state();
    state.set_trust_config_dir(Some(config_dir.clone()));
    assert_eq!(state.trust_config_dir(), Some(config_dir.clone()));

    state.client_trust = TrustPolicy::UserList;
    let user_probe = state.folder_trust_probe();
    assert!(!user_probe.is_trusted(&folder));
    assert!(!state.is_folder_trusted(&folder));

    trust_workspace_in(&folder, Some(&config_dir)).unwrap();
    assert!(user_probe.is_trusted(&folder));
    assert!(state.is_folder_trusted(&folder));

    // Explicit `ClientUntrusted` overrides a trusted entry in `trust.toml`.
    state.client_trust = TrustPolicy::ClientUntrusted;
    assert!(!state.folder_trust_probe().is_trusted(&folder));

    // Explicit `ClientTrusted` authorizes a folder even after revoking from `trust.toml`.
    revoke_workspace_in(&folder, Some(&config_dir)).unwrap();
    assert!(!user_probe.is_trusted(&folder));
    state.client_trust = TrustPolicy::ClientTrusted;
    assert!(state.folder_trust_probe().is_trusted(&folder));
}

/// `synced_from_disk` records canonical paths in `synced_while_indexing` only
/// while `scanning_sources` is active, and `uri_mapper` advertises
/// `vlie-lib:` content capabilities when negotiated.
#[tokio::test]
async fn synced_from_disk_and_uri_mapper_honor_scanning_and_library_content_mode() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("Synced.java");
    std::fs::write(&file_path, "class Synced {}\n").unwrap();

    let mut state = closed_state();
    assert!(!state.workspace.scanning_sources);
    state.synced_from_disk(&file_path);
    assert!(state.workspace.synced_while_indexing.is_empty());

    state.workspace.scanning_sources = true;
    state.synced_from_disk(&file_path);
    assert!(
        state
            .workspace
            .synced_while_indexing
            .contains(&Vfs::canonical_path(&file_path))
    );

    open(&mut state, &file_path, "class Synced { int v; }\n");
    let open_id = state.open_document(&file_path).unwrap().file;
    let mapper = state.uri_mapper();
    assert_eq!(
        mapper.uri(open_id, Path::new("/unmapped/Other.java")),
        uri::from_path(&file_path)
    );
}

/// `register_core` handles `initialize`, `initialized`, `willSave`, `didSave`,
/// `$/cancelRequest`, `$/progress`, `shutdown`, and `exit` cleanly.
#[tokio::test]
async fn register_core_handles_lifecycle_saves_cancel_and_progress_notifications() {
    use serde_json::json;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("SaveMe.java");
    std::fs::write(&path, "class SaveMe {}\n").unwrap();
    let doc_uri = uri::from_path(&path);

    let mut router = core_router(closed_state());
    let init_res = initialize(
        &mut router,
        json!({
            "processId": null,
            "rootUri": uri::from_path(root.path()),
            "capabilities": {
                "workspace": {"textDocumentContent": {"schemes": ["vlie-lib"]}}
            }
        }),
    )
    .await;
    assert!(
        init_res
            .capabilities
            .workspace
            .and_then(|w| w.text_document_content)
            .is_some()
    );
    assert!(!router.state().workspace.started);

    let notify = |router: &mut Router<ServerState>, method: &str, params: serde_json::Value| {
        let msg = serde_json::from_value(json!({"method": method, "params": params})).unwrap();
        router.notify(msg)
    };

    assert!(matches!(
        notify(&mut router, "initialized", json!({})),
        ControlFlow::Continue(())
    ));
    assert!(router.state().workspace.started);

    assert!(matches!(
        notify(
            &mut router,
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": doc_uri, "languageId": "java", "version": 1, "text": "class SaveMe {}"
                }
            })
        ),
        ControlFlow::Continue(())
    ));
    for (method, params) in [
        (
            "textDocument/willSave",
            json!({"textDocument": {"uri": doc_uri}, "reason": 1}),
        ),
        (
            "textDocument/didSave",
            json!({"textDocument": {"uri": doc_uri}}),
        ),
        (
            "textDocument/didSave",
            json!({"textDocument": {"uri": "file:///unopened/Missing.java"}}),
        ),
        ("$/cancelRequest", json!({"id": 999})),
        ("$/progress", json!({"token": "client-tok", "value": {}})),
    ] {
        assert!(
            matches!(
                notify(&mut router, method, params),
                ControlFlow::Continue(())
            ),
            "{method}"
        );
    }

    let shutdown =
        serde_json::from_value(json!({"id": 2, "method": "shutdown", "params": null})).unwrap();
    // Closed transport will not drive the snapshot flush loopback, so check synchronous flag set.
    drop(router.call(shutdown));
    assert!(router.state().shutting_down);

    assert!(matches!(
        notify(&mut router, "exit", serde_json::Value::Null),
        ControlFlow::Break(Ok(()))
    ));
}
