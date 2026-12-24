// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background usage collection (ADR-0452, SPC-0300): once indexing
//! ends and after each save, the server resolves the usage lists the store
//! lacks on a snapshot, off the main loop, writes them back, and sets the
//! summed counts as the `CompletionStats` input on the main loop, so each
//! completion request reads the counts of its own revision and never waits.
//! An edit cancels a running collection, and the collection runs again once
//! edits pause, on the debounce that publishes diagnostics after an edit,
//! so a client that never saves still gets one (ADR-0763, REQ-3988).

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
        // A disk event can arrive between collection and shutdown. Its
        // usage list must be current too, or the next start resolves it again.
        // A usage list resolved against unsaved declarations would be stale
        // at the next start, so the lists already stored stay instead.
        let indexes: Vec<_> = vlie_service::workspace_indexes()
            .into_iter()
            .filter(|index| declarations_saved || index.content_only())
            .collect();
        for folder in &self.stores {
            let files: Vec<_> = folder
                .files
                .iter()
                .filter(|id| !unsaved.contains(*id))
                .filter_map(|&id| db.lookup_file(id))
                .collect();
            match vlie_def::persist::persist(db, &folder.store, &files, &indexes) {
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
    /// An edit landed while the latest ran. The edit cancelled it, and an
    /// edit is no change it runs again after, so it never delivers.
    Cancelled,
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

    /// Persist each saved file’s content and usage indexes after collection.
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

    /// A document edit landed, which cancels a running collection.
    pub(crate) fn edited(&mut self) {
        if self.collection == Collection::Running {
            self.collection = Collection::Cancelled;
        }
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
    /// Probe each folder's store for the files whose handle misses a table
    /// the collection may have written, on the job's thread, so the main
    /// loop only attaches the result (REQ-6049).
    fn refreshed(&self, db: &VlieDatabase) -> Vec<Refreshed> {
        let indexes = vlie_service::workspace_indexes();
        self.stores
            .iter()
            .map(|folder| {
                let (files, sources): (Vec<FileId>, Vec<_>) = folder
                    .files
                    .iter()
                    .filter_map(|&id| Some((id, db.lookup_file(id)?)))
                    .filter(|&(_, file)| {
                        !file.persisted(db).is_some_and(|handle| {
                            handle.content_hash == file.content_hash(db)
                                && indexes
                                    .iter()
                                    .all(|index| handle.has_table(index.table().bit()))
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

/// Start a collection on a snapshot of the current revision. An edit
/// cancels it, and [`edits_paused`] or the edit's save collects again; an
/// internal change collects again on its newer revision, since neither
/// follows it.
pub(crate) fn collect(state: &mut ServerState) {
    if state.db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return;
    }
    state.usages.collection = Collection::Running;
    let write = IndexWrite::new(state);
    let reruns = crate::executor::Reruns::AFTER_INTERNAL;
    crate::executor::spawn_job(state, "usage collection", reruns, move |snapshot| {
        // Subtype warmup walks every item tree. Keep fully persisted
        // workspaces lazy until a hierarchy request actually needs them.
        if write.stores.is_empty()
            || write.stores.iter().any(|folder| {
                folder.files.iter().any(|&id| {
                    snapshot
                        .lookup_file(id)
                        .is_some_and(|file| file.persisted(snapshot).is_none())
                })
            })
        {
            vlie_service::hierarchy::warm_subtypes(snapshot);
        }
        let counts = vlie_service::usages::usage_counts(snapshot);
        write.persist(snapshot);
        UsageCollected(Arc::new(counts), write.refreshed(snapshot))
    });
}

/// Edits paused after the last one: collect again when an edit cancelled
/// the latest collection, so the workspace's usages are collected without
/// waiting for a save (REQ-3988).
pub(crate) fn edits_paused(state: &mut ServerState) {
    if state.usages.collection == Collection::Cancelled {
        collect(state);
    }
}

/// Register the collection's result, the latest collection's alone.
pub fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<UsageCollected>(
        router,
        |state, UsageCollected(counts, refreshed)| {
            // A collection whose snapshot an edit cancelled can still deliver,
            // when it ended before the cancellation reached it.
            state.usages.collection = Collection::Idle;
            state.internal_change();
            state.before_db_mutation(Update::UsageCounts);
            for Refreshed {
                store,
                files,
                presence,
            } in refreshed
            {
                // A scan installed since the job started replaced the stores.
                if !state
                    .usages
                    .stores
                    .iter()
                    .any(|folder| Arc::ptr_eq(&folder.store, &store))
                {
                    continue;
                }
                let files: Vec<_> = files
                    .iter()
                    .filter_map(|&id| state.db.lookup_file(id))
                    .collect();
                vlie_def::persist::attach(&mut state.db, &store, &files, &presence);
            }
            match state.db.completion_stats() {
                Some(stats) => {
                    stats.set_counts(&mut state.db).to(counts);
                }
                None => {
                    let stats = CompletionStats::new(&state.db, counts);
                    state.db.set_completion_stats(stats);
                }
            }
            // Evict full CST / HIR body memos populated during background usage
            // collection while we already hold `&mut state.db` (REQ-9897).
            state.db.gc_sweep();
            crate::refresh::request(state, crate::refresh::Cause::UsagesCollected);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-3988: an edit that lands while a collection runs leaves it
    /// cancelled, for the pause after the edit to run again, and an edit
    /// with no collection running, or after one delivered, leaves none.
    #[test]
    fn an_edit_during_a_collection_leaves_it_to_run_again() {
        let mut collector = Collector::default();
        collector.edited();
        assert_eq!(collector.collection, Collection::Idle);
        collector.collection = Collection::Running;
        collector.edited();
        assert_eq!(collector.collection, Collection::Cancelled);
        collector.edited();
        assert_eq!(collector.collection, Collection::Cancelled);
        collector.clear();
        assert_eq!(collector.collection, Collection::Idle);
    }
}
