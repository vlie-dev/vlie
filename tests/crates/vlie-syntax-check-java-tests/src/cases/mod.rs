// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod declaration_recovery;
mod declarations;
mod doc_comments;
mod expressions;
mod flow;
mod literals;
mod recovery;
mod version_context;
mod versions;

use vlie_core::{FileId, JavaVersion, Language, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parser_java::parse_java_raw;
use vlie_syntax::analysis::{ParentMap, run_checks};
use vlie_syntax::parser::{ParseMode, SyntaxNode};
use vlie_syntax_check_java::all_checks;

fn at_release(release: u8) -> TargetVersions {
    TargetVersions {
        java: JavaVersion(release),
        ..TargetVersions::default()
    }
}

pub(super) fn check(
    source: &str,
    name: &str,
    code: DiagnosticKind,
    target: TargetVersions,
) -> Vec<Diagnostic> {
    let mut matching = all_checks()
        .iter()
        .filter(|check| check.name() == name && check.codes().contains(&code));
    let check = matching.next().expect("registered diagnostic owner");
    assert!(
        matching.next().is_none(),
        "one owner for {name} and {code:?}"
    );
    let tree = parse_java_raw(source, ParseMode::Full);
    let root = SyntaxNode::new_root(tree.green().clone());
    run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Java,
        std::slice::from_ref(check),
        target,
    )
    .into_iter()
    .filter(|diagnostic| diagnostic.kind == code)
    .collect()
}

pub(super) fn count(source: &str, name: &str, code: DiagnosticKind, expected: usize) {
    count_at(source, name, code, TargetVersions::default(), expected);
}

fn count_at(
    source: &str,
    name: &str,
    code: DiagnosticKind,
    target: TargetVersions,
    expected: usize,
) {
    let diagnostics = check(source, name, code, target);
    assert_eq!(diagnostics.len(), expected, "{source}: {diagnostics:?}");
    for diagnostic in diagnostics {
        assert!(usize::from(diagnostic.range.end()) <= source.len());
    }
}

fn pair(name: &str, code: DiagnosticKind, rejected: &str, accepted: &str) {
    count(rejected, name, code, 1);
    count(accepted, name, code, 0);
}
