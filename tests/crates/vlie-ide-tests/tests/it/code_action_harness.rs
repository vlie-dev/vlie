// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The apply-and-reanalyze harness (SPC-0370): every registered provider's
//! actions are applied to a fixture, and the full diagnostic pipeline runs on
//! the result (`REQ-9802`, `REQ-9806`, `REQ-9410`).
//!
//! A new provider adds its fixtures to [`fixtures::FIXTURES`], one for each
//! language it serves, or `every_registered_provider_has_its_fixtures` fails.

use std::sync::Arc;

use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_gold::GoldWriter;
use vlie_parse_queries::ParseMode;
use vlie_salsa::AvailabilityLevel;

use super::diagnostic_correspondence::stands_at;
use rowan::TextRange;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_formatter::imports::ImportLayout;
use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::diagnostic_correspondence::{Change, Edits, Finding, introduced};
use vlie_ide_edit::{
    formatting::FormatOptions,
    transaction::{TransactionError, apply},
};

mod fixtures;
mod qualify;

fn providers() -> &'static [&'static dyn CodeActionProvider] {
    CodeActionRegistry::default().providers()
}

fn add_import_name() -> &'static str {
    "vlie_ide_code_actions::code_actions::builtin::AddImport"
}
fn add_import() -> &'static dyn CodeActionProvider {
    *providers()
        .iter()
        .find(|provider| provider.type_name() == add_import_name())
        .expect("registered add-import provider")
}

/// What makes a provider offer its actions on a fixture.
#[derive(Copy, Clone)]
enum Trigger {
    /// A `quickfix` code action: the diagnostics of the file.
    Diagnostics,
    /// A source action: the whole file.
    File,
    /// A refactoring: the cursor, before the first occurrence of the text.
    Cursor(&'static str),
    /// A refactoring that requires option answers before computing its edit.
    CursorWithOptions(&'static str, &'static [(&'static str, &'static str)]),
}

/// A source on which one provider offers at least one action.
struct Fixture {
    /// The provider, as [`CodeActionProvider::type_name`] gives it.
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

fn finding(file: usize, diagnostic: &Diagnostic) -> Finding {
    Finding {
        file,
        code: diagnostic.code(),
        args: diagnostic.args.to_vec(),
        range: diagnostic.range,
    }
}

/// The diagnostics of `files` that are errors at the level the server reports
/// them at: the file's language features, then the configuration.
fn errors(writer: &GoldWriter, files: &[Arc<[Diagnostic]>]) -> Vec<Finding> {
    let db = writer.test_db().db();
    let is_error = |index: usize, kind: DiagnosticKind| {
        let file = writer.source_file(index).file_id(db);
        let base = vlie_salsa::diagnostic_level(db, file, kind);
        let origin = vlie_salsa::source_origin(db, file);
        let level = match vlie_salsa::diagnostics_config_for_file(db, file) {
            Some(config) => config.resolve(db, kind, base, origin),
            None => origin.unconfigured_level(kind, base),
        };
        level == Some(Severity::Error)
    };
    files
        .iter()
        .enumerate()
        .flat_map(|(index, diagnostics)| diagnostics.iter().map(move |d| (index, d)))
        .filter(|&(index, d)| is_error(index, d.kind))
        .map(|(index, d)| finding(index, d))
        .collect()
}

/// The parser's findings in every file of `writer`.
fn parse_errors(writer: &GoldWriter) -> Vec<Finding> {
    let db = writer.test_db().db();
    (0..writer.files().len())
        .flat_map(|index| {
            let file = writer.source_file(index);
            let parse = vlie_parse_queries::parse_text(
                file.path(db),
                file.content(db),
                file.language(db),
                ParseMode::Full,
            );
            parse
                .errors
                .iter()
                .map(|error| finding(index, error))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn texts(writer: &GoldWriter) -> Vec<Arc<str>> {
    let db = writer.test_db().db();
    (0..writer.files().len())
        .map(|index| writer.source_file(index).content(db).clone())
        .collect()
}

/// One way an action fails.
#[derive(Debug)]
enum Failure {
    NoAction(Arc<[Diagnostic]>),
    Compute(TransactionError),
    Unchanged,
    ParseError(Finding),
    NewError(Finding),
    Remains(&'static str),
}

/// A [`Failure`] of the action titled `title`, with the text it left.
#[derive(Debug)]
struct Failed {
    title: String,
    failure: Failure,
    text: Arc<str>,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "'{}' ", self.title)?;
        match &self.failure {
            Failure::NoAction(diagnostics) => {
                write!(f, "offers no action; diagnostics: {diagnostics:?}")
            }
            Failure::Compute(error) => write!(f, "can't be computed: {error}"),
            Failure::Unchanged => f.write_str("changes nothing"),
            Failure::ParseError(found) => write!(f, "introduces a parse error: {found:?}"),
            Failure::NewError(found) => write!(f, "introduces an error: {found:?}"),
            Failure::Remains(code) => write!(f, "leaves {code} at the edited position"),
        }?;
        write!(f, "\n{}", self.text)
    }
}

/// Applies `action` to a fresh copy of `fixture` and re-analyzes it, giving
/// each way the result is wrong.
fn verify_action(
    registry: CodeActionRegistry,
    fixture: &Fixture,
    action: &CodeAction,
    fixed: Option<&Diagnostic>,
) -> Vec<Failed> {
    let mut writer = fixture.writer();
    let old_texts = texts(&writer);
    let old_errors = errors(&writer, &analyze(&writer));
    let old_parse_errors = parse_errors(&writer);
    let db = writer.test_db().db();
    let primary = writer.source_file(0);
    let failed = |failure, text| Failed {
        title: action.title.clone(),
        failure,
        text,
    };
    let mut data = action.data.clone();
    if let Trigger::CursorWithOptions(_, pairs) = fixture.trigger
        && let CodeActionData::ChangeSignature { options, .. } = &mut data
    {
        for &(k, v) in pairs {
            options.insert(SmolStr::new(k), SmolStr::new(v));
        }
    }
    let transaction =
        match registry.compute_code_action(db, primary, &data, &FormatOptions::default()) {
            Ok(transaction) => transaction,
            Err(error) => return vec![failed(Failure::Compute(error), old_texts[0].clone())],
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
        return vec![failed(Failure::Unchanged, old_texts[0].clone())];
    }

    let mut edits = vec![Vec::new(); old_texts.len()];
    for file_edit in transaction.file_edits {
        let index = (0..old_texts.len())
            .find(|&i| writer.source_file(i).file_id(writer.test_db().db()) == file_edit.file)
            .expect("the edit names a file of the fixture");
        writer.set_file_text(index, &apply(&old_texts[index], &file_edit.edits));
        edits[index] = file_edit.edits;
    }

    let new_texts = texts(&writer);
    let changes: Vec<Change<'_>> = old_texts
        .iter()
        .zip(&new_texts)
        .zip(&edits)
        .map(|((before, after), edits)| Change {
            before,
            after,
            edits,
        })
        .collect();
    let after = analyze(&writer);
    let text = &new_texts[0];
    let parse = introduced(&changes, &old_parse_errors, &parse_errors(&writer));
    let new = introduced(&changes, &old_errors, &errors(&writer, &after));
    let mut failures: Vec<Failed> = parse
        .into_iter()
        .map(Failure::ParseError)
        .chain(new.into_iter().map(Failure::NewError))
        .map(|failure| failed(failure, text.clone()))
        .collect();
    if let Some(fixed) = fixed {
        let edits = Edits::new(&edits[0]);
        let mut positions = edits.written().to_vec();
        positions.push(edits.moved(fixed.range));
        let remains = after[0]
            .iter()
            .any(|d| d.kind == fixed.kind && positions.iter().any(|&at| stands_at(d.range, at)));
        if remains {
            failures.push(failed(Failure::Remains(fixed.code()), text.clone()));
        }
    }
    failures
}

/// The registry `provider` offers from: `single`, holding it alone, or every
/// provider for Fix all, which collects the others' fixes.
fn registry_of(provider: &'static dyn CodeActionProvider) -> CodeActionRegistry {
    if provider.kind() == CodeActionKind::FixAll {
        CodeActionRegistry::default()
    } else {
        CodeActionRegistry::new(Box::leak(Box::new([provider])))
    }
}

/// The diagnostics of `fixture`'s first file, and the actions `provider`
/// offers on it.
fn offers(
    provider: &'static dyn CodeActionProvider,
    fixture: &Fixture,
    writer: &GoldWriter,
) -> (Arc<[Diagnostic]>, Vec<CodeAction>) {
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let diagnostics = analyze(writer).swap_remove(0);
    let range = match fixture.trigger {
        Trigger::Cursor(needle) | Trigger::CursorWithOptions(needle, _) => {
            let at = file.content(db).find(needle).expect("the cursor's text");
            Some(TextRange::empty((at as u32).into()))
        }
        Trigger::Diagnostics | Trigger::File => None,
    };
    let offered = match fixture.trigger {
        Trigger::Diagnostics => diagnostics.as_ref(),
        Trigger::File | Trigger::Cursor(_) | Trigger::CursorWithOptions(_, _) => &[],
    };
    let layout = ImportLayout::default;
    let listing = Listing {
        range,
        diagnostics: offered,
        shown: &diagnostics,
        layout: &layout,
        wanted: &|kind| kind == provider.kind(),
    };
    let actions = registry_of(provider).code_actions(db, file, &listing);
    (diagnostics, actions)
}

/// Offers `provider`'s actions on `fixture`, applies each and re-analyzes the
/// result. Returns how the fixture fails, or nothing when it passes.
fn verify(provider: &'static dyn CodeActionProvider, fixture: &Fixture) -> Vec<Failed> {
    let writer = fixture.writer();
    let (diagnostics, actions) = offers(provider, fixture, &writer);
    let registry = registry_of(provider);
    if actions.is_empty() {
        return vec![Failed {
            title: String::new(),
            text: writer.source_file(0).content(writer.test_db().db()).clone(),
            failure: Failure::NoAction(diagnostics),
        }];
    }
    actions
        .iter()
        .flat_map(|action| {
            // Only a `quickfix` code action names a diagnostic, one of those it was offered.
            let fixed = action.diagnostic.map(|index| &diagnostics[index]);
            verify_action(registry, fixture, action, fixed)
        })
        .collect()
}

/// The providers of `registry`, with each language they serve, that no
/// fixture covers.
fn unverified(registry: &[&dyn CodeActionProvider]) -> Vec<(&'static str, Language)> {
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
    assert_eq!(unverified(providers()), []);
}

/// REQ-9802, REQ-9806, REQ-9410: every action of every registered provider
/// leaves no new error, and a `quickfix` code action removes its diagnostic.
#[test]
fn every_applied_action_survives_reanalysis() {
    let mut failures = Vec::new();
    for fixture in fixtures::FIXTURES {
        let name = (fixture.provider)();
        let provider = providers()
            .iter()
            .find(|provider| provider.type_name() == name)
            .expect("a fixture names a registered provider");
        failures.extend(
            verify(*provider, fixture)
                .into_iter()
                .map(|failed| format!("{name} on {}: {failed}", fixture.name)),
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// REQ-0732: the identifiers each registered provider gives its actions.
/// Callers name fixes by them, so changing one breaks them.
#[test]
fn every_provider_keeps_its_identifiers() {
    let mut identifiers = std::collections::BTreeSet::new();
    for provider in providers() {
        let name = provider.type_name();
        for fixture in fixtures::FIXTURES {
            if (fixture.provider)() != name {
                continue;
            }
            let (_, actions) = offers(*provider, fixture, &fixture.writer());
            identifiers.extend(actions.into_iter().map(|action| {
                let name = name.rsplit("::").next().unwrap_or(name);
                format!("{name} {:?} {}", fixture.language(), action.id)
            }));
        }
    }
    assert_eq!(
        Vec::from_iter(identifiers),
        [
            "AddImport Java add-import:p.Helper",
            "AddImport Java add-import:p.Tools",
            "AddImport Java add-import:qualify:p.Helper",
            "AddImport Kotlin add-import:p.Helper",
            "AddImport Kotlin add-import:p.flag",
            "AddImport Kotlin add-import:p.helper",
            "AddImport Kotlin add-import:p.myAlias",
            "AddImport Kotlin add-import:p.shout",
            "AddImport Kotlin add-import:qualify:p.Helper",
            "AddImport KotlinScript add-import:p.Helper",
            "AddOverride Java add-override",
            "ChangeSignature Java change-signature",
            "ExpandOnDemandImport Java expand-on-demand-import",
            "ExpandStaticImport Java expand-static-import",
            "ExtractLocal Java extract-local-variable",
            "ExtractLocal Java extract-local-variable:all",
            "ExtractLocal Kotlin extract-local-variable",
            "ExtractLocal KotlinScript extract-local-variable",
            "FixAll Java fix-all",
            "FixAll Kotlin fix-all",
            "FixAll KotlinScript fix-all",
            "MoveParameter Java move-parameter:left",
            "MoveParameter Java move-parameter:right",
            "MoveParameter Kotlin move-parameter:left",
            "MoveParameter Kotlin move-parameter:right",
            "MoveParameter KotlinScript move-parameter:right",
            "OrganizeImports Java organize-imports",
            "OrganizeImports Kotlin organize-imports",
            "OrganizeImports KotlinScript organize-imports",
            "RemoveImport Java remove-import",
            "RemoveImport Kotlin remove-import",
            "RemoveImport KotlinScript remove-import",
            "RemoveParameter Java remove-unused-parameter",
            "RemoveParameter Kotlin remove-unused-parameter",
            "RemoveParameter KotlinScript remove-unused-parameter",
            "ReplaceText Java replace-text",
        ]
    );
}

/// A broken `quickfix` code action that writes `text` over the unresolved name `missing`,
/// from `from` bytes before it to `to` bytes after it.
struct Broken {
    from: u32,
    to: u32,
    text: &'static str,
}

impl Broken {
    const fn new(text: &'static str) -> Self {
        Broken {
            from: 0,
            to: 0,
            text,
        }
    }
}

impl CodeActionProvider for Broken {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ReplaceText { .. })
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("broken")
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::UnresolvedName,
            DiagnosticKind::KUnresolvedReference,
        ]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin]
    }

    fn offer(
        &self,
        context: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        let (db, file) = context.file();
        let start = u32::from(diagnostic.range.start());
        if !file.content(db)[start as usize..].starts_with("missing") {
            return Vec::new();
        }
        let data = CodeActionData::ReplaceText {
            start: start - self.from,
            end: u32::from(diagnostic.range.end()) + self.to,
            text: self.text.into(),
            import: None,
        };
        vec![("Break it".to_owned(), data)]
    }
}

const fn broken(name: &'static str, source: &'static str) -> Fixture {
    Fixture {
        provider: std::any::type_name::<Broken>,
        name,
        source,
        trigger: Trigger::Diagnostics,
    }
}

const BROKEN: Fixture = broken(
    "Broken.java",
    "class Broken { int f() { return missing; } }\n",
);

fn failures_of(provider: &'static Broken, fixture: &Fixture) -> Vec<Failure> {
    verify(provider, fixture)
        .into_iter()
        .map(|failed| failed.failure)
        .collect()
}

fn introduces(failures: &[Failure], code: &str, arg: &str) -> bool {
    failures.iter().any(|failure| {
        matches!(failure, Failure::NewError(f) if f.code == code && f.args.iter().any(|a| a == arg))
    })
}

fn remains(failures: &[Failure]) -> bool {
    failures.iter().any(|f| matches!(f, Failure::Remains(_)))
}

#[test]
fn a_fix_that_introduces_an_unresolved_name_fails() {
    static PROVIDER: Broken = Broken::new("absent");
    let failures = failures_of(&PROVIDER, &BROKEN);
    assert!(introduces(&failures, "J06004", "absent"), "{failures:?}");
}

#[test]
fn a_fix_that_leaves_its_diagnostic_fails() {
    static PROVIDER: Broken = Broken::new("missing");
    let failures = failures_of(&PROVIDER, &BROKEN);
    assert!(
        matches!(failures[..], [Failure::Remains("J06004")]),
        "{failures:?}"
    );
}

#[test]
fn a_fix_that_breaks_the_syntax_fails() {
    static PROVIDER: Broken = Broken::new("(");
    let failures = failures_of(&PROVIDER, &BROKEN);
    assert!(
        matches!(
            failures[..],
            [Failure::Compute(TransactionError::BreaksSyntax(_))]
        ),
        "{failures:?}"
    );
}

/// The error moves to another site, so their count stays.
#[test]
fn a_fix_that_moves_an_error_to_another_site_fails() {
    static PROVIDER: Broken = Broken {
        from: 0,
        to: 11,
        text: "0; int b = absent",
    };
    let fixture = broken(
        "Broken.java",
        "class Broken { void f() { int a = missing; int b = 0; } }\n",
    );
    let mut failures = failures_of(&PROVIDER, &fixture);
    assert!(introduces(&failures, "J06004", "absent"), "{failures:?}");
    static EXCHANGE: Broken = Broken {
        from: 0,
        to: 11,
        text: "0; int b = missing",
    };
    failures = failures_of(&EXCHANGE, &fixture);
    assert!(introduces(&failures, "J06004", "missing"), "{failures:?}");
}

/// The fix repairs one syntax error and makes another, which the transaction
/// validator's count lets through.
#[test]
fn a_fix_that_exchanges_parse_errors_fails() {
    static PROVIDER: Broken = Broken {
        from: 0,
        to: 28,
        text: "0; }\n    int g() { return 0; }\n    int h() { return 0 }",
    };
    let fixture = broken(
        "Broken.java",
        "class Broken {\n    int f() { return missing; }\n    int g() { return 0 }\n}\n",
    );
    let failures = failures_of(&PROVIDER, &fixture);
    assert!(
        failures.iter().any(|f| matches!(f, Failure::ParseError(_))),
        "{failures:?}"
    );
}

/// K01066 is an error only where the language feature makes it one.
#[test]
fn a_fix_that_introduces_a_feature_gated_error_fails() {
    static PROVIDER: Broken = Broken::new("(x) = 2");
    let gated = broken(
        "Broken.kt",
        "//! options: -XXLanguage:+ForbidParenthesizedLhsInAssignments
fun f() {
    var x = 0
    missing
}
",
    );
    let failures = failures_of(&PROVIDER, &gated);
    assert!(
        failures
            .iter()
            .any(|f| matches!(f, Failure::NewError(f) if f.code == "K01066")),
        "{failures:?}"
    );
    assert!(!remains(&failures), "{failures:?}");
}

#[test]
fn a_provider_without_a_fixture_is_reported() {
    static UNCOVERED: Broken = Broken::new("");
    let registry: &[&dyn CodeActionProvider] = &[add_import(), &UNCOVERED];
    let broken = std::any::type_name::<Broken>();
    assert_eq!(
        unverified(registry),
        [(broken, Language::Java), (broken, Language::Kotlin)]
    );
}
