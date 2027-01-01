// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP workspace usage collection, persisted file membership, and writeback.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Usage collection retires only closed sources and maintains writeback order. | concurrency or cancellation | REQ-0773 | `tests/crates/vlie-lsp-tests/tests/it/session_usage_contracts.rs::review_usage_store_membership_tracks_and_retires_in_order` |

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use salsa::Setter;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use vlie_core::FileId;
use vlie_item_tree::persist::CheckoutStore;
use vlie_lsp_scheduling::revisions::SnapshotVersion;
use vlie_salsa::{CompletionStats, UsageCounts, VlieDatabase};
use vlie_vfs::Vfs;

pub mod permits;
mod turns;
pub mod write_back;
use turns::Turns;
pub use write_back::IndexWrite;

/// The workspace stores the collection writes the usage lists back to, and
/// where the latest collection stands.
#[derive(Default)]
pub struct Collector {
    /// Each workspace folder's store, with the files indexed under it.
    stores: Vec<WorkspaceStore>,
    collection: Collection,
    /// The gate one collection at a time passes, whatever its folders.
    local_gate: Arc<Mutex<()>>,
    turns: Arc<Turns>,
}

/// The files and store of one indexed workspace folder.
struct WorkspaceStore {
    root: PathBuf,
    store: Arc<CheckoutStore>,
    files: StoreFiles,
}

/// Live file membership with insertion order for writeback. The hash map
/// makes repeated arrivals cheap, and the ordered map removes a retired ID
/// without shifting all the still-live IDs.
#[derive(Default)]
pub struct StoreFiles {
    positions: FxHashMap<FileId, u64>,
    ordered: BTreeMap<u64, FileId>,
}

impl StoreFiles {
    /// Number of tracked file IDs.
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    /// Whether no file remains tracked.
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Allocation capacity of the membership index for churn assertions.
    #[cfg(feature = "test-utils")]
    pub fn position_capacity(&self) -> usize {
        self.positions.capacity()
    }

    /// Track a file without disturbing its insertion order.
    pub fn insert(&mut self, file: FileId) {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.positions.entry(file) {
            let position = self
                .ordered
                .last_key_value()
                .map_or(0, |(&last, _)| last + 1);
            self.ordered.insert(position, file);
            entry.insert(position);
        }
    }

    /// Retire a file and reclaim excess membership capacity.
    pub fn remove(&mut self, file: FileId) {
        if let Some(position) = self.positions.remove(&file) {
            self.ordered.remove(&position);
            // Return high-water capacity after a deletion burst. Geometric
            // shrinking keeps total allocation work proportional to churn.
            if self.positions.capacity() > 64
                && self.positions.len().saturating_mul(4) < self.positions.capacity()
            {
                self.positions.shrink_to_fit();
            }
        }
    }

    /// The files in original insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &FileId> {
        self.ordered.values()
    }
}

impl FromIterator<FileId> for StoreFiles {
    fn from_iter<T: IntoIterator<Item = FileId>>(files: T) -> Self {
        let mut membership = Self::default();
        for file in files {
            membership.insert(file);
        }
        membership
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Collection {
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
    /// A collection settled with no more work pending.
    pub fn finished(&mut self) {
        self.collection = Collection::Idle;
    }

    /// Ordered live file IDs of each attached workspace store.
    pub fn store_memberships(&self) -> impl Iterator<Item = &StoreFiles> {
        self.stores.iter().map(|folder| &folder.files)
    }

    /// The current collection state.
    pub fn collection(&self) -> Collection {
        self.collection
    }

    /// Mark a newly admitted collection as running.
    pub fn begin(&mut self) {
        self.collection = Collection::Running;
    }

    /// The first store and its file membership for contention tests.
    #[cfg(feature = "test-utils")]
    pub fn first_store_for_test(&self) -> (Arc<CheckoutStore>, Vec<FileId>) {
        let folder = &self.stores[0];
        (folder.store.clone(), folder.files.iter().copied().collect())
    }

    /// A live probe of a write waiting on or working in the store.
    #[cfg(feature = "test-utils")]
    pub fn writing_probe(&self) -> impl Fn() -> bool + Send + Sync + 'static {
        let turns = self.turns.clone();
        move || turns.is_writing()
    }

    /// Whether this workspace has any mapped indexes to reclaim.
    pub fn has_stores(&self) -> bool {
        !self.stores.is_empty()
    }

    /// Let the kernel reclaim workspace index pages before evicting memos.
    pub fn release_pages(&self) {
        for folder in &self.stores {
            folder.store.release_pages();
        }
    }

    /// Forget every store, before the workspace is indexed again, which
    /// collects once it ends.
    pub fn clear(&mut self) {
        self.stores.clear();
        self.collection = Collection::Idle;
    }

    /// Match the same canonical paths as the workspace scan, even if a
    /// watcher and the editor reach the folder through different links.
    pub fn track(&mut self, vfs: &Vfs, file: FileId) {
        let path = vfs.file_path(file);
        for folder in &mut self.stores {
            if path.starts_with(&folder.root) {
                folder.files.insert(file);
            }
        }
    }

    /// Drop retired files from every store they belonged to. A rejected
    /// arrival names a physical file, so consider all its compilation views.
    /// A still-live input or an editor overlay retains its membership.
    pub fn retire(
        &mut self,
        db: &VlieDatabase,
        vfs: &Vfs,
        summary: &vlie_workspace::ChangeSummary,
    ) {
        let retired = summary
            .removed
            .iter()
            .copied()
            .chain(summary.rejected.iter().flat_map(|&file| vfs.ids_of(file)));
        for file in retired {
            if db.lookup_file(file).is_none() && !vfs.has_overlay(file) {
                for folder in &mut self.stores {
                    folder.files.remove(file);
                }
            }
        }
    }

    /// Remember the folder whose saved content and open-file usage indexes are persisted.
    pub fn add_store(
        &mut self,
        root: &std::path::Path,
        store: Arc<CheckoutStore>,
        files: Vec<FileId>,
    ) {
        self.stores.push(WorkspaceStore {
            root: Vfs::canonical_path(root),
            store,
            files: files.into_iter().collect(),
        });
    }

    /// Whether the latest collection runs, so its snapshot may come back.
    pub fn is_running(&self) -> bool {
        self.collection == Collection::Running
    }

    /// Whether an edit left a collection to start once edits pause.
    pub fn is_pending(&self) -> bool {
        self.collection == Collection::Pending
    }

    /// An edit requires fresh counts once edits pause.
    pub fn edited(&mut self) {
        self.collection = Collection::Pending;
    }
}

/// What a finished collection found.
pub struct UsageCollected {
    /// Summed usage counts of the completed collection.
    pub counts: Arc<UsageCounts>,
    /// What each folder's store holds now for the files whose handles don't
    /// tell it.
    pub refreshed: Vec<Refreshed>,
    /// The revision both are of.
    pub revision: SnapshotVersion,
}

/// The probe of one folder's store after a collection wrote to it.
pub struct Refreshed {
    store: Arc<CheckoutStore>,
    /// The files probed, and whether the collection wrote a value of each.
    /// What was read through the handle of such a file is outdated even when
    /// the store holds the same tables again.
    files: Vec<(FileId, bool)>,
    presence: vlie_item_tree::persist::Presence,
}

/// A current usage result prepared for installation on the writer.
pub struct UsageInstallation {
    counts: Arc<UsageCounts>,
    counts_changed: bool,
    attachments: Vec<(
        Arc<CheckoutStore>,
        Vec<vlie_salsa::SourceFile>,
        vlie_item_tree::persist::Presence,
    )>,
}

impl UsageInstallation {
    /// Whether installing the delivered result would change an input.
    pub fn changed(&self) -> bool {
        self.counts_changed || !self.attachments.is_empty()
    }

    /// Apply the already prepared result to the same writer revision.
    pub fn install(self, db: &mut VlieDatabase) {
        for (store, files, presence) in self.attachments {
            vlie_item_tree::persist::attach(db, &store, &files, &presence);
        }
        if self.counts_changed {
            match db.completion_stats() {
                Some(stats) => {
                    stats.set_counts(db).to(self.counts);
                }
                None => {
                    let stats = CompletionStats::builder(self.counts)
                        .durability(vlie_salsa::Durability::MEDIUM)
                        .new(db);
                    db.set_completion_stats(stats);
                }
            }
        }
        db.gc_sweep();
    }
}

impl Collector {
    /// Prepare a result of the current revision for installation. The writer
    /// determines whether its revision is still current before calling this.
    pub fn prepare_installation(
        &mut self,
        db: &VlieDatabase,
        collected: UsageCollected,
    ) -> UsageInstallation {
        self.finished();
        let UsageCollected {
            counts, refreshed, ..
        } = collected;
        let attachments = refreshed
            .into_iter()
            .filter_map(|refreshed| {
                if !self
                    .stores
                    .iter()
                    .any(|folder| Arc::ptr_eq(&folder.store, &refreshed.store))
                {
                    return None;
                }
                let files: Vec<_> = refreshed
                    .files
                    .iter()
                    .filter_map(|&(id, rewritten)| Some((db.lookup_file(id)?, rewritten)))
                    .filter(|&(file, rewritten)| {
                        rewritten || refreshed.presence.needs_attach(db, file)
                    })
                    .map(|(file, _)| file)
                    .collect();
                (!files.is_empty()).then_some((refreshed.store, files, refreshed.presence))
            })
            .collect();
        let counts_changed = db
            .completion_stats()
            .is_none_or(|stats| stats.counts(db) != &counts);
        UsageInstallation {
            counts,
            counts_changed,
            attachments,
        }
    }
}
