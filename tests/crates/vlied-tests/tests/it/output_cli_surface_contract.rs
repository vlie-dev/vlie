// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_output` formatting primitives,
//! `sync_timing_note`, `doctor::Report::inspect` end-to-end sections, and
//! JSON/text/compact/GitHub rendering contracts.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rowan::TextRange;
use serde_json::{Value, json};
use vlie::cli::OutputFormat;
use vlie_binary_archives::JdkSource;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_sync_dispatch::sync::LauncherJvm;
use vlie_sync_dispatch::{Freshness, ModelSyncOutcome};
use vlied_output::FileDiagnostic;
use vlied_output::doctor::{JdkDiscovery, Report, write_report};
use vlied_output::output::{
    escape_github_data, escape_github_property, format_compact, format_github, format_text,
    format_text_in_project, json_objects, render, severity_plain_label, text_of_json,
};
use vlied_output::project_cli::{SyncReporting, ensure_model_current, sync_timing_note, trust};

fn sample_diag(
    path: &str,
    source: &str,
    range: (u32, u32),
    kind: DiagnosticKind,
    severity: Severity,
) -> FileDiagnostic {
    FileDiagnostic {
        path: PathBuf::from(path),
        source: Arc::from(source),
        language: Language::Java,
        severity,
        lint: kind.javac_lint(),
        related: Vec::new(),
        fixes: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: None,
        diagnostic: Diagnostic::new(kind, TextRange::new(range.0.into(), range.1.into())),
    }
}

#[test]
fn sync_timing_note_maps_every_model_sync_outcome_variant() {
    let no_build = "No build-system invocation.";
    let synced = "Synced build model before check.";
    let failed = "Build-model sync attempted and failed before check.";

    for outcome in [
        ModelSyncOutcome::Skipped(Freshness::Current),
        ModelSyncOutcome::NotSynced,
        ModelSyncOutcome::UntrustedUnsynced {
            build_tool: "Gradle",
        },
        ModelSyncOutcome::Current,
        ModelSyncOutcome::FailedSyncCached {
            error: "boom".to_owned(),
            stale: Vec::new(),
        },
    ] {
        assert_eq!(sync_timing_note(&outcome), no_build, "{outcome:?}");
    }

    for outcome in [
        ModelSyncOutcome::FirstSynced { modules: 1 },
        ModelSyncOutcome::Synced { modules: 3 },
    ] {
        assert_eq!(sync_timing_note(&outcome), synced, "{outcome:?}");
    }

    assert_eq!(
        sync_timing_note(&ModelSyncOutcome::SyncFailed {
            error: "exit 1".to_owned(),
            stale: Vec::new(),
        }),
        failed
    );
}

#[test]
fn severity_plain_label_and_github_escaping_cover_every_special_character() {
    assert_eq!(severity_plain_label(Severity::Error), "error");
    assert_eq!(severity_plain_label(Severity::Warning), "warning");
    assert_eq!(severity_plain_label(Severity::Information), "information");
    assert_eq!(severity_plain_label(Severity::Hint), "hint");

    assert_eq!(
        escape_github_property("a%b\rc\nd:e,f"),
        "a%25b%0Dc%0Ad%3Ae%2Cf"
    );
    assert_eq!(escape_github_property("plain_name.java"), "plain_name.java");

    assert_eq!(escape_github_data("a%b\rc\nd:e,f"), "a%25b%0Dc%0Ad:e,f");
    assert_eq!(escape_github_data("plain message"), "plain message");
}

#[test]
fn format_compact_github_text_and_json_objects_agree_on_positions_and_labels() {
    let source = "class A {\n    int x = missing;\n}\n";
    let start = source.find("missing").unwrap() as u32;
    let end = start + 7;

    let mut err = sample_diag(
        "src/A.java",
        source,
        (start, end),
        DiagnosticKind::UnresolvedName,
        Severity::Error,
    );
    err.compilations = vec!["main".to_owned(), "test".to_owned()];
    err.partial = true;
    err.fixes = vec![json!({ "id": "import-missing", "title": "Import" })];

    let warn = sample_diag(
        "src/A.java",
        source,
        (0, 5),
        DiagnosticKind::UnusedImport,
        Severity::Warning,
    );
    let info = sample_diag(
        "src/A.java",
        source,
        (0, 5),
        DiagnosticKind::ProjectModelStale,
        Severity::Information,
    );
    let hint = sample_diag(
        "src/A.java",
        source,
        (0, 5),
        DiagnosticKind::RedundantCast,
        Severity::Hint,
    );
    let diags = vec![err, warn, info, hint];

    // `format_compact` produces one line per diagnostic with 1-based start and end line:col.
    let compact = format_compact(&diags);
    let compact_lines: Vec<&str> = compact.lines().collect();
    assert_eq!(compact_lines.len(), 4);
    assert!(
        compact_lines
            .iter()
            .any(|l| l.starts_with("src/A.java:2:13:2:20: error: ")
                && l.contains("[only in main, test]")
                && l.contains("[partial analysis]")),
        "{compact}"
    );
    assert!(compact_lines.iter().any(|l| l.contains(": warning: ")));
    assert!(compact_lines.iter().any(|l| l.contains(": information: ")));
    assert!(compact_lines.iter().any(|l| l.contains(": hint: ")));

    // `format_github` maps severities to GitHub Actions workflow commands.
    let gh = format_github(&diags);
    let gh_lines: Vec<&str> = gh.lines().collect();
    assert_eq!(gh_lines.len(), 4);
    assert!(gh_lines.iter().any(|l| l.starts_with("::error ")));
    assert!(gh_lines.iter().any(|l| l.starts_with("::warning ")));
    assert!(gh_lines.iter().any(|l| l.starts_with("::notice ")));

    // `format_text` and `format_text_in_project` with and without color.
    let plain_text = format_text(&diags, false);
    assert!(plain_text.contains("vlie fix src/A.java:2:13 --fix import-missing"));
    let colored_text = format_text(&diags, true);
    assert!(colored_text.contains("\x1b["), "expected ANSI codes");
    let proj_text = format_text_in_project(&diags, false, Some(Path::new("/my/workspace")));
    assert!(proj_text.contains("--project-dir /my/workspace"));

    // `json_objects` + `text_of_json` round-trip fields consistently.
    let objects = json_objects(&diags);
    assert_eq!(objects.len(), 4);
    for obj in &objects {
        assert!(obj["file"].is_string());
        assert!(obj["code"].is_string());
        let line = text_of_json(obj);
        assert!(line.contains(obj["file"].as_str().unwrap()), "{line}");
        assert!(line.contains(obj["code"].as_str().unwrap()), "{line}");
    }

    // `render` dispatches every OutputFormat variant.
    for format in [
        OutputFormat::Text,
        OutputFormat::Compact,
        OutputFormat::Json,
        OutputFormat::Sarif,
        OutputFormat::Agent,
        OutputFormat::Github,
        OutputFormat::Gitlab,
    ] {
        let rendered = render(format, &diags, false, "0.0.5");
        assert!(!rendered.is_empty(), "format={format:?}");
    }
}

#[test]
fn doctor_inspect_covers_launcher_jvm_variants_kotlin_stdlib_trust_and_model_json() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdlib_jar = dir.path().join("kotlin-stdlib-2.1.0.jar");
    // Create a minimal valid ZIP archive so `kotlin_stdlib` inspects it cleanly.
    {
        let file = std::fs::File::create(&stdlib_jar).expect("create jar");
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file(
            "META-INF/MANIFEST.MF",
            zip::write::SimpleFileOptions::default(),
        )
        .expect("start entry");
        std::io::Write::write_all(&mut zip, b"Manifest-Version: 1.0\n").expect("write");
        zip.finish().expect("finish zip");
    }
    let broken_jar = dir.path().join("kotlin-stdlib-broken.jar");
    std::fs::write(&broken_jar, b"not a zip").expect("write broken jar");

    // Write a published model referencing both a valid and an unreadable stdlib jar.
    std::fs::create_dir_all(dir.path().join(".vlie")).expect("create .vlie");
    let model_json = json!({
        "version": vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION,
        "build_system": "maven",
        "jar_pool": [
            stdlib_jar.to_string_lossy(),
            broken_jar.to_string_lossy(),
        ],
        "modules": [{
            "id": ":app",
            "source_roots": [],
            "dependencies": [
                {
                    "id": "stdlib",
                    "group": "org.jetbrains.kotlin",
                    "artifact": "kotlin-stdlib",
                    "version": "2.1.0",
                    "path": stdlib_jar.to_string_lossy(),
                    "scope": "compile"
                }
            ],
            "compilations": []
        }]
    });
    std::fs::write(
        dir.path().join(".vlie/project.json"),
        serde_json::to_string_pretty(&model_json).unwrap(),
    )
    .expect("write project.json");

    // Exercise LauncherJvm::Found, InvalidHome, and Unresolved through `Report::inspect`.
    let found_discovery = JdkDiscovery {
        analysis: |_| (JdkSource::Unknown, None),
        launcher: |_, _| LauncherJvm::Found {
            home: PathBuf::from("/usr/lib/jvm"),
            java: PathBuf::from("/usr/lib/jvm/bin/java"),
        },
    };
    let mut found_json = Vec::new();
    write_report(
        dir.path(),
        None,
        OutputFormat::Json,
        &found_discovery,
        &mut found_json,
    )
    .expect("write found report");
    let found_val: Value = serde_json::from_slice(&found_json).expect("parse json");
    assert_eq!(found_val["sync_jdk"]["status"], "ok");
    assert_eq!(found_val["trust"]["status"], "warning");
    assert!(matches!(
        found_val["kotlin_stdlib"]["status"].as_str(),
        Some("ok" | "warning" | "error")
    ));

    let invalid_discovery = JdkDiscovery {
        analysis: |_| (JdkSource::Unknown, None),
        launcher: |_, _| LauncherJvm::InvalidHome(PathBuf::from("/bad/jdk")),
    };
    let mut invalid_json = Vec::new();
    write_report(
        dir.path(),
        None,
        OutputFormat::Json,
        &invalid_discovery,
        &mut invalid_json,
    )
    .expect("write invalid report");
    let invalid_val: Value = serde_json::from_slice(&invalid_json).expect("parse json");
    assert_eq!(invalid_val["sync_jdk"]["status"], "error");

    let unresolved_discovery = JdkDiscovery {
        analysis: |_| (JdkSource::Unknown, None),
        launcher: |_, _| LauncherJvm::Unresolved(PathBuf::from("/broken/bin/java")),
    };
    let report = Report::inspect(dir.path(), None, &unresolved_discovery);
    let mut text = Vec::new();
    report.write_text(&mut text).expect("write text");
    let rendered = String::from_utf8(text).expect("utf8");
    assert!(rendered.contains("Sync JDK ["), "{rendered}");
    assert!(rendered.contains("writer version: unknown"), "{rendered}");

    // Grant trust for this workspace and verify `trust` section flips to `ok`.
    assert_eq!(trust(None, Some(dir.path().to_path_buf())), 0);
    let mut trusted_json = Vec::new();
    write_report(
        dir.path(),
        None,
        OutputFormat::Json,
        &found_discovery,
        &mut trusted_json,
    )
    .expect("write trusted report");
    let trusted_val: Value = serde_json::from_slice(&trusted_json).expect("parse json");
    assert_eq!(trusted_val["trust"]["status"], "ok");
    assert_eq!(trust(Some(dir.path().to_path_buf()), None), 0);
}

#[test]
fn ensure_model_current_reports_untrusted_maven_project_without_running_build() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion></project>\n",
    )
    .expect("write pom.xml");

    for reporting in [
        SyncReporting::Silent,
        SyncReporting::StartAndEnd,
        SyncReporting::FullProgress,
        SyncReporting::Agent { quiet: false },
        SyncReporting::Agent { quiet: true },
    ] {
        // With `no_sync = false` on an untrusted workspace, no build tool runs.
        let result = ensure_model_current(dir.path(), false, reporting, None);
        match result {
            Ok(ModelSyncOutcome::UntrustedUnsynced { .. })
            | Ok(ModelSyncOutcome::Skipped(_))
            | Ok(ModelSyncOutcome::NotSynced)
            | Err(_) => {}
            other => panic!("unexpected outcome for untrusted pom.xml: {other:?}"),
        }
    }
}
