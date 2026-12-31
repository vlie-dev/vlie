// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Wave-batched diagnostic collection and between-wave Salsa database rebuilds.

#[cfg(test)]
mod tests;

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_common::{FileId, Severity};
use vlie_def::persist::CheckoutStore;
use vlie_salsa::{DiagnosticsConfig, VlieDatabase};
use vlie_vfs::Vfs;

use crate::diagnostics::{
    Reporter, compilation_reports_with_class_files, incomplete_physical_files, render_merged_files,
};
use crate::load::{
    installed_diagnostics_config, size_memos, sources, sweep_wave, warm_shared_queries,
};
use crate::{FileDiagnostic, FileTiming};

/// Whether `config` promotes any diagnostic whose default severity is below
/// `Error` up to `Error`.
pub(crate) fn promotes_non_error_to_error(db: &VlieDatabase, config: DiagnosticsConfig) -> bool {
    config.lint_default_severity(db) == Some(Severity::Error)
        || config
            .severity_overrides(db)
            .values()
            .any(|&s| s == Severity::Error)
        || config
            .category_overrides(db)
            .values()
            .any(|&s| s == Severity::Error)
        || config
            .group_overrides(db)
            .values()
            .any(|&s| s == Some(Severity::Error))
        || config
            .path_lints(db)
            .overrides()
            .iter()
            .any(|entry| entry.levels.sets_error())
}

/// The Salsa table sizes past which a batch check rebuilds its database
/// between two waves (REQ-9897).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct RebuildCeiling {
    /// Salsa structs, interned types foremost, which Salsa never frees.
    pub(crate) structs: usize,
    /// Memos, the fixpoint ones foremost, which no LRU bounds.
    pub(crate) memos: usize,
}

impl RebuildCeiling {
    /// Allow 500,000 structs and 200,000 memos before paying to warm a new
    /// database. Interned types are numerous and small, while a memo can
    /// retain a whole analysis result. Lower limits repeat more shared
    /// work and higher limits retain more memory between waves.
    pub(crate) const CHECK: Self = Self {
        structs: 500_000,
        memos: 200_000,
    };

    /// Whether `usage` passes this ceiling, or twice `baseline`, what the
    /// database held right after its last rebuild, if that is higher: a
    /// workspace whose shared state alone comes near the ceiling then
    /// rebuilds once it has doubled, not after every wave.
    pub(crate) fn passed_by(
        self,
        usage: vlie_salsa::MemoUsage,
        baseline: vlie_salsa::MemoUsage,
    ) -> bool {
        usage.structs > self.structs.max(baseline.structs.saturating_mul(2))
            || usage.memos > self.memos.max(baseline.memos.saturating_mul(2))
    }
}

/// Simulate the retained interned data of a large check to cross the real
/// rebuild ceiling with only a few waves of small sources.
#[cfg(test)]
pub(crate) fn seed_rebuild_pressure(db: &VlieDatabase) {
    for i in 0..=RebuildCeiling::CHECK.structs {
        vlie_salsa::TypeId::new(
            db,
            vlie_salsa::DeclOrigin::Bytecode,
            vlie_salsa::FqName::from_segments("rebuild_test", &[&format!("C{i}")]),
        );
    }
}

/// How a batch check splits its files into waves, and what it needs to give
/// memory back between them.
pub(crate) struct Waves<'a> {
    pub(crate) formats: vlie_project::FormatConfigs,
    pub(crate) fixes: bool,
    /// The files of one wave, at most.
    pub(crate) size: NonZeroUsize,
    /// The workspace store, which a rebuild writes the item trees to and
    /// reads them back from; with none they are kept in memory.
    pub(crate) store: Option<&'a Arc<CheckoutStore>>,
    /// The measured costs of earlier runs, which order the files across
    /// waves and the bodies within one, and which this run adds to. With none
    /// the order is the files' own and the bodies' expression counts.
    pub(crate) costs: Option<&'a vlie_analysis::StoreCosts>,
    /// Every indexed file, each of whose item trees a rebuild keeps.
    pub(crate) files: &'a [FileId],
    /// The memo caps a rebuilt database takes.
    pub(crate) memo_budget: vlie_common::MemoBudget,
    /// The user's diet-tree cap, which a rebuilt database takes.
    pub(crate) diet_trees: Option<usize>,
    /// When to rebuild.
    pub(crate) ceiling: RebuildCeiling,
    /// The file of a checked source text, which limits the compilation
    /// diagnostics to its module's and the workspace-wide ones.
    pub(crate) text: Option<FileId>,
    /// The active working-set module selection (`REQ-9907`).
    pub(crate) working_set: &'a vlie_workspace::WorkingSet,
}

impl Waves<'_> {
    /// A batch of 512 files keeps workers supplied while limiting how many
    /// files accumulate syntax trees before a sweep. Smaller waves pay for
    /// more sweeps and larger waves increase peak memory.
    pub(crate) const CHECK_SIZE: NonZeroUsize = NonZeroUsize::MIN.saturating_add(511);
}

/// Replace `db` with one built from its inputs, which drops every interned
/// value and fixpoint memo Salsa never evicts, keeping each file's item
/// tree through its persisted input so no file is parsed again for its
/// declarations, and warm the shared queries again.
fn rebuild_between_waves(db: &mut VlieDatabase, waves: &Waves<'_>) {
    *db = db.rebuild_into(VlieDatabase::new());
    size_memos(db, waves.memo_budget, waves.diet_trees);
    warm_shared_queries(db);
    vlie_common::memory::purge();
}

/// The order the waves of `units` run in, as indices into `units`: with
/// `costs`, the most expensive file first, so the files that dominate the run
/// are in the first waves rather than behind the last wave's barrier; without,
/// the caller's.
fn wave_order(
    db: &VlieDatabase,
    units: &[vlie_salsa::SourceFile],
    costs: Option<&vlie_analysis::StoreCosts>,
) -> Vec<usize> {
    let Some(costs) = costs else {
        return (0..units.len()).collect();
    };
    vlie_analysis::order_by_cost(db, units, costs)
}

/// Wave-batched collector for `vlie check`:
/// processes files in bounded waves so Salsa's LRU eviction (`gc_sweep`) runs
/// between waves and caps peak AST/HIR/diagnostic residency (REQ-9897), while
/// collecting completed class files per wave so `class_file_diagnostics` does
/// not re-parse evicted files at the end.
///
/// After each wave's sweep the allocator returns its free pages, and past
/// the ceiling of `waves` the database is rebuilt from its inputs before
/// the next wave (REQ-9897). Every report is owned data and every file is
/// named by its [`FileId`], which a rebuild keeps, so the run reports what
/// it would without one.
pub(crate) fn collect_with_timings_sweeping(
    db: &mut VlieDatabase,
    vfs: &Vfs,
    project_root: &Path,
    file_ids: &[FileId],
    jobs: vlie_analysis::Jobs,
    waves: &Waves<'_>,
) -> Result<(Vec<FileDiagnostic>, Vec<FileTiming>), vlie_analysis::DriverError> {
    let mut baseline = None;
    collect_with_waves(
        db,
        WaveInput {
            vfs,
            project_root,
            file_ids,
        },
        jobs,
        waves,
        |db, more| {
            sweep_wave(db);
            if more {
                let usage = vlie_salsa::memo_usage(db);
                if waves.ceiling.passed_by(usage, baseline.unwrap_or_default()) {
                    tracing::info!(
                        structs = usage.structs,
                        memos = usage.memos,
                        "rebuilding the database from its inputs between check waves"
                    );
                    if baseline.is_none() {
                        let files = sources(db, waves.files);
                        vlie_def::persist::carry_item_trees(db, waves.store, &files);
                    }
                    rebuild_between_waves(db, waves);
                    baseline = Some(vlie_salsa::memo_usage(db));
                }
            }
            Ok(())
        },
    )
}

#[derive(Clone, Copy)]
pub(crate) struct WaveInput<'a> {
    pub(crate) vfs: &'a Vfs,
    pub(crate) project_root: &'a Path,
    pub(crate) file_ids: &'a [FileId],
}

/// The common diagnostic wave loop. The owner chooses how each completed
/// wave releases its memos and obtains the next revision. Each wave resolves
/// its inputs from that revision before reading them.
pub(crate) fn collect_with_waves<E: From<vlie_analysis::DriverError>>(
    db: &mut VlieDatabase,
    input: WaveInput<'_>,
    jobs: vlie_analysis::Jobs,
    waves: &Waves<'_>,
    mut next_wave: impl FnMut(&mut VlieDatabase, bool) -> Result<(), E>,
) -> Result<(Vec<FileDiagnostic>, Vec<FileTiming>), E> {
    let WaveInput {
        vfs,
        project_root,
        file_ids,
    } = input;
    let mut completed = vlie_analysis::CompletedClassFiles::new();
    // Files without a source in the database are not analyzed, and each
    // analyzed file keeps its place in `file_ids`: the waves run in cost
    // order, the report is in caller order. Only ids are kept across waves
    // once a rebuild replaces the database and its handles.
    let (batch, order) = {
        let mut batch = Vec::with_capacity(file_ids.len());
        let mut initial_units = Vec::with_capacity(file_ids.len());
        for &id in file_ids {
            if let Some(unit) = db.lookup_file(id) {
                batch.push(id);
                initial_units.push(unit);
            }
        }
        let order = wave_order(db, &initial_units, waves.costs);
        (batch, order)
    };
    let mut incomplete = FxHashSet::default();
    let mut diagnostics_of: Vec<Vec<_>> = batch.iter().map(|_| Vec::new()).collect();
    let mut timings_of: Vec<Option<FileTiming>> = batch.iter().map(|_| None).collect();
    let wave_size = waves.size.get();
    let wave_count = batch.len().div_ceil(wave_size);

    for (number, indices) in order.chunks(wave_size).enumerate() {
        vlie_common::cancellation::checkpoint();
        {
            let wave: Vec<(usize, FileId, vlie_salsa::SourceFile)> = indices
                .iter()
                .filter_map(|&at| db.lookup_file(batch[at]).map(|unit| (at, batch[at], unit)))
                .collect();
            let units: Vec<vlie_salsa::SourceFile> =
                wave.iter().map(|&(_, _, unit)| unit).collect();
            let result = match waves.costs {
                Some(costs) => vlie_analysis::diagnostics_for_costed(db, &units, jobs, costs),
                None => vlie_analysis::diagnostics_for(
                    db,
                    &units,
                    &vlie_analysis::Schedule::LongestFirst,
                    jobs,
                ),
            };
            // A canceled wave did not check its files, so the run is not clean.
            let reports = result?;
            let reporter = Reporter {
                fixes: waves.fixes,
                db,
                vfs,
                project_root,
                config: installed_diagnostics_config(db),
                formats: &waves.formats,
            };
            if waves.fixes {
                incomplete.extend(incomplete_physical_files(db, vfs, &reports));
            }
            for (report, &(at, file_id, sf)) in reports.iter().zip(&wave) {
                completed.record_report(db, report);
                timings_of[at] = Some(FileTiming {
                    path: vfs.file_path(file_id).to_path_buf(),
                    lines: sf.content(db).lines().count(),
                    bodies: if report.partial || report.capped {
                        0
                    } else {
                        vlie_hir::file_functions(db, sf).len()
                    },
                    wall: report.elapsed,
                });
                Reporter {
                    fixes: reporter.fixes && !incomplete.contains(&vfs.file_of(file_id)),
                    ..reporter
                }
                .append(report, &mut diagnostics_of[at]);
            }
        }
        next_wave(db, number + 1 < wave_count)?;
    }
    let mut diagnostics: Vec<_> = diagnostics_of.into_iter().flatten().collect();
    if !incomplete.is_empty() {
        for (file, diagnostic) in &mut diagnostics {
            if incomplete.contains(&vfs.file_of(*file)) {
                diagnostic.fixes.clear();
            }
        }
    }
    let timings: Vec<FileTiming> = timings_of.into_iter().flatten().collect();

    let class_file_diags = completed.into_diagnostics(db);
    let compilation = compilation_reports_with_class_files(
        db,
        project_root,
        diagnostics.iter().map(|(file, d)| (*file, d)),
        class_file_diags,
        waves.text,
        waves.working_set,
    );
    let mut diagnostics = render_merged_files(db, vfs, diagnostics);
    diagnostics.extend(compilation);
    Ok((diagnostics, timings))
}
