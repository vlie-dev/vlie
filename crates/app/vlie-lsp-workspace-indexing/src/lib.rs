// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP workspace source indexing, checkout stores, and sibling publication.
//!
//! Indexing the workspace: the source scan, then the classpath, each read on
//! a job off the main loop and installed on it (`REQ-8264`).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A scan installs the latest disk content after competing document close. | concurrency or cancellation | REQ-8799 | `tests/crates/vlie-lsp-session-tests/tests/it/server_indexing.rs::a_scan_read_before_a_close_lands_with_the_disk_the_close_saw` |
//! | The percentage clamps at its limits and for any count. | a pure data structure or algorithm | REQ-8808 | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/percentage.rs::indexing_percentage_handles_large_counts_and_clamps` |
//! | A folder of any size sends one report for each percentage. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8808 | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/progress.rs::a_large_folder_sends_one_report_for_each_percentage` |
//! | Progress over shared folders never goes back. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8808 | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/progress.rs::shared_folders_are_counted_one_by_one` |
//! | A cancelled scan does not begin. | concurrency or cancellation | REQ-8264 | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/scan.rs::a_cancelled_scan_does_not_begin` |
//! | A scan cancelled in a folder stops before the next one. | concurrency or cancellation | REQ-8264 | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/scan.rs::a_scan_cancelled_in_a_folder_stops_after_it` |
//! | A scan keeps what it read when the disk changes before it lands. | concurrency or cancellation | — | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/scan.rs::changes_after_the_read_are_left_to_the_installation` |
//! | A folder without a store is scanned. | an error path that no source file can reach | — | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/scan.rs::a_folder_without_a_store_is_scanned` |
//! | A missing leaf under a symlinked workspace root resolves its canonical ancestor. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/scan.rs::a_missing_leaf_under_a_symlinked_root_resolves_its_canonical_ancestor` |
//! | The store offers what it holds of the scanned content. | incremental recomputation | — | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/scan.rs::a_store_offers_what_it_holds_of_the_scanned_files` |
//! | A shared folder is published and its texts retained. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/install.rs::a_shared_folder_is_published_and_retained` |
//! | A sibling attaches to the warm folder by its difference. | incremental recomputation | — | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/install.rs::a_sibling_attaches_to_the_warm_folder` |
//! | A change publishes each folder again with its current files. | incremental recomputation | — | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/siblings.rs::a_change_publishes_each_folder_again` |
//! | A closed folder releases its content partition. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/siblings.rs::a_closed_folder_leaves_its_partition` |

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_lsp_delivery::window::Progress;
use vlie_salsa::{Db as _, VlieDatabase};
use vlie_vfs::{DiskReader, Vfs};

/// Port scanning workspace source files and probing checkout stores off the
/// session writer loop.
pub trait SourceScanner: Send + Sync {
    /// Scan every folder in `roots`, returning sources, bootstrap fingerprints,
    /// and opened checkout stores without holding a database snapshot.
    fn scan(
        &self,
        roots: Vec<PathBuf>,
        reader: &DiskReader,
        cache: &Path,
        sharing: Option<&WorkspaceSharing>,
        progress: Progress,
        started: std::time::Instant,
    ) -> Scanned;
}

/// Production [`SourceScanner`] reading workspace folders and checkout stores
/// on disk.
#[derive(Copy, Clone, Debug, Default)]
pub struct DiskSourceScanner;

impl SourceScanner for DiskSourceScanner {
    fn scan(
        &self,
        roots: Vec<PathBuf>,
        reader: &DiskReader,
        cache: &Path,
        sharing: Option<&WorkspaceSharing>,
        progress: Progress,
        started: std::time::Instant,
    ) -> Scanned {
        scan_sources(roots, reader, cache, sharing, progress, started)
    }
}

/// Lookup callback finding a warm sibling base snapshot in `partition` whose
/// root differs from `target_root`.
pub type SiblingLookup = dyn Fn(
        vlie_workspace::InternerPartition,
        &std::path::Path,
    ) -> Option<Arc<vlie_workspace_git::SiblingBase>>
    + Send
    + Sync;

/// Publication callback recording a folder's disk-only sibling base snapshot
/// and optional delta file count (or clearing on `None`).
pub type SiblingPublisher = dyn Fn(&std::path::Path, Option<(Arc<vlie_workspace_git::SiblingBase>, Option<usize>)>)
    + Send
    + Sync;

/// Daemon-provided content interner and sibling coordination hooks shared with
/// a hosted workspace actor.
#[derive(Clone)]
pub struct WorkspaceSharing {
    /// Daemon-wide content-addressed interner.
    pub interner: Arc<vlie_workspace::ContentInterner>,
    /// Tenant partition key for this session.
    pub tenant: vlie_workspace::TenantId,
    /// Find a warm sibling worktree in the same `(TenantId, RepoGroupId)`.
    pub find_sibling: Arc<SiblingLookup>,
    /// Publish or clear a workspace folder's disk-only base snapshot.
    pub publish_sibling: Arc<SiblingPublisher>,
}

/// Metadata retained for each workspace folder whose disk-only `SiblingBase`
/// was published to the daemon host, so post-bootstrap disk updates can
/// refresh the snapshot without losing model fingerprints or generated roots.
pub struct PublishedRoot {
    /// The folder's canonical path.
    pub root: PathBuf,
    /// The fingerprint of the project model the folder was scanned with.
    pub model_fingerprint: u64,
    /// The folder's generated-source directories, relative to it.
    pub generated_roots_rel: Vec<PathBuf>,
    /// How many files differed from the warm sibling the folder was attached
    /// to, or `None` after a cold scan.
    pub delta_files: Option<usize>,
}

/// What an indexing job's disk scan ended with.
pub enum Scanned {
    /// The client cancelled the scan before it was complete.
    Cancelled(Progress),
    /// The job ended without a result.
    Failed {
        /// The progress the scan reported on.
        progress: Progress,
        /// Why it ended.
        message: String,
    },
    /// The sources of every folder were read.
    Done(Scan),
}

/// The final indexing result shares the progress token of the source scan.
pub enum ClasspathResult {
    /// The classpath was read.
    Done(Classpath),
    /// The job ended without a result.
    Failed {
        /// The progress the indexing reported on.
        progress: Progress,
        /// Why it ended.
        message: String,
    },
}

/// What an indexing job read of the classpath.
pub struct Classpath {
    /// The progress the source scan began.
    pub progress: Progress,
    /// How many source files the source scan read.
    pub total: usize,
    /// When the indexing began.
    pub started: std::time::Instant,
    /// The first root the classpath was scanned for, if it had any.
    pub root: Option<PathBuf>,
    /// The archives, as they were read.
    pub classpath: vlie_workspace::ClasspathScan,
}

/// The sources of one folder, ready to be installed.
pub enum FolderScan {
    /// Every file was read, by a session that shares no content.
    Plain(Box<vlie_workspace::WorkspaceScan>),
    /// The files a warm sibling doesn't have were read, by a session of a
    /// daemon.
    Interned(vlie_workspace_git::PreparedAttach),
}

impl FolderScan {
    fn model_fingerprint(&self) -> u64 {
        match self {
            Self::Plain(scan) => scan.model_fingerprint(),
            Self::Interned(prepared) => prepared.model_fingerprint(),
        }
    }

    fn read_files(&self) -> Vec<vlie_item_tree::persist::StoreEntry> {
        let raw = match self {
            Self::Plain(scan) => scan.read_files(),
            Self::Interned(prepared) => prepared.read_files(),
        };
        raw.into_iter()
            .map(|file| vlie_item_tree::persist::StoreEntry {
                path: file.path,
                compilation: file.compilation,
                language: file.language,
                content_hash: file.content_hash,
            })
            .collect()
    }

    fn uncached_entries(&self) -> Option<Vec<vlie_item_tree::persist::StoreEntry>> {
        let Self::Interned(prepared) = self else {
            return None;
        };
        Some(
            prepared
                .uncached_read_files()
                .into_iter()
                .map(|file| vlie_item_tree::persist::StoreEntry {
                    path: file.path,
                    compilation: file.compilation,
                    language: file.language,
                    content_hash: file.content_hash,
                })
                .collect(),
        )
    }
}

/// What an indexing job's disk scan read: the sources of every root, or of
/// none when the session has no root or the client cancelled the scan.
pub struct Scan {
    /// The progress the scan reported on.
    pub progress: Progress,
    /// How many source files the scan read.
    pub files: usize,
    /// When the indexing began.
    pub started: std::time::Instant,
    /// The roots `scans` holds the sources of, which the classpath is then
    /// scanned for.
    pub roots: Vec<PathBuf>,
    /// The sources of each root, in the order of `roots`.
    pub scans: Vec<(PathBuf, FolderScan)>,
    /// What each root's indexing depends on, captured before it was read.
    pub fingerprints: Vec<vlie_workspace::BootstrapFingerprint>,
    /// Each folder's workspace store and what it holds for the scanned
    /// files, opened and probed by the job, beside `scans`.
    pub stores: Vec<
        Option<(
            Arc<vlie_item_tree::persist::CheckoutStore>,
            vlie_item_tree::persist::Presence,
        )>,
    >,
}

/// Indexing's progress as "Indexing: N/M files" with the percentage of the
/// files read (REQ-8808), reported each time the percentage moves, so a
/// workspace of any size sends at most about a hundred reports.
struct FileProgress {
    progress: Progress,
    total: usize,
    read: usize,
    folder_index: usize,
    folder_count: usize,
    reported: Option<u32>,
}

impl FileProgress {
    fn new(progress: Progress, total: usize, folder_index: usize, folder_count: usize) -> Self {
        FileProgress {
            progress,
            total,
            read: 0,
            folder_index,
            folder_count: folder_count.max(1),
            reported: None,
        }
    }

    fn percentage(&self) -> u32 {
        file_progress_percentage(self.total, self.read, self.folder_index, self.folder_count)
    }

    /// Report the count as it stands.
    fn report(&mut self) {
        let percentage = self.percentage();
        self.reported = Some(percentage);
        let message = if self.folder_count == 1 {
            format!("Indexing: {}/{} files", self.read, self.total)
        } else {
            format!(
                "Indexing: {}/{} files (folder {}/{})",
                self.read,
                self.total,
                self.folder_index.saturating_add(1).min(self.folder_count),
                self.folder_count
            )
        };
        self.progress.report(message, Some(percentage));
    }

    /// Count one file read, and report when the percentage moved.
    fn read_one(&mut self) {
        self.read = self.read.saturating_add(1);
        if self.reported != Some(self.percentage()) {
            self.report();
        }
    }
}

/// Percentage completed across folders, with saturated file counts.
pub fn file_progress_percentage(
    total: usize,
    read: usize,
    folder_index: usize,
    folder_count: usize,
) -> u32 {
    let within_folder = if total == 0 {
        100
    } else {
        read.min(total) as u128 * 100 / total as u128
    };
    ((folder_index as u128 * 100 + within_folder) / folder_count.max(1) as u128).min(100) as u32
}

/// Report `step`, a step after every one of `total` files was read.
pub fn report_step(progress: &Progress, total: usize, step: &str) {
    progress.report(
        format!("Indexing: {total}/{total} files, {step}"),
        Some(100),
    );
}

/// Read every folder, its workspace store and fingerprint.
pub fn scan_sources(
    roots: Vec<PathBuf>,
    reader: &DiskReader,
    cache: &Path,
    sharing: Option<&WorkspaceSharing>,
    progress: Progress,
    started: std::time::Instant,
) -> Scanned {
    if progress.is_cancelled() {
        return Scanned::Cancelled(progress);
    }
    let fingerprints = roots
        .iter()
        .map(|root| vlie_workspace::BootstrapFingerprint::before(root))
        .collect();
    let (scans, total_files) = if let Some(sharing) = sharing {
        let mut scans = Vec::with_capacity(roots.len());
        let mut total = 0usize;
        for (folder_index, folder) in roots.iter().enumerate() {
            if progress.is_cancelled() {
                return Scanned::Cancelled(progress);
            }
            let canonical = Vfs::canonical_path(folder);
            let group = vlie_workspace::repo_group_id(&canonical);
            let partition = vlie_workspace::InternerPartition::new(sharing.tenant, group);
            let base = (sharing.find_sibling)(partition, &canonical);
            let files = std::cell::RefCell::new(None::<FileProgress>);
            let prepared = vlie_workspace_git::prepare_sibling_attach_with_progress(
                &canonical,
                reader,
                base.as_deref(),
                &sharing.interner,
                partition,
                |folder_total| {
                    let mut tracker = FileProgress::new(
                        progress.clone(),
                        folder_total,
                        folder_index,
                        roots.len(),
                    );
                    tracker.report();
                    *files.borrow_mut() = Some(tracker);
                },
                || {
                    if let Some(tracker) = files.borrow_mut().as_mut() {
                        tracker.read_one();
                    }
                },
            );
            total += prepared.file_count();
            scans.push((folder.clone(), FolderScan::Interned(prepared)));
        }
        (scans, total)
    } else {
        let discovered: Vec<_> = roots
            .iter()
            .map(|folder| vlie_workspace::discover_workspace(folder, reader))
            .collect();
        let mut files = FileProgress::new(
            progress.clone(),
            discovered
                .iter()
                .map(vlie_workspace::DiscoveredWorkspace::file_count)
                .sum(),
            0,
            1,
        );
        files.report();
        let mut scans = Vec::with_capacity(roots.len());
        for (folder, found) in roots.iter().zip(discovered) {
            if progress.is_cancelled() {
                return Scanned::Cancelled(progress);
            }
            scans.push((
                folder.clone(),
                FolderScan::Plain(Box::new(found.read(reader, || files.read_one()))),
            ));
        }
        (scans, files.total)
    };
    if progress.is_cancelled() {
        return Scanned::Cancelled(progress);
    }
    report_step(&progress, total_files, "reading the index store");
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let stores = scans
        .iter()
        .map(|(folder, scan)| {
            let store = vlie_item_tree::persist::open_workspace_store_for_model_in(
                folder,
                cache,
                scan.model_fingerprint(),
                &indexes,
            )?;
            let held = scan.read_files();
            // The scan knows every file this checkout holds, so
            // what changed or went away since is given up here.
            store.hold(&held);
            let uncached = scan.uncached_entries();
            let entries = uncached.as_deref().unwrap_or(&held);
            let presence = vlie_item_tree::persist::probe_paths(&store, entries, &indexes);
            Some((store, presence))
        })
        .collect();
    Scanned::Done(Scan {
        progress,
        files: total_files,
        started,
        roots,
        scans,
        stores,
        fingerprints,
    })
}

/// Install a folder's sources and preserve its disk-only sibling base.
pub fn attach_folder(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    scan: FolderScan,
    sharing: Option<WorkspaceSharing>,
    retentions: &mut Vec<vlie_workspace::SessionRetention>,
    published_roots: &mut Vec<PublishedRoot>,
) -> vlie_workspace::BootstrapReport {
    match (scan, sharing) {
        (FolderScan::Interned(prepared), Some(sharing)) => {
            let canonical = prepared.root.clone();
            let attached =
                vlie_workspace_git::apply_prepared_attach(db, vfs, prepared, &sharing.interner);
            retentions.push(attached.retention);
            published_roots.push(PublishedRoot {
                root: canonical.clone(),
                model_fingerprint: attached.bootstrap.model_fingerprint,
                generated_roots_rel: attached
                    .sibling_base
                    .as_ref()
                    .map(|base| base.generated_roots_rel().to_vec())
                    .unwrap_or_default(),
                delta_files: attached.delta_files,
            });
            (sharing.publish_sibling)(
                &canonical,
                attached
                    .sibling_base
                    .map(|base| (base, attached.delta_files)),
            );
            attached.bootstrap
        }
        (FolderScan::Interned(prepared), None) => {
            let temp = vlie_workspace::ContentInterner::new();
            vlie_workspace_git::apply_prepared_attach(db, vfs, prepared, &temp).bootstrap
        }
        (FolderScan::Plain(scan), _) => vlie_workspace::apply_workspace_scan(db, vfs, *scan),
    }
}

/// Re-publish disk-only sibling bases after workspace membership changes.
pub fn refresh_sibling_bases(
    db: &mut VlieDatabase,
    vfs: &Vfs,
    sharing: &WorkspaceSharing,
    published_roots: &[PublishedRoot],
    retentions: &mut Vec<vlie_workspace::SessionRetention>,
) {
    let (files_indexed, copy_keepers) = db
        .workspace()
        .map(|workspace| {
            (
                workspace.files(db).to_vec(),
                workspace.copy_keepers(db).clone(),
            )
        })
        .unwrap_or_default();
    let old_partitions: Vec<_> = retentions
        .drain(..)
        .map(|retention| retention.partition())
        .collect();
    let mut new_retentions = Vec::with_capacity(published_roots.len());
    let mut new_partitions = Vec::with_capacity(published_roots.len());
    for published in published_roots {
        let group = vlie_workspace::repo_group_id(&published.root);
        let partition = vlie_workspace::InternerPartition::new(sharing.tenant, group);
        let (base, retention) = vlie_workspace_git::refresh_sibling_base(
            db,
            vfs,
            vlie_workspace_git::RefreshSiblingBaseArgs {
                root: &published.root,
                model_fingerprint: published.model_fingerprint,
                files_indexed: &files_indexed,
                copy_keepers: &copy_keepers,
                generated_roots_rel: published.generated_roots_rel.clone(),
                interner: &sharing.interner,
                partition,
            },
        );
        new_retentions.push(retention);
        new_partitions.push(partition);
        (sharing.publish_sibling)(
            &published.root,
            base.map(|base| (base, published.delta_files)),
        );
    }
    *retentions = new_retentions;
    for partition in old_partitions.into_iter().chain(new_partitions) {
        sharing.interner.prune(partition);
    }
}
