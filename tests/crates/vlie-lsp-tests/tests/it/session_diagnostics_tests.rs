// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use gen_lsp_types::{
    Diagnostic as LspDiagnostic, DiagnosticSeverity, DiagnosticTag as LspDiagnosticTag, Message,
};
use vlie_analysis::UnitReport;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_lsp_protocol::position::{Encoding, PositionCodec};
use vlie_lsp_protocol::uri_mapper::UriMapper;
use vlie_parse_queries::LineIndex;
use vlie_salsa::DiagnosticsConfig;

use vlie_lsp_protocol::diagnostics::*;

#[test]
fn precomputed_findings_respect_the_configured_severity_floor() {
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    let (unit, _) = db.add_java("class A {}");
    let config = DiagnosticsConfig::new(
        db.db(),
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        Some(Severity::Error),
    );
    db.db_mut().set_diagnostics_config(config);
    let range = rowan::TextRange::up_to(1.into());
    let report = file_diagnostics_from_reports(
        db.db(),
        &[UnitReport {
            unit,
            diagnostics: Arc::from([
                Diagnostic::new(DiagnosticKind::UnusedImport, range),
                Diagnostic::new(DiagnosticKind::JInternalError, range),
            ]),
            partial: false,
            capped: false,
            elapsed: std::time::Duration::ZERO,
        }],
        Rendering::default(),
        &UriMapper::default(),
    );
    assert_eq!(report.sources.len(), 1);
    assert_eq!(report.sources[0].kind, DiagnosticKind::JInternalError);
    assert_eq!(report.items[0].severity, Some(DiagnosticSeverity::Error));
}

#[test]
fn one_partial_view_marks_the_entire_file_report() {
    use vlie_core::Language;
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    let text = "class A {}";
    let (primary, _) = db.add_file_at("A.java", text, Language::Java);
    let (secondary, _) = db.add_file_at("A.java", text, Language::Java);
    let range = rowan::TextRange::up_to(5.into());
    let views = [
        UnitReport {
            unit: primary,
            diagnostics: Arc::from([Diagnostic::new(DiagnosticKind::JInternalError, range)]),
            partial: true,
            capped: false,
            elapsed: std::time::Duration::ZERO,
        },
        UnitReport {
            unit: secondary,
            diagnostics: Arc::from([Diagnostic::new(DiagnosticKind::TypeMismatch, range)]),
            partial: false,
            capped: false,
            elapsed: std::time::Duration::ZERO,
        },
    ];
    for reports in [views.clone(), [views[1].clone(), views[0].clone()]] {
        let report = file_diagnostics_from_reports(
            db.db(),
            &reports,
            Rendering::default(),
            &UriMapper::default(),
        );
        assert!(report.partial);
        assert_eq!(report.items.len(), 2);
        for item in report.items {
            assert_eq!(item.data, Some(serde_json::json!({"partial": true})));
            let Message::String(message) = item.message else {
                panic!("expected plain diagnostics");
            };
            assert!(message.ends_with("[partial analysis]"), "{message}");
        }
        assert!(
            report
                .sources
                .iter()
                .any(|d| d.kind == DiagnosticKind::TypeMismatch)
        );
    }
}

/// A code's tag and documentation page travel with it, for the
/// capability filter to keep where the client declares them (SPC-0262).
#[test]
fn a_converted_diagnostic_carries_its_tag_and_documentation() {
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::RedundantCast,
        rowan::TextRange::new(0.into(), 1.into()),
        [smol_str::SmolStr::from("int")],
    );
    let lines = LineIndex::new("x");
    let codec = PositionCodec::new(Encoding::default(), "x", &lines);
    let item = convert(&diagnostic, Severity::Warning, &codec, false);
    assert_eq!(item.tags, Some(vec![LspDiagnosticTag::Unnecessary]));
    assert_eq!(
        item.code_description.map(|d| d.href.0),
        Some("https://vlie.dev/diagnostics/J29002".to_owned())
    );
    let plain = Diagnostic::new(
        DiagnosticKind::JInternalError,
        rowan::TextRange::new(0.into(), 1.into()),
    );
    assert_eq!(convert(&plain, Severity::Error, &codec, false).tags, None);
}

#[test]
fn equal_items_have_equal_result_ids() {
    assert_eq!(result_id(&[]), result_id(&[]));
}

/// REQ-7423: an editor reports a generated file's compilation errors as
/// it does a written one's, and its configurable diagnostics only where
/// `[lint].generated` is on, with no configuration or with one.
#[test]
fn a_generated_file_reports_errors_and_lints_only_on_request() {
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_core::Language;
    use vlie_test_mocks::TestDb;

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
            .filter(|k| k.default_severity() == vlie_diagnostics::Severity::Error)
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

/// REQ-3418, REQ-3425: when one physical file participates in two
/// compilations with different Kotlin language features, each view
/// resolves its own feature-gated level and configurability before
/// merging across views.
#[test]
fn multi_view_feature_gated_levels_resolve_per_view() {
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_core::{KotlinFeatures, Language, TargetVersions};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, LanguageVersions};
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    let src = "fun f() {\n    var x = 1\n    (x) = 2\n}\n";
    let (plain_sf, plain_id) = db.add_file_at("src/Main.kt", src, Language::Kotlin);
    let (strict_sf, strict_id) = db.add_file_at("src/Main.kt", src, Language::Kotlin);
    db.seal_workspace();

    let plain_comp = CompilationId {
        module: smol_str::SmolStr::new(":app"),
        name: smol_str::SmolStr::new("plain"),
    };
    let strict_comp = CompilationId {
        module: smol_str::SmolStr::new(":app"),
        name: smol_str::SmolStr::new("strict"),
    };
    let empty_comp = || Compilation {
        archives: None,
        depends_on: Vec::new(),
        platform: None,
        patches: Default::default(),
        ..Default::default()
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (plain_id, plain_comp.clone()),
            (strict_id, strict_comp.clone()),
        ]),
        BTreeMap::from([(plain_comp, empty_comp()), (strict_comp, empty_comp())]),
    );
    db.db_mut().set_file_compilations(compilations);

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
    let config = DiagnosticsConfig::new(
        db.db(),
        BTreeSet::from(["K01066".to_string()]),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );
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

#[test]
fn related_information_maps_locations_through_uri_mapper() {
    use std::sync::Arc;
    use vlie_core::Language;

    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir_all(&real).unwrap();
    let target_file = real.join("Base.java");
    let primary_file = real.join("Sub.java");
    std::fs::write(&target_file, "class Base {}\n").unwrap();
    std::fs::write(&primary_file, "class Sub {}\n").unwrap();

    #[cfg(unix)]
    let client_root = {
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        link
    };
    #[cfg(windows)]
    let client_root = {
        let canonical = real.canonicalize().unwrap();
        let text = canonical.to_string_lossy();
        let stripped = text.strip_prefix(r"\\?\").unwrap_or(&text);
        let mut chars = stripped.chars();
        let drive = chars.next().unwrap().to_ascii_lowercase();
        std::path::PathBuf::from(format!("{drive}{}", chars.as_str()))
    };

    let mut state = vlie_lsp_tests::state::closed_state();
    state.connection_roots = Some(vec![client_root.clone()]);
    state.roots = vec![real];
    let base_id = state
        .workspace
        .vfs
        .intern_file(&target_file, vlie_vfs::FileLanguage::Java);
    let sub_id = state
        .workspace
        .vfs
        .intern_file(&primary_file, vlie_vfs::FileLanguage::Java);
    vlie_salsa::apply_vfs_changes(
        &mut state.workspace.db,
        &[
            vlie_salsa::VfsChange::create(
                base_id,
                Arc::from("class Base {}\n"),
                Language::Java,
                vlie_core::logical_path(state.workspace.vfs.file_path(base_id)),
                salsa::Durability::MEDIUM,
            ),
            vlie_salsa::VfsChange::create(
                sub_id,
                Arc::from("class Sub {}\n"),
                Language::Java,
                vlie_core::logical_path(state.workspace.vfs.file_path(sub_id)),
                salsa::Durability::MEDIUM,
            ),
        ],
    );

    let sub = state.workspace.db.lookup_file(sub_id).unwrap();
    let range = rowan::TextRange::up_to(5.into());
    let diag = Diagnostic::new(DiagnosticKind::JInternalError, range).with_related(
        base_id,
        range,
        "declared here",
    );
    let report = file_diagnostics_from_reports(
        &state.workspace.db,
        &[UnitReport {
            unit: sub,
            diagnostics: Arc::from([diag]),
            partial: false,
            capped: false,
            elapsed: std::time::Duration::ZERO,
        }],
        Rendering::default(),
        &state.uri_mapper(),
    );
    let related = report.items[0]
        .related_information
        .as_ref()
        .expect("related information");
    assert_eq!(related.len(), 1);
    assert_eq!(
        related[0].location.uri,
        vlie_lsp_protocol::uri::from_path(&client_root.join("Base.java"))
    );
}
