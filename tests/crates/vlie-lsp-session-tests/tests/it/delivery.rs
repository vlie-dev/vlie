// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gen_lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, LanguageKind,
    TextDocumentContentChangeEvent, TextDocumentContentChangeWholeDocument, TextDocumentIdentifier,
    TextDocumentItem, VersionedTextDocumentIdentifier,
};
use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_core::FileId;
use vlie_ide_diagnostic_reports::DiagnosticScope;
use vlie_lsp_delivery::push::ComputedReport;
use vlie_lsp_delivery::refresh::{Cause, Feature};
use vlie_lsp_delivery::{DebounceElapsed, Mode, Target, sources};
use vlie_lsp_session::delivery;
use vlie_lsp_session::delivery::documents::republished_on_save;
use vlie_lsp_session::diagnostics::{FileReport, file_diagnostics};
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::{OpenDocument, ServerState};
use vlie_lsp_session::uri;
use vlie_salsa::{AvailabilityLevel, Db as _, VlieDatabase};
use vlie_vfs::FileLanguage;

async fn wait_for_snapshots(state: &ServerState) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("background job snapshots settled");
}

fn open_java(state: &mut ServerState, path: &str, text: &str) -> FileId {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(Path::new(path)),
            language_id: LanguageKind::Java,
            version: 1,
            text: text.to_owned(),
        },
    });
    state.open_document(Path::new(path)).unwrap().file
}

fn edit_whole(state: &mut ServerState, path: &str, text: &str) {
    let path = Path::new(path);
    let version = state.open_document(path).unwrap().version + 1;
    let change = TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
        TextDocumentContentChangeWholeDocument {
            text: text.to_owned(),
        },
    );
    state.did_change(DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            text_document_identifier: TextDocumentIdentifier {
                uri: uri::from_path(path),
            },
            version,
        },
        content_changes: vec![change],
    });
}

fn restrict_working_set(state: &mut ServerState, root: &Path) {
    let config: vlie_sync_dispatch::ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "working_set": [":core"],
        "modules": [{"id": ":core", "source_roots": []}],
    }))
    .unwrap();
    state.workspace.working_sets.push(
        root.to_path_buf(),
        vlie_workspace::WorkingSet::from_config(&config),
        vlie_workspace::RootModules::default(),
        vlie_workspace::SourceLayout::default(),
    );
}

#[tokio::test]
async fn pull_after_slow_warm_keeps_syntax_cap() {
    for (path, language_id, text) in [
        ("/w/A.java", LanguageKind::Java, "class A { int n = true; }"),
        ("/w/A.kt", LanguageKind::from("kotlin"), "val n: Int = true"),
    ] {
        let mut state = crate::support::state::closed_state();
        state
            .client
            .filter()
            .set_client(serde_json::json!({"textDocument": {"diagnostic": {}}}));
        state
            .delivery
            .configure(state.client.filter(), state.encoding);
        assert_eq!(state.delivery.mode(), Mode::Pull);
        state
            .workspace
            .db
            .set_availability(AvailabilityLevel::FullSemantic);
        state
            .workspace
            .db
            .set_parse_observations(vlie_salsa::FullParseObservations::with_elapsed(|_| {
                Duration::from_secs(6)
            }));
        state.did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri::from_path(Path::new(path)),
                language_id,
                version: 1,
                text: text.to_owned(),
            },
        });
        wait_for_snapshots(&state).await;
        let id = state.workspace.vfs.lookup(Path::new(path)).unwrap();
        let views = sources(&state.workspace.db, &state.workspace.vfs.ids_of(id)).unwrap();
        assert!(
            state
                .workspace
                .db
                .full_parse_observations()
                .is_slow(id, views[0].content_hash(&state.workspace.db))
        );
        let report = file_diagnostics(
            &state.workspace.db,
            &views,
            state.delivery.rendering,
            &state.uri_mapper(),
        );
        assert!(report.items.is_empty(), "{path}");
    }
}

/// REQ-8797, REQ-9858: `didOpen` computes diagnostics immediately without
/// arming the 200 ms edit debounce in both push and pull modes, whereas
/// `didChange` schedules the debounce.
#[tokio::test]
async fn did_open_bypasses_debounce_in_push_and_pull_modes() {
    for (mode, path, lang, text) in [
        (Mode::Push, "/w/A.java", "java", "class A {}\n"),
        (Mode::Pull, "/w/A.kt", "kotlin", "class A\n"),
    ] {
        let mut state = crate::support::state::closed_state();
        let mut capabilities = serde_json::json!({
            "workspace": {"semanticTokens": {"refreshSupport": true}}
        });
        if mode == Mode::Pull {
            capabilities["textDocument"] = serde_json::json!({"diagnostic": {}});
        }
        state.client.filter().set_client(capabilities);
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        state.workspace.db = VlieDatabase::with_logs(logs.clone());
        state
            .delivery
            .configure(state.client.filter(), state.encoding);
        assert_eq!(state.delivery.mode(), mode);

        let doc_uri = uri::from_path(Path::new(path));
        assert_eq!(crate::support::state::jobs_started(&state, "publish"), 0);
        assert_eq!(crate::support::state::jobs_started(&state, "warm"), 0);
        state.did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: doc_uri.clone(),
                language_id: LanguageKind::from(lang),
                version: 1,
                text: text.to_owned(),
            },
        });
        assert_eq!(state.delivery.generation(), 0);
        let (exp_pub, exp_warm) = if mode == Mode::Push { (1, 0) } else { (0, 1) };
        assert_eq!(
            crate::support::state::jobs_started(&state, "publish"),
            exp_pub
        );
        assert_eq!(
            crate::support::state::jobs_started(&state, "warm"),
            exp_warm
        );

        wait_for_snapshots(&state).await;
        let ran = logs.lock().take().unwrap();
        assert!(ran.iter().any(|e| e.contains("syntax_diagnostics(")));
        assert_eq!(state.delivery.retained_paths().count(), 0);

        let (client, mut wire) = crate::support::wire::Wire::capture();
        let previous = std::mem::replace(&mut state.client, client);
        let file = state.open_document(Path::new(path)).unwrap().file;
        delivery::push::publish_computed(
            &mut state,
            vec![ComputedReport {
                file,
                uri: doc_uri,
                version: Some(1),
                report: FileReport::empty(),
            }],
        );
        let first = wire
            .until(|m| m["method"] == "textDocument/publishDiagnostics")
            .await;
        assert_eq!(first["params"]["diagnostics"], serde_json::json!([]));
        state.client = previous;

        edit_whole(&mut state, path, &format!("{text}\n"));
        assert_eq!(state.delivery.generation(), 1);
    }
}

/// REQ-9830: a save that changes only a body republishes no other open
/// document, and one that changes a declaration republishes every
/// document that can read it.
#[tokio::test]
async fn a_save_republishes_others_only_when_declarations_change() {
    let mut state = crate::support::state::closed_state();
    let a = open_java(
        &mut state,
        "/w/A.java",
        "class A { int f() { return 1; } }\n",
    );
    let b = open_java(
        &mut state,
        "/w/B.java",
        "class B { int g() { return new A().f(); } }\n",
    );
    edit_whole(
        &mut state,
        "/w/A.java",
        "class A { int f() { return 2; } }\n",
    );
    assert!(republished_on_save(&mut state, a).is_empty());
    edit_whole(
        &mut state,
        "/w/A.java",
        "class A { long f() { return 2; } }\n",
    );
    assert_eq!(
        republished_on_save(&mut state, a),
        FxHashSet::from_iter([b])
    );
    assert!(republished_on_save(&mut state, a).is_empty());

    edit_whole(&mut state, "/w/A.java", "class A {}");
    let _ = republished_on_save(&mut state, a);
    edit_whole(
        &mut state,
        "/w/A.java",
        "class A { long f() { return 2; } }\n",
    );
    assert_eq!(
        republished_on_save(&mut state, a),
        FxHashSet::from_iter([b])
    );
}

#[test]
fn delivered_views_admit_open_and_working_set_files_in_java_and_kotlin() {
    let mut state = crate::support::state::closed_state();
    let root = Path::new("/w");
    for (name, lang) in [
        ("A.java", FileLanguage::Java),
        ("B.kt", FileLanguage::Kotlin),
    ] {
        let path = root.join(name);
        let primary = state.workspace.vfs.intern_file(&path, lang);
        let extra = state.workspace.vfs.add_view(primary);
        assert_eq!(delivery::delivered_views(&state, primary), [primary, extra]);

        restrict_working_set(&mut state, root);
        assert!(delivery::delivered_views(&state, primary).is_empty());

        state.open.insert(
            path.clone(),
            OpenDocument {
                file: primary,
                version: 1,
            },
        );
        assert_eq!(delivery::delivered_views(&state, primary), [primary, extra]);
        state.open.remove(&path);
        state.workspace.working_sets.clear();
    }
}

#[test]
fn analysis_jobs_and_batch_prefer_client_option_over_project_config() {
    let mut state = crate::support::state::closed_state();
    let mut config = vlie_sync_dispatch::Config::default();
    config.analysis.jobs = Some(3);
    state
        .workspace
        .project_configs
        .push((PathBuf::from("/w"), config));
    assert_eq!(delivery::analysis_jobs(&state).threads(), 3);

    state.requested_jobs = Some(2);
    assert_eq!(delivery::analysis_jobs(&state).threads(), 2);

    let path = Path::new("/w/A.java");
    let file = state.workspace.vfs.intern_file(path, FileLanguage::Java);
    let demand = DiagnosticScope::new()
        .with_open([file])
        .demand(file)
        .unwrap();
    let batch = delivery::batch(
        &state,
        vec![Target {
            file,
            views: vec![file],
            uri: uri::from_path(path),
            version: Some(1),
            demand,
        }],
    );
    assert_eq!(batch.targets.len(), 1);
    assert_eq!(batch.targets[0].file, file);
}

#[tokio::test]
async fn document_closed_clears_push_diagnostics_and_refreshes_pull_working_set_exit() {
    let root = Path::new("/w");
    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut push = ServerState::new(client);
    let java_path = root.join("Out.java");
    let java_file = push
        .workspace
        .vfs
        .intern_file(&java_path, FileLanguage::Java);
    let java_uri = uri::from_path(&java_path);
    push.open.insert(
        java_path.clone(),
        OpenDocument {
            file: java_file,
            version: 1,
        },
    );
    delivery::push::publish_computed(
        &mut push,
        vec![ComputedReport {
            file: java_file,
            uri: java_uri.clone(),
            version: Some(1),
            report: crate::support::report(1),
        }],
    );
    let _ = wire
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;

    restrict_working_set(&mut push, root);
    push.open.remove(&java_path);
    push.delivery.last_active = Some(java_file);
    let before_pub = crate::support::state::jobs_started(&push, "publish");
    delivery::document_closed(&mut push, java_file, java_uri);
    assert_eq!(push.delivery.last_active, None);
    assert_eq!(push.delivery.retained_paths().count(), 0);
    assert_eq!(
        crate::support::state::jobs_started(&push, "publish"),
        before_pub + 1
    );
    let cleared = wire
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["diagnostics"], serde_json::json!([]));
    wait_for_snapshots(&push).await;

    push.workspace.working_sets.clear();
    let build_path = root.join("build.gradle.kts");
    let build_file = push
        .workspace
        .vfs
        .intern_file(&build_path, FileLanguage::Kotlin);
    let gen_before = push.delivery.generation();
    delivery::document_closed(&mut push, build_file, uri::from_path(&build_path));
    assert_eq!(push.delivery.generation(), gen_before + 1);

    let mut pull = crate::support::state::closed_state();
    pull.client.filter().set_client(serde_json::json!({
        "textDocument": {"diagnostic": {}},
        "workspace": {"diagnostics": {"refreshSupport": true}}
    }));
    pull.delivery.configure(pull.client.filter(), pull.encoding);
    let kt_path = root.join("In.kt");
    let kt_file = pull
        .workspace
        .vfs
        .intern_file(&kt_path, FileLanguage::Kotlin);
    delivery::document_closed(&mut pull, kt_file, uri::from_path(&kt_path));
    assert!(crate::support::state::take_due(&mut pull).is_empty());

    restrict_working_set(&mut pull, root);
    delivery::document_closed(&mut pull, kt_file, uri::from_path(&kt_path));
    assert_eq!(
        crate::support::state::take_due(&mut pull),
        [Feature::Diagnostics]
    );
}

#[tokio::test]
async fn configuration_files_staleness_indexed_descriptors_and_renumber_transitions() {
    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut state = ServerState::new(client);

    delivery::indexed_descriptors(&mut state);
    assert_eq!(crate::support::state::jobs_started(&state, "publish"), 1);
    wait_for_snapshots(&state).await;

    delivery::configuration_changed(&mut state);
    assert_eq!(state.delivery.generation(), 1);
    assert_eq!(crate::support::state::jobs_started(&state, "publish"), 2);
    assert!(crate::support::state::take_due(&mut state).contains(&Feature::SemanticTokens));
    wait_for_snapshots(&state).await;

    let stale = BTreeSet::from([PathBuf::from("/w/pom.xml")]);
    delivery::staleness_changed(&mut state, stale.clone());
    assert_eq!(state.delivery.generation(), 2);
    let _ = crate::support::state::take_due(&mut state);
    delivery::staleness_changed(&mut state, stale);
    assert_eq!(state.delivery.generation(), 2);
    assert!(crate::support::state::take_due(&mut state).is_empty());

    let kept_old = state
        .workspace
        .vfs
        .intern_file(Path::new("/w/Kept.java"), FileLanguage::Java);
    let gone_old = state
        .workspace
        .vfs
        .intern_file(Path::new("/w/Gone.java"), FileLanguage::Java);
    let kept_new = state
        .workspace
        .vfs
        .intern_file(Path::new("/w/Kept2.java"), FileLanguage::Java);
    let gone_uri = uri::from_path(Path::new("/w/Gone.java"));
    delivery::push::publish_computed(
        &mut state,
        vec![
            ComputedReport {
                file: kept_old,
                uri: uri::from_path(Path::new("/w/Kept.java")),
                version: None,
                report: crate::support::report(1),
            },
            ComputedReport {
                file: gone_old,
                uri: gone_uri.clone(),
                version: None,
                report: crate::support::report(1),
            },
        ],
    );
    for _ in 0..2 {
        let _ = wire
            .until(|m| m["method"] == "textDocument/publishDiagnostics")
            .await;
    }
    state.delivery.last_active = Some(kept_old);
    delivery::renumber(&mut state, &[(kept_old, kept_new)]);
    assert_eq!(state.delivery.last_active, Some(kept_new));
    let cleared = wire
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["uri"], gone_uri.0);
    assert_eq!(cleared["params"]["diagnostics"], serde_json::json!([]));

    let mut pull = crate::support::state::closed_state();
    pull.client
        .filter()
        .set_client(serde_json::json!({"textDocument": {"diagnostic": {}}}));
    pull.delivery.configure(pull.client.filter(), pull.encoding);
    delivery::indexed_descriptors(&mut pull);
    delivery::files_changed(&mut pull);
    assert_eq!(pull.delivery.generation(), 0);
    assert_eq!(crate::support::state::jobs_started(&pull, "publish"), 0);
    assert_eq!(
        crate::support::state::take_due(&mut pull).len(),
        Cause::FilesChanged.stales().len()
    );
}

#[tokio::test]
async fn registered_debounce_elapsed_runs_push_and_paused_usage_collection() {
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let done_tx = Mutex::new(Some(done_tx));
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp_session::transport::Session::new(move |client| {
        let filter = client.filter().clone();
        let mut router = Router::new(ServerState::new(client), filter);
        delivery::register(&mut router);
        router
            .event::<u32>(|state, _| {
                state
                    .workspace
                    .db
                    .set_availability(AvailabilityLevel::FullSemantic);
                open_java(state, "/w/A.java", "class A {}\n");
                edit_whole(state, "/w/A.java", "class A { int x; }\n");
                std::ops::ControlFlow::Continue(())
            })
            .event::<bool>(move |state, _| {
                let pub_jobs = crate::support::state::jobs_started(state, "publish");
                let usage_jobs = crate::support::state::jobs_started(state, "usage collection");
                if let Some(tx) = done_tx.lock().take() {
                    let _ = tx.send((pub_jobs, usage_jobs, state.workspace.usages.is_running()));
                }
                std::ops::ControlFlow::Continue(())
            });
        router
    });
    let server_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    client.emit(0u32).unwrap();
    client.emit(DebounceElapsed(99)).unwrap();
    client.emit(DebounceElapsed(1)).unwrap();
    client.emit(true).unwrap();

    let (pub_jobs, usage_jobs, running) = tokio::time::timeout(Duration::from_secs(5), done_rx)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(pub_jobs, 2);
    assert_eq!(usage_jobs, 2);
    assert!(running);
    drop(client_io);
    let _ = server_task.await;
}
