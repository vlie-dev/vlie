// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The composition of one file's diagnostics from its stages (SPC-0240).
//!
//! The stages run in the order of [`DIAGNOSTIC_STAGES`], which decides what
//! wins where two of them report at one position. [`process_diagnostics`]
//! then applies each filter in one fixed order, whatever the configuration.

use std::sync::Arc;

use vlie_analysis_symbols::trim_ranges;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, DiagnosticReport, Severity};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

use crate::driver::unit::StageFailures;
use crate::hir::hir_diagnostics;
use crate::module_graph::module_diagnostics;
use crate::semantic::semantic_diagnostics;
use crate::{counters, external, suppression};

mod javac;

pub use javac::has_source_path_miss;

/// The findings of all available stages, for consumers that only need the
/// diagnostic list. Use [`compute_file_diagnostics`] for the report status.
pub fn all_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    compute_file_diagnostics(db, file, AvailabilityLevel::FullSemantic).diagnostics
}

/// The diagnostics of `file`, before any filtering `all_diagnostics` does,
/// that report a name that doesn't resolve ([`DiagnosticKind::is_unresolved_name`]).
///
/// `all_diagnostics` hides them for a file whose classpath is incomplete and
/// for one the default build doesn't compile, because they say nothing about
/// the project there. A caller that must not act on a file with an
/// unresolved name, such as one deleting imports, asks here instead.
pub fn unresolved_name_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    let stages = [
        vlie_name_resolution::resolution_diagnostics(db, file),
        vlie_inference_bodies::type_diagnostics(db, file),
        semantic_diagnostics(db, file),
        hir_diagnostics(db, file),
    ];
    stages
        .iter()
        .flat_map(|stage| stage.iter())
        .filter(|d| d.kind.is_unresolved_name())
        .cloned()
        .collect()
}

/// Collect the available stages outside Salsa. Only stage results are
/// memoized, so a panic never becomes part of a cached diagnostic result.
pub fn compute_file_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    level: AvailabilityLevel,
) -> DiagnosticReport {
    let _stage =
        vlie_runtime::stage_spans::stage_span("collection", "compute_file_diagnostics", || {
            (file.trace_path(db), None)
        });
    use vlie_runtime::counters::AnalysisPhase;
    if level != AvailabilityLevel::FullSemantic {
        return collect_diagnostics(db, file, level, &DIAGNOSTIC_STAGES);
    }
    vlie_runtime::alloc_stats::measure_allocs(vlie_runtime::alloc_stats::Phase::Diagnostics, || {
        vlie_runtime::phase_spans::phase_span(AnalysisPhase::Collection, || {
            let report = collect_diagnostics(db, file, level, &DIAGNOSTIC_STAGES);
            counters::FILES_COLLECTED.incr();
            counters::DIAGNOSTICS_COLLECTED.add(report.diagnostics.len() as u64);
            report
        })
    })
}

/// Select the file's effective availability outside Salsa. Full-parse execution
/// records slow observations even if another feature forced the query first.
pub(crate) fn file_availability(
    db: &dyn Db,
    file: SourceFile,
    level: AvailabilityLevel,
) -> AvailabilityLevel {
    if level <= AvailabilityLevel::OpenFilesParsed
        || vlie_salsa::is_source_path_file(db, file.file_id(db))
    {
        return level;
    }
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    // The parser reports no error past its cap (REQ-1745). A saturated error
    // list may represent any number of additional faults.
    if parse.errors.len() >= vlie_parse_queries::MAX_ERRORS_PER_FILE
        || db
            .full_parse_observations()
            .is_slow(file.file_id(db), file.content_hash(db))
    {
        AvailabilityLevel::OpenFilesParsed
    } else {
        level
    }
}

pub(crate) type StageQuery = fn(&dyn Db, SourceFile) -> Arc<[Diagnostic]>;

#[derive(Clone, Copy)]
pub(crate) struct DiagnosticStage {
    pub(crate) name: &'static str,
    available_at: AvailabilityLevel,
    pub(crate) query: StageQuery,
}

pub(crate) const DIAGNOSTIC_STAGES: [DiagnosticStage; 8] = {
    use AvailabilityLevel::{FullSemantic, FullyParsed, OpenFilesParsed};
    [
        DiagnosticStage {
            name: "syntax",
            available_at: OpenFilesParsed,
            query: vlie_parse_queries::queries::syntax_diagnostics,
        },
        DiagnosticStage {
            name: "resolution",
            available_at: FullyParsed,
            query: vlie_name_resolution::resolution_diagnostics,
        },
        DiagnosticStage {
            name: "type",
            available_at: FullSemantic,
            query: vlie_inference_bodies::type_diagnostics,
        },
        DiagnosticStage {
            name: "flow",
            available_at: FullSemantic,
            query: vlie_cfg_queries::file_flow_diagnostics,
        },
        DiagnosticStage {
            name: "semantic",
            available_at: FullSemantic,
            query: semantic_diagnostics,
        },
        DiagnosticStage {
            name: "HIR",
            available_at: FullSemantic,
            query: hir_diagnostics,
        },
        DiagnosticStage {
            name: "module",
            available_at: FullSemantic,
            query: module_diagnostics,
        },
        DiagnosticStage {
            name: "external",
            available_at: FullSemantic,
            query: external::file_diagnostics,
        },
    ]
};

pub(crate) fn collect_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    level: AvailabilityLevel,
    stages: &[DiagnosticStage; DIAGNOSTIC_STAGES.len()],
) -> DiagnosticReport {
    // A source-path-only file reports through the reference that made javac
    // read it. At Lexical, none of the file diagnostic stages are available.
    if level == AvailabilityLevel::Lexical || vlie_salsa::is_source_path_file(db, file.file_id(db))
    {
        return DiagnosticReport::default();
    }

    let mut failures = StageFailures::new(db, file);
    let effective = failures
        .run("parse", || file_availability(db, file, level))
        .unwrap_or(level);
    let collected = stages.map(|stage| {
        if stage.available_at <= effective {
            failures.run(stage.name, || (stage.query)(db, file))
        } else {
            None
        }
    });
    let syntax_len = collected[0].as_deref().map_or(0, <[Diagnostic]>::len);
    let mut out = Vec::with_capacity(collected.iter().flatten().map(|stage| stage.len()).sum());
    for stage in collected.iter().flatten() {
        out.extend(stage.iter().cloned());
    }

    failures.run("diagnostic post-processing", || {
        process_diagnostics(db, file, effective, syntax_len, &mut out);
    });
    let mut report = failures.finish(out);
    report.capped = effective < level;
    report
}

/// Filter the stages' findings in `out`, the first `syntax_len` of them the
/// syntax stage's. The order is the same for every file: the parser's own
/// rules, what the model can't prove, the default build, the
/// configuration, source suppression, and one Error per position. Severity
/// overrides, the merge of a file's views and the baseline follow in the
/// consumer, which has the whole project.
fn process_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    level: AvailabilityLevel,
    syntax_len: usize,
    out: &mut Vec<Diagnostic>,
) {
    trim_ranges(db, file, out, syntax_len);
    if file.language(db) == Language::Java {
        javac::place_not_a_statement(db, file, out, syntax_len);
        let missing = javac::missing_semicolons(db, file);
        let syntax_len = javac::drop_syntax_errors_javac_drops(out, syntax_len, &missing);
        javac::keep_first_use_of_each_feature(out, syntax_len);
        if level == AvailabilityLevel::FullSemantic {
            javac::keep_first_source_path_miss(db, file, out);
        }
    }

    // Catch-all files and convention sources in unsynced builds lack a
    // resolved dependency classpath. Keep reports that source can prove.
    let classpath_incomplete = db
        .classpath_completeness()
        .is_some_and(|cc| cc.is_incomplete(db, file.file_id(db)));
    if classpath_incomplete {
        out.retain(|d| !d.kind.is_unresolved_name() && !reports_missing_import_target(d.kind));
    } else if level < AvailabilityLevel::FullSemantic {
        // Until a classpath is installed, an absent import target may come
        // from the JDK, Kotlin stdlib, or a dependency.
        out.retain(|d| !reports_missing_import_target(d.kind));
    }

    // REQ-9760: a file the default build never compiles says nothing about
    // the project through its Errors; it keeps its warnings for the reader.
    if db
        .default_build()
        .is_some_and(|b| !b.builds(db, file.file_id(db)))
    {
        let id = file.file_id(db);
        out.retain(|d| vlie_salsa::diagnostic_level(db, id, d.kind) != Severity::Error);
    }

    finish(db, file, out);
}

/// Whether `kind` reports that an import's target, its owner type or its
/// package is absent, which only a loaded classpath can establish.
fn reports_missing_import_target(kind: DiagnosticKind) -> bool {
    use DiagnosticKind::*;
    matches!(
        kind,
        UnresolvedImport
            | PackageDoesNotExist
            | StaticImportNotFromClassOrInterface
            | KUnresolvedImport
    )
}

/// Apply the configuration, then source suppression, then, in Java, javac's
/// one Error per position. A finding that is off or suppressed must not take
/// the position of another, so that rule comes last.
fn finish(db: &dyn Db, file: SourceFile, out: &mut Vec<Diagnostic>) {
    // A diagnostic configuration turns off, or a javac warning the file's
    // compilation keeps off by its `-Xlint` options, is not reported,
    // whichever stage produced it.
    let file_id = file.file_id(db);
    // A file reports only its own language's codes: each stage runs a Java
    // check on Java source alone and a Kotlin check on Kotlin source, so a
    // code of the other language here is a check that ran on the wrong
    // language.
    let java = file.language(db) == Language::Java;
    debug_assert!(
        out.iter()
            .all(|d| (d.kind.language() == Language::Java) == java),
        "{} reported another language's code: {:?}",
        file.path(db),
        out.iter()
            .filter(|d| (d.kind.language() == Language::Java) != java)
            .map(|d| d.code())
            .collect::<Vec<_>>()
    );
    out.retain(|d| vlie_salsa::check_enabled(db, file_id, d.kind));
    // Suppression belongs to the file's own result, which every consumer and
    // gold fixture reads.
    if !out.is_empty() {
        let suppressions = suppression::suppressions(db, file);
        if !suppressions.is_empty() {
            out.retain(|d| {
                let base = vlie_salsa::diagnostic_level(db, file_id, d.kind);
                !suppression::is_suppressed(&suppressions, d, base)
            });
        }
    }

    if java {
        javac::keep_one_error_per_position(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn slow_parse_caps_only_untracked_composition() {
        use std::time::Duration;
        use vlie_salsa::AvailabilityLevel::*;
        let mut db = TestDb::new();
        let file = db.add_java("class A { int n = true; }").0;
        db.seal_workspace();
        let semantic = compute_file_diagnostics(db.db(), file, FullSemantic);
        assert!(!semantic.diagnostics.is_empty());
        let parse = vlie_parse_queries::queries::full_cst(db.db(), file);
        let hash = file.content_hash(db.db());
        let id = file.file_id(db.db());
        let observations = db.db().full_parse_observations();
        observations.record(id, hash, Duration::from_secs(5));
        assert!(!compute_file_diagnostics(db.db(), file, FullSemantic).capped);
        observations.record(id, hash, Duration::from_secs(6));
        for _ in 0..2 {
            let slow = compute_file_diagnostics(db.db(), file, FullSemantic);
            assert!(slow.capped);
            assert!(slow.diagnostics.is_empty());
            assert!(!slow.partial);
        }
        observations.record(id, hash, Duration::ZERO);
        assert!(compute_file_diagnostics(db.db(), file, FullSemantic).capped);
        assert_eq!(vlie_parse_queries::queries::full_cst(db.db(), file), parse);
        assert!(!vlie_inference_bodies::type_diagnostics(db.db(), file).is_empty());
        let rebuilt = db.db().rebuild_into(vlie_salsa::VlieDatabase::new());
        let rebuilt_file = rebuilt.lookup_file(id).unwrap();
        assert!(compute_file_diagnostics(&rebuilt, rebuilt_file, FullSemantic).capped);
        assert_eq!(
            vlie_parse_queries::queries::full_cst(&rebuilt, rebuilt_file),
            parse
        );
        drop(rebuilt);
        db.set_file_text(file, "class A { int n = false; }");
        assert!(!compute_file_diagnostics(db.db(), file, FullSemantic).capped);
        assert_eq!(file_availability(db.db(), file, Lexical), Lexical);
    }
}
