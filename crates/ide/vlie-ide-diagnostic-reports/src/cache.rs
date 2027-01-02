// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Retained per-file diagnostic reports shared across incremental clients.
//!
//! Salsa's bounded LRU caches evict `full_cst`, `function_body`, `inference`,
//! and file-level diagnostic memos on projects that exceed their capacities
//! (`REQ-9897`). Retaining complete owned per-file reports outside Salsa lets
//! `vlie-lsp` workspace pulls, `vlied_check::Session`, and `vlied` watch mode reuse
//! untouched files across body-only edits without forcing evicted Salsa memos.

use std::sync::Arc;
use std::time::Duration;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_analysis::UnitReport;
use vlie_core::FileId;
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{AvailabilityLevel, SourceFile, VlieDatabase};

use vlie_ide_invalidation::{DeclarationHash, file_declaration_hash};

/// The cross-file surface of a single source file: its declaration hash
/// (signatures, imports, inheritance, and Kotlin expression bodies) plus any
/// Kotlin `contract { ... }` effects declared inside block bodies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrossFileSurface {
    declarations: DeclarationHash,
    contracts: Box<[Arc<[vlie_declaration_types::ContractEffect]>]>,
}

/// Compute `file`'s [`CrossFileSurface`] on `db`.
///
/// For Java files and Kotlin files that neither qualify `kotlin.contracts` nor
/// import `kotlin.contracts` for an unqualified `contract` call, this reads
/// only diet-parsed item-tree data without triggering a full parse or body
/// lowering.
pub fn file_cross_file_surface(db: &VlieDatabase, file: SourceFile) -> CrossFileSurface {
    let declarations = file_declaration_hash(db, file);
    let contracts = vlie_hir_queries::file_contracts(db, file);
    CrossFileSurface {
        declarations,
        contracts,
    }
}

/// One file's retained diagnostic report and cross-file invalidation metadata.
///
/// Only complete (`!report.partial`) reports are cached so a recovered stage
/// panic is retried on the next diagnostic pass rather than pinned forever.
#[derive(Clone, Debug)]
pub struct CachedReport {
    /// Diagnostics reported by the analysis driver for this compilation unit.
    pub diagnostics: Arc<[Diagnostic]>,
    /// Whether analysis hit the per-file parse-error or parse-duration cap.
    pub capped: bool,
    /// Other files referenced by `Diagnostic::related` locations in this
    /// report, whose byte offsets can shift on a body-only edit.
    related_files: FxHashSet<FileId>,
    /// Whether this unit reported any `J06010` (`SourceFileWithoutClass`)
    /// before compilation-wide deduplication.
    has_source_path_miss: bool,
    /// Cross-file surface observed when this report was retained.
    surface: CrossFileSurface,
}

impl CachedReport {
    /// Reconstruct a [`UnitReport`] bound to `unit` on the current database.
    pub fn to_unit_report(&self, unit: SourceFile) -> UnitReport {
        UnitReport {
            unit,
            diagnostics: self.diagnostics.clone(),
            elapsed: Duration::ZERO,
            partial: false,
            capped: self.capped,
        }
    }
}

/// Which cached files an edit or batch invalidated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invalidation {
    /// Every cached entry was cleared because a cross-file surface, workspace
    /// membership, configuration, or availability level changed.
    All,
    /// Only the listed files were invalidated for a body-only modification:
    /// the modified files themselves, cached files holding a `related`
    /// location into a modified file, and cached files with a `J06010`
    /// source-path miss.
    Files(Vec<FileId>),
}

/// Retained per-file diagnostic reports keyed by [`FileId`] and guarded by a
/// monotonic invalidation generation and [`AvailabilityLevel`].
#[derive(Clone, Debug, Default)]
pub struct DiagnosticCache {
    generation: u64,
    availability: Option<AvailabilityLevel>,
    files: FxHashMap<FileId, CachedReport>,
}

impl DiagnosticCache {
    /// Create an empty diagnostic cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Current mutation generation, incremented on every invalidation or clear.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Increment and return the mutation generation without clearing entries.
    ///
    /// Used before applying a single-file body edit so concurrent snapshot
    /// readers from the prior revision cannot store stale reports back into
    /// the cache while the edit is in progress.
    pub fn bump_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    /// The last observed [`AvailabilityLevel`], including when no reports are retained.
    pub fn availability(&self) -> Option<AvailabilityLevel> {
        self.availability
    }

    /// Whether the cache holds no retained file reports.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Look up `file`'s retained report if it was computed at `level`.
    pub fn get(&self, file: FileId, level: AvailabilityLevel) -> Option<&CachedReport> {
        if self.availability != Some(level) {
            return None;
        }
        self.files.get(&file)
    }

    /// Look up the [`CrossFileSurface`] captured for `file`, if retained.
    pub fn surface_of(&self, file: FileId) -> Option<&CrossFileSurface> {
        self.files.get(&file).map(|entry| &entry.surface)
    }

    /// Drop every retained report and advance the generation, preserving
    /// the last observed availability.
    pub fn clear(&mut self) {
        self.files.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    /// Clear retained reports if the database's availability level changed.
    pub fn clear_if_availability_changed(&mut self, level: AvailabilityLevel) {
        if self.availability.is_some_and(|prev| prev != level) {
            self.clear();
        }
        self.availability = Some(level);
    }

    /// Remove `file` from the cache, advancing the generation if it was cached.
    pub fn remove(&mut self, file: FileId) -> bool {
        if self.files.remove(&file).is_some() {
            self.generation = self.generation.wrapping_add(1);
            true
        } else {
            false
        }
    }

    /// Keep only cached entries for which `keep` returns `true`.
    pub fn retain(&mut self, mut keep: impl FnMut(FileId) -> bool) {
        let before = self.files.len();
        self.files.retain(|&id, _| keep(id));
        if self.files.len() != before {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Extract owned cache metadata for `report` from `db` without holding any
    /// lock on the cache.
    ///
    /// Returns `(file_id, None)` when `report.partial` is `true` so partial
    /// reports are never cached.
    pub fn prepare_report(
        db: &VlieDatabase,
        report: &UnitReport,
    ) -> (FileId, Option<CachedReport>) {
        let id = report.unit.file_id(db);
        if report.partial {
            return (id, None);
        }
        let related_files: FxHashSet<FileId> = report
            .diagnostics
            .iter()
            .flat_map(|d| d.related().iter().map(|rel| rel.file))
            .filter(|&target| target != id)
            .collect();
        let has_source_path_miss =
            !report.capped && vlie_analysis::has_source_path_miss(db, report.unit);
        let surface = file_cross_file_surface(db, report.unit);
        let cached = CachedReport {
            diagnostics: report.diagnostics.clone(),
            capped: report.capped,
            related_files,
            has_source_path_miss,
            surface,
        };
        (id, Some(cached))
    }

    /// Store a prepared report at `level`.
    ///
    /// Returns `true` when retained, or `false` when `report` was `None`
    /// (a partial report, which removes any stale entry for `file`).
    pub fn insert_prepared(
        &mut self,
        file: FileId,
        report: Option<CachedReport>,
        level: AvailabilityLevel,
    ) -> bool {
        self.clear_if_availability_changed(level);
        if let Some(cached) = report {
            self.files.insert(file, cached);
            true
        } else {
            self.files.remove(&file);
            false
        }
    }

    /// Store a prepared report only if the cache is still at
    /// `expected_generation` and its observed level agrees with `level`.
    pub fn insert_prepared_if_generation(
        &mut self,
        expected_generation: u64,
        file: FileId,
        report: Option<CachedReport>,
        level: AvailabilityLevel,
    ) -> bool {
        if self.generation != expected_generation
            || self.availability.is_some_and(|observed| observed != level)
        {
            return false;
        }
        self.insert_prepared(file, report, level)
    }

    /// Prepare and store `report` on single-threaded callers.
    ///
    /// Returns `true` if retained, or `false` when `report.partial` is `true`.
    pub fn insert_report(
        &mut self,
        db: &VlieDatabase,
        report: &UnitReport,
        level: AvailabilityLevel,
    ) -> bool {
        let (file, prepared) = Self::prepare_report(db, report);
        self.insert_prepared(file, prepared, level)
    }

    /// Invalidate cached entries after modifying `modified`.
    ///
    /// When `clear_all` is `true` (cross-file surface, membership, or config
    /// changed), clears the entire cache and returns [`Invalidation::All`].
    /// Otherwise invalidates `modified`, every cached file with a `related`
    /// location pointing into `modified`, and every cached file with a
    /// pre-deduplication `J06010` source-path miss.
    pub fn invalidate_after_batch(&mut self, modified: &[FileId], clear_all: bool) -> Invalidation {
        if clear_all {
            self.clear();
            return Invalidation::All;
        }
        self.generation = self.generation.wrapping_add(1);
        let modified_set: FxHashSet<FileId> = modified.iter().copied().collect();
        let mut invalidated = Vec::with_capacity(modified.len());
        let mut seen = FxHashSet::default();
        for &id in modified {
            if seen.insert(id) {
                invalidated.push(id);
            }
        }
        for (&id, entry) in &self.files {
            if seen.contains(&id) {
                continue;
            }
            if entry.has_source_path_miss
                || entry
                    .related_files
                    .iter()
                    .any(|rel| modified_set.contains(rel))
            {
                seen.insert(id);
                invalidated.push(id);
            }
        }
        for &id in &invalidated {
            self.files.remove(&id);
        }
        Invalidation::Files(invalidated)
    }
}
