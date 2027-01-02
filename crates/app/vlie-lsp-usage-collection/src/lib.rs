// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP workspace usage collection, persisted file membership, and writeback.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Sessions over a common folder collect in turn, whatever path names the folder. | concurrency or cancellation | REQ-0773 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/permits.rs::sessions_over_a_common_folder_collect_in_turn` |
//! | A link to a folder shares its permit. | concurrency or cancellation | REQ-0773 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/permits.rs::a_link_to_a_folder_shares_its_permit` |
//! | A folder named twice doesn't make a collection wait for itself. | concurrency or cancellation | REQ-0773 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/permits.rs::a_folder_named_twice_needs_one_permit` |
//! | A second process waits for a held workspace collection permit. | concurrency or cancellation | REQ-0773 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/permits.rs::a_second_process_waits_for_the_workspace` |
//! | A collection that panics gives its permits back. | concurrency or cancellation | REQ-0773 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/permits.rs::a_collection_that_panics_gives_its_permits_back` |
//! | A cancelled wait gives back the permits it took. | concurrency or cancellation | REQ-0773 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/permits.rs::a_wait_that_is_cancelled_gives_back_the_permits_it_took` |
//! | A change ends the wait for a permit. | concurrency or cancellation | REQ-6049 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/permits.rs::a_change_ends_the_wait_for_a_permit` |
//! | A lock file that can't be opened is an error and no endless wait. | an error path that no source file can reach | REQ-0773 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/permits.rs::a_lock_file_that_cannot_be_opened_is_an_error` |
//! | A collection holds its permits until its last look at the revision. | concurrency or cancellation | REQ-0773 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/turns.rs::a_collection_holds_its_permits_from_its_first_look_to_its_last` |
//! | A file that arrives twice has one place in its store. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/batches.rs::a_file_listed_twice_is_written_once` |
//! | The files of a store keep their order, and a retired one that comes back goes last. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/batches.rs::a_change_between_batches_keeps_the_first_in_order_of_membership` |
//! | A burst of deletions keeps the order of the files that stay. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/batches.rs::a_burst_of_deletions_keeps_the_order_of_the_survivors` |
//! | A burst of membership deletions reclaims allocator memory once retired. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-usage-collection-tests/tests/allocation.rs::collector_membership_reclaims_memory_after_deletion_burst` |
//! | Only a file gone from disk, database and editor leaves its stores. | incremental recomputation | REQ-6223 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/membership.rs::only_a_file_that_is_gone_from_disk_database_and_editor_retires` |
//! | Overlapping stores retire closed sources and their views, and keep open ones. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-lsp-session-tests/tests/it/usages.rs::review_usage_store_membership_tracks_and_retires` |
//! | An edit outdates the running collection and asks for another. | a pure data structure or algorithm | REQ-3988 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/membership.rs::an_edit_outdates_the_running_collection` |
//! | A collection that finds nothing new changes no input. | incremental recomputation | — | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/installation.rs::a_collection_that_finds_nothing_new_changes_no_input` |
//! | Counts are installed at medium durability. | incremental recomputation | — | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/installation.rs::counts_are_installed_at_medium_durability` |
//! | A result for a store that is gone attaches nothing. | concurrency or cancellation | — | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/installation.rs::a_result_for_a_store_that_is_gone_attaches_nothing` |
//! | Only the values of a changed file are written. | incremental recomputation | REQ-9909 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/write_back.rs::only_the_values_of_a_changed_file_are_written` |
//! | An unsaved text is never stored, and the values of its saved text are kept. | incremental recomputation | REQ-6223 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/write_back.rs::an_unsaved_text_is_not_stored_and_its_saved_one_is_kept` |
//! | Usage lists wait while an unsaved buffer declares something else. | incremental recomputation | REQ-9909 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/write_back.rs::usage_lists_wait_while_an_unsaved_buffer_declares_something_else` |
//! | A store that takes no write costs neither the counts nor the other folders. | an error path that no source file can reach | REQ-9909 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/write_back.rs::a_store_that_takes_no_write_leaves_the_other_folders_and_the_counts` |
//! | A collection parses the open file and the bodies its types depend on. | incremental recomputation | REQ-1007 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/write_back.rs::a_collection_parses_the_open_file_and_the_bodies_its_types_depend_on` |
//! | A folder is written in batches of bounded size. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/batches.rs::a_folder_is_written_in_batches_of_bounded_size` |
//! | A change ends a run at its next look at the revision. | concurrency or cancellation | REQ-6049 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/turns.rs::a_change_ends_a_run_at_its_next_look` |
//! | An edit lands while a write waits for the store. | concurrency or cancellation | REQ-6049 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/turns.rs::an_edit_lands_while_a_write_waits_for_the_store` |
//! | An edit cancels a run in each phase. | concurrency or cancellation | REQ-6049 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/turns.rs::an_edit_cancels_a_run_in_each_phase` |
//! | The run of a newer revision records the files after the older one. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/turns.rs::a_newer_run_records_after_the_older_one` |
//! | Saved declaration comparisons resolve unsaved views in the current storage. | incremental recomputation | REQ-9897 | `tests/crates/vlie-lsp-usage-collection-tests/tests/it/turns.rs::a_run_after_a_rebuild_compares_unsaved_declarations_in_the_new_storage` |

use parking_lot::Mutex;
use salsa::Setter;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vlie_core::FileId;
use vlie_item_tree::persist::CheckoutStore;
use vlie_lsp_scheduling::revisions::SnapshotVersion;
use vlie_salsa::{CompletionStats, UsageCounts, VlieDatabase};
use vlie_vfs::Vfs;

mod permits;
pub mod store;
mod turns;
mod write_back;
pub use permits::{Held, Permits};
pub use store::{
    CheckoutUsageStore, EncodedBatch, EncodedEntry, ProbedBatch, StorePresence, UsageStore,
};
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
    store: Arc<dyn UsageStore>,
    files: StoreFiles,
}

/// Live file membership with insertion order for writeback. One map finds a
/// file's place, and the other removes a retired file without shifting the
/// live ones. Both give back a retired file's memory, so a burst of
/// deletions leaves only what the live files need.
#[derive(Default)]
struct StoreFiles {
    positions: BTreeMap<FileId, u64>,
    ordered: BTreeMap<u64, FileId>,
}

impl StoreFiles {
    /// Track a file without disturbing its insertion order.
    fn insert(&mut self, file: FileId) {
        if let Entry::Vacant(entry) = self.positions.entry(file) {
            let position = self
                .ordered
                .last_key_value()
                .map_or(0, |(&last, _)| last + 1);
            self.ordered.insert(position, file);
            entry.insert(position);
        }
    }

    /// Retire a file, which a later arrival puts at the end again.
    fn remove(&mut self, file: FileId) {
        if let Some(position) = self.positions.remove(&file) {
            self.ordered.remove(&position);
        }
    }

    /// The files in original insertion order.
    fn iter(&self) -> impl Iterator<Item = &FileId> {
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

/// Where the latest usage collection of a workspace stands.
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

    /// The current collection state.
    pub fn collection(&self) -> Collection {
        self.collection
    }

    /// Mark a newly admitted collection as running.
    pub fn begin(&mut self) {
        self.collection = Collection::Running;
    }

    /// The permits a collection of the workspace folders `roots` needs,
    /// with their lock files in the user cache at `cache`.
    pub fn permits(&self, roots: &[PathBuf], cache: &Path) -> Permits {
        Permits::new(self.local_gate.clone(), roots, cache)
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
    pub fn add_store(&mut self, root: &Path, store: Arc<CheckoutStore>, files: Vec<FileId>) {
        self.add_usage_store(root, Arc::new(CheckoutUsageStore(store)), files);
    }

    /// Remember a folder backed by an arbitrary [`UsageStore`] implementation.
    pub fn add_usage_store(&mut self, root: &Path, store: Arc<dyn UsageStore>, files: Vec<FileId>) {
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
    store: Arc<dyn UsageStore>,
    /// The files probed, and whether the collection wrote a value of each.
    /// What was read through the handle of such a file is outdated even when
    /// the store holds the same tables again.
    files: Vec<(FileId, bool)>,
    presence: StorePresence,
}

/// A current usage result prepared for installation on the writer.
pub struct UsageInstallation {
    counts: Arc<UsageCounts>,
    counts_changed: bool,
    attachments: Vec<(
        Arc<dyn UsageStore>,
        Vec<vlie_salsa::SourceFile>,
        StorePresence,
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
            store.attach(db, &files, &presence);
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
