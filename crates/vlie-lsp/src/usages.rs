// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Background usage collection (SPC-0300) reads current archives and
//! resolves missing lists only for open files on a snapshot after indexing,
//! document opens and closes, and saves. It writes saved open-file lists
//! back and installs the summed `CompletionStats` input on the main loop,
//! so each completion request reads counts of its own revision without waiting.
//! Edits schedule collection on the diagnostic debounce so a client that
//! never saves still gets fresh counts (REQ-3988).

use std::path::PathBuf;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use salsa::Setter;
use vlie_common::FileId;
use vlie_salsa::{CompletionStats, UsageCounts, VlieDatabase};
use vlie_store::Store;
use vlie_vfs::{DiskRead, DiskReader, Vfs};

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

/// The workspace stores the collection writes the usage lists back to, and
/// where the latest collection stands.
#[derive(Default)]
pub struct Collector {
    /// Each workspace folder's store, with the files indexed under it.
    stores: Vec<WorkspaceStore>,
    collection: Collection,
}

/// The files and store of one indexed workspace folder.
#[derive(Clone)]
struct WorkspaceStore {
    root: PathBuf,
    store: Arc<Store>,
    files: Vec<FileId>,
}

/// Folder membership and editor overlays for a write on the analysis pool.
/// The main loop supplies paths and IDs. Only the worker reads disk and Salsa.
pub(crate) struct IndexWrite {
    stores: Vec<WorkspaceStore>,
    reader: DiskReader,
    overlays: Vec<(PathBuf, Vec<FileId>)>,
}

impl IndexWrite {
    pub(crate) fn new(state: &ServerState) -> Self {
        Self {
            // The main loop can install another scan while this job runs.
            stores: state.usages.stores.clone(),
            reader: state.vfs.disk_reader(),
            overlays: state
                .open
                .values()
                .map(|doc| {
                    (
                        state.vfs.file_path(doc.file).to_path_buf(),
                        state.vfs.ids_of(doc.file),
                    )
                })
                .collect(),
        }
    }

    fn open_views(&self) -> FxHashSet<FileId> {
        self.overlays
            .iter()
            .flat_map(|(_, views)| views.iter().copied())
            .collect()
    }

    pub(crate) fn persist(&self, db: &VlieDatabase) {
        let mut unsaved = FxHashSet::default();
        // Whether every unsaved buffer declares what its saved text does, so
        // the workspace declaration fingerprint is the one the saved files
        // alone give, which the next start computes.
        let mut declarations_saved = true;
        for (path, views) in &self.overlays {
            let saved = match self.reader.read(path) {
                Ok(DiskRead::Loaded { hash, content, .. }) => Some((hash, content)),
                _ => None,
            };
            for &id in views {
                let Some(file) = db.lookup_file(id) else {
                    continue;
                };
                if saved
                    .as_ref()
                    .is_some_and(|(hash, _)| *hash == file.content_hash(db))
                {
                    continue;
                }
                unsaved.insert(id);
                declarations_saved &= saved.as_ref().is_some_and(|(_, text)| {
                    vlie_service::declarations::declaration_hash_of_text(
                        file.path(db),
                        text,
                        file.language(db),
                    ) == vlie_service::declarations::file_declaration_hash(db, file)
                });
            }
        }
        let indexes = vlie_service::content_indexes();
        let open = self.open_views();
        let usage = [vlie_def::persist::erased::<vlie_service::usages::UsageIndex>()];
        for folder in &self.stores {
            let files: Vec<_> = folder
                .files
                .iter()
                .filter(|id| !unsaved.contains(*id))
                .filter_map(|&id| db.lookup_file(id))
                .collect();
            let result = vlie_def::persist::persist(db, &folder.store, &files, &indexes).and_then(
                |written| {
                    if !declarations_saved {
                        return Ok(written);
                    }
                    let files: Vec<_> = files
                        .into_iter()
                        .filter(|file| open.contains(&file.file_id(db)))
                        .collect();
                    vlie_def::persist::persist(db, &folder.store, &files, &usage)
                        .map(|usages| written + usages)
                },
            );
            match result {
                Ok(written) => tracing::debug!(written, "workspace indexes flushed"),
                Err(error) => tracing::warn!(%error, "workspace index flush failed"),
            }
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
enum Collection {
    /// None runs: none started, or the latest delivered its counts.
    #[default]
    Idle,
    /// The latest runs, and no edit landed since it started.
    Running,
    /// An edit requires a collection after the debounce, whether or not a
    /// collection was running.
    Pending,
}

impl Collector {
    /// Whether this workspace has any mapped indexes to reclaim.
    pub(crate) fn has_stores(&self) -> bool {
        !self.stores.is_empty()
    }

    /// Let the kernel reclaim workspace index pages before evicting memos.
    pub(crate) fn release_pages(&self) {
        for folder in &self.stores {
            folder.store.release_pages();
        }
    }

    /// Forget every store, before the workspace is indexed again, which
    /// collects once it ends.
    pub(crate) fn clear(&mut self) {
        self.stores.clear();
        self.collection = Collection::Idle;
    }

    /// Match the same canonical paths as the workspace scan, even if a
    /// watcher and the editor reach the folder through different links.
    pub(crate) fn track(&mut self, vfs: &Vfs, file: FileId) {
        let path = vfs.file_path(file);
        for folder in &mut self.stores {
            if path.starts_with(&folder.root) && !folder.files.contains(&file) {
                folder.files.push(file);
            }
        }
    }

    /// Remember the folder whose saved content and open-file usage indexes are persisted.
    pub(crate) fn add_store(
        &mut self,
        root: &std::path::Path,
        store: Arc<Store>,
        files: Vec<FileId>,
    ) {
        self.stores.push(WorkspaceStore {
            root: Vfs::canonical_path(root),
            store,
            files,
        });
    }

    /// Whether the latest collection runs, so its snapshot may come back.
    pub(crate) fn is_running(&self) -> bool {
        self.collection == Collection::Running
    }

    /// An edit requires fresh counts once edits pause.
    pub(crate) fn edited(&mut self) {
        self.collection = Collection::Pending;
    }
}

/// A collection finished with these counts, and with what each folder's
/// store holds now for the files whose handles lacked a table.
struct UsageCollected(Arc<UsageCounts>, Vec<Refreshed>);

/// The probe of one folder's store after a collection wrote to it.
struct Refreshed {
    store: Arc<Store>,
    files: Vec<FileId>,
    presence: vlie_def::persist::Presence,
}

impl IndexWrite {
    /// Collect counts and persist indexes on the worker's snapshot.
    fn collect(&self, snapshot: &VlieDatabase) -> UsageCollected {
        // Subtype warmup walks every item tree. Keep fully persisted
        // workspaces lazy until a hierarchy request actually needs them.
        if self.stores.is_empty()
            || self.stores.iter().any(|folder| {
                folder.files.iter().any(|&id| {
                    snapshot
                        .lookup_file(id)
                        .is_some_and(|file| file.persisted(snapshot).is_none())
                })
            })
        {
            vlie_service::hierarchy::warm_subtypes(snapshot);
        }
        let open = self.open_views();
        let counts = vlie_service::usages::usage_counts_for(snapshot, |file| {
            open.contains(&file.file_id(snapshot))
        });
        self.persist(snapshot);
        UsageCollected(Arc::new(counts), self.refreshed(snapshot))
    }

    /// Probe each folder's store for the files whose handle misses a table
    /// the collection may have written, on the job's thread, so the main
    /// loop only attaches the result (REQ-6049).
    fn refreshed(&self, db: &VlieDatabase) -> Vec<Refreshed> {
        let indexes = vlie_service::workspace_indexes();
        let content_indexes = vlie_service::content_indexes();
        let open = self.open_views();
        self.stores
            .iter()
            .map(|folder| {
                let (files, sources): (Vec<FileId>, Vec<_>) = folder
                    .files
                    .iter()
                    .filter_map(|&id| Some((id, db.lookup_file(id)?)))
                    .filter(|&(id, file)| {
                        !file.persisted(db).is_some_and(|handle| {
                            handle.content_hash == file.content_hash(db)
                                && content_indexes
                                    .iter()
                                    .all(|index| handle.has_table(index.table().bit()))
                                && (!open.contains(&id)
                                    || handle.has_table(vlie_store::Table::Usage.bit()))
                        })
                    })
                    .unzip();
                let presence = vlie_def::persist::probe(db, &folder.store, &sources, &indexes);
                Refreshed {
                    store: folder.store.clone(),
                    files,
                    presence,
                }
            })
            .collect()
    }
}

/// Start a collection on a snapshot of the current revision. Edits schedule
/// a new collection through the debounce or save. An internal change retries
/// on the newer revision.
pub(crate) fn collect(state: &mut ServerState) {
    if state.db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return;
    }
    state.usages.collection = Collection::Running;
    let reruns = crate::executor::Reruns::AFTER_INTERNAL;
    crate::executor::spawn_prepared(state, "usage collection", reruns, |state| {
        let write = IndexWrite::new(state);
        move |snapshot: &VlieDatabase| write.collect(snapshot)
    });
}

/// Collect fresh open-file usages once the diagnostic debounce settles.
pub(crate) fn edits_paused(state: &mut ServerState) {
    if state.usages.collection == Collection::Pending {
        collect(state);
    }
}

/// Install a delivered result only when its revision is still wanted.
fn deliver(state: &mut ServerState, UsageCollected(counts, refreshed): UsageCollected) -> bool {
    if state.usages.collection != Collection::Running {
        return false;
    }
    state.usages.collection = Collection::Idle;
    let attachments: Vec<_> = refreshed
        .into_iter()
        .filter_map(|refreshed| {
            if !state
                .usages
                .stores
                .iter()
                .any(|folder| Arc::ptr_eq(&folder.store, &refreshed.store))
            {
                return None;
            }
            let files: Vec<_> = refreshed
                .files
                .iter()
                .filter_map(|&id| state.db.lookup_file(id))
                .filter(|&file| refreshed.presence.needs_attach(&state.db, file))
                .collect();
            (!files.is_empty()).then_some((refreshed.store, files, refreshed.presence))
        })
        .collect();
    let counts_changed = state
        .db
        .completion_stats()
        .is_none_or(|stats| stats.counts(&state.db) != &counts);
    if !counts_changed && attachments.is_empty() {
        return true;
    }
    state.internal_change();
    state.before_db_mutation(Update::UsageCounts);
    for (store, files, presence) in attachments {
        vlie_def::persist::attach(&mut state.db, &store, &files, &presence);
    }
    if counts_changed {
        match state.db.completion_stats() {
            Some(stats) => {
                stats.set_counts(&mut state.db).to(counts);
            }
            None => {
                let stats = CompletionStats::new(&state.db, counts);
                state.db.set_completion_stats(stats);
            }
        }
    }
    // Evict full CST and HIR body memos while the database is already mutable.
    state.db.gc_sweep();
    crate::refresh::request(state, crate::refresh::Cause::UsagesCollected);
    true
}

/// Register the collection's result, the latest collection's alone.
pub fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job_if::<UsageCollected>(router, deliver);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An edit schedules fresh counts after the debounce, whether or not a
    /// collection was running (REQ-3988).
    #[test]
    fn an_edit_schedules_collection_after_the_pause() {
        let mut collector = Collector::default();
        collector.edited();
        assert_eq!(collector.collection, Collection::Pending);
        collector.collection = Collection::Running;
        collector.edited();
        assert_eq!(collector.collection, Collection::Pending);
        collector.edited();
        assert_eq!(collector.collection, Collection::Pending);
        collector.clear();
        assert_eq!(collector.collection, Collection::Idle);
    }

    #[tokio::test]
    async fn a_finished_collection_after_an_edit_leaves_the_debounce_pending() {
        let mut state = ServerState::for_test();
        state
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        state.usages.collection = Collection::Running;
        state.usages.edited();
        let before = state.internal_changes;
        assert!(!deliver(
            &mut state,
            UsageCollected(Arc::new(UsageCounts::default()), vec![])
        ));
        assert!(state.db.completion_stats().is_none());
        assert_eq!(state.internal_changes, before);
        assert_eq!(state.usages.collection, Collection::Pending);
        let jobs = state.jobs.started("usage collection");
        edits_paused(&mut state);
        assert_eq!(state.jobs.started("usage collection"), jobs + 1);
        assert_eq!(state.usages.collection, Collection::Running);
    }

    #[tokio::test]
    async fn unchanged_usage_counts_do_not_change_the_database_revision() {
        let mut state = ServerState::for_test();
        let counts = Arc::new(UsageCounts::default());
        let stats = CompletionStats::new(&state.db, counts.clone());
        state.db.set_completion_stats(stats);
        state.usages.collection = Collection::Running;
        let before = (state.internal_changes, state.db_mutations);
        assert!(deliver(&mut state, UsageCollected(counts, vec![])));
        assert_eq!((state.internal_changes, state.db_mutations), before);
        assert_eq!(state.usages.collection, Collection::Idle);
    }

    /// Only User is a collection target. Its omitted-return dependency can
    /// require the full CST, while an explicit return type needs only the header.
    #[tokio::test]
    async fn open_kotlin_usage_collection_reads_implicit_return_dependencies() {
        use crate::idle::tests::{full_parses, log_queries};
        use crate::server::OpenDocument;

        for (callee, expected_parses) in [
            ("class K { fun f(): Int { return 1 } }", 1),
            ("class K { fun f() = 1 }", 2),
        ] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("User.kt");
            let text = "class User { fun g(k: K) { k.f() } }";
            std::fs::write(&path, "class User { fun g(k: K) {} }").unwrap();
            std::fs::write(root.path().join("K.kt"), callee).unwrap();
            std::fs::write(
                root.path().join("Unrelated.java"),
                "class Unrelated { int f() { return 1; } }",
            )
            .unwrap();
            let mut state = ServerState::for_test();
            let report =
                vlie_workspace::bootstrap_workspace(&mut state.db, &mut state.vfs, root.path());
            state
                .db
                .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
            let store = vlie_def::persist::open_workspace_store(
                root.path(),
                &vlie_service::workspace_indexes(),
            )
            .unwrap();
            state
                .usages
                .add_store(root.path(), store, report.files_indexed);
            let file = state.vfs.lookup(&path).unwrap();
            let source = state.db.lookup_file(file).unwrap();
            source.set_content(&mut state.db).to(Arc::from(text));
            source
                .set_content_hash(&mut state.db)
                .to(vlie_common::ContentHash::of(text));
            state.vfs.set_overlay(file, text);
            state
                .open
                .insert(path.clone(), OpenDocument { file, version: 1 });
            let logs = log_queries(&mut state);
            let UsageCollected(counts, _) = IndexWrite::new(&state).collect(&state.db);
            assert_eq!(counts.overall.get("K#f()"), Some(&1), "{callee}");
            assert_eq!(
                logs.lock()
                    .as_ref()
                    .unwrap()
                    .iter()
                    .filter(|event| event.contains("file_usages("))
                    .count(),
                1,
                "{callee}"
            );
            assert_eq!(full_parses(&logs), expected_parses, "{callee}");
            // The unsaved overlay has no usage archive. Closing it restores the
            // saved text and removes its usage counts from the next collection.
            state.did_close(gen_lsp_types::DidCloseTextDocumentParams {
                text_document: gen_lsp_types::TextDocumentIdentifier {
                    uri: crate::uri::from_path(&path),
                },
            });
            assert!(state.open.is_empty());
            let UsageCollected(closed, _) = IndexWrite::new(&state).collect(&state.db);
            assert!(closed.overall.is_empty());
            assert_eq!(full_parses(&logs), 0);
        }
    }
}
