// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Indexing the workspace: the source scan, then the classpath, each read on
//! a job off the main loop and installed on it (`REQ-8264`).

use std::path::PathBuf;
use std::sync::Arc;

use vlie_salsa::AvailabilityLevel;

use super::ServerState;
use crate::delivery;
use crate::guard::Update;
use crate::window::{self, Progress};

/// The work of indexing the workspace, run once its progress exists.
pub struct Index;

/// What an indexing job's disk scan ended with.
pub(super) enum Scanned {
    Cancelled(Progress),
    Failed { progress: Progress, message: String },
    Done(Scan),
}

/// The final indexing result shares the progress token of the source scan.
pub(super) enum ClasspathResult {
    Done(Classpath),
    Failed { progress: Progress, message: String },
}

pub(super) struct Classpath {
    pub(super) progress: Progress,
    pub(super) total: usize,
    pub(super) started: std::time::Instant,
    /// The first root the classpath was scanned for, if it had any.
    pub(super) root: Option<PathBuf>,
    pub(super) classpath: vlie_workspace::ClasspathScan,
}

pub(super) enum FolderScan {
    Plain(Box<vlie_workspace::WorkspaceScan>),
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
pub(super) struct Scan {
    pub(super) progress: Progress,
    /// How many source files the scan read.
    pub(super) files: usize,
    pub(super) started: std::time::Instant,
    /// The roots `scans` holds the sources of, which the classpath is then
    /// scanned for.
    pub(super) roots: Vec<PathBuf>,
    pub(super) scans: Vec<(PathBuf, FolderScan)>,
    pub(super) fingerprints: Vec<vlie_workspace::BootstrapFingerprint>,
    /// Each folder's workspace store and what it holds for the scanned
    /// files, opened and probed by the job, beside `scans`.
    pub(super) stores: Vec<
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
        // The quotient is at most 100; widening avoids overflow before division.
        let within_folder = if self.total == 0 {
            100
        } else {
            self.read.min(self.total) as u128 * 100 / self.total as u128
        };
        // Sibling attachment discovers each folder's size independently.
        // Count completed folders and the fraction of the current folder.
        ((self.folder_index as u128 * 100 + within_folder) / self.folder_count as u128).min(100)
            as u32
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

/// Report `step`, a step after every one of `total` files was read.
fn report_step(progress: &Progress, total: usize, step: &str) {
    progress.report(
        format!("Indexing: {total}/{total} files, {step}"),
        Some(100),
    );
}

impl ServerState {
    /// Scan sources and probe workspace stores without holding a database snapshot.
    pub(super) fn index(&mut self, progress: &Progress) {
        self.supersede_indexing();
        self.workspace.rebuilds.indexing();
        let roots = self.roots.clone();
        self.workspace.indexing = Some(progress.clone());
        self.workspace.scanning_sources = true;
        self.workspace.synced_while_indexing.clear();
        // The watchers start before the walk, so a change during it is
        // buffered, and a later scan reads the disk after what it dropped.
        self.workspace.watch.discard_buffered();
        crate::workspace::begin_watching(self);
        let reader = self.workspace.vfs.disk_reader();
        let cache = self.workspace_cache_dir.clone();
        let hold = self.workspace.scan_hold.clone();
        let sharing = self.workspace.sharing.clone();
        let progress = progress.clone();
        let failed = progress.clone();
        let started = std::time::Instant::now();
        crate::executor::spawn_disk_job(
            self,
            "source scan",
            move || {
                if progress.is_cancelled() {
                    return Scanned::Cancelled(progress);
                }
                let fingerprints = roots
                    .iter()
                    .map(|root| vlie_workspace::BootstrapFingerprint::before(root))
                    .collect();
                let (scans, total_files) = if let Some(sharing) = &sharing {
                    let mut scans = Vec::with_capacity(roots.len());
                    let mut total = 0usize;
                    for (folder_index, folder) in roots.iter().enumerate() {
                        if progress.is_cancelled() {
                            return Scanned::Cancelled(progress);
                        }
                        let canonical = folder.canonicalize().unwrap_or_else(|_| folder.clone());
                        let group = vlie_workspace::repo_group_id(&canonical);
                        let partition =
                            vlie_workspace::InternerPartition::new(sharing.tenant, group);
                        let base = (sharing.find_sibling)(partition, &canonical);
                        let files = std::cell::RefCell::new(None::<FileProgress>);
                        let prepared = vlie_workspace_git::prepare_sibling_attach_with_progress(
                            &canonical,
                            &reader,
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
                        .map(|folder| vlie_workspace::discover_workspace(folder, &reader))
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
                            FolderScan::Plain(Box::new(found.read(&reader, || files.read_one()))),
                        ));
                    }
                    (scans, files.total)
                };
                if progress.is_cancelled() {
                    return Scanned::Cancelled(progress);
                }
                if let Some(hold) = &hold {
                    hold.hold();
                }
                report_step(&progress, total_files, "reading the index store");
                let indexes = vlie_ide_workspace_indexes::workspace_indexes();
                let stores = scans
                    .iter()
                    .map(|(folder, scan)| {
                        let store = vlie_item_tree::persist::open_workspace_store_for_model_in(
                            folder,
                            &cache,
                            scan.model_fingerprint(),
                            &indexes,
                        )?;
                        let held = scan.read_files();
                        // The scan knows every file this checkout holds, so
                        // what changed or went away since is given up here.
                        store.hold(&held);
                        let uncached = scan.uncached_entries();
                        let entries = uncached.as_deref().unwrap_or(&held);
                        let presence =
                            vlie_item_tree::persist::probe_paths(&store, entries, &indexes);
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
            },
            move |message| Scanned::Failed {
                progress: failed,
                message,
            },
        );
    }

    pub(super) fn supersede_indexing(&mut self) {
        self.workspace.scanning_sources = false;
        self.workspace.watch.discard_buffered();
        self.workspace.classpath_prefetch.cancel();
        if let Some(progress) = self.workspace.indexing.take() {
            progress.cancel();
            progress.end("Superseded");
        }
    }

    fn indexing_active(&self, progress: &Progress) -> bool {
        self.workspace
            .indexing
            .as_ref()
            .is_some_and(|active| active.is(progress))
    }

    pub(super) fn cancelled_scan(&mut self, progress: &Progress) {
        progress.end("Cancelled");
        crate::executor::indexing_failed(
            self,
            async_lsp::ErrorCode::REQUEST_FAILED,
            "workspace indexing was cancelled".into(),
        );
        if self.workspace.db.availability() == AvailabilityLevel::FullSemantic {
            self.workspace.indexing = None;
            self.workspace.synced_while_indexing.clear();
            self.scan_left_database();
            return;
        }
        let progress = Progress::unreported(self.client.clone());
        self.workspace.indexing = Some(progress.clone());
        self.install_index(Scan {
            progress,
            files: 0,
            started: std::time::Instant::now(),
            roots: Vec::new(),
            scans: Vec::new(),
            fingerprints: Vec::new(),
            stores: Vec::new(),
        });
    }

    /// A scan ended without installing, so the database it would have
    /// replaced stays: apply what the watchers reported while it ran, and
    /// start the scanner and trust monitor the indexing stopped (REQ-8633, REQ-1095).
    fn scan_left_database(&mut self) {
        if self.initialize_project_configs() {
            crate::watch::refresh_config_watch(self);
            delivery::configuration_changed(self);
        }
        crate::workspace::replay_buffered(self);
        crate::watch::start_scanner(self);
    }

    pub(super) fn failed_index(&mut self, progress: &Progress, message: String) {
        self.workspace.indexing = None;
        self.scan_left_database();
        progress.end("Indexing failed");
        crate::executor::indexing_failed(self, async_lsp::ErrorCode::INTERNAL_ERROR, message);
    }

    pub(super) fn scanned(&mut self, scanned: Scanned) {
        let progress = match &scanned {
            Scanned::Cancelled(progress) | Scanned::Failed { progress, .. } => progress,
            Scanned::Done(scan) => &scan.progress,
        };
        if !self.indexing_active(progress) {
            return;
        }
        self.workspace.scanning_sources = false;
        match scanned {
            Scanned::Cancelled(progress) => self.cancelled_scan(&progress),
            Scanned::Failed { progress, message } => self.failed_index(&progress, message),
            Scanned::Done(scan) if scan.progress.is_cancelled() => {
                self.cancelled_scan(&scan.progress);
            }
            Scanned::Done(scan) => self.install_index(scan),
        }
    }

    fn install_index(&mut self, scan: Scan) {
        let Scan {
            progress,
            files: total,
            started,
            roots,
            scans,
            stores,
            fingerprints,
        } = scan;
        self.workspace.fingerprints = fingerprints;
        self.internal_change();
        self.before_db_mutation(Update::Index);
        self.open_files_parsed();
        self.workspace.source_roots.clear();
        self.workspace.workspace_warnings.clear();
        self.workspace.layout = vlie_workspace::SourceLayout::default();
        self.workspace.working_sets.clear();
        self.workspace.usages.clear();
        if let Some(workspace) = self.workspace.db.workspace_handle() {
            let previous: Vec<_> = workspace
                .files(&self.workspace.db)
                .iter()
                .filter_map(|&id| self.workspace.db.lookup_file(id))
                .collect();
            vlie_item_tree::persist::detach(&mut self.workspace.db, &previous);
        }
        let old_partitions: Vec<_> = self
            .workspace
            .retentions
            .drain(..)
            .map(|retention| retention.partition())
            .collect();
        let old_roots = std::mem::take(&mut self.workspace.published_roots);
        if let Some(sharing) = &self.workspace.sharing {
            for old_root in old_roots {
                (sharing.publish_sibling)(&old_root.root, None);
            }
        }
        for ((folder, scan), store) in scans.into_iter().zip(stores) {
            let report = match (scan, self.workspace.sharing.clone()) {
                (FolderScan::Interned(prepared), Some(sharing)) => {
                    let canonical = prepared.root.clone();
                    let attached = vlie_workspace_git::apply_prepared_attach(
                        &mut self.workspace.db,
                        &mut self.workspace.vfs,
                        prepared,
                        &sharing.interner,
                    );
                    self.workspace.retentions.push(attached.retention);
                    self.workspace
                        .published_roots
                        .push(crate::server::PublishedRoot {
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
                    vlie_workspace_git::apply_prepared_attach(
                        &mut self.workspace.db,
                        &mut self.workspace.vfs,
                        prepared,
                        &temp,
                    )
                    .bootstrap
                }
                (FolderScan::Plain(scan), _) => vlie_workspace::apply_workspace_scan(
                    &mut self.workspace.db,
                    &mut self.workspace.vfs,
                    *scan,
                ),
            };
            if let Some(warning) = report.model_warning {
                tracing::warn!("{warning}");
                self.workspace.workspace_warnings.push(warning);
            }
            let root_layout = report.layout.clone_header();
            self.workspace.source_roots.extend(report.source_roots);
            self.workspace.layout.extend(report.layout);
            self.workspace.working_sets.push(
                folder.clone(),
                report.working_set,
                report.file_modules,
                root_layout,
            );
            if let Some((store, presence)) = store {
                let files: Vec<_> = report
                    .files_indexed
                    .iter()
                    .filter_map(|&id| self.workspace.db.lookup_file(id))
                    .collect();
                vlie_item_tree::persist::attach(&mut self.workspace.db, &store, &files, &presence);
                self.workspace
                    .usages
                    .add_store(&folder, store, report.files_indexed);
            }
        }
        if let Some(sharing) = &self.workspace.sharing {
            for partition in old_partitions {
                sharing.interner.prune(partition);
            }
        }
        self.workspace.project_configs.clear();
        self.workspace.db.set_diagnostics_configs(Vec::new());
        let root = roots.first().cloned();
        if self.initialize_project_configs() {
            crate::watch::refresh_config_watch(self);
        }
        self.reapply_open_documents();
        crate::workspace::resync_after_indexing(self);
        crate::workspace::replay_buffered(self);
        self.refresh_published_sibling_bases();
        self.workspace
            .db
            .set_availability(AvailabilityLevel::FullyParsed);
        self.level_reached();
        self.schedule_open_diagnostics();
        crate::staleness::refresh(self, roots.clone());

        report_step(&progress, total, "loading the classpath");
        let failed = progress.clone();
        crate::executor::spawn_disk_job(
            self,
            "indexing",
            move || {
                ClasspathResult::Done(Classpath {
                    classpath: vlie_workspace::scan_classpath(&roots),
                    progress,
                    total,
                    started,
                    root,
                })
            },
            move |message| ClasspathResult::Failed {
                progress: failed,
                message,
            },
        );
    }

    pub(super) fn classpathed(&mut self, result: ClasspathResult) {
        let progress = match &result {
            ClasspathResult::Done(result) => &result.progress,
            ClasspathResult::Failed { progress, .. } => progress,
        };
        if !self.indexing_active(progress) {
            return;
        }
        match result {
            ClasspathResult::Done(result) => self.install_classpath(result),
            ClasspathResult::Failed { progress, message } => self.failed_index(&progress, message),
        }
    }

    fn install_classpath(&mut self, result: Classpath) {
        let Classpath {
            progress,
            total,
            started,
            root,
            classpath,
        } = result;
        self.workspace.indexing = None;
        self.internal_change();
        self.before_db_mutation(Update::Classpath);
        let mut missing = Vec::new();
        for warning in vlie_workspace::apply_classpath(&mut self.workspace.db, classpath) {
            self.workspace.workspace_warnings.push(warning.to_string());
            match warning {
                vlie_workspace::ClasspathWarning::UnreadableToolchain(unreadable) => {
                    tracing::warn!(
                        home = %unreadable.home.display(),
                        reason = %unreadable.reason,
                        "a toolchain JDK can't be read, so its compilations read the detected JDK's platform"
                    );
                }
                vlie_workspace::ClasspathWarning::UnresolvedArchive(archive) => {
                    match &archive {
                        vlie_sync_dispatch::UnresolvedArchive::NotFound { path }
                        | vlie_sync_dispatch::UnresolvedArchive::Unreadable { path, .. } => {
                            missing.push(path.clone());
                        }
                        _ => {}
                    }
                    tracing::warn!(%archive, "a dependency archive is left off the classpath");
                }
            }
        }
        for fingerprint in &mut self.workspace.fingerprints {
            fingerprint.installed(&self.workspace.db, &missing);
        }
        self.warm_classpath();
        self.workspace.db.gc_sweep();
        crate::executor::indexed(self);
        crate::watch::indexed(self);
        crate::delivery::configuration_notices(self);
        progress.end(format!("Indexed {total} files"));
        window::trace(self, format!("indexed {total} files"), || match &root {
            Some(root) => format!("root {}, {:?}", root.display(), started.elapsed()),
            None => format!("no root, {:?}", started.elapsed()),
        });
        window::log_debug(
            self,
            format!("indexed {total} files in {:?}", started.elapsed()),
        );
        window::telemetry(
            self,
            window::TelemetryEvent {
                event: "indexed",
                version: env!("CARGO_PKG_VERSION"),
                counts: std::collections::BTreeMap::from([("files", total as u64)]),
                durations_ms: std::collections::BTreeMap::from([(
                    "indexing",
                    started.elapsed().as_millis() as u64,
                )]),
            },
        );
        self.level_reached();
        crate::refresh::request(self, crate::refresh::Cause::Indexed);
        self.schedule_open_diagnostics();
        crate::usages::collect(self);
    }

    /// Refresh every published disk-only [`vlie_workspace_git::SiblingBase`] after
    /// post-bootstrap disk changes or membership reconciliation so newly
    /// attaching siblings see the current on-disk state without ever exposing
    /// open editor overlays.
    pub fn refresh_published_sibling_bases(&mut self) {
        use vlie_salsa::Db as _;

        if self.workspace.scanning_sources || self.workspace.published_roots.is_empty() {
            return;
        }
        let Some(sharing) = self.workspace.sharing.clone() else {
            return;
        };
        let (files_indexed, copy_keepers) = self
            .workspace
            .db
            .workspace()
            .map(|workspace| {
                (
                    workspace.files(&self.workspace.db).to_vec(),
                    workspace.copy_keepers(&self.workspace.db).clone(),
                )
            })
            .unwrap_or_default();
        let old_partitions: Vec<_> = self
            .workspace
            .retentions
            .drain(..)
            .map(|retention| retention.partition())
            .collect();
        let mut new_retentions = Vec::with_capacity(self.workspace.published_roots.len());
        let mut new_partitions = Vec::with_capacity(self.workspace.published_roots.len());
        for published in &self.workspace.published_roots {
            let group = vlie_workspace::repo_group_id(&published.root);
            let partition = vlie_workspace::InternerPartition::new(sharing.tenant, group);
            let (base, retention) = vlie_workspace_git::refresh_sibling_base(
                &mut self.workspace.db,
                &self.workspace.vfs,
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
        self.workspace.retentions = new_retentions;
        for partition in old_partitions.into_iter().chain(new_partitions) {
            sharing.interner.prune(partition);
        }
    }

    /// Warm the installed classpath's archive indexes on the prefetch pool,
    /// in classpath order, in place of what the pool still had queued. The
    /// pool is at most `min(4, jobs)` threads off the event loop and the
    /// analysis pool, and reloads reuse it. A session that was asked to shut
    /// down warms nothing: an indexing that lands then only unblocks the flush.
    fn warm_classpath(&mut self) {
        if self.shutting_down {
            return;
        }
        let archives = self
            .workspace
            .db
            .classpath()
            .map(|classpath| classpath.jars(&self.workspace.db).to_vec())
            .unwrap_or_default();
        let jobs = delivery::analysis_jobs(self).threads();
        self.workspace.classpath_prefetch.replace(archives, jobs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexing_percentage_handles_large_counts_and_clamps() {
        let state = ServerState::for_test();
        let mut files =
            FileProgress::new(Progress::unreported(state.client.clone()), usize::MAX, 0, 1);
        files.read = usize::MAX / 2;
        assert_eq!(files.percentage(), 49);
        files.read = usize::MAX;
        assert_eq!(files.percentage(), 100);
        files.total = 1;
        assert_eq!(files.percentage(), 100);
        files.total = 0;
        assert_eq!(files.percentage(), 100);

        let files = FileProgress::new(Progress::unreported(state.client.clone()), 1, 0, 0);
        assert_eq!(files.percentage(), 0);
        let files = FileProgress::new(Progress::unreported(state.client.clone()), 0, usize::MAX, 2);
        assert_eq!(files.percentage(), 100);
    }
}

#[cfg(test)]
mod wire_progress_tests {
    use super::*;
    use crate::guard::test_wire::Wire;
    use serde_json::json;

    #[tokio::test]
    async fn review_shared_multi_root_progress_is_monotone() {
        let workspace = tempfile::tempdir().unwrap();
        let first = workspace.path().join("first");
        let second = workspace.path().join("second");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        std::fs::write(first.join("A.java"), "class A {}\n").unwrap();
        std::fs::write(second.join("B.kt"), "class B\n").unwrap();
        let mut wire = Wire::serve(|router| {
            router.state_mut().workspace.sharing = Some(crate::session::WorkspaceSharing {
                interner: Arc::new(vlie_workspace::ContentInterner::new()),
                tenant: vlie_workspace::TenantId::LOCAL,
                find_sibling: Arc::new(|_, _| None),
                publish_sibling: Arc::new(|_, _| {}),
            });
        });
        wire.initialize_ready(
            json!({"processId": null, "rootUri": null, "trace": "messages",
                "workspaceFolders": [
                    {"uri": crate::uri::from_path(&first), "name": "first"},
                    {"uri": crate::uri::from_path(&second), "name": "second"}
                ], "capabilities": {"window": {"workDoneProgress": true}}
            }),
        )
        .await;
        let progress: Vec<_> = wire
            .seen()
            .iter()
            .filter(|message| message["method"] == "$/progress")
            .map(|message| &message["params"]["value"])
            .collect();
        assert_eq!(progress.first().unwrap()["kind"], "begin");
        assert_eq!(progress.last().unwrap()["kind"], "end");
        let percentages: Vec<_> = progress
            .iter()
            .filter_map(|value| value["percentage"].as_u64())
            .collect();
        assert_eq!(percentages.last(), Some(&100));
        assert!(
            percentages.windows(2).all(|pair| pair[0] <= pair[1]),
            "{percentages:?}"
        );
    }
}
