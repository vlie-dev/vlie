// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-unit parse and checks: lexing, parsing, syntax analysis, round-trip,
//! and structural validation.

use rustc_hash::FxHashMap;
use vlie_common::Language;
use vlie_parser::AstNode;
use vlie_parser::parser::Parse;

use super::report::{
    Allowlist, DiagnosticRecord, DiagnosticStage, UnitReport, diagnostic_records, language_label,
};
use super::structural::{check_contiguity, check_hierarchy, check_monotonicity, find_first_diff};
use crate::corpus::check_common::{CorpusProject, SourceUnit};

/// A unit's report with the text its tree reconstructs.
#[derive(Debug)]
pub(super) struct CheckedUnit {
    pub(super) report: UnitReport,
    /// Kept only when the round trip failed, for the failure artifacts.
    pub(super) reconstructed: Option<String>,
}

pub(super) fn check_unit(
    project: &CorpusProject,
    unit: &SourceUnit,
    allowlist: &Allowlist,
    hir_diag_map: &FxHashMap<String, Vec<DiagnosticRecord>>,
) -> CheckedUnit {
    let Some(parsed) = parse_unit(unit) else {
        return CheckedUnit {
            report: UnitReport {
                name: unit.name.clone(),
                language: language_label(unit.language),
                diagnostics: Vec::new(),
                diagnostics_suppressed: 0,
                first_parse_error: None,
                parse_errors_allowlisted: false,
                error_nodes: 0,
                roundtrip_failure: None,
                structural_failures: Vec::new(),
                skipped_reason: Some(format!("unsupported language: {:?}", unit.language)),
            },
            reconstructed: None,
        };
    };

    let mut diagnostics = parsed.diagnostics;
    if let Some(hir_diags) = hir_diag_map.get(&unit.name) {
        diagnostics.extend(hir_diags.iter().cloned());
    }
    let before = diagnostics.len();
    let suppressed = |d: &DiagnosticRecord| {
        allowlist.suppresses_diagnostics(&project.path, Some(&unit.name), Some(&d.code))
    };
    let parse_errors: Vec<&DiagnosticRecord> = diagnostics
        .iter()
        .filter(|d| {
            d.is_error && matches!(d.stage, DiagnosticStage::Lexer | DiagnosticStage::Parser)
        })
        .collect();
    let first_parse_error = parse_errors.iter().map(|d| d.start).min();
    let parse_errors_allowlisted =
        !parse_errors.is_empty() && parse_errors.iter().all(|d| suppressed(d));
    diagnostics.retain(|d| !suppressed(d));
    let diagnostics_suppressed = before - diagnostics.len();

    let mut structural_failures = parsed.structural_failures;
    let listed = allowlist.suppresses_diagnostics(&project.path, Some(&unit.name), None);
    structural_failures.extend(silent_error_nodes(
        parsed.error_nodes,
        first_parse_error,
        listed,
    ));

    CheckedUnit {
        report: UnitReport {
            name: unit.name.clone(),
            language: language_label(unit.language),
            diagnostics,
            diagnostics_suppressed,
            first_parse_error,
            parse_errors_allowlisted,
            error_nodes: parsed.error_nodes,
            roundtrip_failure: parsed.roundtrip_failure,
            structural_failures,
            skipped_reason: None,
        },
        reconstructed: parsed.reconstructed,
    }
}

/// The failure for `error_nodes` `ERROR` nodes that no lexer or parser error
/// explains: a valid file the parser mangled (`REQ-8122`).
///
/// `listed` is a blanket `diagnostics` allowlist entry, which marks a file as
/// intentionally invalid and so allowed to hold `ERROR` nodes.
fn silent_error_nodes(
    error_nodes: usize,
    first_parse_error: Option<u32>,
    listed: bool,
) -> Option<String> {
    (error_nodes > 0 && first_parse_error.is_none() && !listed)
        .then(|| format!("{error_nodes} ERROR node(s) in a unit without a lexer or parser error"))
}

/// The lexer's diagnostics for `unit`, empty for a language without a lexer.
fn lexer_diagnostics(unit: &SourceUnit) -> Vec<vlie_common::Diagnostic> {
    match unit.language {
        Language::Java => vlie_parser::lexer::java::token_stream(&unit.source).diagnostics,
        Language::Kotlin => vlie_parser::lexer::kotlin::token_stream(&unit.source).diagnostics,
        _ => Vec::new(),
    }
}

/// What parsing one unit and checking its tree produced.
struct ParsedUnit {
    /// Lexer, parser, and syntax-analysis diagnostics, before any allowlist suppression.
    diagnostics: Vec<DiagnosticRecord>,
    /// `ERROR` nodes in the tree.
    error_nodes: usize,
    roundtrip_failure: Option<String>,
    /// The text the tree reconstructs, kept only when it differs from the source.
    reconstructed: Option<String>,
    structural_failures: Vec<String>,
}

/// Parses `unit` in the language it declares (`REQ-3702`) and runs the tree checks.
///
/// Returns `None` for a language the corpus does not parse.
fn parse_unit(unit: &SourceUnit) -> Option<ParsedUnit> {
    let is_module = unit.name == "module-info.java" || unit.name.ends_with("/module-info.java");
    match unit.language {
        Language::Java if is_module => Some(check_parse(
            unit,
            &vlie_parser::parse_java_module(&unit.source),
        )),
        Language::Java => Some(check_parse(
            unit,
            &vlie_parser::parse_java(&unit.source, vlie_parser::ParseMode::Full),
        )),
        Language::Kotlin => Some(check_parse(
            unit,
            &vlie_parser::parse_kotlin(&unit.source, vlie_parser::ParseMode::Full),
        )),
        _ => None,
    }
}

fn check_parse<T: AstNode>(unit: &SourceUnit, parse: &Parse<T>) -> ParsedUnit {
    // The Java parser suppresses errors explained by lexer faults. Lexical
    // diagnostics come from the lexer and are absent from parse.errors().
    let mut diagnostics = diagnostic_records(&lexer_diagnostics(unit), DiagnosticStage::Lexer);
    diagnostics.extend(diagnostic_records(parse.errors(), DiagnosticStage::Parser));
    let root = parse.tree().syntax().clone();

    let parent_map = vlie_parser::analysis::ParentMap::build(&root);
    let checks = vlie_parser::analysis::builtin_syntax_checks(unit.language);
    let analysis_diagnostics = vlie_parser::analysis::run_enabled_checks(
        &root,
        &parent_map,
        vlie_common::FileId::new(0),
        unit.language,
        checks,
        vlie_common::TargetVersions::default(),
        &|kind| kind.enabled_by_default(),
    );
    diagnostics.extend(diagnostic_records(
        &analysis_diagnostics,
        DiagnosticStage::SyntaxAnalysis,
    ));

    let reconstructed = root.text().to_string();
    let roundtrip_failure = (reconstructed != unit.source).then(|| {
        find_first_diff(&unit.source, &reconstructed)
            .map(|byte| format!("first diff at byte {byte}"))
            .unwrap_or_else(|| "content differs".to_string())
    });
    let reconstructed = roundtrip_failure.is_some().then_some(reconstructed);

    let mut structural_failures: Vec<String> = Vec::new();
    check_contiguity(&root, &mut structural_failures);
    check_monotonicity(&root, &mut structural_failures);
    check_hierarchy(&root, &mut structural_failures);

    let error_nodes = root
        .descendants()
        .filter(|node| node.kind() == vlie_common::SyntaxKind::ERROR)
        .count();

    ParsedUnit {
        diagnostics,
        error_nodes,
        roundtrip_failure,
        reconstructed,
        structural_failures,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A Java unit with a lexer fault and a parse error.
    pub(crate) const JAVA_WITH_ERRORS: &str = "class A { int x = 1 \u{fffd} 2; int y = ; }";

    pub(crate) fn project_and_unit(
        language: Language,
        source: &str,
    ) -> (CorpusProject, SourceUnit) {
        let unit = SourceUnit {
            name: "A.java".to_string(),
            source: source.to_string(),
            language,
        };
        let project = CorpusProject {
            path: "java/a.java".to_string(),
            language,
            units: Vec::new(),
            skipped_reason: None,
        };
        (project, unit)
    }

    fn allowlist(json: &str) -> Allowlist {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("allowlist.json");
        std::fs::write(&path, json).unwrap();
        Allowlist::load(&path).unwrap()
    }

    pub(crate) fn run(
        project: &CorpusProject,
        unit: &SourceUnit,
        allowlist: &Allowlist,
    ) -> UnitReport {
        check_unit(project, unit, allowlist, &FxHashMap::default()).report
    }

    #[test]
    fn mixed_bundle_dispatches_diagnostics_and_hir_by_unit_language() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bundle.java");
        std::fs::write(
            &file,
            "// FILE: A.java\nclass A { void m() {} int x = ; }\n\
            // FILE: B.kt\nfun f(): Int = return 1\nfun g() {}\n",
        )
        .unwrap();
        let project = crate::corpus::check_common::extract_project(&file, dir.path());
        let report = super::super::check_project(
            project,
            &Allowlist::default(),
            &super::super::javac::JavacVerdicts::default(),
            None,
        );
        assert_eq!(report.units.len(), 2);
        assert!(
            report.units[0]
                .diagnostics
                .iter()
                .any(|d| d.code.starts_with('J'))
        );
        assert!(
            report.units[1]
                .diagnostics
                .iter()
                .any(|d| d.code == "K20002")
        );
        assert_eq!(report.hir_functions, 3);
    }

    #[test]
    fn a_tree_that_loses_text_is_a_round_trip_failure_with_its_reconstruction() {
        let (_, unit) = project_and_unit(Language::Kotlin, "fun a() {}\nfun b() {}");
        // Parse a prefix of the source, as a lexer that dropped a token would.
        let parse = vlie_parser::parse_kotlin("fun a() {}\nfun b(", vlie_parser::ParseMode::Full);
        let parsed = check_parse(&unit, &parse);
        assert_eq!(
            parsed.roundtrip_failure.as_deref(),
            Some("first diff at byte 17")
        );
        assert_eq!(parsed.reconstructed.as_deref(), Some("fun a() {}\nfun b("));
    }

    #[test]
    fn a_tree_that_keeps_every_byte_round_trips_for_each_language() {
        for (language, source) in [
            (Language::Kotlin, "fun a(x: Int) = x >> 2 // end\n"),
            (Language::Java, "class A { int x = 1 >> 2; /* c */ }"),
        ] {
            let (project, unit) = project_and_unit(language, source);
            let report = run(&project, &unit, &Allowlist::default());
            assert_eq!(report.roundtrip_failure, None, "{language:?}");
        }
    }

    #[test]
    fn unsupported_language_skips_the_whole_unit() {
        let (project, unit) = project_and_unit(Language::KotlinScript, "val x = 1");
        let report = run(&project, &unit, &Allowlist::default());
        assert!(
            report
                .skipped_reason
                .as_deref()
                .is_some_and(|r| r.starts_with("unsupported language"))
        );
        assert!(report.diagnostics.is_empty());
    }

    #[test]
    fn diagnostics_are_tagged_by_pass() {
        let (project, unit) = project_and_unit(Language::Java, JAVA_WITH_ERRORS);
        let report = run(&project, &unit, &Allowlist::default());
        let stages: Vec<_> = report
            .diagnostics
            .iter()
            .map(|d| serde_json::to_value(d.stage).unwrap())
            .collect();
        assert!(stages.contains(&serde_json::json!("lexer")), "{stages:?}");
        assert!(stages.contains(&serde_json::json!("parser")), "{stages:?}");
    }

    #[test]
    fn allowlist_suppression_counts_withheld_diagnostics() {
        let (project, unit) = project_and_unit(Language::Java, JAVA_WITH_ERRORS);
        let open = run(&project, &unit, &Allowlist::default());
        let suppressed = run(
            &project,
            &unit,
            &allowlist(
                r#"{"schema_version": 1, "entries": [
                    {"match": "java/a.java", "suppress": ["diagnostics"], "reason": "invalid on purpose"}
                ]}"#,
            ),
        );
        assert!(suppressed.diagnostics.is_empty());
        assert_eq!(suppressed.diagnostics_suppressed, open.diagnostics.len());
        assert!(suppressed.diagnostics_suppressed > 0);
    }

    #[test]
    fn the_first_parse_error_survives_allowlist_suppression() {
        let (project, unit) = project_and_unit(Language::Java, JAVA_WITH_ERRORS);
        let open = run(&project, &unit, &Allowlist::default());
        let first = open.first_parse_error.expect("the source has parse errors");
        assert!(!open.parse_errors_allowlisted);

        let listed = run(
            &project,
            &unit,
            &allowlist(
                r#"{"schema_version": 1, "entries": [
                    {"match": "java/a.java", "suppress": ["diagnostics"], "reason": "invalid on purpose"}
                ]}"#,
            ),
        );
        assert!(listed.diagnostics.is_empty());
        assert_eq!(listed.first_parse_error, Some(first));
        assert!(listed.parse_errors_allowlisted);
    }

    #[test]
    fn a_clean_unit_has_no_parse_error() {
        let (project, unit) = project_and_unit(Language::Java, "class A {}");
        let report = run(&project, &unit, &Allowlist::default());
        assert_eq!(report.first_parse_error, None);
        assert!(!report.parse_errors_allowlisted);
    }

    #[test]
    fn an_error_node_without_a_parse_error_is_a_failure_unless_listed() {
        assert!(silent_error_nodes(1, None, false).is_some());
        assert!(silent_error_nodes(1, None, true).is_none());
        assert!(silent_error_nodes(1, Some(4), false).is_none());
        assert!(silent_error_nodes(0, None, false).is_none());
    }

    #[test]
    fn a_unit_with_a_parse_error_counts_its_error_nodes() {
        let (project, unit) = project_and_unit(Language::Java, JAVA_WITH_ERRORS);
        let report = run(&project, &unit, &Allowlist::default());
        assert!(report.first_parse_error.is_some());
        assert!(report.structural_failures.is_empty());
        let clean = run(
            &project,
            &project_and_unit(Language::Java, "class A {}").1,
            &Allowlist::default(),
        );
        assert_eq!(clean.error_nodes, 0);
    }
}
