// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reconcile workspace membership against an off-writer discovery.

use std::path::PathBuf;

use vlie_salsa::{Db as _, FileId};
use vlie_workspace::Discovery;

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

/// A discovery of the folders, made off the main loop under watch
/// generation `generation`.
pub(super) struct Discovered {
    pub(super) generation: u64,
    pub(super) discovery: Discovery,
}

/// Whether the workspace lists `file`, as bootstrap or a reconciliation
/// placed it, unlike a file only an editor opened.
fn is_member(state: &ServerState, file: FileId) -> bool {
    state
        .workspace
        .db
        .workspace()
        .is_some_and(|w| w.files(&state.workspace.db).contains(&file))
}

/// Leave `file`, which an editor just closed, to a discovery of the folders
/// when the workspace doesn't list it, such as a new file saved while open,
/// or when it waits for one, such as an arrival discovery left out while it
/// was open, or a member an earlier byte-identical copy displaced while it
/// was open.
pub(crate) fn closed(state: &mut ServerState, file: FileId) {
    if !is_member(state, file) || state.workspace.membership.waits_for(file) {
        reconcile_later(state, vec![file]);
    }
}

/// Wait for a discovery of the folders to place or reject `arrived` and to
/// retire or bring back what a removal displaced, starting it off the main
/// loop. Each call starts a discovery that supersedes the one running,
/// which saw the disk before this change, and the arrivals wait across
/// discoveries until one is applied.
pub(crate) fn reconcile_later(state: &mut ServerState, arrived: Vec<FileId>) {
    if state.roots.is_empty() {
        return;
    }
    state.workspace.membership.arrived.extend(arrived);
    state.workspace.membership.discovery_pending = true;
    let roots = state.roots.clone();
    let reader = state.workspace.vfs.disk_reader();
    let generation = state.workspace.watch.generation();
    crate::executor::spawn_disk_job(
        state,
        "membership",
        move || {
            Some(Discovered {
                generation,
                discovery: Discovery::of(&roots, &reader),
            })
        },
        |_| None,
    );
}

/// Outcome of applying an off-writer membership discovery to the database.
pub(super) struct DiscoveredOutcome {
    pub(super) unread: Vec<PathBuf>,
    pub(super) changed: bool,
    pub(super) notify_files_changed: bool,
}

/// Apply the latest discovery, unless a reload replaced the database since
/// it began: place each selected file the workspace lacks, retire each
/// member it no longer selects, reject each waiting file it leaves out, and
/// list the members in bootstrap's order (SPC-0150). Leaves sibling-base
/// refresh and diagnostic invalidation notification to the caller so batch
/// commands can perform each once.
pub(super) fn apply_discovered(
    state: &mut ServerState,
    Discovered {
        generation,
        discovery,
    }: Discovered,
) -> DiscoveredOutcome {
    if generation != state.workspace.watch.generation() {
        return DiscoveredOutcome {
            unread: Vec::new(),
            changed: false,
            notify_files_changed: false,
        };
    }
    state.workspace.membership.discovery_pending = false;
    let arrived = std::mem::take(&mut state.workspace.membership.arrived);
    let copy_keepers_before = state
        .workspace
        .db
        .workspace()
        .map(|w| w.copy_keepers(&state.workspace.db).clone());
    // Release queued snapshots past the limit before a possible Salsa write so
    // `reconcile_membership` cannot stall on unclaimed snapshots.
    state.guard_snapshots(Update::Disk, std::time::Instant::now());
    let mut summary = vlie_workspace::reconcile_membership(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &discovery,
        &arrived,
    );
    let copy_keepers_changed =
        state.workspace.db.workspace().is_some_and(|w| {
            copy_keepers_before.as_ref() != Some(w.copy_keepers(&state.workspace.db))
        });
    let notify_files_changed = summary.changed_membership() || !summary.rejected.is_empty();
    let changed = notify_files_changed || copy_keepers_changed;
    if changed {
        state.internal_change();
        state.record_db_mutation(Update::Disk);
    }
    state.workspace.layout = discovery.into_layout();
    state.workspace.membership.arrived = std::mem::take(&mut summary.arrived);
    state
        .workspace
        .usages
        .retire(&state.workspace.db, &state.workspace.vfs, &summary);
    for &file in &summary.added {
        state.workspace.usages.track(&state.workspace.vfs, file);
    }
    DiscoveredOutcome {
        unread: summary.unread,
        changed,
        notify_files_changed,
    }
}

/// Apply the latest discovery and refresh published bases and client
/// diagnostics when membership, ordering, or metadata changed (REQ-9857,
/// REQ-9927).
fn discovered(state: &mut ServerState, input: Discovered) -> Vec<PathBuf> {
    let outcome = apply_discovered(state, input);
    if outcome.changed {
        state.refresh_published_sibling_bases();
    }
    if outcome.notify_files_changed {
        crate::delivery::files_changed(state);
    }
    outcome.unread
}

/// Register the results of membership discoveries.
pub(super) fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<Option<Discovered>>(router, |state, result| {
        if let Some(result) = result {
            let unread = discovered(state, result);
            state.workspace.layout.record_unread(unread);
        } else {
            state.workspace.membership.discovery_pending = false;
        }
        crate::executor::resume_waiting(state);
    });
}

/// Run the discovery on the test's thread and deliver its result.
#[cfg(test)]
pub(crate) fn reconcile_now(state: &mut ServerState) {
    let discovery = Discovery::of(&state.roots, &state.workspace.vfs.disk_reader());
    let generation = state.workspace.watch.generation();
    let unread = discovered(
        state,
        Discovered {
            generation,
            discovery,
        },
    );
    state.workspace.layout.record_unread(unread);
    crate::executor::resume_waiting(state);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk_sync::tests::{members, open, state_over, sync};
    use std::path::Path;
    use vlie_vfs::ChangeKind;

    /// REQ-8259, REQ-8266: a new file an editor opened and saved stays out
    /// of the workspace's list while open, since the editor holds its text,
    /// and joins it on close as a fresh load places it; one never saved
    /// loses the input the editor gave it.
    #[tokio::test]
    async fn a_new_file_saved_while_open_joins_the_workspace_on_close() {
        use gen_lsp_types::{DidCloseTextDocumentParams, DidOpenTextDocumentParams};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("A.java"), "class A {}").unwrap();
        let mut state = state_over(&root);
        let open = |state: &mut ServerState, path: &Path| {
            let params: DidOpenTextDocumentParams = serde_json::from_value(serde_json::json!({
                "textDocument": {
                    "uri": crate::uri::from_path(path),
                    "languageId": "java", "version": 1, "text": "class N {}",
                }
            }))
            .unwrap();
            state.did_open(params);
        };
        let close = |state: &mut ServerState, path: &Path| {
            let params: DidCloseTextDocumentParams = serde_json::from_value(serde_json::json!({
                "textDocument": { "uri": crate::uri::from_path(path) }
            }))
            .unwrap();
            state.did_close(params);
        };

        let saved = root.join("N.java");
        open(&mut state, &saved);
        let file = state.workspace.vfs.lookup(&saved).unwrap();
        std::fs::write(&saved, "class N {}").unwrap();
        sync(&mut state, &saved, ChangeKind::Created);
        assert!(!members(&state).contains(&file), "an open document waits");
        close(&mut state, &saved);
        reconcile_now(&mut state);
        assert!(members(&state).contains(&file));
        std::fs::write(&saved, "class N { int x; }").unwrap();
        sync(&mut state, &saved, ChangeKind::Modified);
        let sf = state.workspace.db.lookup_file(file).unwrap();
        assert_eq!(
            sf.content(&state.workspace.db).as_ref(),
            "class N { int x; }"
        );

        let unsaved = root.join("U.java");
        open(&mut state, &unsaved);
        let file = state.workspace.vfs.lookup(&unsaved).unwrap();
        close(&mut state, &unsaved);
        reconcile_now(&mut state);
        assert!(state.workspace.db.lookup_file(file).is_none());
        assert!(!members(&state).contains(&file));
    }

    /// REQ-9868: a file a file operation reports is a member before the
    /// discovery that confirms it ends, and stays one after it.
    #[tokio::test]
    async fn an_arrival_is_a_member_before_its_discovery_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("A.java"), "class A {}").unwrap();
        let mut state = state_over(&root);
        let added = root.join("B.java");
        std::fs::write(&added, "class B {}").unwrap();
        sync(&mut state, &added, ChangeKind::Created);

        let file = state.workspace.vfs.lookup(&added).unwrap();
        assert!(members(&state).contains(&file));
        let sf = state.workspace.db.lookup_file(file).unwrap();
        assert_eq!(sf.content(&state.workspace.db).as_ref(), "class B {}");
        assert!(state.workspace.membership.waits_for(file));
        reconcile_now(&mut state);
        assert!(members(&state).contains(&file));
        assert!(!state.workspace.membership.waits_for(file));
    }

    /// REQ-9906, REQ-6049: a new file in a root two compilations share that
    /// an editor opens before its discovery ends is analyzed in one of them
    /// until then. The discovery gives the open file its other view, with the
    /// editor's text, and asks for its diagnostics again.
    #[tokio::test]
    async fn an_open_arrival_joins_its_other_compilation_when_the_discovery_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for dir in [".vlie", "shared", "only_one", "only_two"] {
            std::fs::create_dir(root.join(dir)).unwrap();
        }
        let source_roots = ["shared", "only_one", "only_two"]
            .map(|path| serde_json::json!({"path": path, "kind": "source", "language": "java"}));
        let model = serde_json::json!({"version": 2, "modules": [{
            "id": ":app", "path": ".",
            "source_roots": source_roots,
            "compilations": [
                {"name": "one", "source_roots": ["shared", "only_one"], "scopes": ["compile"]},
                {"name": "two", "source_roots": ["shared", "only_two"], "scopes": ["compile"]}
            ],
            "dependencies": []
        }]});
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        std::fs::write(root.join("only_one/OnlyOne.java"), "class OnlyOne {}").unwrap();
        let mut state = state_over(&root);
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

        let path = root.join("shared/Later.java");
        std::fs::write(&path, "class Later extends OnlyOne {}").unwrap();
        sync(&mut state, &path, ChangeKind::Modified);
        let text = "class Later extends OnlyOne { int edited; }";
        open(&mut state, &path, text);
        let file = state.workspace.vfs.lookup(&path).unwrap();
        let uri = crate::uri::from_path(&path);
        let shown = |state: &ServerState| {
            let report = crate::diagnostics::Shown::of(state, &uri).report(&state.workspace.db);
            serde_json::to_string(&report.items).unwrap()
        };
        assert_eq!(state.workspace.vfs.ids_of(file).len(), 1);
        assert_eq!(shown(&state), "[]");
        state.refresh.settle();

        reconcile_now(&mut state);
        let views = state.workspace.vfs.ids_of(file);
        assert_eq!(views.len(), 2);
        for view in views {
            assert!(members(&state).contains(&view));
            let sf = state.workspace.db.lookup_file(view).unwrap();
            assert_eq!(sf.content(&state.workspace.db).as_ref(), text);
        }
        assert!(shown(&state).contains("[only in two]"), "{}", shown(&state));
        assert!(state.refresh.is_pending(), "the new view went unreported");
    }

    /// REQ-9760, REQ-8259: an arrival placed at once that an editor opens
    /// before its discovery leaves it out waits while open, and leaves the
    /// workspace on close.
    #[tokio::test]
    async fn an_open_arrival_the_discovery_leaves_out_leaves_on_close() {
        use gen_lsp_types::{DidCloseTextDocumentParams, DidOpenTextDocumentParams};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("A.java"), "class Same {}").unwrap();
        let mut state = state_over(&root);
        let copy = root.join("Z.java");
        std::fs::write(&copy, "class Same {}").unwrap();
        sync(&mut state, &copy, ChangeKind::Created);
        let file = state.workspace.vfs.lookup(&copy).unwrap();
        assert!(members(&state).contains(&file));

        let uri = crate::uri::from_path(&copy);
        let params: DidOpenTextDocumentParams = serde_json::from_value(serde_json::json!({
            "textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": "class Same {}"}
        }))
        .unwrap();
        state.did_open(params);
        reconcile_now(&mut state);
        assert!(
            state.workspace.membership.waits_for(file),
            "an open copy waits"
        );

        let params: DidCloseTextDocumentParams =
            serde_json::from_value(serde_json::json!({"textDocument": {"uri": uri}})).unwrap();
        state.did_close(params);
        reconcile_now(&mut state);
        assert!(!members(&state).contains(&file));
        assert!(state.workspace.db.lookup_file(file).is_none());
        assert!(!state.workspace.membership.waits_for(file));
    }

    fn close(state: &mut ServerState, path: &Path) {
        let params = serde_json::from_value(serde_json::json!({
            "textDocument": { "uri": crate::uri::from_path(path) }
        }))
        .unwrap();
        state.did_close(params);
    }

    /// REQ-8266: an indexed file an editor holds when an earlier
    /// byte-identical copy arrives stays a member while open, waits, and
    /// leaves the workspace once the editor closes it, as a fresh load of
    /// the same disk leaves it out.
    #[tokio::test]
    async fn an_open_member_an_earlier_copy_displaces_leaves_on_close() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (a, z) = (root.join("A.java"), root.join("Z.java"));
        std::fs::write(&z, "class Same {}").unwrap();
        let mut state = state_over(&root);
        let file = state.workspace.vfs.lookup(&z).unwrap();
        open(&mut state, &z, "class Same {}");

        std::fs::write(&a, "class Same {}").unwrap();
        sync(&mut state, &a, ChangeKind::Created);
        reconcile_now(&mut state);
        assert!(members(&state).contains(&file), "an open member stays");
        assert!(state.workspace.membership.waits_for(file));

        close(&mut state, &z);
        reconcile_now(&mut state);
        assert!(!members(&state).contains(&file));
        assert!(state.workspace.db.lookup_file(file).is_none());
        assert!(!state.workspace.membership.waits_for(file));
        let mut fresh = ServerState::for_test();
        vlie_workspace::bootstrap_workspace(
            &mut fresh.workspace.db,
            &mut fresh.workspace.vfs,
            &root,
        );
        assert_eq!(members(&state).len(), members(&fresh).len());
    }

    /// REQ-8799, REQ-8266: a file the disk can't give back when its editor
    /// closes it stays, though no discovery can select it: a member stays
    /// listed, and one an earlier deletion took off the list waits, whether
    /// the deletion's discovery ends while the file is open or after the
    /// close. A deletion the watcher reports then takes it out.
    #[tokio::test]
    async fn a_closed_file_that_cant_be_read_outlives_a_discovery() {
        for (deleted_before, ends_while_open) in [(false, false), (true, true), (true, false)] {
            let case = format!("deleted {deleted_before}, ends while open {ends_while_open}");
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            let path = root.join("Dep.java");
            std::fs::write(&path, "class Dep {}").unwrap();
            let mut state = state_over(&root);
            let file = state.workspace.vfs.lookup(&path).unwrap();
            if deleted_before {
                std::fs::remove_file(&path).unwrap();
                sync(&mut state, &path, ChangeKind::Deleted);
                assert!(state.workspace.db.lookup_file(file).is_none(), "{case}");
            }

            open(&mut state, &path, "class Dep { int edited; }");
            if ends_while_open {
                reconcile_now(&mut state);
            }
            if !deleted_before {
                std::fs::remove_file(&path).unwrap();
            }
            std::fs::create_dir(&path).unwrap();
            close(&mut state, &path);
            reconcile_now(&mut state);
            let sf = state.workspace.db.lookup_file(file).expect(&case);
            let text = sf.content(&state.workspace.db);
            assert_eq!(text.as_ref(), "class Dep { int edited; }", "{case}");
            assert_eq!(members(&state).contains(&file), !deleted_before, "{case}");
            assert_eq!(
                state.workspace.membership.waits_for(file),
                deleted_before,
                "{case}"
            );

            std::fs::remove_dir(&path).unwrap();
            sync(&mut state, &path, ChangeKind::Deleted);
            reconcile_now(&mut state);
            assert!(state.workspace.db.lookup_file(file).is_none(), "{case}");
            assert!(!members(&state).contains(&file), "{case}");
            assert!(!state.workspace.membership.waits_for(file), "{case}");
        }
    }

    /// REQ-9857, REQ-9927: a discovery that ends after the client's
    /// refresh went out, and only moves a new file ahead of an open one
    /// that declares the same class, asks for a refresh again, because the
    /// order decides which of the two declarations is the duplicate.
    #[tokio::test]
    async fn a_delayed_discovery_that_only_reorders_asks_for_a_refresh() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (a, z) = (root.join("A.java"), root.join("Z.java"));
        std::fs::write(&z, "class Same { int z; }").unwrap();
        let mut state = state_over(&root);
        open(&mut state, &z, "class Same { int z; }");
        let z_file = state.workspace.vfs.lookup(&z).unwrap();

        std::fs::write(&a, "class Same { int a; }").unwrap();
        sync(&mut state, &a, ChangeKind::Created);
        let a_file = state.workspace.vfs.lookup(&a).unwrap();
        assert_eq!(members(&state), [z_file, a_file], "A waits at the end");
        assert!(state.refresh.is_pending());
        state.refresh.settle();

        reconcile_now(&mut state);
        assert_eq!(members(&state), [a_file, z_file]);
        assert!(state.refresh.is_pending(), "the reorder went unreported");
    }

    /// A discovery begun before a reload replaced the database is of the
    /// old one, so its result is dropped.
    #[tokio::test]
    async fn a_discovery_of_an_earlier_generation_is_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("A.java"), "class A {}").unwrap();
        let mut state = state_over(&root);
        let stale = state.workspace.watch.generation();
        let added = root.join("B.java");
        std::fs::write(&added, "class B {}").unwrap();
        sync(&mut state, &added, ChangeKind::Created);
        let discovery = Discovery::of(&state.roots, &state.workspace.vfs.disk_reader());
        state.workspace.watch.invalidate();
        state.workspace.membership.forget();
        let before = members(&state);
        discovered(
            &mut state,
            Discovered {
                generation: stale,
                discovery,
            },
        );
        assert_eq!(members(&state), before);
    }

    #[tokio::test]
    async fn noop_discovered_membership_preserves_internal_changes_and_diagnostic_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("A.java");
        std::fs::write(&path, "class A {}").unwrap();
        let mut state = state_over(&root);
        let file = state.workspace.vfs.lookup(&path).unwrap();
        let source = state.workspace.db.lookup_file(file).unwrap();
        let report = vlie_analysis::UnitReport {
            unit: source,
            partial: false,
            capped: false,
            diagnostics: std::sync::Arc::from([]),
            elapsed: std::time::Duration::ZERO,
        };
        let level = state.workspace.db.availability();
        assert!(state.workspace.diagnostics.lock().insert_report(
            &state.workspace.db,
            &report,
            level
        ));
        let internal_before = state.workspace.internal_changes;
        let mutations_before = state.workspace.db_mutations;

        reconcile_now(&mut state);

        assert_eq!(state.workspace.internal_changes, internal_before);
        assert_eq!(state.workspace.db_mutations, mutations_before);
        assert!(
            state
                .workspace
                .diagnostics
                .lock()
                .get(file, level)
                .is_some(),
            "no-op membership discovery must preserve the diagnostic cache"
        );
    }
}
