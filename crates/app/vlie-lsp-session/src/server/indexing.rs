// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Indexing the workspace: the source scan, then the classpath, each read on
//! a job off the main loop and installed on it (`REQ-8264`).

use std::sync::Arc;

use vlie_lsp_delivery::window::{Progress, TelemetryEvent};
use vlie_lsp_workspace_indexing::{Classpath, ClasspathResult, Scan, Scanned, report_step};
use vlie_salsa::AvailabilityLevel;

use super::ServerState;
use crate::delivery;
use crate::guard::Update;
use crate::window;

/// The work of indexing the workspace, run once its progress exists.
pub struct Index;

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
        let scanner = Arc::clone(&self.workspace.source_scanner);
        let sharing = self.workspace.sharing.clone();
        let progress = progress.clone();
        let failed = progress.clone();
        let started = std::time::Instant::now();
        crate::executor::spawn_disk_job(
            self,
            "source scan",
            move || scanner.scan(roots, &reader, &cache, sharing.as_ref(), progress, started),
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

    /// Complete a cancelled source scan, preserving an already-indexed database or
    /// installing an empty platform index when no database is warm yet.
    pub fn cancelled_scan(&mut self, progress: &Progress) {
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

    /// End an active indexing run on failure and restore background watchers.
    pub fn failed_index(&mut self, progress: &Progress, message: String) {
        self.workspace.indexing = None;
        self.scan_left_database();
        progress.end("Indexing failed");
        crate::executor::indexing_failed(self, async_lsp::ErrorCode::INTERNAL_ERROR, message);
    }

    /// Apply the completed, cancelled, or failed source scan for the active index.
    pub fn scanned(&mut self, scanned: Scanned) {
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
            let report = vlie_lsp_workspace_indexing::attach_folder(
                &mut self.workspace.db,
                &mut self.workspace.vfs,
                scan,
                self.workspace.sharing.clone(),
                &mut self.workspace.retentions,
                &mut self.workspace.published_roots,
            );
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
        self.workspace.baseline_paths.clear();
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

    /// Apply the completed or failed classpath scan for the active index.
    pub fn classpathed(&mut self, result: ClasspathResult) {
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
            TelemetryEvent {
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
        crate::refresh::request(self, vlie_lsp_delivery::refresh::Cause::Indexed);
        self.schedule_open_diagnostics();
        crate::usages::collect(self);
    }

    /// Refresh every published disk-only `SiblingBase` after
    /// post-bootstrap disk changes or membership reconciliation so newly
    /// attaching siblings see the current on-disk state without ever exposing
    /// open editor overlays.
    pub(crate) fn refresh_published_sibling_bases(&mut self) {
        if self.workspace.scanning_sources || self.workspace.published_roots.is_empty() {
            return;
        }
        let Some(sharing) = self.workspace.sharing.clone() else {
            return;
        };
        vlie_lsp_workspace_indexing::refresh_sibling_bases(
            &mut self.workspace.db,
            &self.workspace.vfs,
            &sharing,
            &self.workspace.published_roots,
            &mut self.workspace.retentions,
        );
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
