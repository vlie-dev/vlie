// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The composition of one file's diagnostics from its stages (SPC-0240).
//!
//! The stages run in the order of [`DIAGNOSTIC_STAGES`], which decides what
//! wins where two of them report at one position. [`process_diagnostics`]
//! then applies each filter in one fixed order, whatever the configuration.

use std::sync::Arc;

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
    let parse = vlie_parser::queries::full_cst(db, file);
    // The parser reports no error past its cap (REQ-1745). A saturated error
    // list may represent any number of additional faults.
    if parse.errors.len() >= vlie_parser::MAX_ERRORS_PER_FILE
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

/// Trim every range in `out` to significant tokens, then order its first
/// `syntax_len` entries, the syntax stage's, on the trimmed ranges.
///
/// A range marks significant tokens only, because the tree attaches trivia
/// to the following node and a node's range would otherwise start on the
/// line above (REQ-3419). It runs before anything compares positions,
/// because a recovery node that starts in trivia otherwise sorts ahead of
/// the diagnostic it shares a position with.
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
    use crate::{Jobs, Schedule, diagnostics_for};
    use smol_str::SmolStr;
    use vlie_salsa::TestDb;

    #[test]
    fn primitive_preview_gates_follow_compiling_jdk() {
        use vlie_core::{JavaVersion, TargetVersions};
        use vlie_diagnostics::DiagnosticKind as K;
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
            vlie_core::Language::Java,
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
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::SourceFileWithoutClass),
            "{:?}",
            report.diagnostics
        );
    }

    #[test]
    fn source_path_miss_is_per_compilation_scope() {
        use std::collections::BTreeMap;
        use vlie_core::Language;
        use vlie_diagnostics::DiagnosticKind::SourceFileWithoutClass;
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
            .add_java(include_str!("../../../../tests/diagnostics/java/01-syntax/TryWithoutCatchFinally_beside_later_stage_errors.java"))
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
            .filter(|d| d.kind == vlie_diagnostics::DiagnosticKind::JBreakOutsideSwitchOrLoop)
            .count();
        assert_eq!(breaks, 150);
    }

    /// REQ-1270: a name that doesn't resolve is reported in a file whose
    /// classpath is complete, and not in one whose classpath isn't.
    #[test]
    fn an_incomplete_classpath_withholds_an_unresolved_method() {
        // The receiver is a source class: a call on a receiver of an unknown
        // type is silent whatever the classpath holds.
        let (mut db, file) = TestDb::single_java(
            "class R {} class T { void f(R o) { o.thisMethodDoesNotExist(); } }",
        );
        db.seal_workspace();
        let unresolved = |db: &TestDb| {
            all_diagnostics(db.db(), file)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::UnresolvedMethod)
                .count()
        };
        assert_eq!(unresolved(&db), 1);

        let incomplete = std::collections::BTreeSet::from([file.file_id(db.db())]);
        let completeness = vlie_salsa::ClasspathCompleteness::new(db.db_mut(), incomplete);
        db.db_mut().set_classpath_completeness(completeness);
        assert_eq!(unresolved(&db), 0);
    }

    /// REQ-9760: a file the default build doesn't compile reports no Error,
    /// and keeps every other diagnostic.
    #[test]
    fn a_file_outside_the_default_build_reports_no_error() {
        let source = "class R {} class T { void f(R o) { o.missing(); int x = 1 / 0; } }";
        let not_error = |diags: &[Diagnostic]| -> Vec<Diagnostic> {
            diags
                .iter()
                .filter(|d| d.kind.default_severity() != vlie_diagnostics::Severity::Error)
                .cloned()
                .collect()
        };
        let (mut built, sf) = TestDb::single_java(source);
        built.seal_workspace();
        let all = all_diagnostics(built.db(), sf);
        assert!(
            all.iter()
                .any(|d| d.kind.default_severity() == vlie_diagnostics::Severity::Error),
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
                .all(|d| d.kind.default_severity() != vlie_diagnostics::Severity::Error)
        );
        assert_eq!(&kept[..], &not_error(&all)[..]);
    }

    /// REQ-9760, REQ-3418: a language feature can make a Kotlin warning an
    /// error, and a file outside the default build doesn't report that one
    /// either.
    #[test]
    fn a_file_outside_the_default_build_reports_no_error_that_a_feature_makes() {
        use vlie_core::TargetVersions;
        use vlie_diagnostics::DiagnosticKind::KWrappedLhsInAssignment;

        for forbidden in [false, true] {
            let (mut db, file) =
                TestDb::single_kotlin("fun f() {\n    var x = 1\n    (x) = 2\n    println(x)\n}\n");
            db.seal_workspace();
            let id = file.file_id(db.db());
            let mut targets = TargetVersions::default();
            if forbidden {
                targets.kotlin_features = vlie_core::KotlinFeatures::from_compiler_args(&[
                    "-XXLanguage:+ForbidParenthesizedLhsInAssignments".to_string(),
                ]);
            }
            let versions = vlie_salsa::LanguageVersions::new(db.db(), Default::default(), targets);
            db.db_mut().set_language_versions(versions);
            let reported = |db: &TestDb| {
                all_diagnostics(db.db(), file)
                    .iter()
                    .any(|d| d.kind == KWrappedLhsInAssignment)
            };
            assert!(reported(&db), "forbidden={forbidden}");

            let unbuilt = std::collections::BTreeSet::from([id]);
            let default_build = vlie_salsa::DefaultBuild::new(db.db_mut(), unbuilt);
            db.db_mut().set_default_build(default_build);
            assert_eq!(reported(&db), !forbidden, "forbidden={forbidden}");
        }
    }

    /// REQ-5624, REQ-9760: javac reports a source path file without its
    /// class at the first file it compiles that needs it. A file the default
    /// build leaves out reports nothing, so it can't be that one.
    #[test]
    fn an_unbuilt_first_file_does_not_hide_a_source_path_miss() {
        let mut db = TestDb::new();
        let (first, first_id) = db.add_java("class First { p.A a; }");
        let (second, _) = db.add_java("class Second { p.A a; }");
        let (_, source) = db.add_file_at(
            "sourcepath/p/A.java",
            "package q; class A {}",
            Language::Java,
        );
        db.seal_workspace();
        let paths = vlie_salsa::SourcePaths::new(
            db.db(),
            Default::default(),
            Some(vec!["sourcepath".into()]),
            [source].into_iter().collect(),
        );
        db.db_mut().set_source_paths(paths);
        let misses = |db: &TestDb| {
            [first, second].map(|file| {
                all_diagnostics(db.db(), file)
                    .iter()
                    .filter(|d| d.kind == DiagnosticKind::SourceFileWithoutClass)
                    .count()
            })
        };
        assert_eq!(misses(&db), [1, 0]);

        let unbuilt = std::collections::BTreeSet::from([first_id]);
        let default_build = vlie_salsa::DefaultBuild::new(db.db_mut(), unbuilt);
        db.db_mut().set_default_build(default_build);
        assert_eq!(misses(&db), [0, 1]);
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
}
