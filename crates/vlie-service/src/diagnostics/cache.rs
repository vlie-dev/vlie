// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Retained per-file diagnostic reports shared across incremental clients.
//!
//! Salsa's bounded LRU caches evict `full_cst`, `function_body`, `inference`,
//! and file-level diagnostic memos on projects that exceed their capacities
//! (`REQ-9897`). Retaining complete owned per-file reports outside Salsa lets
//! `vlie-lsp` workspace pulls, `vlied::Session`, and `vlied` watch mode reuse
//! untouched files across body-only edits without forcing evicted Salsa memos.

use std::sync::Arc;
use std::time::Duration;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_analysis::UnitReport;
use vlie_common::{Diagnostic, FileId};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

use crate::{DeclarationHash, file_declaration_hash};

/// The cross-file surface of a single source file: its declaration hash
/// (signatures, imports, inheritance, and Kotlin expression bodies) plus any
/// Kotlin `contract { ... }` effects declared inside block bodies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrossFileSurface {
    declarations: DeclarationHash,
    contracts: Box<[Arc<[vlie_def::ContractEffect]>]>,
}

/// Compute `file`'s [`CrossFileSurface`] on `db`.
///
/// For Java files and Kotlin files that neither qualify `kotlin.contracts` nor
/// import `kotlin.contracts` for an unqualified `contract` call, this reads
/// only diet-parsed item-tree data without triggering a full parse or body
/// lowering.
pub fn file_cross_file_surface(db: &dyn Db, file: SourceFile) -> CrossFileSurface {
    let declarations = file_declaration_hash(db, file);
    let contracts = vlie_hir::file_contracts(db, file);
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

    /// The cross-file surface captured when this report was retained.
    pub fn surface(&self) -> &CrossFileSurface {
        &self.surface
    }

    /// Whether this unit had any pre-deduplication `J06010` finding.
    pub fn has_source_path_miss(&self) -> bool {
        self.has_source_path_miss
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

    /// The [`AvailabilityLevel`] at which cached entries were computed.
    pub fn availability(&self) -> Option<AvailabilityLevel> {
        self.availability
    }

    /// Whether the cache holds no retained file reports.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Number of retained file reports.
    pub fn len(&self) -> usize {
        self.files.len()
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

    /// Drop every retained report and advance the generation.
    pub fn clear(&mut self) {
        self.files.clear();
        self.availability = None;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Clear retained reports if the database's availability level changed.
    pub fn clear_if_availability_changed(&mut self, level: AvailabilityLevel) {
        if self.availability.is_some_and(|prev| prev != level) {
            self.clear();
        }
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
    pub fn prepare_report(db: &dyn Db, report: &UnitReport) -> (FileId, Option<CachedReport>) {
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
        if self.availability != Some(level) {
            self.files.clear();
            self.availability = Some(level);
        }
        if let Some(cached) = report {
            self.files.insert(file, cached);
            true
        } else {
            self.files.remove(&file);
            false
        }
    }

    /// Store a prepared report only if the cache is still at
    /// `expected_generation`.
    pub fn insert_prepared_if_generation(
        &mut self,
        expected_generation: u64,
        file: FileId,
        report: Option<CachedReport>,
        level: AvailabilityLevel,
    ) -> bool {
        if self.generation != expected_generation {
            return false;
        }
        self.insert_prepared(file, report, level)
    }

    /// Prepare and store `report` on single-threaded callers.
    ///
    /// Returns `true` if retained, or `false` when `report.partial` is `true`.
    pub fn insert_report(
        &mut self,
        db: &dyn Db,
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

#[cfg(test)]
mod tests {
    use rowan::TextRange;
    use salsa::Setter as _;
    use vlie_common::{Diagnostic, DiagnosticKind, Language};
    use vlie_salsa::{AvailabilityLevel, SourceFile, SourcePaths, TestDb};

    use super::*;

    fn test_db_with_files(files: &[(&str, &str, Language)]) -> (TestDb, Vec<SourceFile>) {
        let mut db = TestDb::new();
        let mut sources = Vec::with_capacity(files.len());
        for (path, text, lang) in files {
            let (sf, _) = db.add_file_at(path, text, *lang);
            sources.push(sf);
        }
        db.seal_workspace();
        (db, sources)
    }

    #[test]
    fn partial_report_is_not_cached_and_evicts_prior_entry() {
        let (db, files) = test_db_with_files(&[("A.java", "class A {}", Language::Java)]);
        let a = files[0];
        let id = a.file_id(db.db());
        let mut cache = DiagnosticCache::new();

        let clean = UnitReport {
            unit: a,
            diagnostics: Arc::from([]),
            elapsed: Duration::ZERO,
            partial: false,
            capped: false,
        };
        assert!(cache.insert_report(db.db(), &clean, AvailabilityLevel::FullSemantic));
        assert!(cache.get(id, AvailabilityLevel::FullSemantic).is_some());

        let partial = UnitReport {
            unit: a,
            diagnostics: vec![Diagnostic::new(
                DiagnosticKind::JInternalError,
                TextRange::up_to(1.into()),
            )]
            .into(),
            elapsed: Duration::ZERO,
            partial: true,
            capped: false,
        };
        assert!(!cache.insert_report(db.db(), &partial, AvailabilityLevel::FullSemantic));
        assert!(cache.get(id, AvailabilityLevel::FullSemantic).is_none());
    }

    #[test]
    fn generation_guard_rejects_stale_insert() {
        let (db, files) = test_db_with_files(&[("A.java", "class A {}", Language::Java)]);
        let a = files[0];
        let id = a.file_id(db.db());
        let mut cache = DiagnosticCache::new();
        let initial_gen = cache.generation();
        let (prepared_id, prepared) = DiagnosticCache::prepare_report(
            db.db(),
            &UnitReport {
                unit: a,
                diagnostics: Arc::from([]),
                elapsed: Duration::ZERO,
                partial: false,
                capped: false,
            },
        );
        cache.bump_generation();
        assert!(!cache.insert_prepared_if_generation(
            initial_gen,
            prepared_id,
            prepared,
            AvailabilityLevel::FullSemantic,
        ));
        assert!(cache.get(id, AvailabilityLevel::FullSemantic).is_none());
    }

    #[test]
    fn related_file_invalidated_on_target_body_edit() {
        let (db, files) = test_db_with_files(&[
            ("Base.java", "class Base { void f() {} }", Language::Java),
            ("Sub.java", "class Sub extends Base {}", Language::Java),
            ("Other.java", "class Other {}", Language::Java),
        ]);
        let [base, sub, other] = [files[0], files[1], files[2]];
        let mut cache = DiagnosticCache::new();
        for sf in [base, other] {
            let report = UnitReport {
                unit: sf,
                diagnostics: Arc::from([]),
                elapsed: Duration::ZERO,
                partial: false,
                capped: false,
            };
            cache.insert_report(db.db(), &report, AvailabilityLevel::FullSemantic);
        }
        let diag = Diagnostic::new(DiagnosticKind::UnusedImport, TextRange::up_to(5.into()))
            .with_related(
                base.file_id(db.db()),
                TextRange::up_to(5.into()),
                "overridden method",
            );
        let sub_report = UnitReport {
            unit: sub,
            diagnostics: vec![diag].into(),
            elapsed: Duration::ZERO,
            partial: false,
            capped: false,
        };
        cache.insert_report(db.db(), &sub_report, AvailabilityLevel::FullSemantic);

        let inv = cache.invalidate_after_batch(&[base.file_id(db.db())], false);
        let Invalidation::Files(invalidated) = inv else {
            panic!("expected per-file invalidation, got {inv:?}");
        };
        assert!(invalidated.contains(&base.file_id(db.db())));
        assert!(invalidated.contains(&sub.file_id(db.db())));
        assert!(!invalidated.contains(&other.file_id(db.db())));
        assert!(
            cache
                .get(other.file_id(db.db()), AvailabilityLevel::FullSemantic)
                .is_some()
        );
    }

    #[test]
    fn source_path_miss_invalidates_second_file_in_both_directions() {
        let (mut db, files) = test_db_with_files(&[
            (
                "src/First.java",
                "class First { void f() { p.A a = null; } }",
                Language::Java,
            ),
            (
                "src/Second.java",
                "class Second { void g() { p.A a = null; } }",
                Language::Java,
            ),
            (
                "src/Other.java",
                "class Other { void h() {} }",
                Language::Java,
            ),
            (
                "sp/p/A.java",
                "package q; public class A {}",
                Language::Java,
            ),
        ]);
        let [first, second, other, sp] = [files[0], files[1], files[2], files[3]];
        let sp_id = sp.file_id(db.db());
        let first_id = first.file_id(db.db());
        let second_id = second.file_id(db.db());
        let other_id = other.file_id(db.db());
        let paths = SourcePaths::new(
            db.db(),
            Default::default(),
            Some(vec!["sp".into()]),
            [sp_id].into_iter().collect(),
        );
        db.db_mut().set_source_paths(paths);

        let mut cache = DiagnosticCache::new();
        let reports = vlie_analysis::diagnostics_for(
            db.db(),
            &[first, second, other],
            &vlie_analysis::Schedule::Given,
            vlie_analysis::Jobs::Serial,
        )
        .unwrap();
        // First reports J06010; Second had J06010 deduplicated out of its final
        // diagnostics, yet still records `has_source_path_miss == true`.
        assert!(
            reports[0]
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::SourceFileWithoutClass)
        );
        assert!(
            reports[1]
                .diagnostics
                .iter()
                .all(|d| d.kind != DiagnosticKind::SourceFileWithoutClass)
        );
        for report in &reports {
            cache.insert_report(db.db(), report, AvailabilityLevel::FullSemantic);
        }
        assert!(
            cache
                .get(second_id, AvailabilityLevel::FullSemantic)
                .unwrap()
                .has_source_path_miss()
        );
        assert!(
            !cache
                .get(other_id, AvailabilityLevel::FullSemantic)
                .unwrap()
                .has_source_path_miss()
        );

        // Direction 1: body edit removes First's reference to p.A.
        let before = cache.surface_of(first_id).unwrap().clone();
        let edited_first: Arc<str> = Arc::from("class First { void f() { int x = 1; } }");
        first
            .set_text(db.db_mut())
            .to(vlie_salsa::SourceText::Loaded(edited_first.clone()));
        first
            .set_content_hash(db.db_mut())
            .to(vlie_common::ContentHash::of(&edited_first));
        let after = file_cross_file_surface(db.db(), first);
        assert_eq!(before, after);
        let inv = cache.invalidate_after_batch(&[first_id], false);
        let Invalidation::Files(invalidated) = inv else {
            panic!("expected per-file invalidation, got {inv:?}");
        };
        assert!(invalidated.contains(&first_id));
        assert!(invalidated.contains(&second_id));
        assert!(!invalidated.contains(&other_id));

        // Re-analyze First and Second: now Second reports J06010.
        let refreshed = vlie_analysis::diagnostics_for(
            db.db(),
            &[first, second],
            &vlie_analysis::Schedule::Given,
            vlie_analysis::Jobs::Serial,
        )
        .unwrap();
        assert!(
            refreshed[0]
                .diagnostics
                .iter()
                .all(|d| d.kind != DiagnosticKind::SourceFileWithoutClass)
        );
        assert!(
            refreshed[1]
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::SourceFileWithoutClass)
        );
        for report in &refreshed {
            cache.insert_report(db.db(), report, AvailabilityLevel::FullSemantic);
        }

        // Direction 2: body edit re-introduces p.A in First -> Second is invalidated
        // again and drops J06010.
        let restored_first: Arc<str> = Arc::from("class First { void f() { p.A a = null; } }");
        first
            .set_text(db.db_mut())
            .to(vlie_salsa::SourceText::Loaded(restored_first.clone()));
        first
            .set_content_hash(db.db_mut())
            .to(vlie_common::ContentHash::of(&restored_first));
        let inv = cache.invalidate_after_batch(&[first_id], false);
        let Invalidation::Files(invalidated) = inv else {
            panic!("expected per-file invalidation, got {inv:?}");
        };
        assert!(invalidated.contains(&second_id));
        let refreshed_again = vlie_analysis::diagnostics_for(
            db.db(),
            &[first, second],
            &vlie_analysis::Schedule::Given,
            vlie_analysis::Jobs::Serial,
        )
        .unwrap();
        assert!(
            refreshed_again[0]
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::SourceFileWithoutClass)
        );
        assert!(
            refreshed_again[1]
                .diagnostics
                .iter()
                .all(|d| d.kind != DiagnosticKind::SourceFileWithoutClass)
        );
    }

    #[test]
    fn kotlin_comment_mentioning_contract_does_not_lower_bodies() {
        let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
        let mut db = TestDb::with_logs(logs.clone());
        let (file, _) = db.add_file_at(
            "Service.kt",
            "package app\n// honors the service contract\nfun handle(contractId: Int): Int { return contractId + 1 }\n",
            Language::Kotlin,
        );
        db.seal_workspace();
        let _ = file_cross_file_surface(db.db(), file);
        let queries = logs.lock().take().unwrap().join("\n");
        assert!(
            !queries.contains("function_body(") && !queries.contains("full_cst("),
            "unrelated mention of 'contract' must not trigger full parse or body lowering: {queries}"
        );
    }

    #[test]
    fn kotlin_anonymous_object_in_contract_file_keeps_surface_equal() {
        let (mut db, files) = test_db_with_files(&[(
            "Lib.kt",
            "package app\n\
             import kotlin.contracts.*\n\
             fun requireNonNull(x: Any?) {\n\
                 contract { returns() implies (x != null) }\n\
                 if (x == null) throw IllegalArgumentException()\n\
             }\n",
            Language::Kotlin,
        )]);
        let lib = files[0];
        let before = file_cross_file_surface(db.db(), lib);
        let with_anon: Arc<str> = Arc::from(
            "package app\n\
             import kotlin.contracts.*\n\
             fun requireNonNull(x: Any?) {\n\
                 contract { returns() implies (x != null) }\n\
                 val helper = object : Any() { fun inner(): Int = 1 }\n\
                 if (x == null || helper.inner() == 0) throw IllegalArgumentException()\n\
             }\n",
        );
        lib.set_text(db.db_mut())
            .to(vlie_salsa::SourceText::Loaded(with_anon.clone()));
        lib.set_content_hash(db.db_mut())
            .to(vlie_common::ContentHash::of(&with_anon));
        let after = file_cross_file_surface(db.db(), lib);
        assert_eq!(
            before, after,
            "adding an anonymous object inside a block body must not alter CrossFileSurface"
        );
    }
}
