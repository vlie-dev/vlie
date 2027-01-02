// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Kotlin CST syntax check unit tests.
//!
//! Exercise the real registered Kotlin syntax checks, using their declared
//! diagnostic ownership to isolate the same cases as the original checks.

#![cfg(test)]

use vlie_test_support as _;

use vlie_ast_kotlin::{parse_kotlin, parse_kotlin_script};
use vlie_core::{FileId, Language, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax::analysis::{ParentMap, run_checks};
use vlie_syntax::parser::{AstNode, ParseMode, SyntaxNode};
use vlie_syntax_check_kotlin::all_checks;

/// Expected diagnostic kind and its byte range.
type ExpectedDiagnostic = (DiagnosticKind, usize, usize);

#[derive(Clone, Copy)]
enum Selection {
    Named(&'static str),
    Code(DiagnosticKind),
}

impl From<&'static str> for Selection {
    fn from(name: &'static str) -> Self {
        Self::Named(name)
    }
}

impl From<DiagnosticKind> for Selection {
    fn from(code: DiagnosticKind) -> Self {
        Self::Code(code)
    }
}

fn check_kotlin(source: &str, check: impl Into<Selection>) -> Vec<Diagnostic> {
    check_kotlin_with_version(source, check, TargetVersions::default())
}

fn check_kotlin_script(source: &str, check: impl Into<Selection>) -> Vec<Diagnostic> {
    check_language_with_version(
        source,
        check,
        Language::KotlinScript,
        TargetVersions::default(),
    )
}

fn check_kotlin_with_version(
    source: &str,
    check: impl Into<Selection>,
    target_versions: TargetVersions,
) -> Vec<Diagnostic> {
    check_language_with_version(source, check, Language::Kotlin, target_versions)
}

fn check_kotlin_script_with_version(
    source: &str,
    check: impl Into<Selection>,
    target_versions: TargetVersions,
) -> Vec<Diagnostic> {
    check_language_with_version(source, check, Language::KotlinScript, target_versions)
}

fn check_language_with_version(
    source: &str,
    check: impl Into<Selection>,
    language: Language,
    target_versions: TargetVersions,
) -> Vec<Diagnostic> {
    let selection = check.into();
    let mut matching = all_checks().iter().filter(|check| match selection {
        Selection::Named(name) => check.name() == name,
        Selection::Code(code) => check.codes().contains(&code),
    });
    let check = matching
        .next()
        .expect("the requested Kotlin check is registered");
    assert!(
        matching.next().is_none(),
        "the requested check has one owner"
    );

    let parse = match language {
        Language::KotlinScript => parse_kotlin_script(source, ParseMode::Full),
        _ => parse_kotlin(source, ParseMode::Full),
    };
    let root = parse.tree().syntax().clone();
    let parent_map = ParentMap::build(&root);
    let mut diagnostics = run_checks(
        &root,
        &parent_map,
        FileId::new(0),
        language,
        std::slice::from_ref(check),
        target_versions,
    );
    // The former one-code checks now share a registered implementation.
    if let Selection::Code(code) = selection {
        diagnostics.retain(|diagnostic| diagnostic.kind == code);
    }
    diagnostics
}

fn run_check_on_root(root: &SyntaxNode, name: &str) -> Vec<Diagnostic> {
    let check = all_checks()
        .iter()
        .find(|check| check.name() == name)
        .expect("named Kotlin check is registered");
    run_checks(
        root,
        &ParentMap::build(root),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    )
}

mod annotation_class;
mod class_object;
mod class_recovery;
mod control_flow;
mod data_class;
mod enum_class;
mod feature_gates;
mod fun_interface;
mod function;
mod label;
mod literals;
mod modifier;
mod property;
mod syntax_shape;
mod value_class;
mod version_gates;
mod when;

mod compatibility;
mod pipeline_contracts;
mod value_required;

mod kotlin_unit;

fn assert_ranges(source: &str, check: impl Into<Selection>, expected: &[&str]) {
    let diagnostics = check_kotlin(source, check);
    let actual: Vec<_> = diagnostics.iter().map(|d| source[d.range].trim()).collect();
    assert_eq!(actual, expected, "{source}");
}

fn assert_script_ranges(source: &str, check: impl Into<Selection>, expected: &[&str]) {
    let diagnostics = check_kotlin_script(source, check);
    let actual: Vec<_> = diagnostics.iter().map(|d| source[d.range].trim()).collect();
    assert_eq!(actual, expected, "script: {source}");
}

fn assert_ranges_with_version(
    source: &str,
    check: impl Into<Selection>,
    target_versions: TargetVersions,
    expected: &[&str],
) {
    let diagnostics = check_kotlin_with_version(source, check, target_versions);
    let actual: Vec<_> = diagnostics.iter().map(|d| source[d.range].trim()).collect();
    assert_eq!(actual, expected, "{source}");
}

fn assert_args(source: &str, check: impl Into<Selection>, expected: &[(&str, &[&str])]) {
    let diagnostics = check_kotlin(source, check);
    let actual: Vec<(String, Vec<String>)> = diagnostics
        .iter()
        .map(|d| {
            (
                source[d.range].trim().to_string(),
                d.args.iter().map(|a| a.to_string()).collect(),
            )
        })
        .collect();
    let expected: Vec<(String, Vec<String>)> = expected
        .iter()
        .map(|(span, args)| {
            (
                (*span).to_string(),
                args.iter().map(|a| (*a).to_string()).collect(),
            )
        })
        .collect();
    assert_eq!(actual, expected, "{source}");
}
