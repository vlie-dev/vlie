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
pub(crate) struct Index;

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
    pub(super) scans: Vec<(PathBuf, vlie_workspace::WorkspaceScan)>,
    pub(super) fingerprints: Vec<vlie_workspace::BootstrapFingerprint>,
    /// Each folder's workspace store and what it holds for the scanned
    /// files, opened and probed by the job, beside `scans`.
    pub(super) stores: Vec<
        Option<(
            Arc<vlie_def::persist::CheckoutStore>,
            vlie_def::persist::Presence,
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
    reported: Option<u32>,
}

impl FileProgress {
    fn new(progress: Progress, total: usize) -> Self {
        FileProgress {
            progress,
            total,
            read: 0,
            reported: None,
        }
    }

    fn percentage(&self) -> u32 {
        if self.total == 0 {
            return 100;
        }
        (self.read * 100 / self.total) as u32
    }

    /// Report the count as it stands.
    fn report(&mut self) {
        let percentage = self.percentage();
        self.reported = Some(percentage);
        self.progress.report(
            format!("Indexing: {}/{} files", self.read, self.total),
            Some(percentage),
        );
    }

    /// Count one file read, and report when the percentage moved.
    fn read_one(&mut self) {
        self.read += 1;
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
                );
                files.report();
                let mut scans = Vec::with_capacity(roots.len());
                for (folder, found) in roots.iter().zip(discovered) {
                    if progress.is_cancelled() {
                        return Scanned::Cancelled(progress);
                    }
                    scans.push((folder.clone(), found.read(&reader, || files.read_one())));
                }
                if progress.is_cancelled() {
                    return Scanned::Cancelled(progress);
                }
                if let Some(hold) = &hold {
                    hold.hold();
                }
                report_step(&progress, files.total, "reading the index store");
                let indexes = vlie_service::workspace_indexes();
                let stores = scans
                    .iter()
                    .map(|(folder, scan)| {
                        let store = vlie_def::persist::open_workspace_store_for_model_in(
                            folder,
                            &cache,
                            scan.model_fingerprint(),
                            &indexes,
                        )?;
                        let entries: Vec<_> = scan
                            .read_files()
                            .into_iter()
                            .map(|file| vlie_def::persist::StoreEntry {
                                path: file.path,
                                compilation: file.compilation,
                                language: file.language,
                                content_hash: file.content_hash,
                            })
                            .collect();
                        // The scan knows every file this checkout holds, so
                        // what changed or went away since is given up here.
                        store.hold(&entries);
                        let presence = vlie_def::persist::probe_paths(&store, &entries, &indexes);
                        Some((store, presence))
                    })
                    .collect();
                Scanned::Done(Scan {
                    progress,
                    files: files.total,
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
        self.workspace.usages.clear();
        for ((folder, scan), store) in scans.into_iter().zip(stores) {
            let report = vlie_workspace::apply_workspace_scan(
                &mut self.workspace.db,
                &mut self.workspace.vfs,
                scan,
            );
            if let Some(warning) = report.model_warning {
                tracing::warn!("{warning}");
                self.workspace.workspace_warnings.push(warning);
            }
            self.workspace.source_roots.extend(report.source_roots);
            self.workspace.layout.extend(report.layout);
            if let Some((store, presence)) = store {
                let files: Vec<_> = report
                    .files_indexed
                    .iter()
                    .filter_map(|&id| self.workspace.db.lookup_file(id))
                    .collect();
                vlie_def::persist::attach(&mut self.workspace.db, &store, &files, &presence);
                self.workspace
                    .usages
                    .add_store(&folder, store, report.files_indexed);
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
                        vlie_project::UnresolvedArchive::NotFound { path }
                        | vlie_project::UnresolvedArchive::Unreadable { path, .. } => {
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
