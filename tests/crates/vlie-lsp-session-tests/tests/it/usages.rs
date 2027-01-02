// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::sync::Arc;

use gen_lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, LspNotificationMethod,
    LspRequestMethod, MessageDirection, Notification, Request,
};
use serde_json::{Value, json};
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::usages::{collect, deliver, edits_paused};
use vlie_lsp_usage_collection::{Collection, UsageCollected};
use vlie_salsa::{AvailabilityLevel, CompletionStats, UsageCounts};

use crate::disk_sync_membership::reconcile_now;
use crate::support::wire::{ServeWire as _, Wire};

/// A collection of `counts` on `state`'s current revision that probed nothing.
fn collected(state: &ServerState, counts: Arc<UsageCounts>) -> UsageCollected {
    UsageCollected {
        counts,
        refreshed: Vec::new(),
        revision: state.snapshot_version(),
    }
}

/// Live membership retires closed sources and their views, and preserves
/// editor overlays.
#[tokio::test]
async fn review_usage_store_membership_tracks_and_retires() {
    use gen_lsp_types::{DidCloseTextDocumentParams, DidOpenTextDocumentParams};
    use serde_json::json;
    use vlie_vfs::ChangeKind;

    for extension in ["java", "kt"] {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        std::fs::create_dir(&src).unwrap();
        let a = src.join(format!("A.{extension}"));
        let b = src.join(format!("B.{extension}"));
        let c = src.join(format!("C.{extension}"));
        for (path, text) in [(&a, "class A {}"), (&b, "class B {}"), (&c, "class C {}")] {
            std::fs::write(path, text).unwrap();
        }
        let mut state = crate::support::state::closed_state();
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root.path(),
        );
        let a_id = state.workspace.vfs.lookup(&a).unwrap();
        let b_id = state.workspace.vfs.lookup(&b).unwrap();
        let c_id = state.workspace.vfs.lookup(&c).unwrap();
        let indexed = [a_id, b_id, c_id];
        assert_eq!(report.files_indexed.len(), indexed.len());
        state.workspace.layout = report.layout;
        // Two stores that overlap.
        let stores = [root.path(), src.as_path()].map(|folder| {
            let store = vlie_item_tree::persist::open_workspace_store(
                folder,
                &vlie_ide_workspace_indexes::workspace_indexes(),
            )
            .unwrap();
            state
                .workspace
                .usages
                .add_store(folder, store.clone(), indexed.to_vec());
            store
        });
        // Whether both stores cover `expected` of `files` and no other.
        let assert_covered = |state: &ServerState, files: &[FileId], expected: &[FileId]| {
            let vfs = &state.workspace.vfs;
            let files: Vec<_> = files.iter().map(|&id| (id, vfs.file_path(id))).collect();
            let covered =
                vlie_test_mocks::usages::covered(&state.workspace.usages, &stores, &files);
            assert_eq!(covered, [expected, expected]);
        };
        state.workspace.usages.track(&state.workspace.vfs, a_id);
        assert_covered(&state, &indexed, &indexed);

        std::fs::remove_file(&a).unwrap();
        vlie_lsp_session::disk_sync::sync_paths(&mut state, [(a.clone(), ChangeKind::Deleted)]);
        assert!(state.workspace.db.lookup_file(a_id).is_none());
        assert_covered(&state, &indexed, &[b_id, c_id]);

        // The native disk event cannot retire an open document. Closing it
        // after deletion must remove the source from both stores.
        let uri = vlie_lsp_session::uri::from_path(&b);
        let lang = if extension == "java" {
            "java"
        } else {
            "kotlin"
        };
        let open: DidOpenTextDocumentParams = serde_json::from_value(json!({
            "textDocument": {"uri": uri, "languageId": lang, "version": 1, "text": "class B {}"}
        }))
        .unwrap();
        state.did_open(open);
        std::fs::remove_file(&b).unwrap();
        vlie_lsp_session::disk_sync::sync_paths(&mut state, [(b, ChangeKind::Deleted)]);
        assert_covered(&state, &indexed, &[b_id, c_id]);
        let close: DidCloseTextDocumentParams = serde_json::from_value(json!({
            "textDocument": {"uri": uri}
        }))
        .unwrap();
        state.did_close(close);
        assert!(state.workspace.db.lookup_file(b_id).is_none());
        assert_covered(&state, &indexed, &[c_id]);

        std::fs::write(&a, "class A {}\n").unwrap();
        vlie_lsp_session::workspace::sync_sources(
            &mut state,
            &[vlie_vfs::RawFileEvent {
                path: a.clone(),
                kind: ChangeKind::Created,
            }],
        );
        assert_eq!(state.workspace.vfs.lookup(&a), Some(a_id));
        assert_covered(&state, &indexed, &[a_id, c_id]);

        // A provisional copy selected ahead of discovery is tracked until
        // discovery actually rejects it. Include a secondary compilation
        // view that is not listed as a workspace member.
        state.roots = vec![root.path().to_path_buf()];
        let copy = src.join(format!("Z.{extension}"));
        std::fs::write(&copy, "class C {}").unwrap();
        vlie_lsp_session::disk_sync::sync_paths(&mut state, [(copy.clone(), ChangeKind::Created)]);
        let copy_id = state.workspace.vfs.lookup(&copy).unwrap();
        let view = state.workspace.vfs.add_view(copy_id);
        let language = if extension == "java" {
            vlie_core::Language::Java
        } else {
            vlie_core::Language::Kotlin
        };
        vlie_salsa::apply_vfs_changes(
            &mut state.workspace.db,
            &[vlie_salsa::VfsChange::create(
                view,
                Arc::from("class C {}"),
                language,
                vlie_core::logical_path(&copy),
                salsa::Durability::MEDIUM,
            )],
        );
        state.workspace.usages.track(&state.workspace.vfs, view);
        let arrived = [a_id, b_id, c_id, copy_id, view];
        assert_covered(&state, &arrived, &[a_id, c_id, copy_id, view]);
        reconcile_now(&mut state);
        assert!(state.workspace.db.lookup_file(copy_id).is_none());
        assert!(state.workspace.db.lookup_file(view).is_none());
        assert_covered(&state, &arrived, &[a_id, c_id]);
    }
}

#[tokio::test]
async fn a_finished_collection_after_an_edit_leaves_the_debounce_pending() {
    let mut state = crate::support::state::closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    state.workspace.usages.begin();
    state.workspace.usages.edited();
    let before = state.workspace.internal_changes;
    let counts = collected(&state, Arc::default());
    assert!(!deliver(&mut state, counts));
    assert!(state.workspace.db.completion_stats().is_none());
    assert_eq!(state.workspace.internal_changes, before);
    assert_eq!(state.workspace.usages.collection(), Collection::Pending);
    let jobs = crate::support::state::jobs_started(&state, "usage collection");
    edits_paused(&mut state);
    assert_eq!(
        crate::support::state::jobs_started(&state, "usage collection"),
        jobs + 1
    );
    assert_eq!(state.workspace.usages.collection(), Collection::Running);
}

#[tokio::test]
async fn unchanged_usage_counts_do_not_change_the_database_revision() {
    let mut state = crate::support::state::closed_state();
    assert!(!state.usage_collection_ready());
    let counts = Arc::new(UsageCounts::default());
    let stats = CompletionStats::new(&state.workspace.db, counts.clone());
    state.workspace.db.set_completion_stats(stats);
    assert!(state.usage_collection_ready());
    state.workspace.usages.begin();
    assert!(!state.usage_collection_ready());
    let before = (
        state.workspace.internal_changes,
        state.workspace.db_mutations,
    );
    let counts = collected(&state, counts);
    assert!(deliver(&mut state, counts));
    assert_eq!(
        (
            state.workspace.internal_changes,
            state.workspace.db_mutations
        ),
        before
    );
    assert_eq!(state.workspace.usages.collection(), Collection::Idle);
    assert!(state.usage_collection_ready());
    state.workspace.usages.edited();
    assert!(!state.usage_collection_ready());
}

/// REQ-3988: a change that starts no collection, such as a file changed on
/// disk, can land after the collection's last look at the revision. The main
/// loop then drops the result and collects again.
#[tokio::test]
async fn a_result_an_internal_change_outdated_is_collected_again() {
    let mut state = crate::support::state::closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    collect(&mut state);
    let jobs = crate::support::state::jobs_started(&state, "usage collection");
    let outdated = collected(&state, Arc::default());
    state.internal_change();
    state.before_db_mutation(Update::Disk);
    assert!(!deliver(&mut state, outdated));
    assert!(state.workspace.db.completion_stats().is_none());
    assert_eq!(
        crate::support::state::jobs_started(&state, "usage collection"),
        jobs + 1
    );
    assert_eq!(state.workspace.usages.collection(), Collection::Running);
}

#[tokio::test]
async fn collect_skips_below_full_semantic_during_shutdown_and_ignores_idle_deliveries() {
    let mut state = crate::support::state::closed_state();
    for level in [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
    ] {
        state.workspace.db.set_availability(level);
        collect(&mut state);
        edits_paused(&mut state);
        assert_eq!(state.workspace.usages.collection(), Collection::Idle);
        assert_eq!(
            crate::support::state::jobs_started(&state, "usage collection"),
            0
        );
    }

    // Flushing an unstarted workspace sets `shutting_down` without raising availability;
    // neither `collect` nor `deliver` on an idle collector starts or installs anything.
    state.flush_workspace_stores().await.unwrap();
    assert!(state.shutting_down);
    collect(&mut state);
    assert_eq!(state.workspace.usages.collection(), Collection::Idle);
    assert_eq!(
        crate::support::state::jobs_started(&state, "usage collection"),
        0
    );

    state
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    edits_paused(&mut state);
    assert_eq!(
        crate::support::state::jobs_started(&state, "usage collection"),
        0,
        "edits_paused must not start a collection unless an edit marked it Pending"
    );
    let mut non_empty = UsageCounts::default();
    non_empty.overall.insert(SmolStr::new("Sample#run()"), 3);
    let unexpected = collected(&state, Arc::new(non_empty));
    assert!(!deliver(&mut state, unexpected));
    assert!(state.workspace.db.completion_stats().is_none());
}

#[tokio::test]
async fn collect_without_stores_installs_counts_and_preserves_open_overlays() {
    enum Trigger {}
    impl Notification for Trigger {
        type Params = Value;
        const METHOD: LspNotificationMethod<'static> =
            LspNotificationMethod::Custom("test/collectWithoutStores");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum Inspect {}
    impl Request for Inspect {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/inspectStorelessUsages");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let path = vlie_vfs::Vfs::canonical_path(dir.path()).join("Sample.java");
    std::fs::write(&path, "class Sample {}\n").unwrap();
    let target = path.clone();

    let mut wire = Wire::serve(move |router| {
        router
            .notification::<Trigger>(|state, _| {
                state.workspace.usages.clear();
                assert!(!state.workspace.usages.has_stores());
                collect(state);
                ControlFlow::Continue(())
            })
            .request::<Inspect, _>(move |state, _| {
                let file = state.workspace.vfs.lookup(&target).unwrap();
                let source = state.workspace.db.lookup_file(file).unwrap();
                let total_uses: u32 = state
                    .workspace
                    .db
                    .completion_stats()
                    .map(|stats| stats.counts(&state.workspace.db).overall.values().sum())
                    .unwrap_or(0);
                let low_durability =
                    state.workspace.db.file_durability(file) == Some(salsa::Durability::LOW);
                std::future::ready(Ok(json!({
                    "has_stores": state.workspace.usages.has_stores(),
                    "ready": state.usage_collection_ready(),
                    "total_uses": total_uses,
                    "has_overlay": state.workspace.vfs.has_overlay(file),
                    "version": state.open_document(&target).map(|doc| doc.version),
                    "text": source.content(&state.workspace.db).as_ref(),
                    "low_durability": low_durability,
                })))
            });
    });

    wire.initialize_ready(json!({
        "rootUri": vlie_lsp_session::uri::from_path(dir.path()).0,
        "capabilities": {},
        "trace": "messages",
    }))
    .await;
    wire.wait_for_usage_collection().await;

    let uri = vlie_lsp_session::uri::from_path(&path);
    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "java",
                "version": 1,
                "text": "class Sample { String text = \"hi\"; }\n",
            }
        }),
    )
    .await;
    let edited = "class Sample { String text = \"hi\"; int len() { return text.length(); } }\n";
    wire.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": edited}],
        }),
    )
    .await;

    wire.notify("test/collectWithoutStores", Value::Null).await;
    wire.wait_for_usage_collection().await;

    wire.send_request(1, "test/inspectStorelessUsages", Value::Null)
        .await;
    let result = &wire.response(1).await["result"];
    assert_eq!(result["has_stores"], false);
    assert_eq!(result["ready"], true);
    assert!(
        result["total_uses"].as_u64().unwrap() > 0,
        "expected open-file usage counts without stores: {result}"
    );
    assert_eq!(result["has_overlay"], true);
    assert_eq!(result["version"], 2);
    assert_eq!(result["text"], edited);
    assert_eq!(result["low_durability"], true);
}

#[tokio::test]
async fn edit_outdates_running_collection_and_installing_follow_up_preserves_overlay() {
    let dir = tempfile::tempdir().unwrap();
    let root = vlie_vfs::Vfs::canonical_path(dir.path());
    let path = root.join("Editor.java");
    std::fs::write(&path, "class Editor {}\n").unwrap();

    let mut state = crate::support::state::closed_state();
    state.roots = vec![root.clone()];
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &root,
    );
    state.workspace.layout = report.layout;
    state
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);

    let uri = vlie_lsp_session::uri::from_path(&path);
    let open: DidOpenTextDocumentParams = serde_json::from_value(json!({
        "textDocument": {
            "uri": uri,
            "languageId": "java",
            "version": 1,
            "text": "class Editor { int first = 1; }\n",
        }
    }))
    .unwrap();
    state.did_open(open);
    assert_eq!(state.workspace.usages.collection(), Collection::Running);
    let stale_result = collected(&state, Arc::default());

    // Editing the open buffer marks the running collection Pending for the debounce.
    let updated_text = "class Editor { int second = 2; }\n";
    let edit: DidChangeTextDocumentParams = serde_json::from_value(json!({
        "textDocument": {"uri": uri, "version": 2},
        "contentChanges": [{"text": updated_text}],
    }))
    .unwrap();
    assert!(state.did_change(edit));
    assert_eq!(state.workspace.usages.collection(), Collection::Pending);
    assert!(!deliver(&mut state, stale_result));
    assert!(state.workspace.db.completion_stats().is_none());

    // When the edit debounce elapses, follow-up collection starts and installs fresh counts
    // at MEDIUM durability without disturbing the open editor overlay at LOW durability.
    let before_jobs = crate::support::state::jobs_started(&state, "usage collection");
    edits_paused(&mut state);
    assert_eq!(
        crate::support::state::jobs_started(&state, "usage collection"),
        before_jobs + 1
    );
    assert_eq!(state.workspace.usages.collection(), Collection::Running);

    let mut fresh_counts = UsageCounts::default();
    fresh_counts
        .overall
        .insert(SmolStr::new("Editor#second"), 1);
    let fresh = collected(&state, Arc::new(fresh_counts));
    let internal_before = state.workspace.internal_changes;
    assert!(deliver(&mut state, fresh));
    assert_eq!(state.workspace.internal_changes, internal_before + 1);
    assert!(state.usage_collection_ready());
    let installed = state.workspace.db.completion_stats().unwrap();
    assert_eq!(
        installed
            .counts(&state.workspace.db)
            .overall
            .get("Editor#second"),
        Some(&1)
    );

    let file = state.workspace.vfs.lookup(&path).unwrap();
    assert!(state.workspace.vfs.has_overlay(file));
    assert_eq!(state.open_document(&path).unwrap().version, 2);
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(file)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        updated_text
    );
    assert_eq!(
        state.workspace.db.file_durability(file),
        Some(salsa::Durability::LOW)
    );
}
