// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One file's diagnostics as a pull and a push report them.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gen_lsp_types::{
    Code, Diagnostic as LspDiagnostic, DiagnosticSeverity, DiagnosticTag as LspDiagnosticTag,
    Message, Position, Range,
};
use rowan::TextRange;
use rustc_hash::FxHashMap;
use salsa::Database as _;
use vlie_analysis::UnitReport;
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Baseline, Diagnostic, DiagnosticKind, Severity};
use vlie_lsp_protocol::diagnostics::{
    FileReport, Rendering, Shown, convert, file_diagnostics, file_diagnostics_from_reports,
    result_id,
};
use vlie_lsp_protocol::library_uris::LibraryUris;
use vlie_lsp_protocol::position::{Encoding, PositionCodec};
use vlie_lsp_protocol::uri_mapper::UriMapper;
use vlie_parse_queries::LineIndex;
use vlie_salsa::{
    Compilation, CompilationId, DiagnosticsConfig, FileCompilations, SourceFile, TestDb,
};

const MARKUP: Rendering = Rendering {
    encoding: Encoding::Utf16,
    markup: true,
};

fn span(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

/// What the analysis of one view of a file found.
fn view(unit: SourceFile, diagnostics: impl Into<Arc<[Diagnostic]>>) -> UnitReport {
    UnitReport {
        unit,
        diagnostics: diagnostics.into(),
        partial: false,
        capped: false,
        elapsed: std::time::Duration::ZERO,
    }
}

fn rendered(db: &TestDb, views: &[UnitReport], rendering: Rendering) -> FileReport {
    file_diagnostics_from_reports(db.db(), views, rendering, &UriMapper::default())
}

fn text(item: &LspDiagnostic) -> &str {
    match &item.message {
        Message::String(text) => text,
        Message::MarkupContent(markup) => &markup.value,
    }
}

/// Put each file into a compilation of the module `:app` with its name.
fn set_compilations(db: &mut TestDb, files: &[(FileId, &str)]) {
    let id = |name: &str| CompilationId {
        module: ":app".into(),
        name: name.into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        files.iter().map(|&(file, name)| (file, id(name))).collect(),
        files
            .iter()
            .map(|&(_, name)| (id(name), Compilation::default()))
            .collect(),
    );
    db.db_mut().set_file_compilations(compilations);
}

/// A converted diagnostic of `kind` at `severity`, over `x`.
fn converted(kind: DiagnosticKind, severity: Severity) -> LspDiagnostic {
    let diagnostic = Diagnostic::with_args(kind, span(0, 1), ["int".into()]);
    let lines = LineIndex::new("x");
    let codec = PositionCodec::new(Encoding::default(), "x", &lines);
    convert(&diagnostic, severity, &codec, false)
}

/// A code's tag and documentation page travel with it, for the
/// capability filter to keep where the client declares them.
#[test]
fn a_converted_diagnostic_carries_its_tag_and_documentation() {
    for (kind, code, tags) in [
        (
            DiagnosticKind::RedundantCast,
            "J29002",
            Some(vec![LspDiagnosticTag::Unnecessary]),
        ),
        (
            DiagnosticKind::DeprecatedApiUse,
            "J30002",
            Some(vec![LspDiagnosticTag::Deprecated]),
        ),
        (DiagnosticKind::KTypeMismatch, "K08001", None),
    ] {
        let item = converted(kind, Severity::Warning);
        assert_eq!(item.tags, tags, "{code}");
        assert_eq!(item.code, Some(Code::String(code.to_owned())));
        assert_eq!(item.source.as_deref(), Some("vlie"));
        assert_eq!(
            item.code_description.map(|description| description.href.0),
            Some(format!("https://vlie.dev/diagnostics/{code}"))
        );
        assert_eq!(item.related_information, None);
        assert_eq!(item.data, None);
    }
}

/// The severity is the configured one the caller resolved, not the kind's own.
#[test]
fn a_converted_diagnostic_has_the_severity_it_is_given() {
    for (severity, expected) in [
        (Severity::Error, DiagnosticSeverity::Error),
        (Severity::Warning, DiagnosticSeverity::Warning),
        (Severity::Information, DiagnosticSeverity::Information),
        (Severity::Hint, DiagnosticSeverity::Hint),
    ] {
        let item = converted(DiagnosticKind::TypeMismatch, severity);
        assert_eq!(item.severity, Some(expected));
    }
}

#[test]
fn a_report_counts_positions_in_the_negotiated_encoding() {
    let mut db = TestDb::new();
    let source = "// \u{1f600}\nclass A {} /* \u{1f600} */ class B {}";
    let (unit, _) = db.add_java(source);
    let start = source.rfind("class").unwrap() as u32;
    let views = [view(
        unit,
        [Diagnostic::new(
            DiagnosticKind::TypeMismatch,
            span(start, start + 5),
        )],
    )];
    // The comment before it is `/* `, the emoji and ` */ `.
    for (encoding, character) in [
        (Encoding::Utf8, 22),
        (Encoding::Utf16, 20),
        (Encoding::Utf32, 19),
    ] {
        let rendering = Rendering {
            encoding,
            markup: false,
        };
        let at = |character| Position { line: 1, character };
        assert_eq!(
            rendered(&db, &views, rendering).items[0].range,
            Range {
                start: at(character),
                end: at(character + 5)
            },
            "{encoding:?}"
        );
    }
}

/// The id is a hash of the items alone: equal items have one id, and any
/// change of them another.
#[test]
fn equal_items_have_equal_result_ids() {
    let item = converted(DiagnosticKind::TypeMismatch, Severity::Error);
    let mut moved = item.clone();
    moved.range.end.character += 1;
    let milder = converted(DiagnosticKind::TypeMismatch, Severity::Warning);
    let lists = [
        vec![],
        vec![item.clone()],
        vec![item.clone(), item.clone()],
        vec![moved.clone()],
        vec![milder],
        vec![item.clone(), moved.clone()],
        vec![moved, item],
    ];
    for (n, list) in lists.iter().enumerate() {
        let id = result_id(list);
        assert_eq!(id, result_id(&list.clone()), "{n}");
        assert_eq!(id.len(), 16, "{n}");
        assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()), "{id}");
        for (m, other) in lists.iter().enumerate() {
            assert_eq!(id == result_id(other), n == m, "{n} and {m}");
        }
    }
}

/// An edit that leaves a file's diagnostics as they were leaves its id too.
#[test]
fn a_result_id_survives_a_revision_that_changes_no_item() {
    let mut db = TestDb::new();
    let (unit, _) = db.add_java("class A {}");
    let views = [view(
        unit,
        [Diagnostic::new(DiagnosticKind::TypeMismatch, span(0, 5))],
    )];
    let before = rendered(&db, &views, Rendering::default());
    db.set_file_text(unit, "class A { int x; }");
    assert_eq!(rendered(&db, &views, Rendering::default()), before);
    db.set_file_text(unit, "\nclass A {}");
    let moved = [view(
        unit,
        [Diagnostic::new(DiagnosticKind::TypeMismatch, span(1, 6))],
    )];
    let after = rendered(&db, &moved, Rendering::default());
    assert_ne!(after.result_id, before.result_id);
}

/// Items put after a report's own count in its id. Adding none changes
/// nothing.
#[test]
fn appended_items_change_the_report_and_its_id() {
    let diagnostic = Diagnostic::new(DiagnosticKind::TypeMismatch, span(0, 1));
    let item = converted(DiagnosticKind::TypeMismatch, Severity::Error);
    let mut report = FileReport::empty();
    assert_eq!(report.result_id, result_id(&[]));

    report.append(vec![], vec![]);
    assert_eq!(report, FileReport::empty());

    report.append(vec![item.clone()], vec![diagnostic.clone()]);
    report.append(vec![item.clone()], vec![diagnostic.clone()]);
    let items = vec![item.clone(), item];
    assert_eq!(report.result_id, result_id(&items));
    assert_eq!(report.items, items);
    assert_eq!(report.sources, [diagnostic.clone(), diagnostic]);
    assert!(!report.partial);
}

#[test]
fn a_file_without_views_has_an_empty_report() {
    let db = TestDb::new();
    let empty = FileReport::empty();
    assert_eq!(rendered(&db, &[], Rendering::default()), empty);
    let uris = UriMapper::default();
    assert_eq!(
        file_diagnostics(db.db(), &[], Rendering::default(), &uris),
        empty
    );
}

fn config(disabled: &[&str], floor: Option<Severity>, db: &TestDb) -> DiagnosticsConfig {
    DiagnosticsConfig::new(
        db.db(),
        disabled.iter().map(|code| (*code).to_owned()).collect(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        floor,
    )
}

#[test]
fn precomputed_findings_respect_the_configured_severity_floor() {
    let mut db = TestDb::new();
    let (unit, _) = db.add_java("class A {}");
    let config = config(&[], Some(Severity::Error), &db);
    db.db_mut().set_diagnostics_config(config);
    let range = span(0, 1);
    let views = [view(
        unit,
        [
            Diagnostic::new(DiagnosticKind::UnusedImport, range),
            Diagnostic::new(DiagnosticKind::JInternalError, range),
        ],
    )];
    let report = rendered(&db, &views, Rendering::default());
    assert_eq!(report.sources.len(), 1);
    assert_eq!(report.sources[0].kind, DiagnosticKind::JInternalError);
    assert_eq!(report.items[0].severity, Some(DiagnosticSeverity::Error));
}

#[test]
fn one_partial_view_marks_the_entire_file_report() {
    let mut db = TestDb::new();
    let source = "class A {}";
    let (primary, _) = db.add_file_at("A.java", source, Language::Java);
    let (secondary, _) = db.add_file_at("A.java", source, Language::Java);
    let range = span(0, 5);
    let mut partial = view(
        primary,
        [Diagnostic::new(DiagnosticKind::JInternalError, range)],
    );
    partial.partial = true;
    let complete = view(
        secondary,
        [Diagnostic::new(DiagnosticKind::TypeMismatch, range)],
    );
    for views in [[partial.clone(), complete.clone()], [complete, partial]] {
        for rendering in [Rendering::default(), MARKUP] {
            let report = rendered(&db, &views, rendering);
            assert!(report.partial);
            assert_eq!(report.items.len(), 2);
            for item in &report.items {
                assert_eq!(item.data, Some(serde_json::json!({"partial": true})));
                let message = text(item);
                assert!(message.ends_with(" [partial analysis]"), "{message}");
            }
            assert!(
                report
                    .sources
                    .iter()
                    .any(|d| d.kind == DiagnosticKind::TypeMismatch)
            );
        }
    }
}

/// What only some compilations of a file report names them after its message,
/// in the order of their names.
/// A Markdown message shows each name as it is written.
#[test]
fn a_finding_of_some_compilations_names_them() {
    let mut db = TestDb::new();
    let units = ["main", "_it_", "test"].map(|name| {
        let (unit, file) = db.add_file_at("/w/A.java", "class A {}", Language::Java);
        (unit, file, name)
    });
    set_compilations(&mut db, &units.map(|(_, file, name)| (file, name)));
    let shared = Diagnostic::new(DiagnosticKind::JInternalError, span(0, 5));
    let own = Diagnostic::new(DiagnosticKind::JExpectedLBrace, span(6, 7));
    let views = [
        view(units[0].0, [shared.clone(), own.clone()]),
        view(units[1].0, [shared.clone(), own]),
        view(units[2].0, [shared]),
    ];
    for (rendering, label) in [
        (Rendering::default(), " [only in _it_, main]"),
        (MARKUP, r" [only in \_it\_, main]"),
    ] {
        let report = rendered(&db, &views, rendering);
        assert_eq!(report.items.len(), 2);
        let (everywhere, labelled) = (text(&report.items[0]), text(&report.items[1]));
        assert!(!everywhere.contains("[only in"), "{everywhere}");
        assert!(labelled.ends_with(label), "{labelled}");
    }
}

/// The reports of a file `/w/A.java` with `views`, against a baseline that
/// records `messages` for the code J01021 in `file`.
fn against_baseline(
    db: &mut TestDb,
    file: &str,
    messages: &[&str],
    views: &[UnitReport],
) -> Vec<Diagnostic> {
    let mut baseline = Baseline::new(Path::new("/w"), Path::new("/w"));
    for message in messages {
        baseline.record(Path::new(file), "J01021".to_owned(), message);
    }
    let config = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .baseline(Some(Arc::new(baseline)))
    .new(db.db());
    db.db_mut().set_diagnostics_config(config);
    rendered(db, views, Rendering::default()).sources
}

/// A baseline hides as many findings as it records, those first in the file,
/// whatever order the analysis gives them in.
#[test]
fn a_baseline_hides_the_recorded_number_of_findings() {
    let mut db = TestDb::new();
    let (unit, _) = db.add_file_at("/w/A.java", "class A {}", Language::Java);
    let kind = DiagnosticKind::JExpectedLBrace;
    let [first, second, third] =
        [(0, 1), (2, 3), (4, 5)].map(|(start, end)| Diagnostic::new(kind, span(start, end)));
    let message = kind.message();
    let all = [third.clone(), first, second.clone()];
    let views = [view(unit, all.clone())];
    for (file, messages, left) in [
        ("A.java", &[message][..], vec![third.clone(), second]),
        ("/w/A.java", &[message, message], vec![third]),
        ("A.java", &[message; 3], vec![]),
        ("A.java", &[message; 4], vec![]),
        ("B.java", &[message; 3], all.to_vec()),
        ("A.java", &["Another message."], all.to_vec()),
        ("A.java", &[], all.to_vec()),
    ] {
        let sources = against_baseline(&mut db, file, messages, &views);
        assert_eq!(sources, left, "{} in {file}", messages.len());
    }
}

/// The recorded message has the labels a report shows, so a finding of other
/// compilations, or of an analysis that was cut short, isn't the recorded one.
#[test]
fn a_baseline_matches_the_labels_of_a_finding() {
    let mut db = TestDb::new();
    let units = ["main", "test"].map(|name| {
        let (unit, file) = db.add_file_at("/w/A.java", "class A {}", Language::Java);
        (unit, file, name)
    });
    set_compilations(&mut db, &units.map(|(_, file, name)| (file, name)));
    let kind = DiagnosticKind::JExpectedLBrace;
    let finding = Diagnostic::new(kind, span(0, 1));
    let (plain, label) = (kind.message(), " [only in main]");
    let labelled = format!("{plain}{label}");
    let mut views = [view(units[0].0, [finding]), view(units[1].0, Vec::new())];
    for (message, hidden) in [(plain, false), (labelled.as_str(), true)] {
        let sources = against_baseline(&mut db, "A.java", &[message], &views);
        assert_eq!(sources.is_empty(), hidden, "{message}");
    }
    views[1].partial = true;
    let partial = format!("{labelled} [partial analysis]");
    for (message, hidden) in [(&labelled, false), (&partial, true)] {
        let sources = against_baseline(&mut db, "A.java", &[message.as_str()], &views);
        assert_eq!(sources.is_empty(), hidden, "{message}");
    }
}

/// The places a diagnostic points to are named as the client names their
/// files.
#[test]
fn related_information_maps_locations_through_uri_mapper() {
    let mut db = TestDb::new();
    let (_, base) = db.add_file_at("/real/Base.java", "\nclass Base {}\n", Language::Java);
    let (sub, _) = db.add_file_at("/real/Sub.java", "class Sub {}\n", Language::Java);
    let uris = UriMapper::new(
        FxHashMap::default(),
        vec![(PathBuf::from("/real"), PathBuf::from("/alias"))],
        LibraryUris::default(),
        Path::to_path_buf,
    );
    let diagnostic = Diagnostic::new(DiagnosticKind::JInternalError, span(0, 5))
        .with_related(base, span(1, 6), "declared here")
        .with_related(FileId::new(999), span(0, 1), "in a file that is gone");
    let gone = Diagnostic::new(DiagnosticKind::TypeMismatch, span(0, 5)).with_related(
        FileId::new(999),
        span(0, 1),
        "in a file that is gone",
    );
    let report = file_diagnostics_from_reports(
        db.db(),
        &[view(sub, [diagnostic, gone])],
        Rendering::default(),
        &uris,
    );
    let related = report.items[0].related_information.as_ref().unwrap();
    assert_eq!(related.len(), 1, "a file that is gone has no place");
    assert_eq!(related[0].location.uri.0, "file:///alias/Base.java");
    assert_eq!(related[0].message, "declared here");
    let at = |character| Position { line: 1, character };
    assert_eq!(
        related[0].location.range,
        Range {
            start: at(0),
            end: at(5)
        }
    );
    assert_eq!(report.items[1].related_information, None);
}

/// A snapshot computes what delivery sent, and a view whose file is gone by
/// then has no part in it.
#[test]
fn a_shown_document_reports_as_delivery_does() {
    let mut db = TestDb::new();
    let (unit, file) = db.add_file_at("/w/A.java", "class A { int x = ; }", Language::Java);
    db.seal_workspace();
    let uris = UriMapper::default();
    let sent = file_diagnostics(db.db(), &[unit], MARKUP, &uris);
    assert!(!sent.items.is_empty());
    let shown = |views| Shown::new(views, MARKUP, uris.clone()).report(db.db());
    assert_eq!(shown(vec![file]), sent);
    assert_eq!(shown(vec![FileId::new(999), file]), sent);
    assert_eq!(shown(vec![FileId::new(999)]), FileReport::empty());
}

/// A cancelled analysis unwinds as its queries do, for the executor to catch,
/// and never gives a report that lacks what wasn't computed.
#[test]
fn a_cancelled_analysis_gives_no_report() {
    let mut db = TestDb::new();
    let (unit, _) = db.add_java("class A { int x = ; }");
    db.seal_workspace();
    db.db().cancellation_token().cancel();
    let uris = UriMapper::default();
    let report = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        file_diagnostics(db.db(), &[unit], Rendering::default(), &uris)
    }));
    assert!(
        matches!(report, Err(salsa::Cancelled::Local)),
        "{:?}",
        report.err()
    );
}

/// An editor reports a generated file's compilation errors as
/// it does a written one's, and its configurable diagnostics only where
/// `[lint].generated` is on, with no configuration or with one.
#[test]
fn a_generated_file_reports_errors_and_lints_only_on_request() {
    // The kinds a written file and a generated one report, each holding
    // a Kotlin nullable-type warning and a syntax error.
    let report = |lint_generated: Option<bool>| {
        let mut db = TestDb::new();
        let src = "package test\n\nclass A\n\nfun f(a: A??) {}\n\nfun g( {\n";
        let (written, _) = db.add_file_at("src/main/kotlin/W.kt", src, Language::Kotlin);
        let (generated, _) = db.add_file_at(
            "build/generated/source/kapt/main/G.kt",
            src,
            Language::Kotlin,
        );
        db.seal_workspace();
        if let Some(on) = lint_generated {
            let config = DiagnosticsConfig::builder(
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                true,
                None,
                None,
            )
            .lint_generated(on)
            .new(db.db());
            db.db_mut().set_diagnostics_config(config);
        }
        let kinds = |file| -> Vec<DiagnosticKind> {
            file_diagnostics(
                db.db(),
                &[file],
                Rendering::default(),
                &UriMapper::default(),
            )
            .sources
            .iter()
            .map(|d| d.kind)
            .collect()
        };
        (kinds(written), kinds(generated))
    };
    let errors = |kinds: &[DiagnosticKind]| -> Vec<DiagnosticKind> {
        let mut errors: Vec<_> = kinds
            .iter()
            .copied()
            .filter(|k| k.default_severity() == Severity::Error)
            .collect();
        errors.sort_by_key(|k| k.code());
        errors
    };
    let lint = DiagnosticKind::KNullableTypeMultiple;

    for setting in [None, Some(false)] {
        let (written, generated) = report(setting);
        assert!(written.contains(&lint), "{setting:?}");
        assert!(!generated.contains(&lint), "{setting:?}: {generated:?}");
        assert!(!errors(&written).is_empty(), "{setting:?}");
        assert_eq!(errors(&written), errors(&generated), "{setting:?}");
    }
    let (written, generated) = report(Some(true));
    assert!(generated.contains(&lint));
    assert_eq!(written.len(), generated.len());
}

/// When one physical file participates in two compilations with different
/// Kotlin language features, each view resolves its own feature-gated level
/// and configurability before merging across views.
#[test]
fn multi_view_feature_gated_levels_resolve_per_view() {
    use vlie_core::{KotlinFeatures, TargetVersions};
    use vlie_salsa::LanguageVersions;

    let mut db = TestDb::new();
    let src = "fun f() {\n    var x = 1\n    (x) = 2\n}\n";
    let (plain_sf, plain_id) = db.add_file_at("src/Main.kt", src, Language::Kotlin);
    let (strict_sf, strict_id) = db.add_file_at("src/Main.kt", src, Language::Kotlin);
    db.seal_workspace();

    set_compilations(&mut db, &[(plain_id, "plain"), (strict_id, "strict")]);

    let strict_versions = TargetVersions {
        kotlin_features: KotlinFeatures::default()
            .with("ForbidParenthesizedLhsInAssignments", true),
        ..TargetVersions::default()
    };
    let versions = LanguageVersions::new(
        db.db(),
        BTreeMap::from([(strict_id, strict_versions)]),
        TargetVersions::default(),
    );
    db.db_mut().set_language_versions(versions);

    // Without disabling K01066: plain reports Warning, strict reports
    // Error; the merged diagnostic carries the most severe level (Error)
    // and no `[only in ...]` suffix because both views report it.
    let report = file_diagnostics(
        db.db(),
        &[plain_sf, strict_sf],
        Rendering::default(),
        &UriMapper::default(),
    );
    let wrapped: Vec<&LspDiagnostic> = report
        .items
        .iter()
        .zip(&report.sources)
        .filter(|(_, s)| s.kind == DiagnosticKind::KWrappedLhsInAssignment)
        .map(|(item, _)| item)
        .collect();
    assert_eq!(wrapped.len(), 1);
    assert_eq!(wrapped[0].severity, Some(DiagnosticSeverity::Error));
    if let Message::String(msg) = &wrapped[0].message {
        assert!(!msg.contains("[only in"), "unexpected label: {msg}");
    }

    // Disabling K01066 drops it in `plain` (configurable warning) while
    // keeping it at Error in `strict` (compiler error), labelled with
    // `[only in strict]`.
    let config = config(&["K01066"], None, &db);
    db.db_mut().set_diagnostics_config(config);
    let report = file_diagnostics(
        db.db(),
        &[plain_sf, strict_sf],
        Rendering::default(),
        &UriMapper::default(),
    );
    let wrapped: Vec<&LspDiagnostic> = report
        .items
        .iter()
        .zip(&report.sources)
        .filter(|(_, s)| s.kind == DiagnosticKind::KWrappedLhsInAssignment)
        .map(|(item, _)| item)
        .collect();
    assert_eq!(wrapped.len(), 1);
    assert_eq!(wrapped[0].severity, Some(DiagnosticSeverity::Error));
    match &wrapped[0].message {
        Message::String(msg) => assert!(msg.ends_with(" [only in strict]"), "{msg}"),
        Message::MarkupContent(m) => {
            assert!(m.value.ends_with(" [only in strict]"), "{}", m.value);
        }
    }
}
