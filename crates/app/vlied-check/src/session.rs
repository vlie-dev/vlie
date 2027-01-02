// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Long-lived project sessions that retain per-file findings and completed
//! class files across incremental edits (`REQ-3913`, `REQ-7112`).

use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::{ContentHash, FileId, Language};
use vlie_ide_diagnostic_reports::{DiagnosticCache, Invalidation, file_cross_file_surface};
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::{
    FileDiagnostic, Loaded, Reporter, compilation_reports_with_class_files, load,
    render_merged_files,
};

/// Incremental state retained across [`Session::diagnostics`] calls.
#[derive(Default)]
struct SessionCache {
    reports: DiagnosticCache,
    /// Rendered diagnostics reported for each cached file, before cross-view merging.
    findings: FxHashMap<FileId, Vec<FileDiagnostic>>,
    completed: vlie_analysis::CompletedClassFiles,
}

impl SessionCache {
    fn clear(&mut self) {
        self.reports.clear();
        self.findings.clear();
        self.completed.clear();
    }
}

/// A project loaded and analyzed once and kept in memory, the way an editor
/// holds it, so an edit is measured against warm memos (REQ-3913).
pub struct Session {
    loaded: Loaded,
    /// Protected by a mutex so [`Self::diagnostics`] keeps `&self`. The guard
    /// is never held across any Salsa query call.
    cache: Mutex<SessionCache>,
}

impl Session {
    /// Load the project at `project_dir` and its configuration, as
    /// `vlie check` does, without analyzing any file yet.
    ///
    /// Each toolchain, dependency-archive, or extension warning discovered
    /// while loading the project is delivered immediately to `on_warning`
    /// (REQ-8661) and retained in [`Self::warnings`].
    ///
    /// # Errors
    ///
    /// Returns `Err` if `.vlie.toml` is present but malformed or has an invalid
    /// `[lint.*]`/`[project.*]` value.
    pub fn open(
        project_dir: &Path,
        config_path: Option<&Path>,
        jobs_flag: Option<usize>,
        mut on_warning: impl FnMut(&str),
    ) -> Result<Self, vlie_sync_dispatch::ConfigError> {
        let (loaded, _) = load(project_dir, config_path, jobs_flag, None, &mut on_warning)?;
        Ok(Self {
            loaded,
            cache: Mutex::new(SessionCache::default()),
        })
    }

    /// Use an already loaded workspace for a read session.
    pub fn from_loaded(loaded: Loaded) -> Self {
        Self {
            loaded,
            cache: Mutex::new(SessionCache::default()),
        }
    }

    /// Recover the workspace owned by this session.
    pub fn into_loaded(self) -> Loaded {
        self.loaded
    }

    /// Toolchain, dependency-archive, and extension warnings collected during
    /// [`Self::open`].
    pub fn warnings(&self) -> &[String] {
        &self.loaded.warnings
    }

    /// Every indexed source file, in discovery order.
    pub fn files(&self) -> &[FileId] {
        &self.loaded.files_indexed
    }

    /// The worker count analysis runs on.
    pub fn jobs(&self) -> usize {
        self.loaded.jobs.threads()
    }

    /// The loaded project's database, for a caller that measures one query
    /// beneath [`Self::diagnostics`].
    pub fn database(&self) -> &VlieDatabase {
        &self.loaded.db
    }

    /// The disk reader with the project's source encodings.
    pub fn disk_reader(&self) -> vlie_vfs::DiskReader {
        self.loaded.vfs.disk_reader()
    }

    /// `file`'s absolute path.
    pub fn path(&self, file: FileId) -> &Path {
        self.loaded.vfs.file_path(file)
    }

    /// `file`'s language and current text, if the database holds it.
    pub fn source(&self, file: FileId) -> Option<(Language, Arc<str>)> {
        let sf = self.loaded.db.lookup_file(file)?;
        Some((
            sf.language(&self.loaded.db),
            sf.content(&self.loaded.db).clone(),
        ))
    }

    /// Analyze `files`, reusing retained per-file results and completed class
    /// files for every file no edit invalidated.
    ///
    /// # Errors
    ///
    /// Returns [`vlie_analysis::DriverError::Cancelled`] if analysis is canceled.
    pub fn diagnostics(
        &self,
        files: &[FileId],
    ) -> Result<Vec<FileDiagnostic>, vlie_analysis::DriverError> {
        self.diagnostics_with(files, |db, units, jobs| {
            vlie_analysis::diagnostics_for(db, units, &vlie_analysis::Schedule::LongestFirst, jobs)
        })
    }

    /// Collect diagnostics using the supplied analysis provider.
    pub fn diagnostics_with(
        &self,
        files: &[FileId],
        analyze: impl FnOnce(
            &VlieDatabase,
            &[SourceFile],
            vlie_analysis::Jobs,
        ) -> vlie_analysis::BatchResult,
    ) -> Result<Vec<FileDiagnostic>, vlie_analysis::DriverError> {
        let loaded = &self.loaded;
        let db = &loaded.db;
        let level = db.availability();

        let missing: Vec<FileId> = {
            let mut cache = self.cache.lock();
            if cache
                .reports
                .availability()
                .is_some_and(|prev| prev != level)
            {
                cache.clear();
            }
            let mut seen = FxHashSet::default();
            files
                .iter()
                .copied()
                .filter(|&id| {
                    seen.insert(id)
                        && cache.reports.get(id, level).is_none()
                        && db.lookup_file(id).is_some()
                })
                .collect()
        };

        // Partial reports are returned for this call only and never retained
        // so the next call retries analysis after a transient failure.
        let mut ephemeral: FxHashMap<FileId, Vec<FileDiagnostic>> = FxHashMap::default();
        if !missing.is_empty() {
            let units: Vec<SourceFile> = missing
                .iter()
                .filter_map(|&id| db.lookup_file(id))
                .collect();
            let reports = analyze(db, &units, loaded.jobs)?;
            let reporter = Reporter {
                actions: None,
                db,
                vfs: &loaded.vfs,
                project_root: &loaded.project_root,
                config: crate::installed_diagnostics_config(db),
                formats: &vlie_sync_dispatch::FormatConfigs::default(),
            };
            let mut prepared_batch = Vec::with_capacity(reports.len());
            let mut batch_completed = vlie_analysis::CompletedClassFiles::new();
            let mut forgotten = Vec::new();
            for report in &reports {
                let (file_id, prepared) = DiagnosticCache::prepare_report(db, report);
                let mut per_file = Vec::new();
                reporter.append(report, &mut per_file);
                let findings: Vec<FileDiagnostic> =
                    per_file.into_iter().map(|(_, diag)| diag).collect();
                if report.partial {
                    forgotten.push(file_id);
                    ephemeral.insert(file_id, findings);
                    prepared_batch.push((file_id, None, None));
                } else {
                    if report.capped {
                        forgotten.push(file_id);
                    } else {
                        batch_completed.record_report(db, report);
                    }
                    prepared_batch.push((file_id, prepared, Some(findings)));
                }
            }
            let mut cache = self.cache.lock();
            for id in forgotten {
                cache.completed.forget_file(id);
            }
            cache.completed.merge(batch_completed);
            for (file_id, prepared, findings) in prepared_batch {
                if cache.reports.insert_prepared(file_id, prepared, level) {
                    if let Some(findings) = findings {
                        cache.findings.insert(file_id, findings);
                    }
                } else {
                    cache.findings.remove(&file_id);
                }
            }
        }

        let (reported, completed_for_call) = {
            let cache = self.cache.lock();
            let mut reported = Vec::new();
            let mut emitted = FxHashSet::default();
            for &file_id in files {
                if !emitted.insert(file_id) {
                    continue;
                }
                if let Some(partial_findings) = ephemeral.get(&file_id) {
                    reported.extend(partial_findings.iter().cloned().map(|d| (file_id, d)));
                } else if let Some(entry) = cache.findings.get(&file_id) {
                    reported.extend(entry.iter().cloned().map(|d| (file_id, d)));
                }
            }
            let completed_for_call = cache.completed.subset(files);
            (reported, completed_for_call)
        };

        let class_file_diags = completed_for_call.into_diagnostics(db);
        let compilation = compilation_reports_with_class_files(
            db,
            &loaded.project_root,
            reported.iter().map(|(file, d)| (*file, d)),
            class_file_diags,
            None,
            &loaded.working_set,
        );
        let mut diagnostics = render_merged_files(db, &loaded.vfs, reported);
        diagnostics.extend(compilation);
        Ok(diagnostics)
    }

    /// Replace `file`'s text, as an editor does on a keystroke, so the next
    /// [`Self::diagnostics`] re-runs only the work the edit invalidates.
    pub fn set_text(&mut self, file: FileId, text: Arc<str>) {
        let Some(sf) = self.loaded.db.lookup_file(file) else {
            return;
        };
        if sf.content_hash(&self.loaded.db) == ContentHash::of(&text) {
            return;
        }
        let had_cache = !self.cache.get_mut().reports.is_empty();
        let before_surface = had_cache.then(|| {
            self.cache
                .get_mut()
                .reports
                .surface_of(file)
                .cloned()
                .unwrap_or_else(|| file_cross_file_surface(&self.loaded.db, sf))
        });

        let change = vlie_salsa::VfsChange::modify(file, text, vlie_salsa::Durability::LOW);
        vlie_salsa::apply_vfs_changes(&mut self.loaded.db, &[change]);

        if let Some(before_surface) = before_surface {
            let after_surface = file_cross_file_surface(&self.loaded.db, sf);
            let surface_changed = before_surface != after_surface;
            let cache = self.cache.get_mut();
            match cache
                .reports
                .invalidate_after_batch(&[file], surface_changed)
            {
                Invalidation::All => {
                    cache.findings.clear();
                    cache.completed.clear();
                }
                Invalidation::Files(invalidated) => {
                    for id in invalidated {
                        cache.findings.remove(&id);
                        cache.completed.forget_file(id);
                    }
                }
            }
        }
    }

    /// Turn on every configurable diagnostic, as a `.vlie.toml` naming each
    /// code would: nothing is disabled, no severity floor applies, and each
    /// code without a configured level takes its default one. Call it before
    /// the first [`Self::diagnostics`], so the memos are built with every
    /// check on.
    pub fn enable_all_diagnostics(&mut self) {
        let config = crate::installed_diagnostics_config(&self.loaded.db);
        config.enable_all(&mut self.loaded.db);
        self.cache.get_mut().clear();
    }

    /// What Salsa's memos hold now (REQ-3914).
    pub fn memo_usage(&mut self) -> vlie_salsa::MemoUsage {
        vlie_salsa::memo_usage(&mut self.loaded.db)
    }
}
