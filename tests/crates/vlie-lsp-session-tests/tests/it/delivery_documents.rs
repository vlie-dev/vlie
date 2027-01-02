// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::time::Duration;

use crate::support::state::take_due;
use gen_lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, LanguageKind,
    TextDocumentContentChangeEvent, TextDocumentContentChangeWholeDocument, TextDocumentIdentifier,
    TextDocumentItem, VersionedTextDocumentIdentifier,
};
use rustc_hash::FxHashSet;
use vlie_core::FileId;
use vlie_lsp_delivery::Mode;
use vlie_lsp_delivery::refresh::{Cause, Feature};
use vlie_lsp_session::delivery::documents::{
    did_save, document_changed, document_opened, republished_on_save, will_save,
};
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::uri;
use vlie_salsa::AvailabilityLevel;

async fn wait_for_snapshots(state: &ServerState) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("background job snapshots settled");
}

fn configure_mode(state: &mut ServerState, mode: Mode) {
    let mut capabilities = serde_json::json!({
        "workspace": {
            "diagnostics": {"refreshSupport": true},
            "semanticTokens": {"refreshSupport": true},
            "inlayHint": {"refreshSupport": true},
            "inlineValue": {"refreshSupport": true},
            "codeLens": {"refreshSupport": true}
        }
    });
    if mode == Mode::Pull {
        capabilities["textDocument"] = serde_json::json!({"diagnostic": {}});
    }
    state.client.filter().set_client(capabilities);
    state
        .delivery
        .configure(state.client.filter(), state.encoding);
    assert_eq!(state.delivery.mode(), mode);
}

fn open_file(state: &mut ServerState, path: &Path, lang: &str, text: &str) -> FileId {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(path),
            language_id: LanguageKind::from(lang.to_owned()),
            version: 1,
            text: text.to_owned(),
        },
    });
    let file = state.open_document(path).unwrap().file;
    let _ = take_due(state);
    file
}

fn replace_text(state: &mut ServerState, path: &Path, text: &str) {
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

#[tokio::test]
async fn document_opened_branches_on_mutation_and_delivery_mode() {
    for (mode, name, lang, text) in [
        (Mode::Push, "A.java", "java", "class A { int x = 1; }\n"),
        (Mode::Pull, "B.kt", "kotlin", "class B { val x: Int = 1 }\n"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join(name);
        std::fs::write(&path, text).unwrap();

        let mut state = crate::support::state::closed_state();
        configure_mode(&mut state, mode);
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            &root,
        );
        state
            .workspace
            .db
            .set_availability(AvailabilityLevel::FullSemantic);
        let file = open_file(&mut state, &path, lang, text);
        wait_for_snapshots(&state).await;

        let pub_before = crate::support::state::jobs_started(&state, "publish");
        let warm_before = crate::support::state::jobs_started(&state, "warm");
        let cfg_before = crate::support::state::jobs_started(&state, "configuration diagnostics");

        document_opened(&mut state, file, false);
        assert_eq!(state.delivery.last_active, Some(file));
        assert_eq!(
            crate::support::state::jobs_started(&state, "configuration diagnostics"),
            cfg_before
        );
        assert_eq!(take_due(&mut state), [Feature::InlineValues]);
        let (exp_pub, exp_warm) = match mode {
            Mode::Push => (pub_before + 1, warm_before),
            Mode::Pull => (pub_before, warm_before + 1),
        };
        assert_eq!(
            crate::support::state::jobs_started(&state, "publish"),
            exp_pub
        );
        assert_eq!(
            crate::support::state::jobs_started(&state, "warm"),
            exp_warm
        );
        wait_for_snapshots(&state).await;

        document_opened(&mut state, file, true);
        assert_eq!(
            crate::support::state::jobs_started(&state, "configuration diagnostics"),
            cfg_before + 1
        );
        let due = take_due(&mut state);
        for feature in Cause::FilesChanged.stales() {
            assert!(due.contains(feature), "missing {feature:?}");
        }
        wait_for_snapshots(&state).await;
    }
}

#[tokio::test]
async fn document_changed_and_will_save_update_active_file_usages_and_jobs() {
    for (mode, name, lang, text) in [
        (Mode::Push, "Edit.java", "java", "class Edit {}\n"),
        (Mode::Pull, "Edit.kt", "kotlin", "class Edit\n"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        let mut state = crate::support::state::closed_state();
        configure_mode(&mut state, mode);
        let file = open_file(&mut state, &path, lang, text);
        wait_for_snapshots(&state).await;

        state.delivery.last_active = None;
        state.workspace.usages.finished();
        let gen_before = state.delivery.generation();
        document_changed(&mut state, file);
        assert_eq!(state.delivery.last_active, Some(file));
        assert!(state.workspace.usages.is_pending());
        assert_eq!(state.delivery.generation(), gen_before + 1);
        assert_eq!(take_due(&mut state), [Feature::InlineValues]);

        state.delivery.last_active = None;
        let gen_before_save = state.delivery.generation();
        let pub_before = crate::support::state::jobs_started(&state, "publish");
        let warm_before = crate::support::state::jobs_started(&state, "warm");
        will_save(&mut state, file);
        assert_eq!(state.delivery.last_active, Some(file));
        assert_eq!(state.delivery.generation(), gen_before_save);
        assert_eq!(
            crate::support::state::jobs_started(&state, "publish"),
            pub_before + u64::from(mode == Mode::Push)
        );
        assert_eq!(
            crate::support::state::jobs_started(&state, "warm"),
            warm_before + u64::from(mode == Mode::Pull)
        );
        wait_for_snapshots(&state).await;
    }
}

#[tokio::test]
async fn did_save_handles_multi_view_open_and_closed_files_and_working_sets() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for sub in [".vlie", "shared", "app"] {
        std::fs::create_dir_all(root.join(sub)).unwrap();
    }
    let model = serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "working_set": [":core"],
        "modules": [
            {
                "id": ":core",
                "path": "shared",
                "source_roots": [{"path": "shared", "kind": "source", "language": "kotlin"}],
                "compilations": [
                    {"name": "jvm", "source_roots": ["shared"], "scopes": ["compile"]},
                    {"name": "js", "source_roots": ["shared"], "scopes": ["compile"]}
                ],
                "dependencies": []
            },
            {
                "id": ":app",
                "path": "app",
                "source_roots": [{"path": "app", "kind": "source", "language": "java"}],
                "compilations": [
                    {"name": "main", "source_roots": ["app"], "scopes": ["compile"]}
                ],
                "dependencies": [],
                "module_deps": [{"id": ":core", "scope": "compile", "compilation": "jvm"}]
            }
        ]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let (shared_kt, open_java, closed_java) = (
        root.join("shared/Api.kt"),
        root.join("app/Consumer.java"),
        root.join("app/ClosedConsumer.java"),
    );
    std::fs::write(&shared_kt, "class Api { fun value(): Int { return 1 } }\n").unwrap();
    std::fs::write(&open_java, "class Consumer { Api api; }\n").unwrap();
    std::fs::write(&closed_java, "class ClosedConsumer { Api api; }\n").unwrap();

    for mode in [Mode::Push, Mode::Pull] {
        let mut state = crate::support::state::closed_state();
        configure_mode(&mut state, mode);
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            &root,
        );
        state.workspace.working_sets.push(
            root.clone(),
            report.working_set,
            report.file_modules,
            report.layout,
        );
        let api_src = "class Api { fun value(): Int { return 1 } }\n";
        let api = open_file(&mut state, &shared_kt, "kotlin", api_src);
        let consumer = open_file(
            &mut state,
            &open_java,
            "java",
            "class Consumer { Api api; }\n",
        );
        let closed_id = state.workspace.vfs.lookup(&closed_java).unwrap();
        assert_eq!(state.workspace.vfs.ids_of(api).len(), 2);
        assert!(!state.file_in_working_set(consumer) && !state.file_in_working_set(closed_id));
        wait_for_snapshots(&state).await;

        replace_text(
            &mut state,
            &shared_kt,
            "class Api { fun value(): Int { return 2 } }\n",
        );
        let pub_before = crate::support::state::jobs_started(&state, "publish");
        did_save(&mut state, api);
        assert_eq!(state.delivery.last_active, Some(api));
        assert_eq!(
            crate::support::state::jobs_started(&state, "publish"),
            pub_before
        );
        assert_eq!(take_due(&mut state), [Feature::InlineValues]);

        replace_text(
            &mut state,
            &shared_kt,
            "class Api { fun value(): Long { return 2L } }\n",
        );
        if mode == Mode::Push {
            did_save(&mut state, api);
            assert_eq!(
                crate::support::state::jobs_started(&state, "publish"),
                pub_before + 1
            );
            assert!(republished_on_save(&mut state, api).is_empty());
        } else {
            assert_eq!(
                republished_on_save(&mut state, api),
                FxHashSet::from_iter([consumer])
            );
            did_save(&mut state, api);
            assert_eq!(
                crate::support::state::jobs_started(&state, "publish"),
                pub_before
            );
        }
        let due = take_due(&mut state);
        assert!(due.contains(&Feature::Diagnostics) && due.contains(&Feature::SemanticTokens));
        wait_for_snapshots(&state).await;
    }
}
