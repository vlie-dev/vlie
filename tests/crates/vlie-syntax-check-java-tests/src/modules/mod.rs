// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod annotation_syntax;
mod control_flow;
mod dangling;
mod deprecation;
mod doc_comment;
mod label;
mod lambda;
mod lint;
mod literals;
mod method;
mod modifier;
mod modifier_contexts;
mod params;
mod poly_context;
mod registry;
mod restricted;
mod statement;
mod structure;
mod structure_expressions;
mod switch;
mod text_block;
mod try_catch;
mod type_decl;
mod var;
mod varargs;
mod version_gates_dedicated;
mod version_gates_features;
mod version_gates_inner_and_underscore;

use rowan::{TextRange, TextSize};
use vlie_core::{FileId, JavaVersion, Language, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parser_java::parse_java_raw;
use vlie_syntax::analysis::{ParentMap, SyntaxCheck, run_checks, run_enabled_checks};
use vlie_syntax::parser::{ParseMode, SyntaxNode};
use vlie_syntax_check_java::all_checks;
use vlie_syntax_kind::SyntaxKind;

pub(super) fn at_release(release: u8) -> TargetVersions {
    TargetVersions {
        java: JavaVersion(release),
        ..TargetVersions::default()
    }
}

pub(super) fn preview_at(release: u8, enabled: bool) -> TargetVersions {
    TargetVersions {
        java: JavaVersion(release),
        java_compiler: JavaVersion(release),
        java_preview: enabled,
        ..TargetVersions::default()
    }
}

pub(super) fn forced_preview_at(release: u8, enabled: bool) -> TargetVersions {
    TargetVersions {
        java: JavaVersion(release),
        java_preview: enabled,
        java_force_preview: true,
        ..TargetVersions::default()
    }
}

pub(super) fn raw(kind: SyntaxKind) -> rowan::SyntaxKind {
    rowan::SyntaxKind(kind as u16)
}

fn find_check_slice(name: &str, code: DiagnosticKind) -> &'static [Box<dyn SyntaxCheck>] {
    let checks = all_checks();
    let mut matching = checks
        .iter()
        .enumerate()
        .filter(|(_, check)| check.name() == name && check.codes().contains(&code));
    let (index, _) = matching
        .next()
        .unwrap_or_else(|| panic!("registered check {name} owning {code:?}"));
    assert!(
        matching.next().is_none(),
        "multiple checks named {name} own {code:?}"
    );
    &checks[index..=index]
}

pub(super) fn find_check(name: &str, code: DiagnosticKind) -> &'static dyn SyntaxCheck {
    find_check_slice(name, code)[0].as_ref()
}

pub(super) fn parse_root(source: &str) -> SyntaxNode {
    let tree = parse_java_raw(source, ParseMode::Full);
    SyntaxNode::new_root(tree.green().clone())
}

pub(super) fn run_check(
    source: &str,
    name: &str,
    code: DiagnosticKind,
    target: TargetVersions,
) -> Vec<Diagnostic> {
    run_check_all(source, name, code, target)
        .into_iter()
        .filter(|diagnostic| diagnostic.kind == code)
        .collect()
}

pub(super) fn run_check_all(
    source: &str,
    name: &str,
    code: DiagnosticKind,
    target: TargetVersions,
) -> Vec<Diagnostic> {
    let root = parse_root(source);
    run_on_root(&root, name, code, target)
}

pub(super) fn run_on_root(
    root: &SyntaxNode,
    name: &str,
    code: DiagnosticKind,
    target: TargetVersions,
) -> Vec<Diagnostic> {
    run_checks(
        root,
        &ParentMap::build(root),
        FileId::new(0),
        Language::Java,
        find_check_slice(name, code),
        target,
    )
}

pub(super) fn run_all_at(source: &str, target: TargetVersions) -> Vec<Diagnostic> {
    let root = parse_root(source);
    run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Java,
        all_checks(),
        target,
    )
}

pub(super) fn run_enabled_at(
    source: &str,
    target: TargetVersions,
    enabled: &dyn Fn(DiagnosticKind) -> bool,
) -> Vec<Diagnostic> {
    let root = parse_root(source);
    run_enabled_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Java,
        all_checks(),
        target,
        enabled,
    )
}

pub(super) fn direct_visit(
    node: &SyntaxNode,
    root: &SyntaxNode,
    name: &str,
    code: DiagnosticKind,
) -> Vec<Diagnostic> {
    let check = find_check(name, code);
    let mut diagnostics = Vec::new();
    check.visit(
        node,
        &ParentMap::build(root),
        FileId::new(0),
        Language::Java,
        &mut diagnostics,
    );
    diagnostics
}

pub(super) fn slice(source: &str, range: TextRange) -> &str {
    &source[usize::from(range.start())..usize::from(range.end())]
}

pub(super) fn offset_of(source: &str, needle: &str) -> TextSize {
    let index = source
        .find(needle)
        .unwrap_or_else(|| panic!("needle `{needle}` not found in `{source}`"));
    TextSize::try_from(index).expect("source index fits in TextSize")
}

pub(super) fn end_of(source: &str, needle: &str) -> TextSize {
    let index = source
        .find(needle)
        .unwrap_or_else(|| panic!("needle `{needle}` not found in `{source}`"))
        + needle.len();
    TextSize::try_from(index).expect("source end fits in TextSize")
}
