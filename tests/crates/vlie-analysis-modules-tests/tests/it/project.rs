// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic assertions over the shared JPMS project fixture.

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_analysis_modules::module_graph::module_diagnostics;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, run_semantic_checks};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
pub(crate) use vlie_test_mocks::jpms::Project;

/// A diagnostic a test expects: its kind, where it is, as [`range_of`] reads
/// the pattern, and its arguments.
pub(crate) type Expected<'a> = (DiagnosticKind, &'a str, &'a [&'a str]);

/// Module diagnostic assertions for a shared project fixture.
pub(crate) trait DiagnosticProject {
    fn module_diagnostics(&self, path: &str) -> Arc<[Diagnostic]>;
    #[track_caller]
    fn expect(&self, case: &str, path: &str, expected: &[Expected<'_>]);
    #[track_caller]
    fn expect_of(
        &self,
        checks: &[Box<dyn SemanticCheck>],
        case: &str,
        path: &str,
        expected: &[Expected<'_>],
    );
}

impl DiagnosticProject for Project {
    fn module_diagnostics(&self, path: &str) -> Arc<[Diagnostic]> {
        module_diagnostics(self.db.db(), self.file(path))
    }

    /// Asserts that the module checks report exactly `expected` in the file
    /// at `path`.
    #[track_caller]
    fn expect(&self, case: &str, path: &str, expected: &[Expected<'_>]) {
        let found = self.module_diagnostics(path);
        compare(self, case, path, &found, expected);
    }

    /// Asserts that `checks` report exactly `expected` in the file at `path`.
    #[track_caller]
    fn expect_of(
        &self,
        checks: &[Box<dyn SemanticCheck>],
        case: &str,
        path: &str,
        expected: &[Expected<'_>],
    ) {
        let found = run_semantic_checks(self.db.db(), self.file(path), checks);
        compare(self, case, path, &found, expected);
    }
}

#[track_caller]
fn compare(
    project: &Project,
    case: &str,
    path: &str,
    found: &[Diagnostic],
    expected: &[Expected<'_>],
) {
    let text = project.source_text(path);
    // The range a reader sees leaves out the trivia a node starts with.
    let root = vlie_parse_queries::queries::full_cst(project.db.db(), project.file(path)).cst();
    let shown = |range| vlie_parse_queries::positioning::significant_range(&root, range);
    let describe = |kind: DiagnosticKind, range: text_size::TextRange, args: Vec<&str>| {
        let (start, end) = (usize::from(range.start()), usize::from(range.end()));
        format!(
            "{kind:?} at {start}..{end} `{}` {args:?}",
            &text[start..end]
        )
    };
    let mut found: Vec<String> = found
        .iter()
        .map(|d| {
            describe(
                d.kind,
                shown(d.range),
                d.args.iter().map(SmolStr::as_str).collect(),
            )
        })
        .collect();
    let mut wanted: Vec<String> = expected
        .iter()
        .map(|(kind, at, args)| describe(*kind, range_of(text, at), args.to_vec()))
        .collect();
    found.sort();
    wanted.sort();
    assert_eq!(found, wanted, "{case}: {path}:\n{text}");
}

/// The range of `pattern` in `text`, which holds it once: of the part between
/// `⟦` and `⟧`, when the pattern marks one.
#[track_caller]
pub(crate) fn range_of(text: &str, pattern: &str) -> text_size::TextRange {
    let plain = pattern.replace(['⟦', '⟧'], "");
    let mut places = text.match_indices(&plain).map(|(at, _)| at);
    let at = places
        .next()
        .unwrap_or_else(|| panic!("no `{plain}` in:\n{text}"));
    assert!(places.next().is_none(), "`{plain}` is twice in:\n{text}");
    let (start, end) = match (pattern.find('⟦'), pattern.find('⟧')) {
        (Some(open), Some(close)) => (open, close - '⟦'.len_utf8()),
        _ => (0, plain.len()),
    };
    let offset = |place: usize| text_size::TextSize::try_from(at + place).unwrap();
    text_size::TextRange::new(offset(start), offset(end))
}
