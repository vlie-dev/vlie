// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_analysis_compilation::compilation::{
    CompilationDiagnostic, FindingCounts, diagnose, merge_findings, push_captured,
};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::JavacOptions;

#[test]
fn captured_answers_respect_module_and_processor_scope() {
    let (mut db, _) = vlie_test_mocks::TestDb::single_java("class A {}");
    db.seal_workspace();
    let version = "compiler.warn.proc.processor.incompatible.source.version";
    let options = "compiler.warn.proc.unmatched.processor.options";
    let captured = |module: &str, processor: &str, key: &str| vlie_salsa::ExternalDiagnostic {
        producer: vlie_salsa::Producer::BuildJavac {
            processor: Some(processor.into()),
        },
        key: key.into(),
        error: false,
        position: None,
        module: Some(module.into()),
        message: processor.into(),
        provenance: "sync".into(),
    };
    let entries = vec![
        captured("app", "P", version),
        captured("app", "Q", version),
        captured("app", "Q", options),
        captured("lib", "P", version),
    ];
    let input = vlie_salsa::ExternalDiagnostics::new(db.db_mut(), entries.into(), Arc::default());
    db.db_mut().set_external_diagnostics(input);
    let decided = [
        (
            Some("app".into()),
            DiagnosticKind::ProcessorIncompatibleSourceVersion.code(),
            Some("P".into()),
        ),
        (
            Some("app".into()),
            DiagnosticKind::ProcessorUnmatchedOptions.code(),
            None,
        ),
    ]
    .into_iter()
    .collect();
    let mut out = Vec::new();
    push_captured(db.db(), &decided, &mut out);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].module.as_deref(), Some("app"));
    assert!(out[0].diagnostic.args[0].starts_with("Q "));
    assert_eq!(out[1].module.as_deref(), Some("lib"));
    assert!(out[1].diagnostic.args[0].starts_with("P "));
}

#[test]
fn merge_findings_preserves_multiset_maximum_and_discovery_order() {
    let finding = |kind: DiagnosticKind, argument: &str| {
        CompilationDiagnostic::new(
            Some(SmolStr::new(":m")),
            Diagnostic::of_compilation(kind, [SmolStr::new(argument)]),
            kind.default_severity(),
        )
    };
    let path = |argument| finding(DiagnosticKind::PathElementNotFound, argument);
    let elevated = |argument| CompilationDiagnostic {
        severity: Severity::Error,
        ..path(argument)
    };
    let mut reported = Vec::new();
    let mut totals = FindingCounts::default();
    for group in [
        vec![path("x"), path("y"), path("x")],
        vec![
            path("y"),
            path("z"),
            elevated("x"),
            path("y"),
            path("x"),
            path("x"),
            path("z"),
        ],
        vec![path("x"), path("z"), path("y"), path("z"), path("x")],
        vec![finding(DiagnosticKind::PluginNotFound, "x")],
    ] {
        merge_findings(&mut reported, &mut totals, group);
    }
    assert_eq!(
        reported,
        [
            elevated("x"),
            path("y"),
            path("x"),
            path("z"),
            path("y"),
            path("x"),
            path("z"),
            finding(DiagnosticKind::PluginNotFound, "x"),
        ]
    );
}

fn options(args: &[&str]) -> JavacOptions {
    JavacOptions::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
}

fn default_level(kind: DiagnosticKind) -> Option<Severity> {
    Some(kind.default_severity())
}

#[test]
fn an_unknown_encoding_and_an_empty_boot_class_path_are_reported() {
    let mut out = Vec::new();
    diagnose(
        &None,
        &options(&["-encoding", "UNSUPPORTED", "-Xbootclasspath:"]),
        None,
        false,
        default_level,
        &mut out,
    );
    let codes: Vec<&str> = out.iter().map(|d| d.diagnostic.code()).collect();
    assert_eq!(codes, ["J33001", "J33003"]);
    out.clear();
    diagnose(
        &None,
        &options(&["-encoding", "cp1252", "-bootclasspath", "a.jar"]),
        None,
        false,
        default_level,
        &mut out,
    );
    assert!(out.is_empty());
}

#[test]
fn two_patched_modules_without_a_module_source_path_are_reported() {
    let two: std::collections::BTreeSet<SmolStr> = ["java.compiler", "jdk.compiler"]
        .into_iter()
        .map(SmolStr::new)
        .collect();
    let mut out = Vec::new();
    diagnose(
        &None,
        &options(&[]),
        Some(&two),
        false,
        default_level,
        &mut out,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].diagnostic.code(), "J33004");
    out.clear();
    diagnose(
        &None,
        &options(&["--module-source-path", "src"]),
        Some(&two),
        false,
        default_level,
        &mut out,
    );
    assert!(out.is_empty());
}
