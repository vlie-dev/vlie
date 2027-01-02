// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused public-API tests for source-corpus whole-cache scanning, `javac`
//! manifest validation, allowlist validation, failure artifacts, HIR checking,
//! report rendering, and in-process report comparison.

use std::fs;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::Language;
use vlie_source_conformance_corpus::corpus::check::failures::{record as record_failure, save_all};
use vlie_source_conformance_corpus::corpus::check::hir::{
    catch_salsa_panic, check_hir, project_database,
};
use vlie_source_conformance_corpus::corpus::check::javac::{
    JavacManifest, JavacOutcome, JavacVerdicts, POSITION_TOLERANCE, Rejection, VlieVerdict,
};
use vlie_source_conformance_corpus::corpus::check::report::{
    Allowlist, CorpusReport, ProjectReport, ReportTotals, UnitReport, render_report,
    write_json_report,
};
use vlie_source_conformance_corpus::corpus::check::stored::StoredReport;
use vlie_source_conformance_corpus::corpus::check::unit::check_unit;
use vlie_source_conformance_corpus::corpus::check::{
    REPORT_SCHEMA_VERSION, check_in, check_paths, check_project, unpinned_warning,
};
use vlie_source_conformance_corpus::corpus::check_common::{CorpusProject, SourceUnit};
use vlie_source_conformance_corpus::corpus::{
    CorpusAction, CorpusArgs, UpstreamSource, run, upstream_sources,
};

#[test]
fn check_in_rejects_unknown_cache_subdirectory_with_source_file() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let unknown = cache.join("rust");
    fs::create_dir_all(&unknown).unwrap();
    fs::write(unknown.join("A.java"), "class A {}\n").unwrap();
    let json_out = dir.path().join("out.json");
    let fails_dir = dir.path().join("fails");

    let err = check_in(
        &cache,
        Some(&unknown),
        &json_out,
        &fails_dir,
        &Allowlist::default(),
        &JavacVerdicts::default(),
    )
    .unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("expected a java/ or kotlin/ corpus directory"),
        "expected unknown-directory error, got: {msg}"
    );
}

#[test]
fn check_in_rejects_empty_language_dir_and_missing_scan_path() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let empty_java = cache.join("java");
    fs::create_dir_all(&empty_java).unwrap();
    let json_out = dir.path().join("out.json");
    let fails_dir = dir.path().join("fails");

    let err = check_in(
        &cache,
        Some(&empty_java),
        &json_out,
        &fails_dir,
        &Allowlist::default(),
        &JavacVerdicts::default(),
    )
    .unwrap_err();
    assert!(
        format!("{err:#}").contains("no source files found"),
        "{err:#}"
    );

    assert!(unpinned_warning(&cache, &empty_java).unwrap().is_some());
    assert!(unpinned_warning(&cache, dir.path()).unwrap().is_none());
    assert!(check_paths(&cache, Some(&dir.path().join("nope"))).is_err());
}

#[test]
fn check_in_whole_cache_scan_succeeds_with_minimal_pinned_sources() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");

    let mut total_expected = 0usize;
    let mut java_expected = 0usize;
    for lang in ["java", "kotlin"] {
        let lang_dir = cache.join(lang);
        fs::create_dir_all(&lang_dir).unwrap();
        for source in upstream_sources(lang).unwrap() {
            let root = lang_dir.join(source.name);
            for path in source.paths {
                fs::create_dir_all(root.join(path)).unwrap();
            }
            let sample_dir = root.join(source.paths[0]);
            if source.extension == "java" {
                fs::write(sample_dir.join("Sample.java"), "class Sample {}\n").unwrap();
                java_expected += 1;
            } else {
                fs::write(sample_dir.join("Sample.kt"), "fun sample(): Int = 1\n").unwrap();
            }
            total_expected += 1;
            let record_path = lang_dir.join(format!(
                ".vlie-corpus-ref-{}",
                source.repo.replace('/', "-")
            ));
            fs::write(
                record_path,
                format!("{}\n{}\n", source.commit, source.paths.join("\n")),
            )
            .unwrap();
        }
    }

    let java_sources = upstream_sources("java").unwrap();
    let verdicts = JavacManifest::new(25, java_expected, &java_sources, vec![]).into_verdicts();
    let json_out = dir.path().join("whole-report.json");
    let fails_dir = dir.path().join("failures");

    check_in(
        &cache,
        None,
        &json_out,
        &fails_dir,
        &Allowlist::default(),
        &verdicts,
    )
    .unwrap();

    let stored = StoredReport::parse(&fs::read_to_string(&json_out).unwrap()).unwrap();
    assert_eq!(stored.projects.len(), total_expected);
    assert_eq!(stored.totals.panics, 0);
    assert_eq!(stored.totals.failed_units, 0);
    assert_eq!(stored.totals.read_errors, 0);
    assert_eq!(stored.totals.hir_unexpected_missing, 0);
    assert_eq!(stored.totals.hir_arena_violations, 0);
    assert!(stored.projects.iter().any(|p| p.path.starts_with("java/")));
    assert!(
        stored
            .projects
            .iter()
            .any(|p| p.path.starts_with("kotlin/"))
    );
}

#[test]
fn javac_manifest_validates_schema_fields_and_position_tolerance_boundary() {
    let dir = tempfile::tempdir().unwrap();
    assert!(JavacManifest::load(&dir.path().join("missing.json")).is_err());
    let bad_json = dir.path().join("bad.json");
    fs::write(&bad_json, "{bad").unwrap();
    assert!(JavacManifest::load(&bad_json).is_err());

    let src_pin = [UpstreamSource {
        repo: "org/repo",
        name: "",
        git_ref: "v1",
        commit: "0123456789abcdef0123456789abcdef01234567",
        paths: &["src"],
        extension: "java",
    }];
    for invalid in [
        r#"{"schema_version":99,"java_release":25,"files":1,"sources":[{"repo":"org/repo","git_ref":"v1"}],"rejected":[]}"#,
        r#"{"schema_version":1,"java_release":25,"files":1,"sources":[{"repo":"org/repo","git_ref":"v1"}],"rejected":[],"extra":1}"#,
        r#"{"schema_version":1,"java_release":25,"files":1,"sources":[{"repo":"org/repo","git_ref":"v1"}],"rejected":[{"path":"kotlin/A.kt","position":0,"key":"k"}]}"#,
        r#"{"schema_version":1,"java_release":25,"files":1,"sources":[{"repo":"org/repo","git_ref":"v1"}],"rejected":[{"path":"java/A.java","position":0,"key":""}]}"#,
    ] {
        assert!(
            JavacManifest::parse(invalid, &src_pin).is_err(),
            "{invalid}"
        );
    }

    let manifest = JavacManifest::new(
        25,
        2,
        &src_pin,
        vec![
            Rejection {
                path: "java/B.java".into(),
                position: Some(100),
                key: "compiler.err.x".into(),
            },
            Rejection {
                path: "java/A.java".into(),
                position: Some(10),
                key: "compiler.err.y".into(),
            },
        ],
    );
    assert_eq!(manifest.rejected[0].path, "java/A.java");
    let verdicts = manifest.into_verdicts();
    assert!(verdicts.coverage_warning(2).is_none());
    assert!(verdicts.coverage_warning(1).is_some());

    let cmp_agree = verdicts
        .compare(
            "java/B.java",
            VlieVerdict {
                first_error: Some(100 + POSITION_TOLERANCE),
                allowlisted: false,
            },
        )
        .unwrap();
    assert_eq!(cmp_agree.outcome, JavacOutcome::Agree);

    let cmp_far = verdicts
        .compare(
            "java/B.java",
            VlieVerdict {
                first_error: Some(100 + POSITION_TOLERANCE + 1),
                allowlisted: false,
            },
        )
        .unwrap();
    assert_eq!(cmp_far.outcome, JavacOutcome::PositionMismatch);

    assert!(
        verdicts
            .compare(
                "kotlin/C.kt",
                VlieVerdict {
                    first_error: None,
                    allowlisted: false,
                }
            )
            .is_none()
    );
}

#[test]
fn allowlist_rejects_invalid_paths_and_invalid_suppressions_independently() {
    // Each bad-path case uses a valid suppression ("diagnostics") so the path
    // validator alone rejects it.
    for bad_path in [
        r#"{"schema_version":1,"entries":[{"match":"bad/path.java","suppress":["diagnostics"],"reason":"r"}]}"#,
        r#"{"schema_version":1,"entries":[{"match":"java/a.java/","suppress":["diagnostics"],"reason":"r"}]}"#,
        r#"{"schema_version":1,"entries":[{"match":"java/../a.java","suppress":["diagnostics"],"reason":"r"}]}"#,
        r#"{"schema_version":1,"entries":[{"match":"java/./a.java","suppress":["diagnostics"],"reason":"r"}]}"#,
        r#"{"schema_version":1,"entries":[{"match":"java/a//b.java","suppress":["diagnostics"],"reason":"r"}]}"#,
        r#"{"schema_version":1,"entries":[{"match":"java/a\\b.java","suppress":["diagnostics"],"reason":"r"}]}"#,
    ] {
        let err = Allowlist::parse(bad_path).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("invalid corpus path"),
            "input {bad_path}: {msg}"
        );
    }

    // Each bad-suppression case uses a valid path ("java/a.java") so the
    // suppression validator alone rejects it.
    for bad_sup in [
        r#"{"schema_version":1,"entries":[{"match":"java/a.java","suppress":["parse-errors"],"reason":"r"}]}"#,
        r#"{"schema_version":1,"entries":[{"match":"java/a.java","suppress":["diagnostics:X00001"],"reason":"r"}]}"#,
        r#"{"schema_version":1,"entries":[{"match":"java/a.java","suppress":["diagnostics:J123"],"reason":"r"}]}"#,
    ] {
        let err = Allowlist::parse(bad_sup).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("invalid suppression"),
            "input {bad_sup}: {msg}"
        );
    }

    let valid_al = Allowlist::parse(
        r#"{"schema_version":1,"entries":[
            {"match":"java/a.java","suppress":["diagnostics:J12345"],"reason":"r"},
            {"match":{"prefix":"kotlin/sub/"},"suppress":["diagnostics:K00001"],"reason":"r"}
        ]}"#,
    )
    .unwrap();
    let empty_seen = FxHashSet::default();
    assert_eq!(valid_al.stale_entries(&empty_seen, "").len(), 2);
    assert_eq!(valid_al.stale_entries(&empty_seen, "java/a.java").len(), 1);
    assert_eq!(valid_al.stale_entries(&empty_seen, "kotlin/sub/").len(), 1);
}

#[test]
fn failures_record_and_save_all_handle_unwritable_dir_multibyte_stems_and_missing_units() {
    let dir = tempfile::tempdir().unwrap();
    let regular_file = dir.path().join("not-a-dir");
    fs::write(&regular_file, "").unwrap();
    let unit = SourceUnit {
        name: "é".repeat(100),
        language: Language::Java,
        source: "class A {}\n".into(),
    };
    let project = CorpusProject {
        path: "java/A.java".into(),
        language: Language::Java,
        units: vec![unit],
        skipped_reason: None,
    };
    assert!(
        record_failure(
            &regular_file,
            &project,
            &project.units[0],
            None,
            &["err".into()]
        )
        .is_err()
    );

    let fail_dir = dir.path().join("fail_artifacts");
    record_failure(
        &fail_dir,
        &project,
        &project.units[0],
        Some("reconstructed"),
        &["err".into()],
    )
    .unwrap();

    let missing_unit_report = UnitReport {
        name: "other-missing-unit".into(),
        language: "java",
        diagnostics: vec![],
        diagnostics_suppressed: 0,
        first_parse_error: None,
        parse_errors_allowlisted: false,
        error_nodes: 0,
        roundtrip_failure: Some("diff".into()),
        structural_failures: vec![],
        skipped_reason: None,
    };
    save_all(
        &fail_dir,
        &project,
        &[missing_unit_report],
        &FxHashMap::default(),
    );
}

#[test]
fn report_rendering_truncates_long_lists_and_stored_report_validates_schema() {
    let dir = tempfile::tempdir().unwrap();
    let totals = ReportTotals {
        projects: 55,
        read_errors: 55,
        ..ReportTotals::default()
    };
    let projects: Vec<ProjectReport> = (0..55)
        .map(|i| ProjectReport {
            path: format!("java/F{i}.java"),
            language: "java",
            units: vec![],
            unit_panics: vec![],
            hir_panics: vec![],
            hir_functions: 0,
            hir_unexpected_missing: 0,
            hir_arena_violations: 0,
            javac: None,
            skipped_reason: Some("read error: io".into()),
        })
        .collect();
    let corpus_report = CorpusReport {
        schema_version: REPORT_SCHEMA_VERSION,
        totals,
        projects,
    };
    let rendered = render_report(&corpus_report).unwrap();
    assert!(rendered.contains("... and 30 more"), "{rendered}");

    let json_path = dir.path().join("nested/report.json");
    write_json_report(&json_path, &corpus_report).unwrap();
    assert!(json_path.is_file());
    assert!(write_json_report(dir.path(), &corpus_report).is_err());

    assert!(StoredReport::parse("not-json").is_err());
    assert!(
        StoredReport::parse(
            r#"{"schema_version":3,"totals":{"read_errors":0,"panics":0,"failed_units":0,"hir_unexpected_missing":0,"hir_arena_violations":0},"projects":[]}"#
        )
        .is_err()
    );
    let stored = StoredReport::parse(&fs::read_to_string(&json_path).unwrap()).unwrap();
    assert_eq!(stored.projects.len(), 55);
}

#[test]
fn hir_check_captures_salsa_panics_and_lowers_mixed_java_kotlin_units() {
    let err_str = catch_salsa_panic(|| -> usize { panic!("static msg") }).unwrap_err();
    assert_eq!(err_str, "static msg");
    let err_string = catch_salsa_panic(|| -> usize { panic!("{}", "owned msg") }).unwrap_err();
    assert_eq!(err_string, "owned msg");
    let err_other = catch_salsa_panic(|| -> usize { std::panic::panic_any(42u32) }).unwrap_err();
    assert_eq!(err_other, "unknown panic");

    let kt_unit = SourceUnit {
        name: "Top.kt".into(),
        language: Language::Kotlin,
        source: "fun top(): Int = 1\nclass Outer { class Inner { val x = object : Any() {} } }\n"
            .into(),
    };
    let java_unit = SourceUnit {
        name: "Outer.java".into(),
        language: Language::Java,
        source: "class Outer { class Inner { Object o = new Object() {}; } }\n".into(),
    };
    let project = CorpusProject {
        path: "kotlin/Top.kt".into(),
        language: Language::Kotlin,
        units: vec![kt_unit, java_unit],
        skipped_reason: None,
    };
    let (_db, files) = project_database(&project.units);
    assert_eq!(files.len(), 2);
    let hir = check_hir(&project);
    assert!(hir.panics.is_empty());
    assert_eq!(hir.arena_violations, 0);
}

#[test]
fn check_unit_and_check_project_record_kotlin_parse_errors_and_skipped_projects() {
    let broken_kt = SourceUnit {
        name: "Broken.kt".into(),
        language: Language::Kotlin,
        source: "fun f( { val x = \"unterminated\n".into(),
    };
    let broken_proj = CorpusProject {
        path: "kotlin/Broken.kt".into(),
        language: Language::Kotlin,
        units: vec![broken_kt],
        skipped_reason: None,
    };
    let checked = check_unit(
        &broken_proj,
        &broken_proj.units[0],
        &Allowlist::default(),
        &FxHashMap::default(),
    );
    assert!(checked.report.first_parse_error.is_some());
    assert!(!checked.report.parse_errors_allowlisted);

    let skipped = CorpusProject {
        path: "java/Skip.java".into(),
        language: Language::Java,
        units: vec![],
        skipped_reason: Some("unsupported-extension".into()),
    };
    let srep = check_project(
        skipped,
        &Allowlist::default(),
        &JavacVerdicts::default(),
        None,
    );
    assert_eq!(
        srep.skipped_reason.as_deref(),
        Some("unsupported-extension")
    );
}

#[test]
fn corpus_compare_fails_on_missing_projects_panics_arena_violations_and_read_errors() {
    let dir = tempfile::tempdir().unwrap();
    let baseline = dir.path().join("base.json");
    let candidate = dir.path().join("cand.json");
    let missing_projects: Vec<serde_json::Value> = (0..30)
        .map(|i| {
            serde_json::json!({
                "path": format!("java/M{i}.java"),
                "units": [],
                "unit_panics": [],
                "hir_panics": [],
                "hir_unexpected_missing": 0,
                "hir_arena_violations": 0,
                "javac": null,
                "skipped_reason": null,
            })
        })
        .collect();
    let base_json = serde_json::json!({
        "schema_version": REPORT_SCHEMA_VERSION,
        "totals": {
            "read_errors": 0,
            "panics": 0,
            "failed_units": 0,
            "hir_unexpected_missing": 0,
            "hir_arena_violations": 0
        },
        "projects": missing_projects
    });
    let cand_json = serde_json::json!({
        "schema_version": REPORT_SCHEMA_VERSION,
        "totals": {
            "read_errors": 1,
            "panics": 1,
            "failed_units": 0,
            "hir_unexpected_missing": 0,
            "hir_arena_violations": 2
        },
        "projects": [{
            "path": "java/New.java",
            "units": [],
            "unit_panics": [{"unit": "New.java"}],
            "hir_panics": [],
            "hir_unexpected_missing": 0,
            "hir_arena_violations": 2,
            "javac": null,
            "skipped_reason": "read error: io"
        }]
    });
    fs::write(&baseline, serde_json::to_vec(&base_json).unwrap()).unwrap();
    fs::write(&candidate, serde_json::to_vec(&cand_json).unwrap()).unwrap();

    let err = run(CorpusArgs {
        action: CorpusAction::Compare {
            baseline,
            candidate,
        },
    })
    .unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("corpus comparison failed"), "{msg}");
}
