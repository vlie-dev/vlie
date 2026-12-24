// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The apply-and-reanalyze harness (SPC-0370): every registered provider's
//! actions are applied to a fixture, and the full diagnostic pipeline runs on
//! the result (`REQ-9802`, `REQ-9806`, `REQ-9410`).
//!
//! A new provider adds its fixtures to [`fixtures::FIXTURES`], one for each
//! language it serves, or `every_registered_provider_has_its_fixtures` fails.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_common::{Diagnostic, DiagnosticKind, Severity};
use vlie_gold::GoldWriter;
use vlie_parser::ParseMode;
use vlie_salsa::AvailabilityLevel;

use super::*;
use crate::transaction::{TextEdit, apply};

mod fixtures;

/// What makes a provider offer its actions on a fixture.
#[derive(Copy, Clone)]
enum Trigger {
    /// A quick fix: the diagnostics of the file.
    Diagnostics,
    /// A source action: the whole file.
    File,
    /// A refactoring: the cursor, before the first occurrence of the text.
    Cursor(&'static str),
}

/// A source on which one provider offers at least one action.
struct Fixture {
    /// The provider, as [`FixProvider::type_name`] gives it.
    provider: fn() -> &'static str,
    /// The name of the first file, whose extension gives its language. The
    /// actions are offered for this file.
    name: &'static str,
    /// The source, with the `//!` header and `// ===== file: =====` markers
    /// of a gold fixture.
    source: &'static str,
    trigger: Trigger,
}

impl Fixture {
    fn language(&self) -> Language {
        Language::from_extension(self.name.rsplit('.').next().unwrap_or_default())
    }

    fn writer(&self) -> GoldWriter {
        GoldWriter::new(self.source, self.name, self.language())
    }
}

/// A diagnostic as it is compared across an edit, which moves its range.
type Finding = (usize, &'static str, Vec<SmolStr>);

/// The diagnostics of every file of `writer`, by file, from the full pipeline.
fn analyze(writer: &GoldWriter) -> Vec<Arc<[Diagnostic]>> {
    let db = writer.test_db().db();
    (0..writer.files().len())
        .map(|index| {
            let report = vlie_analysis::compute_file_diagnostics(
                db,
                writer.source_file(index),
                AvailabilityLevel::FullSemantic,
            );
            assert!(!report.partial, "a diagnostic stage failed");
            report.diagnostics
        })
        .collect()
}

/// The error-level diagnostics of `after` that `before` lacked.
fn new_errors(before: &[Arc<[Diagnostic]>], after: &[Arc<[Diagnostic]>]) -> Vec<Finding> {
    let errors = |files: &[Arc<[Diagnostic]>]| -> Vec<Finding> {
        files
            .iter()
            .enumerate()
            .flat_map(|(file, diagnostics)| diagnostics.iter().map(move |d| (file, d)))
            .filter(|(_, d)| d.kind.default_severity() == Severity::Error)
            .map(|(file, d)| (file, d.code(), d.args.to_vec()))
            .collect()
    };
    let mut had: FxHashMap<Finding, usize> = FxHashMap::default();
    for finding in errors(before) {
        *had.entry(finding).or_default() += 1;
    }
    errors(after)
        .into_iter()
        .filter(|finding| match had.get_mut(finding) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        })
        .collect()
}

/// Where `range` of the original text lies once `edits`, sorted, are applied.
fn moved(edits: &[TextEdit], range: TextRange) -> TextRange {
    let map = |offset: u32, is_end: bool| {
        let mut delta = 0i64;
        for edit in edits {
            let start = u32::from(edit.range.start());
            let end = u32::from(edit.range.end());
            if end <= offset {
                delta += edit.new_text.len() as i64 - i64::from(end - start);
            } else if start < offset {
                // Inside replaced text: the replacement holds the position.
                let at = if is_end {
                    start as usize + edit.new_text.len()
                } else {
                    start as usize
                };
                return (at as i64 + delta) as u32;
            } else {
                break;
            }
        }
        (i64::from(offset) + delta) as u32
    };
    let start = map(range.start().into(), false);
    let end = map(range.end().into(), true);
    TextRange::new(start.into(), end.max(start).into())
}

/// The ranges of the new text the edits wrote.
fn written(edits: &[TextEdit]) -> Vec<TextRange> {
    let mut delta = 0i64;
    edits
        .iter()
        .map(|edit| {
            let start = (i64::from(u32::from(edit.range.start())) + delta) as u32;
            let len = edit.new_text.len() as u32;
            delta += i64::from(len) - i64::from(u32::from(edit.range.len()));
            TextRange::at(start.into(), len.into())
        })
        .collect()
}

/// Whether `diagnostic` stands at the edited position `at`. A diagnostic that
/// only touches it belongs to the neighboring text, such as the next unused
/// import after a removed one.
fn stands_at(diagnostic: TextRange, at: TextRange) -> bool {
    if diagnostic.is_empty() {
        at.contains_inclusive(diagnostic.start())
    } else if at.is_empty() {
        diagnostic.start() < at.start() && at.start() < diagnostic.end()
    } else {
        diagnostic.start() < at.end() && at.start() < diagnostic.end()
    }
}

fn parse_errors(writer: &GoldWriter, index: usize) -> usize {
    let db = writer.test_db().db();
    let file = writer.source_file(index);
    vlie_parser::parse_text(
        file.path(db),
        file.content(db),
        file.language(db),
        ParseMode::Full,
    )
    .errors
    .len()
}

/// Applies `action` to a fresh copy of `fixture` and re-analyzes it, giving
/// each way the result is wrong.
fn verify_action(
    fixture: &Fixture,
    action: &CodeAction,
    fixed: Option<&Diagnostic>,
) -> Vec<String> {
    let mut writer = fixture.writer();
    let before = analyze(&writer);
    let db = writer.test_db().db();
    let primary = writer.source_file(0);
    let transaction = match compute_fix(db, primary, &action.data, &FormatOptions::default()) {
        Ok(transaction) => transaction,
        Err(error) => return vec![format!("'{}' can't be computed: {error}", action.title)],
    };
    // A provider that creates, deletes or moves files extends the harness
    // with that operation first, or its result goes unchecked.
    assert!(
        transaction.creates.is_empty()
            && transaction.deletes.is_empty()
            && transaction.moves.is_empty(),
        "the harness applies text edits only"
    );
    if transaction.is_empty() {
        return vec![format!("'{}' changes nothing", action.title)];
    }

    let mut failures = Vec::new();
    let mut positions = Vec::new();
    for file_edit in &transaction.file_edits {
        let index = (0..writer.files().len())
            .find(|&i| writer.source_file(i).file_id(writer.test_db().db()) == file_edit.file)
            .expect("the edit names a file of the fixture");
        let content = writer.source_file(index).content(writer.test_db().db());
        let text = apply(content, &file_edit.edits);
        let had = parse_errors(&writer, index);
        writer.set_file_text(index, &text);
        if parse_errors(&writer, index) > had {
            failures.push(format!(
                "'{}' introduces a parse error:\n{text}",
                action.title
            ));
        }
        if index == 0 {
            positions = written(&file_edit.edits);
            positions.extend(fixed.map(|d| moved(&file_edit.edits, d.range)));
        }
    }

    let after = analyze(&writer);
    let text = writer.source_file(0).content(writer.test_db().db());
    for (file, code, args) in new_errors(&before, &after) {
        failures.push(format!(
            "'{}' introduces {code} {args:?} in file {file}:\n{text}",
            action.title
        ));
    }
    if let Some(fixed) = fixed
        && after[0]
            .iter()
            .any(|d| d.kind == fixed.kind && positions.iter().any(|&at| stands_at(d.range, at)))
    {
        failures.push(format!(
            "'{}' leaves {} at the edited position:\n{text}",
            action.title,
            fixed.kind.code()
        ));
    }
    failures
}

/// Offers `provider`'s actions on `fixture`, applies each and re-analyzes the
/// result. Returns how the fixture fails, or nothing when it passes.
fn verify(provider: &'static dyn FixProvider, fixture: &Fixture) -> Vec<String> {
    let writer = fixture.writer();
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let diagnostics = analyze(&writer).swap_remove(0);
    let range = match fixture.trigger {
        Trigger::Cursor(needle) => {
            let at = file.content(db).find(needle).expect("the cursor's text");
            Some(TextRange::empty((at as u32).into()))
        }
        Trigger::Diagnostics | Trigger::File => None,
    };
    let offered = match fixture.trigger {
        Trigger::Diagnostics => diagnostics.as_ref(),
        Trigger::File | Trigger::Cursor(_) => &[],
    };
    let layout = ImportLayout::default;
    let source = SourceContext {
        shown: &diagnostics,
        layout: &layout,
    };
    let actions = actions_of(&[provider], db, file, range, offered, &source, &|_| true);
    if actions.is_empty() {
        return vec![format!("offers no action; diagnostics: {diagnostics:?}")];
    }
    actions
        .iter()
        .flat_map(|action| {
            let fixed = action.diagnostic.map(|index| &offered[index]);
            verify_action(fixture, action, fixed)
        })
        .collect()
}

/// The providers of `registry`, with each language they serve, that no
/// fixture covers.
fn unverified(registry: &[&dyn FixProvider]) -> Vec<(&'static str, Language)> {
    let mut missing = Vec::new();
    for provider in registry {
        for &language in provider.languages() {
            let covered = fixtures::FIXTURES.iter().any(|fixture| {
                (fixture.provider)() == provider.type_name() && fixture.language() == language
            });
            if !covered {
                missing.push((provider.type_name(), language));
            }
        }
    }
    missing
}

#[test]
fn every_registered_provider_has_its_fixtures() {
    assert_eq!(unverified(PROVIDERS), []);
}

/// REQ-9802, REQ-9806, REQ-9410: every action of every registered provider
/// leaves no new error, and a quick fix removes its diagnostic.
#[test]
fn every_applied_action_survives_reanalysis() {
    let mut failures = Vec::new();
    for fixture in fixtures::FIXTURES {
        let name = (fixture.provider)();
        let provider = PROVIDERS
            .iter()
            .find(|provider| provider.type_name() == name)
            .expect("a fixture names a registered provider");
        failures.extend(
            verify(*provider, fixture)
                .into_iter()
                .map(|failure| format!("{name} on {}: {failure}", fixture.name)),
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// A broken quick fix that puts `text` in place of the unresolved name.
struct Broken {
    text: &'static str,
}

impl FixProvider for Broken {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn offer(
        &self,
        _: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        let data = FixData::ReplaceText {
            start: diagnostic.range.start().into(),
            end: diagnostic.range.end().into(),
            text: self.text.into(),
            import: None,
        };
        vec![("Break it".to_owned(), data)]
    }
}

const BROKEN: Fixture = Fixture {
    provider: std::any::type_name::<Broken>,
    name: "Broken.java",
    source: "class Broken { int f() { return missing; } }\n",
    trigger: Trigger::Diagnostics,
};

fn failures_of(provider: &'static Broken) -> String {
    verify(provider, &BROKEN).join("\n")
}

#[test]
fn a_fix_that_introduces_an_unresolved_name_fails() {
    let failures = failures_of(&Broken { text: "absent" });
    assert!(
        failures.contains("introduces J06004 [\"absent\""),
        "{failures}"
    );
}

#[test]
fn a_fix_that_leaves_its_diagnostic_fails() {
    let failures = failures_of(&Broken { text: "missing" });
    assert!(
        failures.contains("leaves J06004 at the edited position"),
        "{failures}"
    );
    assert!(!failures.contains("introduces"), "{failures}");
}

#[test]
fn a_fix_that_breaks_the_syntax_fails() {
    let failures = failures_of(&Broken { text: "(" });
    assert!(failures.contains("doesn't parse"), "{failures}");
}

#[test]
fn a_provider_without_a_fixture_is_reported() {
    static UNCOVERED: Broken = Broken { text: "" };
    let registry: &[&dyn FixProvider] = &[&AddImport, &UNCOVERED];
    assert_eq!(
        unverified(registry),
        [(std::any::type_name::<Broken>(), Language::Java)]
    );
}
