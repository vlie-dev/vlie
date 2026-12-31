// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bringing the workspace into line with the disk after a change the
//! client's watchers, the server's own watcher, the background scanner or a
//! file operation reports (SPC-0140, SPC-0266).
//!
//! Every change of one report is validated against the VFS, as the change
//! pipeline validates the server's own watcher's, and applied to the
//! database in one batch, so a file is classified by whether the workspace
//! held it before the report, and dependents refresh once. A file the
//! workspace doesn't hold joins it at once, and a report that brings one or
//! takes one away then leaves the membership to a discovery of the
//! folders, which runs off the main loop and is applied when the latest one
//! of the current watch generation ends.
//!
//! The main loop reads only the files a report names. A directory to
//! rescan, as the server's watcher reports each root after an error, is
//! walked and read on a background job, and its result is applied when the
//! latest rescan of the current watch generation ends (REQ-6049).

use std::path::{Path, PathBuf};

use vlie_salsa::{Db as _, FileId};
use vlie_vfs::{ChangeKind, DiskValidation, FileDurability, RawFileEvent};
use vlie_workspace::Discovery;

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

mod command;
mod rescan;

pub(crate) use command::refresh_for_command;
pub(crate) use rescan::OperationWait;

/// What waits for work off the main loop: the files a discovery of the
/// folders places or rejects, and the directories a rescan reads.
#[derive(Default)]
pub(crate) struct Membership {
    /// The files that arrived on disk, or an editor closed, outside the
    /// workspace, and the members a discovery no longer selects that an
    /// editor holds.
    arrived: Vec<FileId>,
    /// Whether the latest membership discovery has yet to deliver.
    discovery_pending: bool,
    /// The directories a rescan reads off the main loop.
    rescans: rescan::Rescans,
}

impl Membership {
    /// Forget everything that waits, as a reload does with the database it
    /// was of.
    pub(crate) fn forget(&mut self) {
        self.arrived.clear();
        self.discovery_pending = false;
        self.rescans.forget();
    }

    /// Whether a discovery or file-operation stage must settle before a
    /// finite or shutdown turn takes its snapshot.
    pub(crate) fn discovery_pending(&self) -> bool {
        self.discovery_pending || self.rescans.required()
    }

    pub(crate) fn begin_file_operations(&mut self) {
        self.rescans.require_operations();
    }

    pub(crate) fn wait_for_file_operations(&self) -> Option<OperationWait> {
        self.rescans.wait_for_operations()
    }

    /// Whether `file` waits for a discovery to place or reject it.
    pub(crate) fn waits_for(&self, file: FileId) -> bool {
        self.arrived.contains(&file)
    }
}

/// A discovery of the folders, made off the main loop under watch
/// generation `generation`.
struct Discovered {
    generation: u64,
    discovery: Discovery,
}

/// Bring every source file the changes affect into line with the disk, in
/// one batch: each change names a file or a whole directory, as a file
/// watcher, a file operation or a rename reports it.
///
/// [`vlie_vfs::Vfs::validate_disk_events`] collapses the changes to one per
/// file, so a rename chain reads each path once, skips an open document,
/// which keeps its editor text, and reads only what the workspace's
/// exclusions admit. Members take their new text at once, and arrivals
/// join the workspace at once, as [`vlie_workspace::place_arrivals`] places
/// them, so every result computed next reflects them (REQ-9868); the
/// discovery [`reconcile_later`] starts then places them as a fresh
/// bootstrap does, rejects those it leaves out and brings back what a
/// removal displaced.
///
/// A created directory names a whole tree to walk and read, so it is left
/// to [`rescan::later`] and the main loop reads none of it (REQ-6049).
pub(crate) fn sync_paths(
    state: &mut ServerState,
    changes: impl IntoIterator<Item = (PathBuf, ChangeKind)>,
) {
    let events: Vec<RawFileEvent> = changes
        .into_iter()
        .map(|(path, kind)| RawFileEvent { path, kind })
        .collect();
    let is_directory =
        |event: &RawFileEvent| event.kind == ChangeKind::Created && event.path.is_dir();
    // A file-operation notification is one transaction. If a directory
    // needs a walk, keep its deletions and creations together, including
    // subsequent reports received before the stage lands.
    if state.workspace.membership.rescans.required()
        && (state.workspace.membership.rescans.in_flight() || events.iter().any(is_directory))
    {
        rescan::later(state, events);
        return;
    }
    let (rescans, events): (Vec<_>, Vec<_>) = events.into_iter().partition(is_directory);
    let mut result = Ok(());
    if !events.is_empty() {
        state
            .workspace
            .membership
            .rescans
            .settle(events.iter().map(|event| event.path.as_path()));
        let validated = state
            .workspace
            .vfs
            .validate_disk_events(&events, |_| FileDurability::Medium);
        result = operation_result(&validated);
        apply(state, validated);
    }
    if rescans.is_empty() {
        finish_operations(state, result);
    } else {
        rescan::later(state, rescans);
    }
}

/// A failed source read cannot establish a complete result for a request
/// waiting on the file operation.
fn operation_result(validated: &DiskValidation) -> Result<(), String> {
    if let Some(path) = validated.unread.first() {
        Err(format!(
            "could not read {}; retry after workspace discovery",
            path.display()
        ))
    } else {
        Ok(())
    }
}

fn finish_operations(state: &mut ServerState, result: Result<(), String>) {
    if state.workspace.membership.rescans.finish_operations(result) {
        crate::executor::resume_waiting(state);
    }
}

/// Record paths to retry when a disk validation could not read them.
pub(super) fn record_unread(state: &mut ServerState, validated: &mut DiskValidation) {
    if let Some(first) = validated.unread.first() {
        crate::window::log_error(
            &state.client,
            format!(
                "could not read {} changed paths (first: {}); \
                 workspace discovery will retry unread paths",
                validated.unread.len(),
                first.display()
            ),
        );
        state
            .workspace
            .layout
            .record_unread(std::mem::take(&mut validated.unread));
    }
}

/// Apply what a report's validation changed to the database, in one batch.
fn apply(state: &mut ServerState, mut validated: DiskValidation) {
    record_unread(state, &mut validated);
    let Some(summary) = apply_changes(state, validated) else {
        return;
    };
    if summary.needs_reconcile() {
        reconcile_later(state, summary.arrived);
    }
    state.refresh_published_sibling_bases();
    crate::delivery::files_changed(state);
}

fn apply_changes(
    state: &mut ServerState,
    validated: DiskValidation,
) -> Option<vlie_workspace::ChangeSummary> {
    if validated.changes.is_empty() {
        return None;
    }
    for change in &validated.changes {
        let path = state.workspace.vfs.file_path(change.file).to_path_buf();
        state.synced_from_disk(&path);
    }
    state.internal_change();
    state.before_db_mutation(Update::Disk);
    let summary = vlie_workspace::apply_disk_changes(
        &mut state.workspace.db,
        &state.workspace.vfs,
        validated.changes,
    );
    if summary.needs_reconcile() {
        for file in vlie_workspace::place_arrivals(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            &summary.arrived,
        ) {
            state.workspace.usages.track(&state.workspace.vfs, file);
        }
    }
    state
        .workspace
        .usages
        .retire(&state.workspace.db, &state.workspace.vfs, &summary);
    Some(summary)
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

/// Apply the latest discovery, unless a reload replaced the database since
/// it began: place each selected file the workspace lacks, retire each
/// member it no longer selects, reject each waiting file it leaves out, and
/// list the members in bootstrap's order (SPC-0150). Whatever it changes,
/// a file's membership, the order of the list or a file's metadata, stales
/// what the client shows, so each asks for a refresh (REQ-9857, REQ-9927).
fn discovered(
    state: &mut ServerState,
    Discovered {
        generation,
        discovery,
    }: Discovered,
) -> Vec<PathBuf> {
    if generation != state.workspace.watch.generation() {
        return Vec::new();
    }
    state.workspace.membership.discovery_pending = false;
    let arrived = std::mem::take(&mut state.workspace.membership.arrived);
    state.internal_change();
    state.before_db_mutation(Update::Disk);
    let mut summary = vlie_workspace::reconcile_membership(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &discovery,
        &arrived,
    );
    state.workspace.layout = discovery.into_layout();
    state.workspace.membership.arrived = std::mem::take(&mut summary.arrived);
    state
        .workspace
        .usages
        .retire(&state.workspace.db, &state.workspace.vfs, &summary);
    for &file in &summary.added {
        state.workspace.usages.track(&state.workspace.vfs, file);
    }
    state.refresh_published_sibling_bases();
    if summary.changed_membership() || !summary.rejected.is_empty() {
        crate::delivery::files_changed(state);
    }
    summary.unread
}

/// Register the handlers of the membership discoveries' and the rescans'
/// results.
pub(crate) fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<Option<Discovered>>(router, |state, result| {
        if let Some(result) = result {
            let unread = discovered(state, result);
            state.workspace.layout.record_unread(unread);
        } else {
            state.workspace.membership.discovery_pending = false;
        }
        crate::executor::resume_waiting(state);
    });
    rescan::register(router);
}

/// Whether `path` names a Java or Kotlin source file.
pub(crate) fn is_source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("java" | "kt" | "kts")
    )
}

/// Whether `path` names a Gradle, Maven, or Bazel build input file.
pub(crate) fn is_build_file(path: &Path) -> bool {
    vlie_project::is_build_input(path)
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
    use crate::workspace::files_changed;

    #[test]
    fn build_files_and_sources_are_told_apart() {
        assert!(is_build_file(Path::new("/w/app/build.gradle.kts")));
        assert!(is_build_file(Path::new("/w/pom.xml")));
        assert!(is_build_file(Path::new("/w/MODULE.bazel")));
        assert!(is_build_file(Path::new("/w/WORKSPACE.bazel")));
        assert!(is_build_file(Path::new("/w/WORKSPACE")));
        assert!(is_build_file(Path::new("/w/app/BUILD.bazel")));
        assert!(is_build_file(Path::new("/w/app/BUILD")));
        assert!(is_build_file(Path::new("/w/tools/defs.bzl")));
        assert!(!is_build_file(Path::new("/w/App.java")));
        // Gradle makes this directory at every build (REQ-9824).
        assert!(!is_build_file(Path::new("/w/.gradle")));
        assert!(is_build_file(Path::new("/w/app/other.gradle")));
        assert!(is_source(Path::new("/w/App.kt")));
    }

    pub(super) fn state_over(root: &Path) -> ServerState {
        let mut state = ServerState::for_test();
        state.roots = vec![root.to_path_buf()];
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root,
        );
        state
    }

    pub(super) fn sync(state: &mut ServerState, path: &Path, kind: ChangeKind) {
        sync_paths(state, [(path.to_path_buf(), kind)]);
    }

    fn members(state: &ServerState) -> Vec<FileId> {
        state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .to_vec()
    }

    #[test]
    fn unread_disk_events_are_retained_for_discovery() {
        let mut state = ServerState::for_test();
        let unread = PathBuf::from("src/A.kt");
        apply(
            &mut state,
            DiskValidation {
                unread: vec![unread.clone()],
                ..DiskValidation::default()
            },
        );
        assert!(
            state
                .workspace
                .layout
                .unread_paths()
                .any(|path| path == unread.as_path())
        );
    }

    /// REQ-8259, REQ-8266: a rename chain, `B` to `C` then `A` to `B`, as
    /// `workspace/didRenameFiles` reports it, reads each path once, leaves
    /// `B` with `A`'s text and `C` with `B`'s, and keeps both members, as a
    /// fresh bootstrap of the moved files gives them.
    #[tokio::test]
    async fn a_rename_chain_reaches_both_destinations() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (a, b, c) = (
            root.join("A.java"),
            root.join("B.java"),
            root.join("C.java"),
        );
        std::fs::write(&a, "class A {}").unwrap();
        std::fs::write(&b, "class B {}").unwrap();
        let mut state = state_over(&root);

        std::fs::rename(&b, &c).unwrap();
        std::fs::rename(&a, &b).unwrap();
        sync_paths(
            &mut state,
            [
                (b.clone(), ChangeKind::Deleted),
                (c.clone(), ChangeKind::Created),
                (a.clone(), ChangeKind::Deleted),
                (b.clone(), ChangeKind::Created),
            ],
        );
        reconcile_now(&mut state);

        for (path, text) in [(&b, "class A {}"), (&c, "class B {}")] {
            let file = state.workspace.vfs.lookup(path).unwrap();
            let sf = state.workspace.db.lookup_file(file).unwrap();
            assert_eq!(
                sf.content(&state.workspace.db).as_ref(),
                text,
                "{}",
                path.display()
            );
            assert!(members(&state).contains(&file));
        }
        assert!(
            state.workspace.vfs.lookup(&a).is_none_or(|f| state
                .workspace
                .db
                .lookup_file(f)
                .is_none())
        );
        let mut fresh = ServerState::for_test();
        vlie_workspace::bootstrap_workspace(
            &mut fresh.workspace.db,
            &mut fresh.workspace.vfs,
            &root,
        );
        assert_eq!(members(&state).len(), members(&fresh).len());
    }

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

    pub(super) fn open(state: &mut ServerState, path: &Path, text: &str) {
        let params = serde_json::from_value(serde_json::json!({
            "textDocument": {
                "uri": crate::uri::from_path(path),
                "languageId": "java", "version": 1, "text": text,
            }
        }))
        .unwrap();
        state.did_open(params);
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

    /// REQ-1094, REQ-8271: an mtime-only touch whose decoded content hash and
    /// undecodable record are unchanged does not mutate Salsa or trigger
    /// refreshes; a real content edit, undecodable byte change, deletion, or
    /// recreation does, and a duplicate deletion is ignored.
    #[tokio::test]
    async fn syncing_skips_unchanged_content_and_repeated_deletes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("A.java");
        std::fs::write(&path, "class A {}").unwrap();

        let mut state = state_over(&root);
        let file = state.workspace.vfs.lookup(&path).unwrap();
        assert!(!state.refresh.is_pending());
        let before_changes = state.workspace.internal_changes;

        // Mtime-only touch with identical content must not churn Salsa or refresh.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(2))
            .unwrap();
        sync(&mut state, &path, ChangeKind::Modified);
        assert_eq!(state.workspace.internal_changes, before_changes);
        assert!(!state.refresh.is_pending());

        // Real content change updates Salsa and schedules a refresh.
        std::fs::write(&path, "class A { int x; }").unwrap();
        sync(&mut state, &path, ChangeKind::Modified);
        assert_eq!(state.workspace.internal_changes, before_changes + 1);
        assert!(state.refresh.is_pending());
        assert_eq!(
            state
                .workspace
                .db
                .lookup_file(file)
                .unwrap()
                .content(&state.workspace.db)
                .as_ref(),
            "class A { int x; }"
        );

        // Changing one invalid UTF-8 byte to another keeps the same decoded
        // text (`U+FFFD`) but changes the undecodable record, so it must update Salsa.
        std::fs::write(&path, b"class A { // \xFF\n}").unwrap();
        sync(&mut state, &path, ChangeKind::Modified);
        let after_first_bad = state.workspace.internal_changes;
        std::fs::write(&path, b"class A { // \xFE\n}").unwrap();
        sync(&mut state, &path, ChangeKind::Modified);
        assert_eq!(state.workspace.internal_changes, after_first_bad + 1);

        // Deletion removes the file once; a second Deleted event is a no-op.
        std::fs::remove_file(&path).unwrap();
        sync(&mut state, &path, ChangeKind::Deleted);
        let after_delete = state.workspace.internal_changes;
        assert!(state.workspace.db.lookup_file(file).is_none());
        sync(&mut state, &path, ChangeKind::Deleted);
        assert_eq!(state.workspace.internal_changes, after_delete);

        // Recreating the file revives it in Salsa with the same stable FileId.
        std::fs::write(&path, "class A { int x; }").unwrap();
        sync(&mut state, &path, ChangeKind::Created);
        assert_eq!(state.workspace.internal_changes, after_delete + 1);
        reconcile_now(&mut state);
        assert!(state.workspace.db.lookup_file(file).is_some());
        assert!(members(&state).contains(&file));
    }

    /// REQ-8265: a client report that deletes and recreates an indexed file
    /// modifies it in one batch, and a report that holds several changes
    /// applies them as one internal change.
    #[tokio::test]
    async fn one_report_is_one_batch_classified_by_what_the_workspace_held() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let a = root.join("A.java");
        let b = root.join("B.java");
        std::fs::write(&a, "class A {}").unwrap();
        let mut state = state_over(&root);
        let file = state.workspace.vfs.lookup(&a).unwrap();
        let before = state.workspace.internal_changes;

        std::fs::write(&a, "class A { int x; }").unwrap();
        std::fs::write(&b, "class B {}").unwrap();
        files_changed(
            &mut state,
            [
                (a.clone(), ChangeKind::Deleted),
                (a, ChangeKind::Created),
                (b.clone(), ChangeKind::Created),
            ],
        );
        assert_eq!(state.workspace.internal_changes, before + 1);
        let sf = state.workspace.db.lookup_file(file).unwrap();
        assert_eq!(
            sf.content(&state.workspace.db).as_ref(),
            "class A { int x; }"
        );
        reconcile_now(&mut state);
        let b_file = state.workspace.vfs.lookup(&b).unwrap();
        assert!(state.workspace.db.lookup_file(b_file).is_some());
        let listed = state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .to_vec();
        assert!(listed.contains(&file) && listed.contains(&b_file));
    }
}
