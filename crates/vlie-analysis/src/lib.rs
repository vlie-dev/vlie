// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File-level diagnostic aggregation for the Vlie platform.
//!
//! [`all_diagnostics`] is the single query that combines every pipeline stage's
//! diagnostics for one file. `vlie check` uses it at every availability level.
//! The LSP calls [`compute_file_diagnostics`] to select the available stages.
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

pub mod class_files;
pub mod compilation;
pub mod counters;
pub mod driver;
pub mod external;
pub mod hir;
pub mod kotlin_stdlib;
pub mod module_graph;
mod processing;
pub mod semantic;
pub mod suppression;
pub mod views;

pub use class_files::{CompletedClassFiles, class_file_diagnostics, class_files_completed};
pub use compilation::{CompilationDiagnostic, compilation_diagnostics, werror_diagnostic};
pub use driver::{
    BatchResult, CostKey, CostLedger, DriverError, DriverEvent, ForcingTotals, Jobs, JobsSource,
    PHASE_TARGET, Schedule, StoreCosts, UnitReport, diagnostics_for, diagnostics_for_costed,
    diagnostics_for_streaming, diagnostics_for_streaming_at, diagnostics_resuming, forcing_totals,
    order_by_cost, resolve_jobs, warm_shared_queries,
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
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

/// Every diagnostic Vlie can emit for `file`, across all stages, ordered by
/// source position.
///
/// The union of the syntax phases (lexer + parser + syntax analysis), name
/// resolution, type inference, the flow analysis, and the semantic analysis.
/// Sorted by range, with no limit on their number (REQ-1273).
#[salsa::tracked(lru = 128, returns(clone))]
pub fn all_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    use vlie_common::counters::AnalysisPhase;
    vlie_common::alloc_stats::measure_allocs(vlie_common::alloc_stats::Phase::Diagnostics, || {
        // Each stage query it forces opens its own span, so this phase is
        // charged only the merging, filtering and sorting done here.
        vlie_common::phase_spans::phase_span(AnalysisPhase::Collection, || {
            let out = all_diagnostics_inner(db, file, AvailabilityLevel::FullSemantic);
            counters::FILES_COLLECTED.incr();
            counters::DIAGNOSTICS_COLLECTED.add(out.len() as u64);
            out
        })
    })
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
fn drop_syntax_errors_javac_drops(out: &mut Vec<Diagnostic>, syntax_len: usize) -> usize {
    let is_error = |d: &Diagnostic| d.kind.default_severity() == vlie_common::Severity::Error;
    let stage = |d: &Diagnostic| d.javac_stage().unwrap_or(JavacStage::Attribution);
    // javac's report order: by the offset it reports at, and at one offset
    // the lexer's error first, then the parser's syntax errors there, then
    // the checks it makes once it has read a construct ending there.
    let mut order: Vec<usize> = (0..syntax_len)
        .filter(|&i| {
            is_error(&out[i]) && matches!(stage(&out[i]), JavacStage::Lexer | JavacStage::Syntax)
        })
        .collect();
    order.sort_by_key(|&i| {
        let d = &out[i];
        let reported_at = d.reported_at().max(d.range.start());
        let rank = match stage(d) {
            JavacStage::Lexer => 0,
            _ if reported_at > d.range.start() => 2,
            _ => 1,
        };
        (reported_at, rank, d.range.start())
    });
    let mut dropped = vec![false; out.len()];
    let mut mark = None;
    for i in order {
        let start = out[i].range.start();
        if stage(&out[i]) == JavacStage::Syntax && mark.is_some_and(|mark| start <= mark) {
            dropped[i] = true;
        }
        mark = Some(start);
    }
    let removed = dropped.iter().filter(|&&d| d).count();
    let mut dropped = dropped.into_iter();
    out.retain(|_| !dropped.next().unwrap_or(false));
    syntax_len - removed
}

/// Collect the stages available to an editor request. Keep the untracked
/// startup level outside the memoized full-pipeline query.
pub fn compute_file_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    level: AvailabilityLevel,
) -> Arc<[Diagnostic]> {
    match level {
        AvailabilityLevel::Lexical => Arc::from([]),
        AvailabilityLevel::OpenFilesParsed | AvailabilityLevel::FullyParsed => {
            all_diagnostics_inner(db, file, level)
        }
        AvailabilityLevel::FullSemantic => all_diagnostics(db, file),
    }
}

fn all_diagnostics_inner(
    db: &dyn Db,
    file: SourceFile,
    level: AvailabilityLevel,
) -> Arc<[Diagnostic]> {
    // ADR-0570: a file read from the source path alone is compiled by no
    // compilation, and javac reports what reading it raises at the
    // reference that made it read the file, not in the file.
    if vlie_salsa::is_source_path_file(db, file.file_id(db)) {
        return Arc::from([]);
    }
    // Model by-products.
    let syntax = vlie_parser::queries::syntax_diagnostics(db, file);
    // Kotlin keeps the older, coarser rule below until its phase: any
    // `Error`-severity syntax finding drops the reports error recovery makes
    // unreliable; a warning (`K12012`, `K19008`) drops nothing.
    let has_syntax_errors = file.language(db) != vlie_common::Language::Java
        && syntax
            .iter()
            .any(|d| d.kind.default_severity() == vlie_common::Severity::Error);
    // ADR-0530: no stage hides another's findings in a Java file, as javac
    // reports every stage's errors once it doesn't stop at its first.
    let resolution = (level >= AvailabilityLevel::FullyParsed)
        .then(|| vlie_resolve::resolution_diagnostics(db, file));
    let semantic = (level == AvailabilityLevel::FullSemantic).then(|| {
        [
            vlie_infer::type_diagnostics(db, file),
            vlie_cfg::file_flow_diagnostics(db, file),
            semantic_diagnostics(db, file),
            hir_diagnostics(db, file),
            module_diagnostics(db, file),
        ]
    });
    // Keep stage order for ties and allocate once even for large files.
    let stages = std::iter::once(&syntax)
        .chain(resolution.iter())
        .chain(semantic.iter().flatten());
    let mut out = Vec::with_capacity(stages.clone().map(|stage| stage.len()).sum());
    for stage in stages {
        out.extend(stage.iter().cloned());
    }
    if level == AvailabilityLevel::FullSemantic {
        out.extend(external::file_diagnostics(db, file).iter().cloned());
    }
    trim_ranges(db, file, &mut out, syntax.len());
    if file.language(db) == vlie_common::Language::Java {
        place_not_a_statement(db, file, &mut out, syntax.len());
        let syntax_len = drop_syntax_errors_javac_drops(&mut out, syntax.len());
        keep_first_use_of_each_feature(&mut out, syntax_len);
        if level == AvailabilityLevel::FullSemantic {
            keep_first_source_path_miss(db, file, &mut out);
        }
    }

    // Reachability, definite-assignment, and return-completeness/return-value
    // reconciliation all depend on well-formed control flow. Error recovery
    // synthesizes control flow and leaves dangling operands, so these are
    // unreliable when the file failed to parse — drop them when any syntax error
    // is present. Everything else survives.
    if has_syntax_errors {
        use vlie_common::DiagnosticKind::*;
        out.retain(|d| {
            !matches!(
                d.kind,
                UnreachableStatement
                    | KUnreachableCode
                    | InitializerCannotCompleteNormally
                    | SwitchExpressionCompletesNormally
                    | SwitchExpressionNoResultExpressions
                    | VariableMightNotBeInitialized
                    | FinalParameterAssignment
                    | AssignmentToFinal
                    | FinalVariableMightAlreadyBeAssigned
                    | FinalVariableAssignedInLoop
                    | MissingReturnStatement
                    | KNoReturnInFunctionWithBlockBody
                    | KReturnNotAllowed
                    | KUninitializedVariable
                    | KValReassignment
                    | KUnusedVariable
                    | KVariableNeverRead
                    | KAssignedValueIsNeverRead
                    | KVariableInitializerIsRedundant
                    | MissingReturnValue
                    | UnexpectedReturnValue
                    | NonExhaustiveSwitchExpression
                    | NonExhaustiveSwitchStatement
                    // Error recovery synthesizes bogus paths and type refs
                    // (a bare type name mis-parsed into value position, an
                    // operand dropped from a broken cast), so "cannot find
                    // symbol" reports are unreliable on a file that failed to
                    // parse. Drop them; the syntax error is the real report.
                    | UnresolvedName
                    | UnresolvedTypeRef
                    | KUnresolvedTypeRef
                    | KInvisibleReference
                    | KInvisibleSetter
                    | KNoThis
                    | KSuperNotAvailable
                    | KAmbiguousSuper
                    | KInaccessibleOuterClassReceiver
                    | UnresolvedQualifierSegment
                    // Same rationale: recovery can mis-parse a type name into a
                    // value position (`catch(T e)` with no `try`), so a
                    // "type used as a value" report is unreliable here.
                    | UnexpectedType
                    | JPatternExpected
            )
        });
    }

    // A file discovered only by `bootstrap_workspace`'s workspace-root
    // catch-all (no synced or convention module claimed it) has no resolved
    // classpath beyond the JDK/Kotlin stdlib — every third-party reference is
    // guaranteed unresolved. Suppress exactly the diagnostic families whose
    // entire premise is a complete classpath; syntax, structural, and other
    // semantic diagnostics stay. See
    // `project/specs/SPC-0150-workspace-bootstrap.md`.
    let classpath_incomplete = db
        .classpath_completeness()
        .is_some_and(|cc| cc.is_incomplete(db, file.file_id(db)));
    if classpath_incomplete {
        use vlie_common::DiagnosticKind::*;
        out.retain(|d| {
            !matches!(
                d.kind,
                UnresolvedImport
                    | UnresolvedQualifierSegment
                    | UnresolvedName
                    | UnresolvedMethod
                    | UnresolvedField
                    | UnresolvedTypeRef
                    | KUnresolvedImport
                    | KUnresolvedTypeRef
                    | KUnresolvedReference
                    | KUnresolvedReferenceWrongReceiver
            )
        });
    }

    // Before `FullSemantic` no classpath is installed, so an import that names
    // a JDK, Kotlin stdlib or dependency declaration finds no target. Only a
    // finding that the target is missing depends on that absence; an import
    // error source declarations prove, such as a clash with the file's own
    // type, stays.
    if level < AvailabilityLevel::FullSemantic {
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

    finish(db, file, out)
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
            other.content(db).contains(simple) && source_path_misses(db, other).contains(class)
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
    let compilations = db.file_compilations();
    let assignments = db.module_assignments();
    let own_compilation = compilations.and_then(|c| c.compilation_of(db, own));
    let own_module = assignments.and_then(|a| a.module_of(db, own));
    workspace
        .files(db)
        .iter()
        .copied()
        .take_while(|&f| f != own)
        .filter(|&f| !vlie_salsa::is_source_path_file(db, f))
        .filter(|&f| match &own_compilation {
            Some(own) => compilations.and_then(|c| c.compilation_of(db, f)).as_ref() == Some(own),
            None => assignments.and_then(|a| a.module_of(db, f)) == own_module,
        })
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
            .find(|n| n.kind() == vlie_common::SyntaxKind::EXPR_STMT)
            .and_then(|statement| statement.children().next());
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

/// Apply suppressions and, in Java, javac's one Error per position, then
/// sort `out`.
fn finish(db: &dyn Db, file: SourceFile, mut out: Vec<Diagnostic>) -> Arc<[Diagnostic]> {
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
    // first (ADR-0530, REQ-1272). Nothing is dropped for its count: javac's
    // `-Xmaxerrs` and `-Xmaxwarns` count a whole compilation's output
    // (ADR-0579, REQ-1273).
    if file.language(db) == vlie_common::Language::Java {
        let mut error_starts = rustc_hash::FxHashSet::default();
        out.retain(|d| {
            d.kind.default_severity() != vlie_common::Severity::Error
                || error_starts.insert(d.reported_at())
        });
    }

    // A stable sort by range: the stages' fixed order decides ties, so the
    // same file gives the same list whatever ran before it (REQ-9893), and
    // the earlier stage's report stays first at a position.
    out.sort_by_key(|d| (d.range.start(), d.range.end()));
    Arc::from(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn diagnostic_stages_follow_availability() {
        use vlie_salsa::AvailabilityLevel::*;
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs_at(logs.clone(), Lexical);
        let file = db
            .add_java(include_str!("../../../tests/diagnostics/java/01-syntax/TryWithoutCatchFinally_progressive_stages.java"))
            .0;
        db.seal_workspace();
        for level in [Lexical, OpenFilesParsed, FullyParsed, FullSemantic] {
            db.set_availability(level);
            *logs.lock() = Some(Vec::new());
            let diagnostics = compute_file_diagnostics(db.db(), file, level);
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
                        ran("all_diagnostics")
                            && ran("type_diagnostics")
                            && ran("file_flow_diagnostics"),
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
                .iter()
                .map(|d| d.code())
                .collect()
        };
        assert_eq!(codes(&db, java, FullyParsed), ["J03003"]);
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
mod incremental_property {
    use super::*;
    use vlie_salsa::TestDb;

    /// Observe the analysis at several layers, not just the top.
    ///
    /// `all_diagnostics` alone is too coarse an observable: a stale memo can be
    /// genuinely wrong without changing any *reported* diagnostic for a given
    /// input, and the first version of this harness missed the known
    /// `TypeDecl` backdating bug for exactly that reason while a direct
    /// test of `parameterized_supertypes` caught it immediately. A property
    /// test is only as strong as what it looks at, so intermediate queries are
    /// part of the observable.
    fn observe(db: &TestDb, sf: vlie_salsa::SourceFile) -> Vec<String> {
        let mut out: Vec<String> = all_diagnostics(db.db(), sf)
            .iter()
            .map(|d| format!("diag {:?}@{:?}:{}", d.kind, d.range, d.message()))
            .collect();

        // Names visible at each function's root scope. `visible_names_in_scope`
        // is memoized per scope, and a completion result that goes stale after
        // an edit is exactly the defect batch analysis cannot see.
        for func in vlie_hir::file_functions(db.db(), sf).iter() {
            let bws = vlie_hir::function_body(db.db(), *func);
            let names: Vec<String> = vlie_resolve::visible_names_at(
                db.db(),
                *func,
                bws.scopes.root,
                vlie_resolve::Namespace::Value,
                None,
            )
            .iter()
            .map(|c| c.name.to_string())
            .collect();
            out.push(format!("visible {}: {}", out.len(), names.join(",")));
        }

        // Supertype chains of every type declared in the file. This is the
        // layer the backdating bug corrupted, and it is invisible from the
        // diagnostic output for many inputs.
        let tree = vlie_def::queries::item_tree(db.db(), sf);
        for item in tree.items.iter() {
            let vlie_def::Item::Class(class) = item else {
                continue;
            };
            let Some(name) = class.name.as_ref() else {
                continue;
            };
            let Some(tid) = vlie_def::resolve_type_id(db.db(), "", name.as_str()) else {
                continue;
            };
            let ty = vlie_types::Type::new(
                db.db(),
                vlie_types::TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: None,
                },
                vlie_types::Nullability::NotNull,
            );
            out.push(format!(
                "supers {}: {}",
                name.as_str(),
                render_supertypes(db, ty)
            ));
        }

        observe_inference(db, sf, &mut out);
        out
    }

    /// `origin` with every `FileId` shown as the file's path, so two databases
    /// that number their files differently still print the same text.
    fn render_origin(db: &TestDb, origin: &vlie_salsa::DeclOrigin) -> String {
        use vlie_salsa::DeclOrigin;
        let file_path = |file: vlie_salsa::FileId| {
            db.db()
                .lookup_file(file)
                .map_or_else(|| format!("{file:?}"), |sf| sf.path(db.db()).to_string())
        };
        match origin {
            DeclOrigin::Source(file) => format!("Source({})", file_path(*file)),
            DeclOrigin::MethodTypeParams {
                file,
                top_level,
                nesting,
                member_index,
            } => format!(
                "MethodTypeParams({}, top_level={top_level}, nesting={nesting:?}, member={member_index})",
                file_path(*file)
            ),
            DeclOrigin::InnerMethodTypeParams {
                class_origin,
                member_index,
            } => format!(
                "InnerMethodTypeParams({}, member={member_index})",
                render_origin(db, class_origin)
            ),
            DeclOrigin::Local {
                file,
                top_level,
                nesting,
                owner,
                inner,
                local_index,
            } => format!(
                "Local({}, top_level={top_level:?}, nesting={nesting:?}, owner={owner:?}, inner={inner:?}, local={local_index})",
                file_path(*file)
            ),
            DeclOrigin::Anonymous {
                file,
                top_level,
                nesting,
                owner,
                inner,
                anon_index,
            } => format!(
                "Anonymous({}, top_level={top_level:?}, nesting={nesting:?}, owner={owner:?}, inner={inner:?}, anon={anon_index})",
                file_path(*file)
            ),
            other => format!("{other:?}"),
        }
    }

    /// The declared type parameters of `owner`, read solely from `type_decl`.
    ///
    /// Unlike [`declared_bounds`] (which resolves bound names through the
    /// enclosing class's item tree), this tracked probe depends on `type_decl`
    /// alone, so it goes stale whenever `type_decl` falsely backdates even for
    /// a method inside a class whose item tree changed.
    #[salsa::tracked(returns(clone))]
    fn declared_type_params<'db>(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
    ) -> std::sync::Arc<[vlie_def::TypeParamDecl]> {
        vlie_def::type_decl(db, owner).type_params(db)
    }

    /// The declared bounds of type parameter `index` of `owner`, as the
    /// memoized `type_decl` gives them.
    #[salsa::tracked(returns(clone))]
    fn declared_bounds<'db>(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        index: u16,
    ) -> (Vec<(vlie_salsa::FqName, vlie_salsa::DeclOrigin)>, Vec<u16>) {
        let decl = vlie_def::type_decl(db, owner);
        let bounds = decl
            .type_param_bounds(db, index as usize)
            .iter()
            .map(|b| (b.fqn(db), b.origin(db)))
            .collect();
        (
            bounds,
            decl.type_param_bound_vars(db, index as usize).to_vec(),
        )
    }

    /// The declared bounds of type parameter `index` of an inner-class method
    /// (`DeclOrigin::InnerMethodTypeParams`), read through `vlie_hir` because
    /// `vlie_def::type_decl` cannot reach body-local declarations.
    #[salsa::tracked(returns(clone))]
    fn inner_method_bounds<'db>(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        index: u16,
    ) -> Option<Vec<vlie_def::TypeRef>> {
        let params = vlie_hir::inner_method_type_params(db, owner)?;
        params.get(index as usize).map(|tp| tp.bounds.to_vec())
    }

    /// A type as text, built from its structure rather than its interned
    /// identity, so it compares across databases. A type parameter prints its
    /// owner's origin and index, which is the identity a stale memo gets
    /// wrong, and also prints the bounds a tracked probe reads for that owner.
    fn render_type<'db>(db: &'db TestDb, ty: vlie_types::Type<'db>) -> String {
        use std::fmt::Write as _;
        use vlie_types::{TypeArg, TypeKind};
        let render_arg = |arg: &TypeArg<'db>| match arg {
            TypeArg::Invariant(t) => render_type(db, *t),
            TypeArg::Covariant(t) => format!("out {}", render_type(db, *t)),
            TypeArg::Contravariant(t) => format!("in {}", render_type(db, *t)),
            TypeArg::Star => "*".to_string(),
        };
        let list = |tys: &[vlie_types::Type<'db>]| {
            tys.iter()
                .map(|t| render_type(db, *t))
                .collect::<Vec<_>>()
                .join(",")
        };
        let nullability = ty.nullability(db.db());
        let body = match ty.kind(db.db()) {
            TypeKind::Applied { base, args, outer } => format!(
                "{}@{}<{}>{}",
                base.fqn(db.db()).class_path.join("."),
                render_origin(db, &base.origin(db.db())),
                args.iter().map(render_arg).collect::<Vec<_>>().join(","),
                outer.map_or_else(String::new, |o| format!(" in {}", render_type(db, o)))
            ),
            TypeKind::Array(elem) => format!("{}[]", render_type(db, *elem)),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => format!(
                "fn(suspend={suspend}, recv={}, [{}]) -> {}",
                receiver.map_or_else(String::new, |r| render_type(db, r)),
                list(params),
                render_type(db, *ret)
            ),
            TypeKind::TypeParam { owner, index } => {
                let mut text = format!(
                    "TypeParam[{} / {} #{index}",
                    render_origin(db, &owner.origin(db.db())),
                    owner.fqn(db.db()).class_path.join(".")
                );
                match owner.origin(db.db()) {
                    vlie_salsa::DeclOrigin::MethodTypeParams { .. }
                    | vlie_salsa::DeclOrigin::Source(_) => {
                        let decl_params = declared_type_params(db.db(), *owner);
                        let (bounds, bound_vars) = declared_bounds(db.db(), *owner, *index);
                        let bounds: Vec<String> = bounds
                            .iter()
                            .map(|(fqn, origin)| {
                                format!(
                                    "{}@{}",
                                    fqn.class_path.join("."),
                                    render_origin(db, origin)
                                )
                            })
                            .collect();
                        let _ = write!(
                            text,
                            " decl={:?} bounds=[{}] bound_vars={bound_vars:?}",
                            decl_params.get(*index as usize),
                            bounds.join(",")
                        );
                    }
                    vlie_salsa::DeclOrigin::InnerMethodTypeParams { .. } => {
                        let bounds = inner_method_bounds(db.db(), *owner, *index);
                        let _ = write!(text, " inner_bounds={bounds:?}");
                    }
                    _ => {}
                }
                text.push(']');
                text
            }
            TypeKind::Intersection(parts) => format!("&({})", list(parts)),
            TypeKind::Flexible { lower, upper } => {
                format!(
                    "flex({}..{})",
                    render_type(db, *lower),
                    render_type(db, *upper)
                )
            }
            TypeKind::Alias {
                alias_id,
                expansion,
            } => format!(
                "alias {} = {}",
                alias_id.fqn(db.db()).class_path.join("."),
                render_type(db, *expansion)
            ),
            TypeKind::Captured {
                owner,
                index,
                upper,
                lower,
                site,
            } => format!(
                "capture[{} / {} #{index} upper={} lower={} site={site:?}]",
                render_origin(db, &owner.origin(db.db())),
                owner.fqn(db.db()).class_path.join("."),
                render_type(db, *upper),
                lower.map_or_else(|| "none".to_string(), |l| render_type(db, l)),
            ),
            other => format!("{other:?}"),
        };
        format!("{body}/{nullability:?}")
    }

    /// A resolved definition as text, by the owner's structure and the member
    /// index, since the interned ids differ between databases.
    fn render_def<'db>(db: &'db TestDb, def: &vlie_hir::DefId<'db>) -> String {
        use vlie_hir::DefKind;
        let member = |tag: &str, m: &vlie_hir::MemberId<'db>| {
            format!(
                "{tag} {}@{}#{}",
                m.owner.fqn(db.db()).class_path.join("."),
                render_origin(db, &m.owner.origin(db.db())),
                m.index
            )
        };
        match def.kind {
            DefKind::Type(t) => format!(
                "type {}@{}",
                t.fqn(db.db()).class_path.join("."),
                render_origin(db, &t.origin(db.db()))
            ),
            DefKind::Package(name) => format!("package {}", name.text(db.db())),
            DefKind::Function(m) => member("fn", &m),
            DefKind::Field(m) => member("field", &m),
            DefKind::Property(m) => member("prop", &m),
            DefKind::Constructor(m) => member("ctor", &m),
            DefKind::Local { binding, .. } => format!("local {}", binding.into_raw().into_u32()),
            DefKind::TypeParam { owner, index } => format!(
                "typaram {}@{}#{index}",
                owner.fqn(db.db()).class_path.join("."),
                render_origin(db, &owner.origin(db.db()))
            ),
        }
    }

    /// The memoized supertype chain of an `Applied` type `ty`, as text.
    fn render_supertypes<'db>(db: &'db TestDb, ty: vlie_types::Type<'db>) -> String {
        vlie_infer::parameterized_supertypes(db.db(), vlie_def::ClassViewKey::POOL, ty)
            .iter()
            .map(|s| match s.kind(db.db()) {
                vlie_types::TypeKind::Applied { base, .. } => {
                    base.fqn(db.db()).class_path.join(".")
                }
                other => format!("{other:?}"),
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    /// The inference of every function of `sf`, as text: each local's and
    /// expression's type and each resolved call's target, which is where a
    /// method type parameter's identity reaches a Salsa-stored result, and
    /// the return type a Kotlin expression body infers for itself.
    fn observe_inference(db: &TestDb, sf: vlie_salsa::SourceFile, out: &mut Vec<String>) {
        for func in vlie_hir::file_functions(db.db(), sf).iter() {
            let inference = vlie_infer::inference(db.db(), *func);
            let slot = out.len();
            for (binding, ty) in inference.binding_types.iter() {
                out.push(format!(
                    "binding {slot}.{}: {}",
                    binding.into_raw().into_u32(),
                    render_type(db, *ty)
                ));
            }
            for (expr, ty) in inference.expr_types.iter() {
                out.push(format!(
                    "expr {slot}.{}: {}",
                    expr.into_raw().into_u32(),
                    render_type(db, ty)
                ));
            }
            for (expr, def) in inference.call_resolutions.iter() {
                out.push(format!(
                    "call {slot}.{}: {}",
                    expr.into_raw().into_u32(),
                    render_def(db, def)
                ));
            }
            if sf.language(db.db()) == vlie_salsa::Language::Kotlin {
                let ret = vlie_infer::fn_inferred_return_type(db.db(), *func);
                out.push(format!(
                    "inferred return {slot}: {}",
                    ret.map_or_else(|| "none".to_string(), |t| render_type(db, t))
                ));
            }
        }
    }

    fn catalog(db: &TestDb, sf: vlie_salsa::SourceFile) -> Vec<String> {
        observe(db, sf)
    }

    /// Assert that editing the files `before` into `after` leaves the
    /// incremental database agreeing with a fresh one built directly on
    /// `after`, returning `(before_observable, after_observable)` so callers
    /// can assert that the case actually exercised the targeted query values.
    /// Both lists name the same paths in the same order; only the text of a
    /// file may differ.
    fn assert_files_match_fresh(
        name: &str,
        language: vlie_salsa::Language,
        before: &[(&str, &str)],
        after: &[(&str, &str)],
    ) -> (Vec<String>, Vec<String>) {
        use salsa::Setter as _;
        use std::sync::Arc;
        use vlie_common::ContentHash;

        fn build(
            files: &[(&str, &str)],
            language: vlie_salsa::Language,
        ) -> (TestDb, Vec<vlie_salsa::SourceFile>) {
            let mut db = TestDb::new();
            let handles = files
                .iter()
                .map(|(path, text)| db.add_file_at(path, text, language).0)
                .collect();
            db.seal_workspace();
            (db, handles)
        }
        fn catalog_all(db: &TestDb, files: &[vlie_salsa::SourceFile]) -> Vec<String> {
            files.iter().flat_map(|sf| catalog(db, *sf)).collect()
        }

        let (mut db, handles) = build(before, language);
        // Force the pre-edit state to be computed, so every downstream memo is
        // populated and has something stale to serve.
        let before_obs = catalog_all(&db, &handles);

        for (sf, ((path, old), (new_path, new))) in handles.iter().zip(before.iter().zip(after)) {
            assert_eq!(path, new_path, "[{name}] an edit keeps each file's path");
            if old != new {
                let edited: Arc<str> = Arc::from(*new);
                sf.set_content(db.db_mut()).to(edited.clone());
                sf.set_content_hash(db.db_mut())
                    .to(ContentHash::of(&edited));
            }
        }
        let incremental = catalog_all(&db, &handles);

        let (fresh_db, fresh_handles) = build(after, language);
        let fresh = catalog_all(&fresh_db, &fresh_handles);

        assert_eq!(
            incremental, fresh,
            "[{name}] incremental analysis disagrees with a fresh database on the same source.\n\
             This is an incremental-only defect: a batch run cannot observe it.\n\
             after edit:\n{after:#?}"
        );
        (before_obs, fresh)
    }

    /// Assert that editing the Java file `before` into `after` leaves the
    /// incremental database agreeing with a fresh one built on `after`.
    fn assert_incremental_matches_fresh(
        name: &str,
        before: &str,
        after: &str,
    ) -> (Vec<String>, Vec<String>) {
        assert_files_match_fresh(
            name,
            vlie_salsa::Language::Java,
            &[("src/File0.java", before)],
            &[("src/File0.java", after)],
        )
    }

    /// The Kotlin counterpart of [`assert_incremental_matches_fresh`].
    fn assert_incremental_kotlin_matches_fresh(
        name: &str,
        before: &str,
        after: &str,
    ) -> (Vec<String>, Vec<String>) {
        assert_files_match_fresh(
            name,
            vlie_salsa::Language::Kotlin,
            &[("src/File0.kt", before)],
            &[("src/File0.kt", after)],
        )
    }

    #[test]
    fn body_edit() {
        assert_incremental_matches_fresh(
            "body edit",
            "class A { int f() { return 1; } }",
            "class A { int f() { int x = 2; return x; } }",
        );
    }

    #[test]
    fn extends_clause_change() {
        assert_incremental_matches_fresh(
            "extends change",
            "class P { int v() { return 1; } } class Q {} class C extends P { int u() { return v(); } }",
            "class P { int v() { return 1; } } class Q {} class C extends Q { int u() { return v(); } }",
        );
    }

    #[test]
    fn method_added() {
        assert_incremental_matches_fresh(
            "method added",
            "class A { int f() { return g(); } }",
            "class A { int f() { return g(); } int g() { return 1; } }",
        );
    }

    #[test]
    fn method_removed() {
        assert_incremental_matches_fresh(
            "method removed",
            "class A { int f() { return g(); } int g() { return 1; } }",
            "class A { int f() { return g(); } }",
        );
    }

    #[test]
    fn signature_changed() {
        assert_incremental_matches_fresh(
            "signature changed",
            "class A { int g(int x) { return x; } int f() { return g(1); } }",
            "class A { int g(String x) { return 0; } int f() { return g(1); } }",
        );
    }

    #[test]
    fn field_type_changed() {
        assert_incremental_matches_fresh(
            "field type changed",
            "class A { int v = 1; int f() { return v; } }",
            "class A { String v = \"s\"; int f() { return v; } }",
        );
    }

    const GENERIC_PRELUDE: &str = "class P { int v() { return 1; } } class Q {}";

    fn generic_class(members: &str) -> String {
        format!("{GENERIC_PRELUDE} class A {{ {members} }}")
    }

    /// Inserting a member ahead of a generic method shifts the
    /// `member_index` that keys its type-parameter owner, and removing it
    /// shifts the key back. A caller reads the bound through the owner.
    #[test]
    fn generic_method_shifted_by_inserted_and_removed_member() {
        let plain =
            generic_class("<T extends P> T id(T t) { return t; } int f(P p) { return id(p).v(); }");
        let padded = generic_class(
            "void pad() {} <T extends P> T id(T t) { return t; } int f(P p) { return id(p).v(); }",
        );
        let (before, after) = assert_incremental_matches_fresh(
            "generic method shifted by an insert",
            &plain,
            &padded,
        );
        assert!(
            before
                .iter()
                .any(|s| s.contains("MethodTypeParams") && s.contains("member=0)")),
            "expected MethodTypeParams at member=0 before shift: {before:#?}"
        );
        assert!(
            after
                .iter()
                .any(|s| s.contains("MethodTypeParams") && s.contains("member=1)")),
            "expected MethodTypeParams at member=1 after shift: {after:#?}"
        );
        assert_incremental_matches_fresh("generic method shifted by a removal", &padded, &plain);
    }

    /// A same-named overload inserted ahead of a generic method takes over its
    /// `(member_index, name)` slot, so the interned owner is the same one the
    /// old method had, now with a different bound: a `type_decl` that
    /// backdated across the edit would serve `P`'s members for `Q`'s bound.
    #[test]
    fn generic_method_slot_reused_by_same_named_overload() {
        let single = generic_class(
            "<T extends P> T pick(T t) { return t; } int f(P p) { return pick(p).v(); }",
        );
        let overloaded = generic_class(
            "<T extends Q> T pick(int tag, T t) { return t; } \
             <T extends P> T pick(T t) { return t; } \
             int f(P p) { return pick(p).v(); } \
             Q g(Q q) { return pick(1, q); }",
        );
        let (before, after) =
            assert_incremental_matches_fresh("overload takes the slot", &single, &overloaded);
        assert!(
            before
                .iter()
                .any(|s| s.contains("member=0) / pick #0") && s.contains("bounds=[P@")),
            "expected pick at member=0 bounded by P before overload: {before:#?}"
        );
        assert!(
            after
                .iter()
                .any(|s| s.contains("member=0) / pick #0") && s.contains("bounds=[Q@")),
            "expected pick at member=0 bounded by Q after overload: {after:#?}"
        );
        assert_incremental_matches_fresh("overload gives the slot back", &overloaded, &single);
    }

    /// Editing the bound in place keeps the owner's key and changes only what
    /// it bounds: member access on the parameter and the check of an argument
    /// against it both flip between clean and reported.
    #[test]
    fn generic_method_bound_changed() {
        let members = |bound: &str| {
            generic_class(&format!(
                "<T extends {bound}> int use(T t) {{ return t.v(); }} \
                 <T extends {bound}> T id(T t) {{ return t; }} \
                 P f(P p) {{ return id(p); }}"
            ))
        };
        let (before, after) =
            assert_incremental_matches_fresh("bound P to Q", &members("P"), &members("Q"));
        assert!(
            before
                .iter()
                .any(|s| s.contains("member=0) / use #0") && s.contains("bounds=[P@")),
            "expected use bounded by P before edit: {before:#?}"
        );
        assert!(
            after
                .iter()
                .any(|s| s.contains("member=0) / use #0") && s.contains("bounds=[Q@")),
            "expected use bounded by Q after edit: {after:#?}"
        );
        assert_incremental_matches_fresh("bound Q to P", &members("Q"), &members("P"));
    }

    /// The same bound edit seen by a caller in another file, which reads the
    /// owner only through the other file's memoized declaration.
    #[test]
    fn generic_method_bound_changed_across_files() {
        let declaring = |bound: &str| {
            format!(
                "class P {{ int v() {{ return 1; }} }} class Q {{}} class A {{ <T extends {bound}> T id(T t) {{ return t; }} }}"
            )
        };
        let caller = "class B { int f(P p) { return new A().id(p).v(); } }";
        let before_a = declaring("P");
        let after_a = declaring("Q");
        let (before, after) = assert_files_match_fresh(
            "cross-file bound P to Q",
            vlie_salsa::Language::Java,
            &[("src/A.java", &before_a), ("src/B.java", caller)],
            &[("src/A.java", &after_a), ("src/B.java", caller)],
        );
        assert!(
            before
                .iter()
                .any(|s| s.contains("MethodTypeParams(src/A.java") && s.contains("bounds=[P@")),
            "expected cross-file MethodTypeParams bounded by P: {before:#?}"
        );
        assert!(
            after
                .iter()
                .any(|s| s.contains("MethodTypeParams(src/A.java") && s.contains("bounds=[Q@")),
            "expected cross-file MethodTypeParams bounded by Q: {after:#?}"
        );
        assert_files_match_fresh(
            "cross-file bound Q to P",
            vlie_salsa::Language::Java,
            &[("src/A.java", &after_a), ("src/B.java", caller)],
            &[("src/A.java", &before_a), ("src/B.java", caller)],
        );
    }

    /// A method of a class declared inside a body has no item-tree location,
    /// so its type parameters are owned by `InnerMethodTypeParams`, keyed by
    /// the class's origin and the method's member index.
    #[test]
    fn inner_class_generic_method_shifted_and_bound_changed() {
        let local = |pad: &str, bound: &str| {
            format!(
                "{GENERIC_PRELUDE} class Host {{ int run(P p) {{ \
                 class L {{ {pad} <T extends {bound}> int use(T t) {{ return t.v(); }} \
                 <T extends {bound}> T id(T t) {{ return t; }} }} \
                 return new L().id(p).v(); }} }}"
            )
        };
        let (before_local, after_local) = assert_incremental_matches_fresh(
            "local class method shifted",
            &local("", "P"),
            &local("void pad() {}", "P"),
        );
        assert!(
            before_local
                .iter()
                .any(|s| s.contains("InnerMethodTypeParams(Local(") && s.contains("member=0)")),
            "expected InnerMethodTypeParams(Local) at member=0: {before_local:#?}"
        );
        assert!(
            after_local
                .iter()
                .any(|s| s.contains("InnerMethodTypeParams(Local(") && s.contains("member=1)")),
            "expected InnerMethodTypeParams(Local) at member=1: {after_local:#?}"
        );
        let (before_local_bound, after_local_bound) = assert_incremental_matches_fresh(
            "local class method bound changed",
            &local("void pad() {}", "P"),
            &local("void pad() {}", "Q"),
        );
        assert!(
            before_local_bound.iter().any(|s| {
                s.contains("InnerMethodTypeParams(Local(")
                    && s.contains("inner_bounds=Some(")
                    && s.contains("\"P\"")
            }),
            "expected local class inner_bounds to contain P before edit: {before_local_bound:#?}"
        );
        assert!(
            after_local_bound.iter().any(|s| {
                s.contains("InnerMethodTypeParams(Local(")
                    && s.contains("inner_bounds=Some(")
                    && s.contains("\"Q\"")
            }),
            "expected local class inner_bounds to contain Q after edit: {after_local_bound:#?}"
        );
        let anonymous = |pad: &str, bound: &str| {
            format!(
                "{GENERIC_PRELUDE} class Host {{ int run(P p) {{ \
                 return new Object() {{ {pad} <T extends {bound}> int use(T t) {{ return t.v(); }} \
                 <T extends {bound}> T id(T t) {{ return t; }} }}.id(p).v(); }} }}"
            )
        };
        let (before_anon, after_anon) = assert_incremental_matches_fresh(
            "anonymous class method shifted",
            &anonymous("", "P"),
            &anonymous("void pad() {}", "P"),
        );
        assert!(
            before_anon
                .iter()
                .any(|s| s.contains("InnerMethodTypeParams(Anonymous(") && s.contains("member=0)")),
            "expected InnerMethodTypeParams(Anonymous) at member=0: {before_anon:#?}"
        );
        assert!(
            after_anon
                .iter()
                .any(|s| s.contains("InnerMethodTypeParams(Anonymous(") && s.contains("member=1)")),
            "expected InnerMethodTypeParams(Anonymous) at member=1: {after_anon:#?}"
        );
        let (before_anon_bound, after_anon_bound) = assert_incremental_matches_fresh(
            "anonymous class method bound changed",
            &anonymous("void pad() {}", "P"),
            &anonymous("void pad() {}", "Q"),
        );
        assert!(
            before_anon_bound.iter().any(|s| {
                s.contains("InnerMethodTypeParams(Anonymous(")
                    && s.contains("inner_bounds=Some(")
                    && s.contains("\"P\"")
            }),
            "expected anonymous class inner_bounds to contain P before edit: {before_anon_bound:#?}"
        );
        assert!(
            after_anon_bound.iter().any(|s| {
                s.contains("InnerMethodTypeParams(Anonymous(")
                    && s.contains("inner_bounds=Some(")
                    && s.contains("\"Q\"")
            }),
            "expected anonymous class inner_bounds to contain Q after edit: {after_anon_bound:#?}"
        );
    }

    /// An expression-bodied Kotlin function stores its inferred return type,
    /// which holds the type parameter of the function itself.
    #[test]
    fn kotlin_generic_function_shifted_and_bound_changed() {
        let source = |pad: &str, bound: &str| {
            format!(
                "open class P {{ fun v() = 1 }}\n\
                 open class Q\n\
                 {pad}\n\
                 fun <T : {bound}> use(t: T) = t.v()\n\
                 fun <T : {bound}> id(t: T) = t\n\
                 fun f(p: P) = id(p).v()\n"
            )
        };
        let (before_shift, after_shift) = assert_incremental_kotlin_matches_fresh(
            "kotlin function shifted by an insert",
            &source("", "P"),
            &source("fun pad() {}", "P"),
        );
        assert!(
            before_shift
                .iter()
                .any(|s| s.starts_with("inferred return ")
                    && s.contains("MethodTypeParams")
                    && s.contains("/ id #0")),
            "expected Kotlin fn_inferred_return_type to store TypeParam for id: {before_shift:#?}"
        );
        assert!(
            after_shift.iter().any(|s| s.starts_with("inferred return ")
                && s.contains("top_level=4")
                && s.contains("/ id #0")),
            "expected Kotlin id top_level to shift to 4: {after_shift:#?}"
        );
        assert_incremental_kotlin_matches_fresh(
            "kotlin function shifted by a removal",
            &source("fun pad() {}", "P"),
            &source("", "P"),
        );
        let (before_bound, after_bound) = assert_incremental_kotlin_matches_fresh(
            "kotlin function bound changed",
            &source("fun pad() {}", "P"),
            &source("fun pad() {}", "Q"),
        );
        assert!(
            before_bound.iter().any(|s| {
                s.starts_with("inferred return ")
                    && s.contains("/ id #0")
                    && s.contains("bounds=[P@")
            }),
            "expected Kotlin id return type bounded by P: {before_bound:#?}"
        );
        assert!(
            after_bound.iter().any(|s| {
                s.starts_with("inferred return ")
                    && s.contains("/ id #0")
                    && s.contains("bounds=[Q@")
            }),
            "expected Kotlin id return type bounded by Q: {after_bound:#?}"
        );
    }
}

#[cfg(test)]
mod name_resolution_property;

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
        all_diagnostics::set_lru_capacity(db, cap);
        suppression::set_memo_capacity(db, cap);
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
