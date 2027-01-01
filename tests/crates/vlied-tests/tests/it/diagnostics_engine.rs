// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_core::Language;
use vlie_diagnostics::{Category, Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;

use vlie_salsa::DiagnosticsConfig;
use vlied_engine::diagnostics::*;
use vlied_engine::{Session, load, output};

#[test]
fn cli_lsp_source_reporting_parity() {
    for count in [1, 2] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("pom.xml", "<project/>");
        write("src/p/Helper.java", "package p; public class Helper {}\n");
        write(
            "src/q/Written.java",
            "package q; import p.Helper; class Written {}\n",
        );
        write(
            "target/generated-sources/annotations/q/Emitted.java",
            "package q; import p.Helper; class Emitted {}\n",
        );
        write(
            "target/generated-sources/annotations/q/Broken.java",
            "package q; class Broken { int field = ; }\n",
        );
        write(
            ".vlie.toml",
            &format!(
                "[lint.rules]\n\"{}\" = \"warning\"\n",
                DiagnosticKind::UnusedImport.code()
            ),
        );
        let roots = ["src", "target/generated-sources/annotations"];
        let compilations: Vec<_> = (0..count)
            .map(|index| {
                serde_json::json!({
                    "name": format!("view{index}"),
                    "source_roots": roots,
                    "scopes": []
                })
            })
            .collect();
        write(
            ".vlie/project.json",
            &serde_json::json!({
                "version": 2, "build_system": "maven",
                "modules": [{"id": ":app", "path": ".", "source_roots": [
                    {"path": roots[0], "kind": "source", "language": "java"},
                    {"path": roots[1], "kind": "source", "language": "java", "generated": true}
                ], "compilations": compilations}]
            })
            .to_string(),
        );
        let (mut loaded, _) = load(root, None, Some(1), None, &mut |_| {}).unwrap();
        loaded
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let session = Session::from_loaded(loaded);
        let cli = session.diagnostics(session.files()).unwrap();
        let mut loaded = session.into_loaded();
        let db = &loaded.db;
        for path in [
            "src/q/Written.java",
            "target/generated-sources/annotations/q/Emitted.java",
            "target/generated-sources/annotations/q/Broken.java",
        ] {
            let id = loaded
                .files_indexed
                .iter()
                .copied()
                .find(|&id| loaded.vfs.file_path(id).ends_with(path))
                .unwrap();
            let ids = loaded.vfs.ids_of(loaded.vfs.file_of(id));
            assert_eq!(ids.len(), count);
            let views: Vec<_> = ids.iter().map(|&id| db.lookup_file(id).unwrap()).collect();
            let lsp = vlie_lsp::diagnostics::file_diagnostics(
                db,
                &views,
                Default::default(),
                &vlie_lsp::server::UriMapper::default(),
            );
            let mut cli: Vec<_> = cli
                .iter()
                .filter(|d| d.path.ends_with(path))
                .map(|d| (d.diagnostic.code(), format!("{:?}", d.severity)))
                .collect();
            let mut lsp: Vec<_> = lsp
                .sources
                .iter()
                .zip(&lsp.items)
                .map(|(d, item)| {
                    assert_eq!(
                        serde_json::to_value(&item.code).unwrap(),
                        serde_json::json!(d.code())
                    );
                    (d.code(), format!("{:?}", item.severity.unwrap()))
                })
                .collect();
            cli.sort();
            lsp.sort();
            assert_eq!(cli, lsp, "{count} views of {path}");
            assert_eq!(
                cli.iter().any(
                    |(code, severity)| *code == DiagnosticKind::UnusedImport.code()
                        && severity == "Warning"
                ),
                path.ends_with("Written.java")
            );
            if path.ends_with("Broken.java") {
                assert!(cli.iter().any(|(_, severity)| severity == "Error"));
            }
        }
        let cp = vlie_salsa::ClasspathInput::new(&loaded.db, Vec::new().into());
        loaded.db.set_classpath(cp);
        let cli = compilation_reports_with_class_files(
            &loaded.db,
            &loaded.project_root,
            [],
            Vec::new(),
            None,
            &loaded.working_set,
        );
        let lsp = vlie_lsp::diagnostics::compilation_reports(&loaded.db, Default::default());
        let mut lsp: Vec<_> = lsp
            .iter()
            .flat_map(|(_, report)| report.sources.iter().zip(&report.items))
            .map(|(d, item)| (d.code(), format!("{:?}", item.severity.unwrap())))
            .collect();
        let mut cli: Vec<_> = cli
            .iter()
            .map(|d| (d.diagnostic.code(), format!("{:?}", d.severity)))
            .collect();
        cli.sort();
        lsp.sort();
        assert!(
            cli.iter()
                .any(|(code, _)| *code == DiagnosticKind::MissingPlatformLibrary.code())
        );
        assert_eq!(cli, lsp, "compilation reports with {count} views");
    }
}

#[test]
fn check_reports_one_missing_jdk_for_all_module_compilations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join("build.gradle.kts"), "").unwrap();
    let mut modules = Vec::new();
    for module in ["one", "two"] {
        let mut roots = Vec::new();
        for (scope, class) in [("main", "Main"), ("test", "Test")] {
            let path = format!("{module}/src/{scope}/java");
            std::fs::create_dir_all(root.join(&path)).unwrap();
            std::fs::write(
                root.join(&path).join(format!("{module}{class}.java")),
                format!("class {module}{class} {{}}"),
            )
            .unwrap();
            roots.push(serde_json::json!({"path": path, "kind": if scope == "test" { "test" } else { "source" }, "language": "java"}));
        }
        modules.push(serde_json::json!({"id": module, "path": module, "source_roots": roots, "dependencies": []}));
    }
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        serde_json::json!({"version": 2, "build_system": "maven", "modules": modules}).to_string(),
    )
    .unwrap();
    let (mut loaded, _) = load(root, None, Some(1), None, &mut |_| {}).unwrap();
    let cp = vlie_salsa::ClasspathInput::new(&loaded.db, Vec::new().into());
    loaded.db.set_classpath(cp);
    assert_eq!(
        loaded
            .db
            .file_compilations()
            .unwrap()
            .by_file(&loaded.db)
            .values()
            .collect::<BTreeSet<_>>()
            .len(),
        4
    );
    let reports = compilation_reports_with_class_files(
        &loaded.db,
        &loaded.project_root,
        [],
        Vec::new(),
        None,
        &loaded.working_set,
    );
    let missing: Vec<_> = reports
        .iter()
        .filter(|report| report.diagnostic.kind == DiagnosticKind::MissingPlatformLibrary)
        .collect();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].path, Path::new("pom.xml"));
    assert!(missing[0].diagnostic.message().contains("JDK"));
    loaded
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let lsp = vlie_lsp::diagnostics::compilation_reports(&loaded.db, Default::default());
    let lsp_missing: Vec<_> = lsp
        .iter()
        .flat_map(|(_, report)| report.sources.iter().zip(&report.items))
        .filter(|(d, _)| d.kind == DiagnosticKind::MissingPlatformLibrary)
        .collect();
    assert_eq!(lsp_missing.len(), 1);
    assert_eq!(
        format!("{:?}", lsp_missing[0].1.severity.unwrap()),
        format!("{:?}", missing[0].severity)
    );
}

#[test]
fn one_partial_view_marks_cli_findings_and_clears_json_fixes() {
    use vlie_vfs::FileLanguage;

    let mut vfs = Vfs::new();
    let path = Path::new("/project/A.java");
    let primary = vfs.intern_file(path, FileLanguage::from_path(path));
    let secondary = vfs.add_view(primary);
    let mut db = VlieDatabase::new();
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let text = "import java.util.List;\n\nclass A {}\n";
    let sources = [primary, secondary].map(|id| {
        let file = vlie_salsa::SourceFile::new(
            &db,
            id,
            vlie_salsa::SourceText::from(text),
            vlie_core::ContentHash::of(text),
            Language::Java,
            "/project/A.java".into(),
        );
        db.insert_file(id, file);
        file
    });
    let config =
        vlie_workspace::diagnostics_config(&db, &Default::default(), Path::new("."), None, None);
    let reporter = Reporter {
        fixes: true,
        db: &db,
        vfs: &vfs,
        project_root: Path::new("/project"),
        config,
        formats: &vlie_sync_dispatch::FormatConfigs::default(),
    };
    let range = rowan::TextRange::up_to(22.into());
    let mut findings = Vec::new();
    reporter.append(
        &vlie_analysis::UnitReport {
            unit: sources[0],
            diagnostics: Arc::from([Diagnostic::new(DiagnosticKind::UnusedImport, range)]),
            partial: false,
            capped: false,
            elapsed: std::time::Duration::ZERO,
        },
        &mut findings,
    );
    assert_eq!(
        findings[0].1.fixes.len(),
        1,
        "the complete view offers an import removal"
    );
    reporter.append(
        &vlie_analysis::UnitReport {
            unit: sources[1],
            diagnostics: Arc::from([
                Diagnostic::new(DiagnosticKind::UnusedImport, range),
                Diagnostic::new(DiagnosticKind::JInternalError, range),
            ]),
            partial: true,
            capped: false,
            elapsed: std::time::Duration::ZERO,
        },
        &mut findings,
    );
    assert!(
        findings
            .iter()
            .filter(|(id, _)| *id == secondary)
            .all(|(_, d)| d.fixes.is_empty())
    );
    for (partial, capped) in [(true, false), (false, true), (false, false)] {
        let reports = [
            vlie_analysis::UnitReport {
                unit: sources[0],
                diagnostics: Arc::from([Diagnostic::new(DiagnosticKind::UnusedImport, range)]),
                partial: false,
                capped: false,
                elapsed: std::time::Duration::ZERO,
            },
            vlie_analysis::UnitReport {
                unit: sources[1],
                diagnostics: Arc::from([]),
                partial,
                capped,
                elapsed: std::time::Duration::ZERO,
            },
        ];
        let (batch, _) = reporter.collect_reports(&reports);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].1.fixes.is_empty(), partial || capped);
    }
    let findings = render_merged_files(&db, &vfs, findings);
    assert_eq!(findings.len(), 2);
    let json = output::format_json(&findings);
    for line in json.lines() {
        let item: serde_json::Value = serde_json::from_str(line).unwrap();
        assert!(
            item["message"]
                .as_str()
                .unwrap()
                .ends_with("[partial analysis]")
        );
        assert_eq!(item["fixes"], serde_json::json!([]));
    }
}

/// [`SeverityOverrides::resolve`](vlie_diagnostics::SeverityOverrides::resolve) wiring: a category
/// disable filters the diagnostic out of the collected results entirely, and
/// a per-code severity override changes the resolved [`Severity`] a
/// [`FileDiagnostic`] carries — not just in isolation (already covered by
/// `vlie-salsa`'s own tests), but through `collect_with`, the function
/// `run_check`/`run_check_watch` actually call.
///
/// Uses `KNullableTypeMultiple` (`K12012`) as the stub diagnostic, not an
/// `E`-coded one — only a *configurable* code can be disabled/overridden at
/// all (see [`DiagnosticKind::configurable`]); a hard compiler error would
/// ignore every mechanism this test exercises.
#[test]
fn collect_with_applies_config_disable_and_severity_override() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let file_ids = report.files_indexed;

    // A stub stage query, so the test is independent of what actually
    // triggers KNullableTypeMultiple in real inference.
    let stub_query =
        |_db: &VlieDatabase, _sf: vlie_salsa::SourceFile| vlie_diagnostics::DiagnosticReport {
            diagnostics: Arc::from([Diagnostic::new(
                DiagnosticKind::KNullableTypeMultiple,
                rowan::TextRange::new(0.into(), 1.into()),
            )]),
            ..Default::default()
        };

    let default_config = DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );
    let with_default = collect_with(&db, &vfs, tmp.path(), &file_ids, default_config, stub_query);
    assert_eq!(with_default.len(), 1);
    assert_eq!(with_default[0].severity, Severity::Warning);

    let mut disabled_categories = BTreeSet::new();
    disabled_categories.insert(Category::Nullability);
    let disabling_config = DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        disabled_categories,
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );
    let with_disabled = collect_with(
        &db,
        &vfs,
        tmp.path(),
        &file_ids,
        disabling_config,
        stub_query,
    );
    assert!(
        with_disabled.is_empty(),
        "category-disabled diagnostic must not reach FileDiagnostic"
    );

    let mut severity_overrides = BTreeMap::new();
    severity_overrides.insert("K12012".to_string(), Severity::Hint);
    let overriding_config = DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        BTreeSet::new(),
        severity_overrides,
        BTreeMap::new(),
        true,
        None,
        None,
    );
    let with_override = collect_with(
        &db,
        &vfs,
        tmp.path(),
        &file_ids,
        overriding_config,
        stub_query,
    );
    assert_eq!(with_override.len(), 1);
    assert_eq!(
        with_override[0].severity,
        Severity::Hint,
        "per-code override must change the resolved severity without changing the code"
    );
    assert_eq!(with_override[0].diagnostic.code(), "K12012");
}

/// REQ-3418, REQ-3425: a diagnostic whose level depends on a Kotlin
/// language feature is reported, and fails the run, at the level the
/// file's features give it. `K01066` is a warning the configuration can
/// turn off in a file without `ForbidParenthesizedLhsInAssignments`, and
/// an error it can't turn off in one with it.
#[test]
fn a_feature_gated_level_follows_the_files_features() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("Main.kt"),
        "fun f() {\n    var x = 1\n    (x) = 2\n}\n",
    )
    .unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let file_ids = report.files_indexed;
    let query = |db: &VlieDatabase, sf: vlie_salsa::SourceFile| {
        vlie_analysis::compute_file_diagnostics(db, sf, vlie_salsa::AvailabilityLevel::FullSemantic)
    };
    let config = |db: &VlieDatabase, disabled: &[&str]| {
        DiagnosticsConfig::new(
            db,
            disabled.iter().map(|code| code.to_string()).collect(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
    };
    let wrapped = |found: &[FileDiagnostic]| -> Vec<Severity> {
        found
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::KWrappedLhsInAssignment)
            .map(|d| d.severity)
            .collect()
    };

    let plain = config(&db, &[]);
    let found = collect_with(&db, &vfs, tmp.path(), &file_ids, plain, query);
    assert_eq!(wrapped(&found), [Severity::Warning]);
    let off = config(&db, &["K01066"]);
    let found = collect_with(&db, &vfs, tmp.path(), &file_ids, off, query);
    assert!(wrapped(&found).is_empty(), "a warning can be turned off");

    let versions = vlie_core::TargetVersions {
        kotlin_features: vlie_core::KotlinFeatures::default()
            .with("ForbidParenthesizedLhsInAssignments", true),
        ..vlie_core::TargetVersions::default()
    };
    let versions = vlie_salsa::LanguageVersions::new(&db, BTreeMap::new(), versions);
    db.set_language_versions(versions);
    let plain = config(&db, &[]);
    let found = collect_with(&db, &vfs, tmp.path(), &file_ids, plain, query);
    assert_eq!(wrapped(&found), [Severity::Error]);
    let off = config(&db, &["K01066"]);
    let found = collect_with(&db, &vfs, tmp.path(), &file_ids, off, query);
    assert_eq!(
        wrapped(&found),
        [Severity::Error],
        "a compiler error can't be turned off"
    );
}

/// REQ-3217, issue #530: every output format must print a path relative
/// to the project root, so the same project checked from two different
/// checkouts gives the same output. `collect_with` is where every
/// `FileDiagnostic::path` is filled, from the VFS's canonicalized
/// absolute path.
#[test]
fn collect_with_reports_paths_relative_to_the_project_root() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
    // `tmp.path()` is not itself canonical (`/var` is a symlink to
    // `/private/var` on macOS), while the VFS stores each indexed file's
    // canonicalized path — the same mismatch `run_check_scoped` and
    // `run_check_watch` canonicalize `project_dir` to avoid.
    let root = tmp.path().canonicalize().unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let file_ids = report.files_indexed;

    let stub_query =
        |_db: &VlieDatabase, _sf: vlie_salsa::SourceFile| vlie_diagnostics::DiagnosticReport {
            diagnostics: Arc::from([Diagnostic::new(
                DiagnosticKind::KNullableTypeMultiple,
                rowan::TextRange::new(0.into(), 1.into()),
            )]),
            ..Default::default()
        };
    let config = DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );

    let diagnostics = collect_with(&db, &vfs, &root, &file_ids, config, stub_query);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].path,
        std::path::PathBuf::from("Foo.java"),
        "path must be relative to the project root, not {}",
        diagnostics[0].path.display()
    );
}

/// REQ-3217: `<stdin>` is preserved verbatim by `relativize`.
#[test]
fn relativize_preserves_stdin_verbatim() {
    assert_eq!(
        relativize(Path::new("<stdin>"), Path::new("/tmp/project")),
        PathBuf::from("<stdin>")
    );
    assert_eq!(
        relativize(Path::new("<stdin>"), Path::new("<stdin>")),
        PathBuf::from("<stdin>")
    );
}

/// `emit_watch_output` writes rendered diagnostics to `--output` and
/// replaces the file contents cleanly on subsequent watch batches.

#[test]
fn relativize_keeps_outside_paths_and_nested_stdin() {
    let root = Path::new("/workspace/project");
    assert_eq!(
        relativize(Path::new("/other/place/Foo.java"), root),
        PathBuf::from("/other/place/Foo.java")
    );
    assert_eq!(
        relativize(&root.join("sub").join(STDIN_NAME), root),
        PathBuf::from(STDIN_NAME)
    );
}

#[test]
fn stale_model_diagnostic_respects_anchors_and_min_severity() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pom = dir.path().join("pom.xml");
    std::fs::write(&pom, "<project/>").expect("write pom");
    let pom = vlie_sync_dispatch::StaleInput {
        path: pom,
        change: vlie_sync_dispatch::InputChange::Changed,
    };

    assert!(stale_model_diagnostic(dir.path(), &[], None).is_none());
    assert!(
        stale_model_diagnostic(
            dir.path(),
            std::slice::from_ref(&pom),
            Some(Severity::Error)
        )
        .is_none()
    );
    assert!(
        stale_model_diagnostic(
            dir.path(),
            std::slice::from_ref(&pom),
            Some(Severity::Warning)
        )
        .is_none()
    );

    let diag = stale_model_diagnostic(dir.path(), &[pom], Some(Severity::Information))
        .expect("stale model diagnostic");
    assert_eq!(diag.path, PathBuf::from("pom.xml"));
    assert_eq!(diag.diagnostic.kind, DiagnosticKind::ProjectModelStale);
    assert_eq!(diag.severity, Severity::Information);
    assert!(diag.module.is_none());
}

#[test]
fn name_stdin_edits_rekeys_document_uri_to_stdin() {
    let uri = "file:///workspace/project/%3Cstdin%3E";
    let mut fixes = vec![serde_json::json!({
        "id": "test-fix",
        "title": "Fix",
        "edit": {
            "changes": {
                uri: [{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } }, "newText": "x" }],
                "file:///workspace/project/Other.java": []
            }
        }
    })];
    name_stdin_edits(&mut fixes, uri);
    let changes = fixes[0]["edit"]["changes"].as_object().expect("changes");
    assert!(changes.contains_key(STDIN_NAME));
    assert!(!changes.contains_key(uri));
    assert!(changes.contains_key("file:///workspace/project/Other.java"));
}

#[test]
fn resolve_related_drops_missing_files() {
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let root = PathBuf::from("/workspace");
    let present_path = root.join("A.java");
    let present = vfs.intern_file(&present_path, vlie_vfs::FileLanguage::Java);
    let text = "class A {}";
    let file = vlie_salsa::SourceFile::new(
        &db,
        present,
        vlie_salsa::SourceText::from(text),
        vlie_core::ContentHash::of(text),
        Language::Java,
        present_path.to_string_lossy().as_ref().into(),
    );
    db.insert_file(present, file);
    let missing = vfs.intern_file(root.join("Missing.java"), vlie_vfs::FileLanguage::Java);

    let diagnostic = Diagnostic::new(
        DiagnosticKind::JUndefinedLabel,
        rowan::TextRange::new(0.into(), 1.into()),
    )
    .with_related(
        present,
        rowan::TextRange::new(0.into(), 5.into()),
        "present",
    )
    .with_related(
        missing,
        rowan::TextRange::new(0.into(), 5.into()),
        "missing",
    );

    let resolved = resolve_related(&db, &vfs, &root, &diagnostic);
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].path, PathBuf::from("A.java"));
    assert_eq!(resolved[0].message, "present");
}
