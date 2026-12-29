// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File-level diagnostic aggregation for the Vlie platform.
//!
//! [`all_diagnostics`] combines the independently memoized diagnostic stages
//! for one file. [`compute_file_diagnostics`] limits composition to the stages
//! available during startup and under per-file parse caps.
//! It unifies the two emission backends described in the diagnostic reference:
//!
//! - **model by-products** — `lexer` / `parser` / `syntax-analysis`
//!   ([`vlie_parser`]), name resolution ([`vlie_resolve::resolution_diagnostics`]),
//!   and type inference ([`vlie_infer::type_diagnostics`]);
//! - **analyses** — the flow analysis
//!   ([`vlie_cfg::file_flow_diagnostics`]), the semantic analysis
//!   ([`semantic::semantic_diagnostics`]), and the HIR analysis
//!   ([`hir::hir_diagnostics`]).
//!
//! Source suppression (`@SuppressWarnings`, `@Suppress`, `// noinspection`)
//! is applied here, because it depends only on the file's own text. Severity
//! resolution is not: it depends on the configuration, so consumers apply
//! `DiagnosticsConfig::resolve_severity` on top. Whether a configurable check
//! runs at all is decided earlier, by the stage that owns it, through
//! [`vlie_salsa::check_enabled`].
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Preview gates and lint follow the compiling JDK, including an older target. | configuration, project-model or command-line parsing | REQ-6224 | `tests::primitive_preview_gates_follow_compiling_jdk` |
//! | A Kotlin `super` ambiguity follows an override edited into another file. | incremental recomputation | REQ-5903 | `semantic::kotlin::receivers::tests::super_call_ambiguity_follows_an_override_edited_into_another_file` |
//! | A diagnostic-stage query revalidates the shared reference index of another file after editing it. | incremental recomputation | REQ-9204 | `semantic::reference_index_tests::diagnostic_stage_reads_and_revalidates_another_files_index` |
//! | Kotlin convention and callable-reference uses share one index. | pure data structure or algorithm | REQ-9930 | `references::tests::shared_index_records_kotlin_conventions_and_callable_references` |
//! | Java JVM names resolve to Kotlin source declarations. | pure data structure or algorithm | REQ-9905 | `references::tests::shared_index_normalizes_java_calls_to_kotlin_declarations` |
//! | KDoc links are indexed by their resolved declarations. | pure data structure or algorithm | REQ-9843 | `references::tests::shared_index_resolves_kdoc_links_to_declarations` |
//! | Shared driver workers keep the Java and Kotlin gold diagnostics and report order. | concurrency or cancellation | REQ-9893 | `driver::pool::tests::shared_workers_preserve_gold_diagnostics` |
//! | Platform advisories follow archive and workspace membership changes. | incremental recomputation | REQ-7514 | `configuration::tests::platform_faults_follow_archives_and_workspace_membership` |
//! | A root advisory is shown on the module whose descriptor the root holds, also after a Windows verbatim prefix. | a pure data structure or algorithm | REQ-7514 | `configuration::tests::a_root_advisory_names_the_module_of_its_descriptor` |
//! | Root advisory counts follow changes to classpath completeness. | incremental recomputation | REQ-7514 | `configuration::tests::root_counts_follow_membership_and_completeness` |
//! | A saturated parse limits composition to syntax diagnostics. | property over generated input | REQ-8742 | `tests::saturated_parse_caps_diagnostics` |
//! | A slow parse caps composition across memo hits and rebuilds until the text changes. | incremental recomputation | REQ-8742 | `tests::slow_parse_caps_only_untracked_composition` |
//! | A slow parse during planning prevents body forcing and caps collection. | pure data structure or algorithm | REQ-8742 | `tests::slow_parse_in_planning_stays_capped_in_collection` |
//! | A capped first file cannot suppress a later source-path miss. | property over generated input | REQ-5624 | `tests::a_capped_first_file_does_not_hide_a_source_path_miss` |
//! | Successful diagnostic stages survive a stage panic. | an error path that no source file can reach | REQ-1228 | `driver::unit::tests::diagnostic_stage_panic_keeps_other_stages` |
//! | Cancelling the caller's handle stops every worker of a batch. | concurrency or cancellation | REQ-0788 | `driver::tests::cancelling_the_callers_handle_stops_every_worker` |
//! | Cancellation in a diagnostic stage aborts the unit. | concurrency or cancellation | REQ-1228 | `driver::unit::tests::diagnostic_stage_cancellation_abandons_the_unit` |
//! | A preparatory panic permits diagnostic collection and marks the report partial. | an error path that no source file can reach | REQ-1228 | `driver::longest_first::tests::a_one_time_panic_is_reported_even_when_a_retry_would_succeed` |
//! | Collected findings survive a panic in diagnostic post-processing. | an error path that no source file can reach | REQ-1228 | `driver::unit::tests::diagnostic_post_processing_panic_keeps_collected_findings` |
//! | Every failed stage remains visible alongside a source error at the same position. | an error path that no source file can reach | REQ-1228 | `driver::unit::tests::multiple_stage_errors_survive_suppression_and_a_shared_source_error_position` |
//! | Both analysis pool schedules carry the caller's tracing context to worker events. | concurrency or cancellation | REQ-8875 | `tests/jobs_invariance.rs::analysis_workers_inherit_the_callers_tracing_context` |
//! | Oversized and 2^30-shared Kotlin typealias expansions recover with zero spurious diagnostics. | pure data structure or algorithm | REQ-6953 | `semantic::kotlin::resolution::tests::oversized_and_exponential_typealiases_emit_no_spurious_diagnostics` |
//! | Deeply nested use-site Kotlin typealias applications stay bounded in inference and emit no spurious diagnostics. | pure data structure or algorithm | REQ-6953 | `semantic::kotlin::resolution::tests::nested_use_site_typealias_application_is_bounded` |
//! | Shared scheduler workers enter the coordinator's tracing span. | concurrency or cancellation | REQ-8875 | `driver::pool::tests::shared_pass_uses_exactly_the_session_jobs` |
//! | Class output directory containment normalizes dot/parent segments and roots and enforces path boundaries. | pure data structure or algorithm | REQ-6836 | `module_graph::tests::path_under_dir_normalizes_dot_parent_and_root_paths` |
//! | A compilation's class output directory exempts only files in that compilation from J25047. | pure data structure or algorithm | REQ-6836 | `module_graph::tests::file_not_on_source_path_isolates_class_output_dir_across_compilations` |
//! | Mutating a compilation's class output directory recomputes J25047. | incremental recomputation | REQ-6836 | `module_graph::tests::file_not_on_source_path_recomputes_when_class_output_dir_changes` |
//! | Package-level Kotlin top-level redeclarations recompute on top-level edits and backdate on body edits. | incremental recomputation | REQ-5802 | `semantic::kotlin::redeclaration::package::tests::package_redeclarations_recompute_on_top_level_edit_and_backdate_on_body_edit` |
//! | Nested Kotlin class primary constructor parameters shadow outer instance members in property delegate expressions and recompute on parameter edits. | incremental recomputation | REQ-5904 | `hir::kotlin::outer_receivers::tests::nested_constructor_param_in_delegate_recomputes_on_param_edit` |

pub mod argument_labels;
pub mod body_classes;
pub mod callables;
pub mod class_files;
pub mod compilation;
mod configuration;
pub mod counters;
pub mod documentation;
pub mod driver;
pub mod external;
pub mod hir;
pub mod kotlin_stdlib;
pub mod module_graph;
pub mod navigation;
mod processing;
pub mod reference_types;
pub mod references;
pub mod semantic;
pub mod spelling;
pub mod suppression;
pub mod symbol;
pub mod views;

pub use class_files::{CompletedClassFiles, class_file_diagnostics, class_files_completed};
pub use compilation::{
    CompilationDiagnostic, add_finding, compilation_diagnostics, options_module, werror_diagnostic,
};
pub use configuration::configuration_diagnostics;
pub use driver::{
    BatchResult, CostKey, CostLedger, DriverError, DriverEvent, ForcingTotals, Jobs, JobsSource,
    PHASE_TARGET, Resumed, Schedule, StoreCosts, UnitReport, diagnostics_for,
    diagnostics_for_costed, diagnostics_for_streaming, diagnostics_for_streaming_at,
    diagnostics_resuming, forcing_totals, order_by_cost, resolve_jobs, warm_shared_queries,
};
pub use hir::{
    HirCheck, HirContext, HirFileCheck, HirVisitor, builtin_hir_checks, builtin_hir_file_checks,
    hir_diagnostics,
};
pub use module_graph::{ModuleGraph, module_diagnostics};
pub use semantic::{SemanticCheck, SemanticContext, builtin_semantic_checks, semantic_diagnostics};

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::{Diagnostic, JavacStage};
use vlie_def::same_compilation;
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

pub use vlie_common::DiagnosticReport;

/// Whether the file belongs to a test compilation in the project model.
/// Files without a known compilation count as production sources.
pub fn is_test_source(db: &dyn Db, file: SourceFile) -> bool {
    vlie_salsa::is_test_source(db, file.file_id(db))
}

/// The findings of all available stages, for consumers that only need the
/// diagnostic list. Use [`compute_file_diagnostics`] for the report status.
pub fn all_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    compute_file_diagnostics(db, file, AvailabilityLevel::FullSemantic).diagnostics
}

/// The diagnostics of `file`, before any filtering `all_diagnostics` does,
/// that report a name that doesn't resolve ([`vlie_common::DiagnosticKind::is_unresolved_name`]).
///
/// `all_diagnostics` hides them for a file whose classpath is incomplete and
/// for one the default build doesn't compile, because they say nothing about
/// the project there. A caller that must not act on a file with an
/// unresolved name, such as one deleting imports, asks here instead.
pub fn unresolved_name_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    let stages = [
        vlie_resolve::resolution_diagnostics(db, file),
        vlie_infer::type_diagnostics(db, file),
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

/// Each `;` the parser found missing in `file`: the start of the token it
/// should stand before, and where it is missing, the end of the token before
/// that one.
fn missing_semicolons(
    db: &dyn Db,
    file: SourceFile,
) -> rustc_hash::FxHashMap<rowan::TextSize, rowan::TextSize> {
    let errors = vlie_parser::queries::full_parser_diagnostics(db, file);
    let mut missing = errors
        .iter()
        .filter(|d| d.kind == vlie_common::DiagnosticKind::JExpectedSemicolon)
        .map(|d| d.range.start())
        .peekable();
    if missing.peek().is_none() {
        return Default::default();
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    missing
        .filter_map(|at| {
            let after = vlie_parser::positioning::token_at_offset(&root, at).right_biased()?;
            let next = std::iter::successors(Some(after), |t| t.next_token())
                .find(|t| t.text_range().start() >= at && !t.kind().is_trivia())?;
            Some((next.text_range().start(), at))
        })
        .collect()
}

/// Drops from `out[..syntax_len]`, the syntax stage's findings with their
/// ranges trimmed, each syntax error javac's parser doesn't report
/// (REQ-9787), and returns how many syntax findings are left.
///
/// javac drops a syntax error unless it stands past one mark, a position
/// its lexer and its parser share: each lexer error moves the mark to its
/// position, and so does each syntax error, kept or dropped, which can lower
/// it. javac reports a syntax error where it finds it, except the few it
/// checks only once it has read their whole construct, such as
/// `var a = 1, ;`, whose `restricted.type.not.allowed.compound` at `var`
/// follows the missing name after the comma.
///
/// Every error a parse reports, held back by the mark or not, also yields to
/// one reported before it at the same offset, because javac's log keeps one
/// error per offset: a missing name is found before the declaration it is
/// missing from proves to stand where none may. That offset is where the
/// error is reported, while the mark is where it was found, which for a
/// missing token are the end of the token before it and the token there.
///
/// A check on a construct a `;` should follow comes before the `;` is found
/// missing. `missing_semicolons` maps the token each `;` the parser found
/// missing should stand before to where it is missing. The parser finds one
/// missing only where no error of its own covers it, so nothing it found at
/// that token was part of the construct.
fn drop_syntax_errors_javac_drops(
    out: &mut Vec<Diagnostic>,
    syntax_len: usize,
    missing_semicolons: &rustc_hash::FxHashMap<rowan::TextSize, rowan::TextSize>,
) -> usize {
    let is_error = |d: &Diagnostic| d.kind.default_severity() == vlie_common::Severity::Error;
    let stage = |d: &Diagnostic| d.javac_stage().unwrap_or(JavacStage::Attribution);
    // javac's report order: what the parse finds before what attribution
    // does, by the offset its parser stands at, and at one offset the
    // lexer's error first, then the parser's syntax errors there, then the
    // checks it makes once it has read a construct ending there.
    let mut order: Vec<usize> = (0..syntax_len).filter(|&i| is_error(&out[i])).collect();
    order.sort_by_key(|&i| {
        let d = &out[i];
        let start = u32::from(d.range.start());
        let reported_at = d.reported_at().max(d.range.start());
        let (found_at, rank, start) = match (stage(d), d.checked_at()) {
            (JavacStage::Lexer, _) => (reported_at, 0, start),
            // Of the checks on constructs that end together, javac makes the
            // innermost construct's first, which starts last.
            (_, Some(token)) => match missing_semicolons.get(&token) {
                Some(&end) => (end, 1, u32::MAX - start),
                None => (token, 3, u32::MAX - start),
            },
            _ if reported_at > d.range.start() => (reported_at, 3, start),
            _ => (reported_at, 2, start),
        };
        (!found_by_the_parse(d), found_at, rank, start)
    });
    let mut dropped = vec![false; out.len()];
    let mut mark = None;
    let mut reported = rustc_hash::FxHashSet::default();
    for i in order {
        // A check stands where javac reports it.
        let start = match out[i].checked_at() {
            Some(_) => out[i].reported_at(),
            None => out[i].range.start(),
        };
        let stage = stage(&out[i]);
        if stage == JavacStage::Syntax && mark.is_some_and(|mark| start <= mark) {
            dropped[i] = true;
        }
        if matches!(stage, JavacStage::Lexer | JavacStage::Syntax) {
            mark = Some(start);
        }
        if !dropped[i] && !reported.insert(out[i].reported_at()) {
            dropped[i] = true;
        }
    }
    let removed = dropped.iter().filter(|&&d| d).count();
    let mut dropped = dropped.into_iter();
    out.retain(|_| !dropped.next().unwrap_or(false));
    syntax_len - removed
}

/// Whether javac's lexer or parser reports `d`, before it attributes anything.
fn found_by_the_parse(d: &Diagnostic) -> bool {
    matches!(
        d.javac_stage(),
        Some(JavacStage::Lexer | JavacStage::Parser | JavacStage::Syntax)
    )
}

/// Collect the available stages outside Salsa. Only stage results are
/// memoized, so a panic never becomes part of a cached diagnostic result.
pub fn compute_file_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    level: AvailabilityLevel,
) -> DiagnosticReport {
    let _stage =
        vlie_common::stage_spans::stage_span("collection", "compute_file_diagnostics", || {
            (file.trace_path(db), None)
        });
    use vlie_common::counters::AnalysisPhase;
    if level != AvailabilityLevel::FullSemantic {
        return collect_diagnostics(db, file, level, &DIAGNOSTIC_STAGES);
    }
    vlie_common::alloc_stats::measure_allocs(vlie_common::alloc_stats::Phase::Diagnostics, || {
        vlie_common::phase_spans::phase_span(AnalysisPhase::Collection, || {
            let report = collect_diagnostics(db, file, level, &DIAGNOSTIC_STAGES);
            counters::FILES_COLLECTED.incr();
            counters::DIAGNOSTICS_COLLECTED.add(report.diagnostics.len() as u64);
            report
        })
    })
}

/// Select the file's effective availability outside Salsa. Full-parse execution
/// records slow observations even if another feature forced the query first.
fn file_availability(db: &dyn Db, file: SourceFile, level: AvailabilityLevel) -> AvailabilityLevel {
    if level <= AvailabilityLevel::OpenFilesParsed
        || vlie_salsa::is_source_path_file(db, file.file_id(db))
    {
        return level;
    }
    let parse = vlie_parser::queries::full_cst(db, file);
    // The parser suppresses errors past 100 (REQ-1745). A saturated error
    // list may represent any number of additional faults.
    if parse.errors.len() >= 100
        || db
            .full_parse_observations()
            .is_slow(file.file_id(db), file.content_hash(db))
    {
        AvailabilityLevel::OpenFilesParsed
    } else {
        level
    }
}

type StageQuery = fn(&dyn Db, SourceFile) -> Arc<[Diagnostic]>;

#[derive(Clone, Copy)]
struct DiagnosticStage {
    name: &'static str,
    available_at: AvailabilityLevel,
    query: StageQuery,
}

const DIAGNOSTIC_STAGES: [DiagnosticStage; 8] = {
    use AvailabilityLevel::{FullSemantic, FullyParsed, OpenFilesParsed};
    [
        DiagnosticStage {
            name: "syntax",
            available_at: OpenFilesParsed,
            query: vlie_parser::queries::syntax_diagnostics,
        },
        DiagnosticStage {
            name: "resolution",
            available_at: FullyParsed,
            query: vlie_resolve::resolution_diagnostics,
        },
        DiagnosticStage {
            name: "type",
            available_at: FullSemantic,
            query: vlie_infer::type_diagnostics,
        },
        DiagnosticStage {
            name: "flow",
            available_at: FullSemantic,
            query: vlie_cfg::file_flow_diagnostics,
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

fn collect_diagnostics(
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

    let mut failures = driver::unit::StageFailures::new(db, file);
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

fn process_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    level: AvailabilityLevel,
    syntax_len: usize,
    out: &mut Vec<Diagnostic>,
) {
    trim_ranges(db, file, out, syntax_len);
    if file.language(db) == vlie_common::Language::Java {
        place_not_a_statement(db, file, out, syntax_len);
        let missing = missing_semicolons(db, file);
        let syntax_len = drop_syntax_errors_javac_drops(out, syntax_len, &missing);
        keep_first_use_of_each_feature(out, syntax_len);
        if level == AvailabilityLevel::FullSemantic {
            keep_first_source_path_miss(db, file, out);
        }
    }

    // Catch-all files and convention sources in unsynced builds lack a
    // resolved dependency classpath. Keep reports that source can prove.
    let classpath_incomplete = db
        .classpath_completeness()
        .is_some_and(|cc| cc.is_incomplete(db, file.file_id(db)));
    if classpath_incomplete {
        use vlie_common::DiagnosticKind::*;
        out.retain(|d| {
            !reports_missing_import_target(d.kind)
                && !matches!(
                    d.kind,
                    UnresolvedQualifierSegment
                        | UnresolvedName
                        | UnresolvedMethod
                        | UnresolvedField
                        | UnresolvedTypeRef
                        | KUnresolvedTypeRef
                        | KUnresolvedReference
                        | KUnresolvedReferenceWrongReceiver
                )
        });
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
        out.retain(|d| d.kind.default_severity() != vlie_common::Severity::Error);
    }

    finish(db, file, out);
}

/// Whether `kind` reports that an import's target, its owner type or its
/// package is absent, which only a loaded classpath can establish.
fn reports_missing_import_target(kind: vlie_common::DiagnosticKind) -> bool {
    use vlie_common::DiagnosticKind::*;
    matches!(
        kind,
        UnresolvedImport
            | PackageDoesNotExist
            | StaticImportNotFromClassOrInterface
            | KUnresolvedImport
    )
}

/// Keep only the first use of each feature a version gate reports.
///
/// javac reports a feature its release lacks once per file, the first time
/// it meets one, and it parses the whole file before it attributes any of it.
/// So a use the syntax stage finds, which javac's parser finds, wins over
/// one the semantic validator finds from a type, such as a switch on an
/// `Object`, wherever the two stand; within a stage the earlier use wins.
/// The syntax stage's findings are the first `syntax_len` entries of `out`.
/// A gate's code and its first argument, the feature's name, identify the
/// feature.
fn keep_first_use_of_each_feature(out: &mut Vec<Diagnostic>, syntax_len: usize) {
    // A feature javac reports at every use, not the first, isn't deduplicated.
    let every_use = |d: &Diagnostic| {
        vlie_common::JAVA_FEATURES.iter().any(|row| {
            row.every_use
                && row.code == d.kind
                && d.args.first().map(|a| a.as_str()) == Some(row.name)
        })
    };
    let is_gate = |d: &Diagnostic| {
        (d.kind == vlie_common::DiagnosticKind::JPreviewFeatureDisabled
            || vlie_common::JAVA_FEATURES
                .iter()
                .any(|row| row.code == d.kind))
            && !every_use(d)
    };
    let key = |d: &Diagnostic| (d.code(), d.args.first().cloned());
    let mut first: rustc_hash::FxHashMap<_, (bool, rowan::TextSize, usize)> =
        rustc_hash::FxHashMap::default();
    for (index, d) in out.iter().enumerate().filter(|(_, d)| is_gate(d)) {
        let rank = (index >= syntax_len, d.range.start(), index);
        let best = first.entry(key(d)).or_insert(rank);
        *best = (*best).min(rank);
    }
    let mut index = 0;
    out.retain(|d| {
        let at = index;
        index += 1;
        !is_gate(d) || first.get(&key(d)).is_some_and(|best| best.2 == at)
    });
}

/// The classes `file`'s stages report as `J06010` (ADR-0570), each once, in
/// no particular order, before [`keep_first_source_path_miss`] keeps one a
/// compilation.
#[salsa::tracked(returns(clone))]
fn source_path_misses(db: &dyn Db, file: SourceFile) -> Arc<[SmolStr]> {
    let mut classes: Vec<SmolStr> = vlie_infer::type_diagnostics(db, file)
        .iter()
        .chain(semantic_diagnostics(db, file).iter())
        .filter(|d| d.kind == vlie_common::DiagnosticKind::SourceFileWithoutClass)
        .filter_map(|d| d.args.first().cloned())
        .collect();
    classes.sort();
    classes.dedup();
    classes.into()
}

/// Whether `file`'s diagnostic stages report any `J06010`
/// (`SourceFileWithoutClass`) finding before compilation-wide deduplication.
///
/// Returns `false` without forcing type or semantic stages for non-Java files,
/// source-path-only files, databases below `FullSemantic`, or parse-capped
/// files.
pub fn has_source_path_miss(db: &dyn Db, file: SourceFile) -> bool {
    if file.language(db) != vlie_common::Language::Java
        || vlie_salsa::is_source_path_file(db, file.file_id(db))
        || file_availability(db, file, db.availability()) < AvailabilityLevel::FullSemantic
    {
        return false;
    }
    !source_path_misses(db, file).is_empty()
}

/// Keep `J06010` where javac reports it, once a compilation (ADR-0570).
///
/// javac completes a class from a source path file once, and the class it
/// failed to complete stays failed, so it reports `cant.access` at the first
/// reference it completes and at no later one. Within a file that is the
/// first reference in a declaration's signature, which `MemberEnter`
/// completes before `Attr` reaches any body, and otherwise the first in a
/// body; across files it is the first file of the compilation, in the order
/// the build hands them to javac, that refers to the class.
fn keep_first_source_path_miss(db: &dyn Db, file: SourceFile, out: &mut Vec<Diagnostic>) {
    use vlie_common::DiagnosticKind::SourceFileWithoutClass;
    if !out.iter().any(|d| d.kind == SourceFileWithoutClass) {
        return;
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    // javac's `MemberEnter` completes the types of a member's signature, and
    // `Attr` later reaches the bodies and the field initializers.
    let in_body = |d: &Diagnostic| {
        let at = match root.covering_element(d.range) {
            rowan::NodeOrToken::Node(n) => Some(n),
            rowan::NodeOrToken::Token(t) => t.parent(),
        };
        at.into_iter().flat_map(|n| n.ancestors()).any(|a| {
            a.kind() == vlie_common::SyntaxKind::BLOCK
                || (a
                    .parent()
                    .is_some_and(|p| p.kind() == vlie_common::SyntaxKind::DECLARATOR)
                    && std::iter::successors(a.prev_sibling_or_token(), |e| {
                        e.prev_sibling_or_token()
                    })
                    .any(|e| e.kind() == vlie_common::SyntaxKind::EQ))
        })
    };
    let mut first: rustc_hash::FxHashMap<SmolStr, (bool, rowan::TextSize, usize)> =
        rustc_hash::FxHashMap::default();
    for (index, d) in out.iter().enumerate() {
        if d.kind != SourceFileWithoutClass {
            continue;
        }
        let Some(class) = d.args.first() else {
            continue;
        };
        let rank = (in_body(d), d.range.start(), index);
        let best = first.entry(class.clone()).or_insert(rank);
        *best = (*best).min(rank);
    }
    let earlier = earlier_files_of_compilation(db, file);
    first.retain(|class, _| {
        let simple = class.rsplit('.').next().unwrap_or(class);
        !earlier.iter().any(|&other| {
            other.content(db).contains(simple)
                && file_availability(db, other, AvailabilityLevel::FullSemantic)
                    == AvailabilityLevel::FullSemantic
                && source_path_misses(db, other).contains(class)
        })
    });
    let mut index = 0;
    out.retain(|d| {
        let at = index;
        index += 1;
        d.kind != SourceFileWithoutClass
            || d.args
                .first()
                .and_then(|class| first.get(class))
                .is_some_and(|best| best.2 == at)
    });
}

/// The Java files of `file`'s compilation that the workspace lists before
/// it, the order a build hands them to javac as far as Vlie knows it: the
/// files of its compilation, or of its build module when it has none, or of
/// the whole workspace when it has no module either, less the source path
/// files, which no compilation compiles.
fn earlier_files_of_compilation(db: &dyn Db, file: SourceFile) -> Vec<SourceFile> {
    let Some(workspace) = db.workspace() else {
        return Vec::new();
    };
    let own = file.file_id(db);
    workspace
        .files(db)
        .iter()
        .copied()
        .take_while(|&f| f != own)
        .filter(|&f| !vlie_salsa::is_source_path_file(db, f))
        .filter(|&f| same_compilation(db, own, f))
        .filter_map(|f| db.lookup_file(f))
        .filter(|sf| sf.language(db) == vlie_common::Language::Java)
        .collect()
}

/// Record where javac reports `not.stmt`: at the `pos` of the expression's
/// tree, such as the `+` of `x + 1;`, and not at the expression's start.
///
/// javac wraps the expression in an erroneous tree and goes on to attribute
/// it, so the names inside it get their own errors. At the expression's start
/// the syntax error would take that position, and the one-Error-per-position
/// rule in `finish` would drop the name's error.
fn place_not_a_statement(db: &dyn Db, file: SourceFile, out: &mut [Diagnostic], syntax_len: usize) {
    use vlie_common::DiagnosticKind::JNotAStatement;
    if !out[..syntax_len].iter().any(|d| d.kind == JNotAStatement) {
        return;
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    for d in out[..syntax_len]
        .iter_mut()
        .filter(|d| d.kind == JNotAStatement)
    {
        let covering = match root.covering_element(d.range) {
            rowan::NodeOrToken::Node(n) => Some(n),
            rowan::NodeOrToken::Token(t) => t.parent(),
        };
        let expr = covering
            .into_iter()
            .flat_map(|n| n.ancestors())
            .find_map(|n| match n.kind() {
                vlie_common::SyntaxKind::EXPR_STMT => n.children().next(),
                // A `for` initializer holds its expression itself.
                _ => (n.parent()?.kind() == vlie_common::SyntaxKind::FOR_STMT).then_some(n),
            });
        if let Some(expr) = expr {
            let at = vlie_parser::positioning::javac_expression_position(&expr);
            *d = d.clone().with_reported_at(at);
        }
    }
}

/// Trim every range in `out` to significant tokens, then order its first
/// `syntax_len` entries, the syntax stage's, on the trimmed ranges.
///
/// A range marks significant tokens only, because the tree attaches trivia
/// to the following node and a node's range would otherwise start on the
/// line above (REQ-3419, ADR-0384). It runs before anything compares
/// positions, because a recovery node that starts in trivia otherwise sorts
/// ahead of the diagnostic it shares a position with.
fn trim_ranges(db: &dyn Db, file: SourceFile, out: &mut [Diagnostic], syntax_len: usize) {
    if out.is_empty() {
        return;
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let file_id = file.file_id(db);
    for d in out.iter_mut() {
        d.range = vlie_parser::positioning::significant_range(&root, d.range);
        // A related range in another file comes from that file's
        // `decl_name_ranges`, which trims it there.
        if let Some(context) = d.context.as_mut() {
            for r in context.related.iter_mut().filter(|r| r.file == file_id) {
                r.range = vlie_parser::positioning::significant_range(&root, r.range);
            }
        }
        debug_assert!(
            vlie_parser::positioning::is_significant(&root, d.range),
            "{} range {:?} starts or ends in trivia",
            d.code(),
            d.range
        );
    }
    // Lexer codes before parser codes at one position, so the
    // one-Error-per-position rule in `finish` keeps the first stage's report.
    out[..syntax_len].sort_by_key(|d| (d.range.start(), d.code()));
}

/// Apply suppressions and, in Java, javac's one Error per position.
fn finish(db: &dyn Db, file: SourceFile, out: &mut Vec<Diagnostic>) {
    // A diagnostic configuration turns off, or a javac warning the file's
    // compilation keeps off by its `-Xlint` options, is not reported,
    // whichever stage produced it (ADR-0394, ADR-0670).
    let file_id = file.file_id(db);
    // A file reports only its own language's codes: each stage runs a Java
    // check on Java source alone and a Kotlin check on Kotlin source, so a
    // code of the other language here is a check that ran on the wrong
    // language (ADR-0399).
    let java = file.language(db) == vlie_salsa::Language::Java;
    debug_assert!(
        out.iter()
            .all(|d| (d.kind.language() == vlie_common::Language::Java) == java),
        "{} reported another language's code: {:?}",
        file.path(db),
        out.iter()
            .filter(|d| (d.kind.language() == vlie_common::Language::Java) != java)
            .map(|d| d.code())
            .collect::<Vec<_>>()
    );
    out.retain(|d| vlie_salsa::check_enabled(db, file_id, d.kind));
    // Suppression depends only on this file's text, so it belongs to the
    // file's own result, which every consumer and gold fixture reads
    // (ADR-0385).
    if !out.is_empty() {
        let suppressions = suppression::suppressions(db, file);
        if !suppressions.is_empty() {
            out.retain(|d| {
                let base = vlie_salsa::diagnostic_level(db, file_id, d.kind);
                !suppression::is_suppressed(&suppressions, d, base)
            });
        }
    }

    // As javac's per-position check does, a Java file keeps one Error per
    // position javac reports at, the earlier stage winning, so syntax comes
    // first (ADR-0530, REQ-1272). A check javac makes before it attributes
    // the tree there wins over all but an error of the parse. Doclint
    // reports outside javac's `Log` check, so its errors neither hide nor
    // are hidden. Nothing is dropped for its count: javac's `-Xmaxerrs` and
    // `-Xmaxwarns` count a whole compilation's output (ADR-0579, REQ-1273).
    if file.language(db) == vlie_common::Language::Java {
        let competes = |d: &Diagnostic| {
            d.kind.default_severity() == vlie_common::Severity::Error
                && d.kind.doclint_group().is_none()
        };
        let mut kept = rustc_hash::FxHashMap::default();
        for (i, d) in out.iter().enumerate().filter(|(_, d)| competes(d)) {
            let first = *kept.entry(d.reported_at()).or_insert(i);
            if d.before_attribution()
                && !out[first].before_attribution()
                && !found_by_the_parse(&out[first])
            {
                kept.insert(d.reported_at(), i);
            }
        }
        let mut indices = 0..out.len();
        out.retain(|d| {
            let index = indices.next();
            !competes(d) || kept.get(&d.reported_at()).copied() == index
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn primitive_preview_gates_follow_compiling_jdk() {
        use vlie_common::{DiagnosticKind as K, JavaVersion, TargetVersions};
        for source in [
            "class T { boolean f(Object o) { return o instanceof int i; } }",
            "class T { void f(boolean b) { switch (b) { default -> {} } } }",
        ] {
            for (compiler, preview, lint, expected) in [
                (
                    JavaVersion::V26,
                    false,
                    false,
                    Some(K::JPreviewFeatureDisabled),
                ),
                (JavaVersion::V26, true, false, None),
                (JavaVersion::V26, true, true, Some(K::PreviewFeatureUse)),
                (
                    JavaVersion::V27,
                    false,
                    false,
                    Some(K::JPrimitivePatternsUnsupported),
                ),
                (
                    JavaVersion::V27,
                    true,
                    true,
                    Some(K::JPrimitivePatternsUnsupported),
                ),
            ] {
                let (mut db, file) = TestDb::single_java(source);
                db.seal_workspace();
                let versions = vlie_salsa::LanguageVersions::new(
                    db.db(),
                    Default::default(),
                    TargetVersions {
                        java: JavaVersion::V26,
                        java_compiler: compiler,
                        java_preview: preview,
                        ..Default::default()
                    },
                );
                db.db_mut().set_language_versions(versions);
                let args = if lint {
                    vec!["-Xlint:preview".to_string()]
                } else {
                    Vec::new()
                };
                let options = vlie_salsa::CompilerOptions::new(
                    db.db(),
                    Default::default(),
                    Default::default(),
                    std::sync::Arc::new(vlie_salsa::JavacOptions::parse(&args)),
                    Default::default(),
                    std::sync::Arc::default(),
                );
                db.db_mut().set_compiler_options(options);
                let kinds: Vec<_> = all_diagnostics(db.db(), file)
                    .iter()
                    .map(|d| d.kind)
                    .filter(|k| {
                        matches!(
                            k,
                            K::JPreviewFeatureDisabled
                                | K::JPrimitivePatternsUnsupported
                                | K::PreviewFeatureUse
                        )
                    })
                    .collect();
                assert_eq!(
                    kinds,
                    expected.into_iter().collect::<Vec<_>>(),
                    "{compiler:?}, preview={preview}, lint={lint}, {source}"
                );
            }
        }
    }

    #[test]
    fn slow_parse_caps_only_untracked_composition() {
        use std::time::Duration;
        use vlie_salsa::AvailabilityLevel::*;
        let mut db = TestDb::new();
        let file = db.add_java("class A { int n = true; }").0;
        db.seal_workspace();
        let semantic = compute_file_diagnostics(db.db(), file, FullSemantic);
        assert!(!semantic.diagnostics.is_empty());
        let parse = vlie_parser::queries::full_cst(db.db(), file);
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
        assert_eq!(vlie_parser::queries::full_cst(db.db(), file), parse);
        assert!(!vlie_infer::type_diagnostics(db.db(), file).is_empty());
        let rebuilt = db.db().rebuild_into(vlie_salsa::VlieDatabase::new());
        let rebuilt_file = rebuilt.lookup_file(id).unwrap();
        assert!(compute_file_diagnostics(&rebuilt, rebuilt_file, FullSemantic).capped);
        assert_eq!(
            vlie_parser::queries::full_cst(&rebuilt, rebuilt_file),
            parse
        );
        drop(rebuilt);
        db.set_file_text(file, "class A { int n = false; }");
        assert!(!compute_file_diagnostics(db.db(), file, FullSemantic).capped);
        assert_eq!(file_availability(db.db(), file, Lexical), Lexical);
    }

    #[test]
    fn slow_parse_in_planning_stays_capped_in_collection() {
        use std::time::Duration;
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let file = db.add_java("class A { int f() { return true; } }").0;
        db.seal_workspace();
        db.db_mut()
            .set_parse_observations(vlie_salsa::FullParseObservations::with_elapsed(|_| {
                Duration::from_secs(6)
            }));
        *logs.lock() = Some(Vec::new());
        let report =
            diagnostics_for(db.db(), &[file], &Schedule::LongestFirst, Jobs::Serial).unwrap();
        assert!(report[0].capped);
        assert!(report[0].diagnostics.is_empty());
        let queries = logs.lock().take().unwrap().join("\n");
        assert!(!queries.contains("inference("), "{queries}");
        assert_eq!(queries.matches("full_cst(").count(), 1, "{queries}");
        assert!(compute_file_diagnostics(db.db(), file, AvailabilityLevel::FullSemantic).capped);
    }

    #[test]
    fn a_capped_first_file_does_not_hide_a_source_path_miss() {
        let mut db = TestDb::new();
        let first = db
            .add_java(&format!(
                "class First {{ p.A a; {} }}",
                "int x = ; ".repeat(101)
            ))
            .0;
        let second = db.add_java("class Second { p.A a; }").0;
        let (_, source) = db.add_file_at(
            "sourcepath/p/A.java",
            "package q; class A {}",
            vlie_common::Language::Java,
        );
        db.seal_workspace();
        let paths = vlie_salsa::SourcePaths::new(
            db.db(),
            Default::default(),
            Some(vec!["sourcepath".into()]),
            [source].into_iter().collect(),
        );
        db.db_mut().set_source_paths(paths);
        assert!(compute_file_diagnostics(db.db(), first, AvailabilityLevel::FullSemantic).capped);
        let report = compute_file_diagnostics(db.db(), second, AvailabilityLevel::FullSemantic);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::SourceFileWithoutClass),
            "{:?}",
            report.diagnostics
        );
    }

    #[test]
    fn source_path_miss_is_per_compilation_scope() {
        use std::collections::BTreeMap;
        use vlie_common::DiagnosticKind::SourceFileWithoutClass;
        use vlie_common::Language;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, ModuleAssignments};

        let main = CompilationId {
            module: ":app".into(),
            name: "main".into(),
        };
        let count_j06010 = |db: &TestDb, file: SourceFile| {
            all_diagnostics(db.db(), file)
                .iter()
                .filter(|d| d.kind == SourceFileWithoutClass)
                .count()
        };

        for with_same_module in [false, true] {
            let mut db = TestDb::new();
            // Recorded first, unrecorded second: both refer to p.A.
            let (rec_first, rec_first_id) =
                db.add_file_at("a/First.java", "class First { p.A a; }", Language::Java);
            let (unrec_second, unrec_second_id) =
                db.add_file_at("b/Second.java", "class Second { p.A a; }", Language::Java);
            // Unrecorded first, recorded second: both refer to p.B.
            let (unrec_first, unrec_first_id) =
                db.add_file_at("c/Third.java", "class Third { p.B b; }", Language::Java);
            let (rec_second, rec_second_id) =
                db.add_file_at("d/Fourth.java", "class Fourth { p.B b; }", Language::Java);
            // Positive control: both in the same recorded compilation refer to p.C.
            let (same_first, same_first_id) =
                db.add_file_at("e/Fifth.java", "class Fifth { p.C c; }", Language::Java);
            let (same_second, same_second_id) =
                db.add_file_at("f/Sixth.java", "class Sixth { p.C c; }", Language::Java);

            let (_, sp_a) = db.add_file_at(
                "sourcepath/p/A.java",
                "package q; class A {}",
                Language::Java,
            );
            let (_, sp_b) = db.add_file_at(
                "sourcepath/p/B.java",
                "package q; class B {}",
                Language::Java,
            );
            let (_, sp_c) = db.add_file_at(
                "sourcepath/p/C.java",
                "package q; class C {}",
                Language::Java,
            );
            db.seal_workspace();

            let entries = vec![SmolStr::new("sourcepath")];
            let paths = vlie_salsa::SourcePaths::new(
                db.db(),
                BTreeMap::from([(SmolStr::new(":app"), entries.clone())]),
                Some(entries),
                [sp_a, sp_b, sp_c].into_iter().collect(),
            );
            db.db_mut().set_source_paths(paths);

            let compilations = FileCompilations::new(
                db.db(),
                BTreeMap::from([
                    (rec_first_id, main.clone()),
                    (rec_second_id, main.clone()),
                    (same_first_id, main.clone()),
                    (same_second_id, main.clone()),
                ]),
                BTreeMap::from([(main.clone(), Compilation::default())]),
            );
            db.db_mut().set_file_compilations(compilations);

            if with_same_module {
                let modules = ModuleAssignments::new(
                    db.db(),
                    BTreeMap::from([
                        (rec_first_id, ":app".into()),
                        (unrec_second_id, ":app".into()),
                        (unrec_first_id, ":app".into()),
                        (rec_second_id, ":app".into()),
                        (same_first_id, ":app".into()),
                        (same_second_id, ":app".into()),
                    ]),
                    BTreeMap::new(),
                );
                db.db_mut().set_module_assignments(modules);
            }

            assert_eq!(
                count_j06010(&db, rec_first),
                1,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                count_j06010(&db, unrec_second),
                1,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                count_j06010(&db, unrec_first),
                1,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                count_j06010(&db, rec_second),
                1,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                count_j06010(&db, same_first),
                1,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                count_j06010(&db, same_second),
                0,
                "with_same_module={with_same_module}"
            );
        }
    }

    #[test]
    fn saturated_parse_caps_diagnostics() {
        use vlie_salsa::AvailabilityLevel::*;
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let java = format!(
            "class A {{ void f() {{ {} }} int n = true; }}",
            "int x = ) ; ".repeat(200)
        );
        let kotlin = format!("{}\nval n: Int = true\n", "val x = )\n".repeat(200));
        let files = [db.add_java(&java).0, db.add_kotlin(&kotlin).0];
        db.seal_workspace();
        *logs.lock() = Some(Vec::new());
        let reports =
            diagnostics_for(db.db(), &files, &Schedule::LongestFirst, Jobs::Serial).unwrap();
        let queries = logs.lock().take().unwrap().join("\n");
        assert!(!queries.contains("inference("), "{queries}");
        for (file, report) in files.into_iter().zip(reports) {
            assert_eq!(
                vlie_parser::queries::full_cst(db.db(), file).errors.len(),
                100
            );
            let syntax = compute_file_diagnostics(db.db(), file, OpenFilesParsed);
            assert!(!syntax.diagnostics.is_empty());
            assert!(report.capped);
            assert_eq!(report.diagnostics, syntax.diagnostics);
            assert_eq!(
                compute_file_diagnostics(db.db(), file, FullSemantic).diagnostics,
                syntax.diagnostics
            );
        }
    }

    #[test]
    fn diagnostic_stages_follow_availability() {
        use vlie_salsa::AvailabilityLevel::*;
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs_at(logs.clone(), Lexical);
        let file = db
            .add_java(include_str!("../../../tests/diagnostics/java/01-syntax/TryWithoutCatchFinally_beside_later_stage_errors.java"))
            .0;
        db.seal_workspace();
        for level in [Lexical, OpenFilesParsed, FullyParsed, FullSemantic] {
            db.set_availability(level);
            *logs.lock() = Some(Vec::new());
            let report = compute_file_diagnostics(db.db(), file, level);
            assert!(!report.partial);
            let diagnostics = report.diagnostics;
            let queries = logs.lock().take().unwrap().join("\n");
            let ran = |name: &str| queries.contains(name);
            // Each stage runs once. Raising availability alone must leave
            // its memo available to every later stage (REQ-1035).
            assert_eq!(
                ran("syntax_diagnostics"),
                level == OpenFilesParsed,
                "{queries}"
            );
            assert_eq!(
                ran("resolution_diagnostics"),
                level == FullyParsed,
                "{queries}"
            );
            let codes: Vec<_> = diagnostics.iter().map(|d| d.code()).collect();
            match level {
                Lexical => assert!(queries.is_empty() && diagnostics.is_empty()),
                OpenFilesParsed => {
                    assert_eq!(codes, ["J01068"]);
                }
                FullyParsed => {
                    // `absent.Widget` may yet come from the classpath.
                    assert_eq!(codes, ["J01068"]);
                }
                FullSemantic => {
                    assert!(
                        ran("type_diagnostics") && ran("file_flow_diagnostics"),
                        "{queries}"
                    );
                    assert_eq!(codes, ["J03001", "J01068", "J08001"]);
                    assert_eq!(diagnostics, all_diagnostics(db.db(), file));
                }
            }
            if level < FullSemantic {
                for query in [
                    "inference(",
                    "type_diagnostics",
                    "file_flow_diagnostics",
                    "classpath_types",
                ] {
                    assert!(!ran(query), "{level:?}: {query}");
                }
            }
        }
    }

    /// Before the classpath loads, an import of a JDK, Kotlin stdlib or
    /// dependency declaration finds no target, so `FullyParsed` drops every
    /// missing-target finding and keeps the import errors source proves.
    #[test]
    fn fully_parsed_keeps_only_source_provable_import_errors() {
        use vlie_salsa::AvailabilityLevel::*;
        let mut db = TestDb::at_availability(FullyParsed);
        db.add_java("package p;\nclass Service {}\n");
        db.add_java("package q;\nclass Service {}\n");
        let (java, _) = db.add_java(
            "import java.util.List;\n\
             import java.util.*;\n\
             import static java.util.Collections.emptyList;\n\
             import static java.lang.Math.*;\n\
             import p.Service;\n\
             import q.Service;\n\
             class App {}\n",
        );
        db.add_kotlin("package a\nclass C\n");
        db.add_kotlin("package b\nclass C\n");
        let (kotlin, _) = db.add_kotlin(
            "import kotlin.math.max\n\
             import java.util.UUID\n\
             import a.C\n\
             import b.C\n",
        );
        db.seal_workspace();
        let codes = |db: &TestDb, file, level| -> Vec<_> {
            compute_file_diagnostics(db.db(), file, level)
                .diagnostics
                .iter()
                .map(|d| d.code())
                .collect()
        };
        // The two source classes aren't public, which their files prove too.
        assert_eq!(
            codes(&db, java, FullyParsed),
            ["J04006", "J04006", "J03003"]
        );
        assert_eq!(codes(&db, kotlin, FullyParsed), ["K03005"]);
        // This database has no classpath, so the full pipeline reports what
        // the startup levels hold back.
        let full = codes(&db, java, FullSemantic);
        for code in ["J03001", "J03002", "J03003", "J03006"] {
            assert!(full.contains(&code), "{code} missing from {full:?}");
        }
        assert!(codes(&db, kotlin, FullSemantic).contains(&"K03001"));
    }

    /// A Java file keeps every Error it has, past javac's default
    /// `-Xmaxerrs` of 100, which counts a compilation's output and not a
    /// file's (REQ-1273).
    #[test]
    fn a_java_file_keeps_every_error() {
        let src = format!("class Foo {{ void bar() {{ {} }} }}", "break; ".repeat(150));
        let (_db, sf) = TestDb::single_java(&src);
        let breaks = all_diagnostics(_db.db(), sf)
            .iter()
            .filter(|d| d.kind == vlie_common::DiagnosticKind::JBreakOutsideSwitchOrLoop)
            .count();
        assert_eq!(breaks, 150);
    }

    /// Where each J04005 lands in `src`, with a class directory holding a
    /// malformed `com/example/Bad.class` on the classpath.
    fn unreadable_class_reports(src: &str, case: &str) -> Vec<String> {
        let root = std::env::temp_dir().join(format!("vlie-j04005-{}-{case}", std::process::id()));
        let classes = root.join("com/example");
        std::fs::create_dir_all(&classes).unwrap();
        std::fs::write(classes.join("Bad.class"), b"not a class file").unwrap();

        let (mut db, sf) = TestDb::single_java(src);
        let entry = vlie_salsa::JarEntry::new(root.clone(), [7u8; 16]);
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![entry]);
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let at = all_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == vlie_common::DiagnosticKind::CannotAccessClassFile)
            .map(|d| src[d.range.start().into()..d.range.end().into()].to_string())
            .collect();
        std::fs::remove_dir_all(&root).ok();
        at
    }

    /// A reference to a classpath class whose class file is malformed is
    /// J04005, as javac's `cant.access` is, in a signature and in a body
    /// alike, whether qualified or a simple name the class's own package or
    /// an on-demand import reaches (REQ-9774).
    #[test]
    fn reference_to_an_unreadable_class_file_is_j04005() {
        assert_eq!(
            unreadable_class_reports(
                "class Use { com.example.Bad field; void m() { com.example.Bad local = null; } }",
                "qualified"
            ),
            ["com.example.Bad", "com.example.Bad"]
        );
        assert_eq!(
            unreadable_class_reports("package com.example; class Use { Bad field; }", "package"),
            ["Bad"]
        );
        assert_eq!(
            unreadable_class_reports(
                "import com.example.*; class Use { Bad field; }",
                "on-demand"
            ),
            ["Bad"]
        );
    }

    /// Sealed types arrived in Java 17, and below it javac reads no
    /// `PermittedSubclasses`, so implementing the JDK's sealed `ConstantDesc`
    /// from a JDK image is J14016 at 17 and no error at 16, as a `-source 16`
    /// build sees it (REQ-9772).
    #[test]
    fn a_sealed_class_file_is_sealed_from_java_17() {
        let jdk = vlie_stubs::detect_jdk();
        let Some(image) = jdk.path() else {
            return;
        };
        let sealed_errors = |java: u8| {
            let (mut db, sf) = TestDb::single_java(
                "final class Mine implements java.lang.constant.ConstantDesc { \
                 public Object resolveConstantDesc(java.lang.invoke.MethodHandles.Lookup l) \
                 { return null; } }",
            );
            let entry = vlie_salsa::JarEntry::new(image.to_path_buf(), [0u8; 16]);
            let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![entry]);
            let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
            db.db_mut().set_classpath(cp);
            db.seal_workspace();
            let versions = vlie_common::TargetVersions {
                java: vlie_common::JavaVersion(java),
                java_release: true,
                ..Default::default()
            };
            let versions = vlie_salsa::LanguageVersions::new(
                db.db(),
                std::collections::BTreeMap::new(),
                versions,
            );
            db.db_mut().set_language_versions(versions);
            all_diagnostics(db.db(), sf)
                .iter()
                .filter(|d| d.kind == vlie_common::DiagnosticKind::IllegalSealedSubtype)
                .count()
        };
        assert_eq!(sealed_errors(17), 1);
        assert_eq!(sealed_errors(16), 0);
    }

    /// A simple name that a type parameter or an enclosing class's member
    /// type declares names that, never the classpath class (JLS 6.4.1).
    #[test]
    fn a_shadowed_simple_name_is_no_j04005() {
        assert!(
            unreadable_class_reports(
                "import com.example.*; class Use<Bad> { Bad field; <Bad> void m(Bad b) {} }",
                "type-parameter"
            )
            .is_empty()
        );
        assert!(
            unreadable_class_reports(
                "import com.example.*; class Use { static class Bad {} Bad field; }",
                "member-type"
            )
            .is_empty()
        );
    }

    /// A class file for `binary_name`, a subclass of `Object` whose own
    /// `InnerClasses` entry has an outer class and a simple name, or, for an
    /// anonymous class, neither (JVM Spec 4.7.6).
    fn nested_class_file(binary_name: &str, simple_name: Option<&str>) -> Vec<u8> {
        let utf8 = |out: &mut Vec<u8>, s: &str| {
            out.push(1);
            out.extend_from_slice(&(s.len() as u16).to_be_bytes());
            out.extend_from_slice(s.as_bytes());
        };
        let outer = &binary_name[..binary_name.rfind('$').unwrap()];
        let mut pool = Vec::new();
        utf8(&mut pool, binary_name); // 1
        pool.extend_from_slice(&[7, 0, 1]); // 2: this class
        utf8(&mut pool, "java/lang/Object"); // 3
        pool.extend_from_slice(&[7, 0, 3]); // 4: Object
        utf8(&mut pool, "InnerClasses"); // 5
        utf8(&mut pool, outer); // 6
        pool.extend_from_slice(&[7, 0, 6]); // 7: outer class
        utf8(&mut pool, simple_name.unwrap_or("unused")); // 8
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
        out.extend_from_slice(&9u16.to_be_bytes());
        out.extend_from_slice(&pool);
        // Package access, `ACC_SUPER`; this, super; no interfaces, fields
        // or methods; one attribute.
        out.extend_from_slice(&[0x00, 0x20, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 1]);
        out.extend_from_slice(&[0, 5, 0, 0, 0, 10, 0, 1, 0, 2]);
        match simple_name {
            Some(_) => out.extend_from_slice(&[0, 7, 0, 8]),
            None => out.extend_from_slice(&[0, 0, 0, 0]),
        }
        out.extend_from_slice(&[0, 0]);
        out
    }

    /// The J13011 lines `src` reports with a class directory holding the
    /// anonymous class `p/Outer$1.class` and the member class
    /// `p/Outer$Named.class` on the classpath.
    fn anonymous_supertype_reports(src: &str, case: &str) -> Vec<String> {
        let root = std::env::temp_dir().join(format!("vlie-j13011-{}-{case}", std::process::id()));
        let classes = root.join("p");
        std::fs::create_dir_all(&classes).unwrap();
        std::fs::write(
            classes.join("Outer$1.class"),
            nested_class_file("p/Outer$1", None),
        )
        .unwrap();
        std::fs::write(
            classes.join("Outer$Named.class"),
            nested_class_file("p/Outer$Named", Some("Named")),
        )
        .unwrap();

        let (mut db, sf) = TestDb::single_java(src);
        let entry = vlie_salsa::JarEntry::new(root.clone(), [0x13; 16]);
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![entry]);
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let at = all_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == vlie_common::DiagnosticKind::CannotInheritFromAnonymous)
            .map(|d| src[d.range.start().into()..d.range.end().into()].to_string())
            .collect();
        std::fs::remove_dir_all(&root).ok();
        at
    }

    /// A supertype clause naming an anonymous class of a class file is
    /// J13028, javac's `cant.inherit.from.anon`, in `extends` and
    /// `implements` alike, and a named member class of the same file isn't
    /// (REQ-5623). No gold fixture can hold this condition: a fixture is
    /// source only, and an anonymous class of the JDK is package-private, so
    /// javac rejects a reference to it from any other package as an access
    /// error before it reaches the supertype check.
    #[test]
    fn an_anonymous_class_file_supertype_is_j13028() {
        assert_eq!(
            anonymous_supertype_reports("package p; class X extends Outer$1 {}", "extends"),
            ["Outer$1"]
        );
        assert_eq!(
            anonymous_supertype_reports("package p; class Y implements Outer$1 {}", "implements"),
            ["Outer$1"]
        );
        assert!(
            anonymous_supertype_reports("package p; class Z extends Outer.Named {}", "named")
                .is_empty()
        );
    }

    #[test]
    fn all_diagnostics_clean_file_is_empty() {
        let (mut db, sf) = TestDb::single_java("class A { void m() { int x = 1; } }");
        db.seal_workspace();
        assert!(all_diagnostics(db.db(), sf).is_empty());
    }

    #[test]
    fn all_diagnostics_surfaces_lexer_error() {
        // A stray control character is a lexer diagnostic — proves the syntax
        // phases reach the aggregate.
        let (mut db, sf) = TestDb::single_java("class A { \u{0007} }");
        db.seal_workspace();
        assert!(
            !all_diagnostics(db.db(), sf).is_empty(),
            "expected a lexer diagnostic in the aggregate"
        );
    }

    #[test]
    fn all_diagnostics_reports_unreachable_statement() {
        let (mut db, sf) =
            TestDb::single_java("class T { int f() { return 1; int x = 2; return x; } }");
        db.seal_workspace();
        assert!(
            all_diagnostics(db.db(), sf)
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::UnreachableStatement),
            "dead code after a return must yield J20001"
        );
    }

    #[test]
    fn all_diagnostics_reports_use_before_assignment() {
        let (mut db, sf) = TestDb::single_java("class T { int f() { int y; return y; } }");
        db.seal_workspace();
        assert!(
            all_diagnostics(db.db(), sf)
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::VariableMightNotBeInitialized),
            "reading an unassigned local must yield J21001"
        );
    }

    #[test]
    fn all_diagnostics_definite_assignment_all_paths_is_silent() {
        // Assigned on both branches → definitely assigned; no J21001.
        let (mut db, sf) = TestDb::single_java(
            "class T { int f(boolean b) { int z; if (b) { z = 1; } else { z = 2; } return z; } }",
        );
        db.seal_workspace();
        assert!(
            !all_diagnostics(db.db(), sf)
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::VariableMightNotBeInitialized),
            "a local assigned on every path must not yield J21001"
        );
    }

    /// JLS §6.3: a local declared in a switch block goes out of scope at the
    /// end of that block, so a same-named declaration after the switch is a
    /// fresh variable. Without a scope for the switch block, reads of the
    /// later `act` resolved back to the case-scoped binding — assigned only on
    /// a path that returns from inside the switch — and reported J21001.
    #[test]
    fn all_diagnostics_switch_case_local_does_not_shadow_a_later_same_named_local() {
        let (mut db, sf) = TestDb::single_java(
            "class T { int f(int id) { \
               switch (id) { case 1: int act = 5; return act; default: break; } \
               int act = 7; return act; } }",
        );
        db.seal_workspace();
        assert!(
            !all_diagnostics(db.db(), sf)
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::VariableMightNotBeInitialized),
            "a local declared after a switch must not resolve to a case-scoped binding"
        );
    }

    /// JLS §14.21: a basic `for`'s `ForUpdate` is a `StatementExpressionList`,
    /// not a `Statement`, so it is never subject to the unreachable-statement
    /// check — even when the body reaches it only through `continue` and the
    /// desugared update therefore lands in a predecessor-less block. Only the
    /// update's root expression was exempt, so an *operand* of `i = i + 1` was
    /// reported instead.
    #[test]
    fn all_diagnostics_for_update_operand_is_never_reported_unreachable() {
        let (mut db, sf) = TestDb::single_java(
            "class T { void f(int n) { \
               for (int i = 0; i < n; i = i + 1) { if (i > 2) { continue; } return; } } }",
        );
        db.seal_workspace();
        assert!(
            !all_diagnostics(db.db(), sf)
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::UnreachableStatement),
            "no part of a `for` update expression may be reported as J20001"
        );
    }

    #[test]
    fn all_diagnostics_reports_unreachable_past_a_syntax_error() {
        // A missing semicolon after the return doesn't stop flow analysis:
        // javac 25 under `--should-stop=ifError=FLOW` reports the missing `;`
        // and the unreachable declaration after it (ADR-0530).
        let (mut db, sf) = TestDb::single_java("class T { int f() { return 1 int x = 2; } }");
        db.seal_workspace();
        let kinds: Vec<_> = all_diagnostics(db.db(), sf)
            .iter()
            .map(|d| d.kind)
            .collect();
        assert!(kinds.contains(&vlie_common::DiagnosticKind::JExpectedSemicolon));
        assert!(kinds.contains(&vlie_common::DiagnosticKind::UnreachableStatement));
    }

    #[test]
    fn all_diagnostics_reports_unresolved_method_on_an_ordinary_file() {
        // The receiver is a locally declared class on purpose. This pair of
        // tests is about the classpath-completeness *gate*, so the receiver has
        // to resolve for either of them to reach it: a call on a receiver whose
        // own type is unknown is silent by design (an unknown receiver cannot
        // establish that a method is missing), and `Object` has no declaration
        // to resolve to in `TestDb`.
        let (mut db, sf) = TestDb::single_java(
            "class R {} class T { void f(R o) { o.thisMethodDoesNotExist(); } }",
        );
        db.seal_workspace();
        assert!(
            all_diagnostics(db.db(), sf)
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::UnresolvedMethod),
            "an unresolved method must yield J06005 on an ordinary file"
        );
    }

    #[test]
    fn all_diagnostics_suppresses_unresolved_method_for_classpath_incomplete_file() {
        // The completeness marker must be set before `all_diagnostics` is ever
        // queried for this file — it's a plain (untracked) field on the
        // concrete database, mutating it after the query has already been
        // memoized would not invalidate the cached result (same as
        // `LanguageVersions`'s existing pattern: set once at bootstrap, never
        // swapped mid-query in production).
        let (mut db, sf) = TestDb::single_java(
            "class R {} class T { void f(R o) { o.thisMethodDoesNotExist(); } }",
        );
        db.seal_workspace();

        let file_id = sf.file_id(db.db());
        let incomplete = std::collections::BTreeSet::from([file_id]);
        let inner = db.db_mut();
        let completeness = vlie_salsa::ClasspathCompleteness::new(inner, incomplete);
        inner.set_classpath_completeness(completeness);

        assert!(
            !all_diagnostics(db.db(), sf)
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::UnresolvedMethod),
            "J06005 must be suppressed for a classpath-incomplete file"
        );
    }

    /// REQ-9760: a file the default build doesn't compile reports no Error,
    /// and keeps every other diagnostic.
    #[test]
    fn a_file_outside_the_default_build_reports_no_error() {
        let source = "class R {} class T { void f(R o) { o.missing(); int x = 1 / 0; } }";
        let not_error = |diags: &[Diagnostic]| -> Vec<Diagnostic> {
            diags
                .iter()
                .filter(|d| d.kind.default_severity() != vlie_common::Severity::Error)
                .cloned()
                .collect()
        };
        let (mut built, sf) = TestDb::single_java(source);
        built.seal_workspace();
        let all = all_diagnostics(built.db(), sf);
        assert!(
            all.iter()
                .any(|d| d.kind.default_severity() == vlie_common::Severity::Error),
            "the fixture must have an Error to drop"
        );

        let (mut unbuilt, sf) = TestDb::single_java(source);
        unbuilt.seal_workspace();
        let file_id = sf.file_id(unbuilt.db());
        let inner = unbuilt.db_mut();
        let default_build =
            vlie_salsa::DefaultBuild::new(inner, std::collections::BTreeSet::from([file_id]));
        inner.set_default_build(default_build);
        let kept = all_diagnostics(unbuilt.db(), sf);
        assert!(
            kept.iter()
                .all(|d| d.kind.default_severity() != vlie_common::Severity::Error)
        );
        assert_eq!(&kept[..], &not_error(&all)[..]);
    }

    /// The missing name is found before the declaration proves to stand where
    /// none may, and both are reported at the `:`.
    #[test]
    fn a_missing_name_comes_before_the_misplaced_declaration_at_its_offset() {
        let codes = |statement: &str| {
            let source = format!("class A {{ void f(boolean b) {{ if (b) {statement} }} }}");
            let (mut db, sf) = TestDb::single_java(&source);
            db.seal_workspace();
            all_diagnostics(db.db(), sf)
                .iter()
                .map(Diagnostic::code)
                .collect::<Vec<_>>()
        };
        let missing = codes("final int: ;");
        assert!(missing.contains(&"J01006"), "{missing:?}");
        assert!(!missing.contains(&"J01077"), "{missing:?}");
        assert_eq!(codes("final int s;"), ["J01077"]);
    }

    #[test]
    fn all_diagnostics_is_sorted_by_position() {
        let (mut db, sf) = TestDb::single_java("class A { \u{0007} \u{0007} }");
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        assert!(
            diags
                .windows(2)
                .all(|w| w[0].range.start() <= w[1].range.start()),
            "aggregate must be ordered by range start"
        );
    }
}

#[cfg(test)]
mod incremental_property;

#[cfg(test)]
mod bug_1027_conformance_tests {
    use super::*;
    use vlie_common::{DiagnosticKind, Language};
    use vlie_salsa::TestDb;

    #[test]
    fn static_star_import_ignores_instance_members() {
        let mut db = TestDb::new();
        db.add_file_at(
            "p/Base.java",
            "package p;\npublic class Base { public int size; public static int COUNT = 1; }\n",
            Language::Java,
        );
        let (sf, _) = db.add_file_at(
            "q/Use.java",
            "package q;\nimport static p.Base.*;\nclass Use {\n  void f() { int x = size; int y = COUNT; }\n}\n",
            Language::Java,
        );
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
        assert!(
            kinds
                .iter()
                .any(|k| matches!(k.code(), "J06001" | "J06004" | "J06007")),
            "static star import must not import instance field `size`: {diags:?}"
        );
    }

    #[test]
    fn local_class_extends_sibling_local_class() {
        let (mut db, sf) = TestDb::single_java(
            "class Host {
               void m() {
                 class Base { int value = 1; int get() { return value; } }
                 class Sub extends Base { int read() { return get() + value; } }
               }
             }",
        );
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "local class extending sibling local class must inherit its members: {diags:?}"
        );
    }

    #[test]
    fn recursive_ctor_check_accounts_for_varargs() {
        let (mut db, sf) = TestDb::single_java(
            "class A {
               A(String s) { this(s, 1); }
               A(Object... args) {}
             }",
        );
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::RecursiveConstructorInvocation),
            "constructor delegating to varargs overload must not report J24004: {diags:?}"
        );
        let (mut db2, sf2) = TestDb::single_java(
            "class B {
               B(String s) { this((Object) s); }
               B(Object... args) {}
             }",
        );
        db2.seal_workspace();
        let diags2 = all_diagnostics(db2.db(), sf2);
        assert!(
            !diags2
                .iter()
                .any(|d| d.kind == DiagnosticKind::RecursiveConstructorInvocation),
            "1-arg ctor delegating to varargs overload with 1 arg must not report J24004: {diags2:?}"
        );
    }

    #[test]
    fn cyclic_annotation_ignores_type_arguments() {
        let (mut db, sf) = TestDb::single_java(
            "@interface MyAnn {
               Class<? extends MyAnn> value();
             }",
        );
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::CyclicAnnotationElement),
            "Class<? extends MyAnn> is not a cyclic annotation element: {diags:?}"
        );
    }

    #[test]
    fn catch_clause_resolves_qualified_exception_type() {
        let (mut db, sf) = TestDb::single_java(
            "class OuterA { static class Ex extends Exception {} }
             class OuterB { static class Ex extends Exception {} }
             class Test {
               void f() {
                 try {}
                 catch (OuterA.Ex e) {}
                 catch (OuterB.Ex e) {}
               }
             }",
        );
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::ExceptionAlreadyCaught),
            "distinct qualified OuterA.Ex and OuterB.Ex must not report J23004: {diags:?}"
        );
    }

    #[test]
    fn named_module_honors_add_exports() {
        let mut db = TestDb::new();
        db.add_file_at("a/module-info.java", "module mod.a { }\n", Language::Java);
        db.add_file_at(
            "a/internal/Secret.java",
            "package internal;\npublic class Secret {}\n",
            Language::Java,
        );
        db.add_file_at(
            "b/module-info.java",
            "module mod.b { requires mod.a; }\n",
            Language::Java,
        );
        let (sf, _) = db.add_file_at(
            "b/use/Use.java",
            "package use;\nimport internal.Secret;\npublic class Use { Secret s; }\n",
            Language::Java,
        );
        db.seal_workspace();
        let opts = vlie_salsa::JavacOptions::parse(&[
            "--add-exports".to_string(),
            "mod.a/internal=mod.b".to_string(),
        ]);
        let compiler = vlie_salsa::CompilerOptions::new(
            db.db_mut(),
            Default::default(),
            Default::default(),
            std::sync::Arc::new(opts),
            Default::default(),
            std::sync::Arc::default(),
        );
        db.db_mut().set_compiler_options(compiler);
        let diags = all_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::TypeNotVisibleAcrossModule),
            "named module must honor --add-exports mod.a/internal=mod.b: {diags:?}"
        );
    }

    #[test]
    fn bug_1028_sealed_patched_same_module_emits_no_j14027() {
        let mut db = TestDb::new();
        let (sf_base, base_fid) = db.add_file_at(
            "patch/p/Base.java",
            "package p;\npublic sealed interface Base permits q.Sub {}\n",
            Language::Java,
        );
        let (_, sub_fid) = db.add_file_at(
            "patch/q/Sub.java",
            "package q;\npublic final class Sub implements p.Base {}\n",
            Language::Java,
        );
        db.seal_workspace();
        let mut placements = std::collections::BTreeMap::new();
        placements.insert(
            base_fid,
            vlie_salsa::ModulePlacement::Patch {
                name: "java.base".into(),
            },
        );
        placements.insert(
            sub_fid,
            vlie_salsa::ModulePlacement::Patch {
                name: "java.base".into(),
            },
        );
        let mp = vlie_salsa::ModulePlacements::new(db.db_mut(), placements);
        db.db_mut().set_module_placements(mp);
        let diags = all_diagnostics(db.db(), sf_base);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                DiagnosticKind::PermittedSubtypeInOtherPackage
                    | DiagnosticKind::PermittedSubtypeInOtherModule
            )),
            "sealed type and permitted subtype patched into same module must not emit J14027 or J14041: {diags:?}"
        );
    }

    /// A sealed type that permits a subtype patched into another named module
    /// is J14041, javac's `class.in.module.cant.extend.sealed.in.diff.module`.
    /// No gold fixture can hold this condition: a sealed type names a permitted
    /// subtype in another module only when its module reads that module, and
    /// the subtype extends the sealed type, so the module graph of the two
    /// source modules is cyclic and javac rejects it as such; only a patched
    /// module placement reaches the check.
    #[test]
    fn a_permitted_subtype_patched_into_another_module_is_j14041() {
        let mut db = TestDb::new();
        let (sf_base, base_fid) = db.add_file_at(
            "patch/p/Base.java",
            "package p;\npublic sealed interface Base permits q.Sub {}\n",
            Language::Java,
        );
        let (_, sub_fid) = db.add_file_at(
            "patch/q/Sub.java",
            "package q;\npublic final class Sub implements p.Base {}\n",
            Language::Java,
        );
        db.seal_workspace();
        let mut placements = std::collections::BTreeMap::new();
        placements.insert(
            base_fid,
            vlie_salsa::ModulePlacement::Patch {
                name: "java.base".into(),
            },
        );
        placements.insert(
            sub_fid,
            vlie_salsa::ModulePlacement::Patch {
                name: "java.sql".into(),
            },
        );
        let mp = vlie_salsa::ModulePlacements::new(db.db_mut(), placements);
        db.db_mut().set_module_placements(mp);
        let kinds: Vec<_> = all_diagnostics(db.db(), sf_base)
            .iter()
            .map(|d| d.kind)
            .filter(|k| {
                matches!(
                    k,
                    DiagnosticKind::PermittedSubtypeInOtherPackage
                        | DiagnosticKind::PermittedSubtypeInOtherModule
                )
            })
            .collect();
        assert_eq!(kinds, [DiagnosticKind::PermittedSubtypeInOtherModule]);
    }

    #[test]
    fn bug_1028_java_8_file_emits_no_j25016() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_file_at(
            "src/java/lang/Helper.java",
            "package java.lang;\npublic class Helper {}\n",
            Language::Java,
        );
        db.seal_workspace();
        let versions = vlie_common::TargetVersions {
            java: vlie_common::JavaVersion(8),
            java_compiler: vlie_common::JavaVersion(8),
            ..Default::default()
        };
        let lv =
            vlie_salsa::LanguageVersions::new(db.db(), std::collections::BTreeMap::new(), versions);
        db.db_mut().set_language_versions(lv);
        let diags = all_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::PackageInOtherModule),
            "Java 8 file must not emit JPMS J25016: {diags:?}"
        );
    }

    #[test]
    fn bug_1028_switch_case_cast_before_arrow_parses_cleanly() {
        let (mut db, sf) = TestDb::single_java(
            "class A {
               static final byte C = 1;
               void f(int x) {
                 switch (x) {
                   case (int) C -> { return; }
                   default -> {}
                 }
               }
             }",
        );
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        let syntax: Vec<_> = diags
            .iter()
            .filter(|d| d.kind.code().starts_with("J01"))
            .collect();
        assert!(
            syntax.is_empty(),
            "case (int) C -> {{ ... }} must parse without syntax errors: {syntax:?}"
        );
    }

    #[test]
    fn bug_1027_diamond_does_not_match_rigid_class_type_param() {
        let (mut db, sf) = TestDb::single_java(
            "class Box<E> {}
             interface It<E> {}
             class Impl<E> implements It<E> { Impl(Box<E> b) {} }
             class Performer<I extends Box<E>, E> {
               private void perform(It<E> it) {}
               public void perform(I in) {
                 perform(new Impl<>(in));
               }
             }",
        );
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        let errors: Vec<_> = diags.iter().filter(|d| d.kind.code() == "J11006").collect();
        assert!(
            errors.is_empty(),
            "diamond Impl<>(in) must not match rigid class type variable I: {errors:?}"
        );
    }

    #[test]
    fn bug_1027_conditional_primitive_and_null_unboxes_to_primitive_return() {
        let Some(jdk) = vlie_gold::jdk_jar_entry() else {
            return;
        };
        let mut db = TestDb::new();
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> =
            std::sync::Arc::from([jdk.clone()].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        let (sf, _) = db.add_file_at(
            "A.java",
            "class A {
               long ok(boolean b, long v) { return b ? v : null; }
               int bad(boolean b) { return b ? null : null; }
             }",
            Language::Java,
        );
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        let j08001: Vec<_> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::TypeMismatch)
            .collect();
        assert_eq!(
            j08001.len(),
            1,
            "only `b ? null : null` (not `b ? v : null`) must emit J08001: {j08001:?}"
        );
    }

    #[test]
    fn bug_1027_raw_generic_inner_class_is_reifiable_in_instanceof_java_11() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_file_at(
            "Outer.java",
            "class Outer<E> {
               class GenericInner<X> {
                 boolean ok(Object o) { return o instanceof GenericInner; }
               }
               class PlainInner {
                 boolean bad(Object o) { return o instanceof PlainInner; }
               }
             }",
            Language::Java,
        );
        db.seal_workspace();
        let versions = vlie_common::TargetVersions {
            java: vlie_common::JavaVersion(11),
            java_compiler: vlie_common::JavaVersion(11),
            ..Default::default()
        };
        let lv =
            vlie_salsa::LanguageVersions::new(db.db(), std::collections::BTreeMap::new(), versions);
        db.db_mut().set_language_versions(lv);
        let diags = all_diagnostics(db.db(), sf);
        let j27014: Vec<_> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::JFeatureBelowMinVersion)
            .collect();
        assert_eq!(
            j27014.len(),
            1,
            "only PlainInner (not raw GenericInner) must emit J27014 on Java 11: {j27014:?}"
        );
    }

    #[test]
    fn bug_1027_nested_generic_covariant_wildcard_return_propagates() {
        let (mut db, sf) = TestDb::single_java(
            "class Box<X> {}
             class Holder<X> {}
             class A {
               <T> Holder<T> ok(Box<T> c) { return g(toSub(c)); }
               <T> Box<? extends T> toSub(Box<T> c) { return c; }
               <U> Holder<U> g(Box<U> c) { return null; }
             }",
        );
        db.seal_workspace();
        let diags = all_diagnostics(db.db(), sf);
        let errors: Vec<_> = diags
            .iter()
            .filter(|d| d.kind.code().starts_with("J10") || d.kind.code().starts_with("J08"))
            .collect();
        assert!(
            errors.is_empty(),
            "nested generic call returning Box<? extends T> must propagate without J10002: {errors:?}"
        );
    }
}

/// Size every crate's memo capacities for `budget`.
///
/// One call site for the whole pipeline, so a consumer does not have to know
/// which crates hold LRU-capped queries. See [`vlie_common::MemoBudget`] for
/// what the numbers mean and why the pool term is sized the way it is.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        suppression::set_memo_capacity(db, cap);
        references::set_memo_capacity(db, cap);
        documentation::java::set_memo_capacity(db, cap);
        argument_labels::set_memo_capacity(db, cap);
        class_files::set_memo_capacity(db, cap);
        module_graph::set_memo_capacity(db, cap);
        semantic::set_memo_capacity(db, cap);
        hir::set_memo_capacity(db, cap);
    }
    vlie_parser::queries::set_memo_capacity(db, budget);
    vlie_stubs::set_memo_capacity(db, budget);
    vlie_def::queries::set_memo_capacity(db, budget);
    vlie_resolve::set_memo_capacity(db, budget);
    vlie_hir::set_memo_capacity(db, budget);
    vlie_infer::set_memo_capacity(db, budget);
    vlie_cfg::set_memo_capacity(db, budget);
}
