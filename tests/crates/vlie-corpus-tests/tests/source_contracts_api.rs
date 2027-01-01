// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-corpus readers, checking, reporting, and command contracts.

use vlie_test_support as _;

mod catalog {
    use vlie_source_conformance_corpus::corpus::{UpstreamSource, upstream_sources};

    fn all_sources() -> Vec<UpstreamSource> {
        ["java", "kotlin"]
            .into_iter()
            .flat_map(|lang| upstream_sources(lang).unwrap())
            .collect()
    }

    /// REQ-8120: a source is fetched by a full commit hash, never by a tag or
    /// branch that can move.
    #[test]
    fn every_source_is_pinned_to_a_full_commit_hash() {
        for source in all_sources() {
            let commit = source.commit;
            assert!(
                commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
                "{} pins {commit:?}, which is not a full commit hash",
                source.repo
            );
        }
    }
}

mod extraction {
    use vlie_source_conformance_corpus::corpus::check_common::{collect_files, extract_project};

    #[test]
    fn directory_lookup_errors_propagate() {
        let dir = tempfile::tempdir().unwrap();
        assert!(collect_files(&dir.path().join("missing"), &["java"]).is_err());
    }

    #[test]
    fn non_utf8_source_file_decodes_lossily_without_read_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("java/Unmappable.java");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            b"public class Unmappable { String s = \"z\xe4hler\"; }\n",
        )
        .unwrap();

        let project = extract_project(&file, dir.path());
        assert_eq!(project.skipped_reason, None);
        assert_eq!(project.units.len(), 1);
        assert!(project.units[0].source.contains('\u{FFFD}'));
    }

    #[test]
    fn missing_source_file_records_read_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("java/Absent.java");
        let project = extract_project(&missing, dir.path());
        assert!(
            project
                .skipped_reason
                .as_deref()
                .is_some_and(|r| r.starts_with("read error:"))
        );
    }
}

mod extraction_extraction_tests {
    use vlie_core::Language;
    use vlie_source_conformance_corpus::corpus::check_common::extract_project;

    #[test]
    fn every_section_owns_an_ordinal_key_whatever_its_name() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("kotlin/collision.kt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            "// FILE: lib/Test.kt\nclass UnqualifiedNested\n\
             // FILE: lib/Test.kt\nclass UnqualifiedNestedDup\n\
             // MODULE: lib\nval modFirst = 1\n\
             // FILE: Test.kt\nclass QualifiedDirect\n\
             // FILE: pkg/Test.kt\nclass QualifiedNested\n\
             // FILE: Test.kt\nclass QualifiedDirectDup\n\
             // MODULE: lib\nval modSecond = 2\n\
             // MODULE: main(lib)\n//FILE: Test.kt\nclass Other\n\
             // FILE: MODULE:A.kt\nclass Colon\n\
             // FILE: A.kt\nclass Upper\n\
             // FILE: a.kt\nclass Lower\n",
        )
        .unwrap();

        let project = extract_project(&file, temp.path());
        let units: Vec<(&str, &str)> = project
            .units
            .iter()
            .map(|u| (u.name.as_str(), u.source.as_str()))
            .collect();
        assert_eq!(
            units,
            vec![
                ("1/files/lib/Test.kt", "class UnqualifiedNested"),
                ("2/files/lib/Test.kt", "class UnqualifiedNestedDup"),
                ("3/modules/lib/module", "val modFirst = 1"),
                ("4/modules/lib/files/Test.kt", "class QualifiedDirect"),
                ("5/modules/lib/files/pkg/Test.kt", "class QualifiedNested"),
                ("6/modules/lib/files/Test.kt", "class QualifiedDirectDup"),
                ("7/modules/lib/module", "val modSecond = 2"),
                ("8/modules/main(lib)/module", ""),
                ("9/modules/main(lib)/files/Test.kt", "class Other"),
                // A file named `MODULE:A.kt` stays a file of the current module.
                ("10/modules/main(lib)/files/MODULE%3AA.kt", "class Colon"),
                // Names that differ only in case get separate directories.
                ("11/modules/main(lib)/files/A.kt", "class Upper"),
                ("12/modules/main(lib)/files/a.kt", "class Lower"),
            ]
        );
    }

    #[test]
    fn mixed_bundles_strip_markers_by_unit_language_and_skip_scripts() {
        let temp = tempfile::tempdir().unwrap();
        let kt_file = temp.path().join("kotlin/mixed.kt");
        let java_in_kt = temp.path().join("kotlin/Markers.java");
        let kt_in_java = temp.path().join("java/Standalone.kt");
        let fixture_mixed = temp.path().join("kotlin/FixtureMixed.kt");
        let java_kts_only = temp.path().join("java/ScriptOnly.java");
        let fixture_kts_only = temp.path().join("kotlin/FixtureScriptOnly.kt");
        std::fs::create_dir_all(kt_file.parent().unwrap()).unwrap();
        std::fs::create_dir_all(kt_in_java.parent().unwrap()).unwrap();

        std::fs::write(
            &kt_file,
            "// MODULE: m1\n\
             // FILE: A.java\npublic class A { String s = \"<!KEEP!>\"; }\n\
             // FILE: Main.kt\nval <!TAG!>x<!> = 1\n\
             // FILE: ignore.kts\nval s = 1\n\
             // FILE: annotations.xml\n<root/>\n",
        )
        .unwrap();
        std::fs::write(
            &java_in_kt,
            "// FILE: Main.kt\nval <!TAG!>x<!> = 1\n\
             // FILE: Verbatim.java\nclass Verbatim { String s = \"<!TAG!>\"; }\n",
        )
        .unwrap();
        std::fs::write(&kt_in_java, "val <!TAG!>y<!> = 2").unwrap();
        std::fs::write(
            &fixture_mixed,
            "// ===== file: Main.kt =====\nval <!TAG!>z<!> = 3\n\
             // ===== file: Keep.java =====\nclass Keep { String s = \"<!TAG!>\"; }\n\
             // ===== file: skip.kts =====\nprintln(1)\n\
             // ===== file: README =====\nnotes\n",
        )
        .unwrap();
        std::fs::write(&java_kts_only, "// FILE: script.kts\nprintln(1)\n").unwrap();
        std::fs::write(
            &fixture_kts_only,
            "// ===== file: script.kts =====\nprintln(1)\n",
        )
        .unwrap();

        let kt = extract_project(&kt_file, temp.path());
        let kt_units: Vec<(&str, Language, &str)> = kt
            .units
            .iter()
            .map(|u| (u.name.as_str(), u.language, u.source.as_str()))
            .collect();
        assert_eq!(
            kt_units,
            vec![
                ("1/modules/m1/module", Language::Kotlin, ""),
                (
                    "2/modules/m1/files/A.java",
                    Language::Java,
                    "public class A { String s = \"<!KEEP!>\"; }",
                ),
                ("3/modules/m1/files/Main.kt", Language::Kotlin, "val x = 1"),
            ]
        );

        let markers_java = extract_project(&java_in_kt, temp.path());
        let mj_units: Vec<(&str, Language, &str)> = markers_java
            .units
            .iter()
            .map(|u| (u.name.as_str(), u.language, u.source.as_str()))
            .collect();
        assert_eq!(
            mj_units,
            vec![
                ("1/files/Main.kt", Language::Kotlin, "val x = 1"),
                (
                    "2/files/Verbatim.java",
                    Language::Java,
                    "class Verbatim { String s = \"<!TAG!>\"; }",
                ),
            ]
        );

        let standalone_kt = extract_project(&kt_in_java, temp.path());
        assert_eq!(standalone_kt.path, "java/Standalone.kt");
        assert_eq!(standalone_kt.units[0].language, Language::Kotlin);
        assert_eq!(standalone_kt.units[0].source, "val y = 2");

        let fix = extract_project(&fixture_mixed, temp.path());
        let fix_units: Vec<(&str, Language, &str)> = fix
            .units
            .iter()
            .map(|u| (u.name.as_str(), u.language, u.source.as_str()))
            .collect();
        assert_eq!(
            fix_units,
            vec![
                ("1/files/Main.kt", Language::Kotlin, "val z = 3\n"),
                (
                    "2/files/Keep.java",
                    Language::Java,
                    "class Keep { String s = \"<!TAG!>\"; }\n",
                ),
            ]
        );

        for script_only in [&java_kts_only, &fixture_kts_only] {
            let skipped = extract_project(script_only, temp.path());
            assert!(skipped.units.is_empty());
            assert_eq!(skipped.skipped_reason.as_deref(), Some("kts-only-bundle"));
        }
    }
}

mod check {
    use vlie_core::Language;
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};

    use super::unit::project_and_unit;
    use anyhow::Result;
    use std::path::{Path, PathBuf};
    use vlie_source_conformance_corpus::corpus::{
        check::javac::{self, JavacManifest, JavacOutcome, JavacVerdicts},
        check::report::{
            Allowlist, DiagnosticRecord, DiagnosticStage, ProjectReport, ReportTotals, UnitReport,
            diagnostic_records,
        },
        check::unit::CheckedUnit,
        check::{
            accumulate_totals, check_in, check_paths, check_project, ensure_no_failures,
            isolate_unit, scan_scope, unpinned_warning,
        },
        check_common::{CorpusProject, extract_project},
    };

    fn unit_report(name: &str) -> UnitReport {
        UnitReport {
            name: name.to_string(),
            language: "java",
            diagnostics: Vec::new(),
            diagnostics_suppressed: 0,
            first_parse_error: None,
            parse_errors_allowlisted: false,
            error_nodes: 0,
            roundtrip_failure: None,
            structural_failures: Vec::new(),
            skipped_reason: None,
        }
    }

    fn project_report(units: Vec<UnitReport>) -> ProjectReport {
        ProjectReport {
            path: "java/a.java".to_string(),
            language: "java",
            units,
            unit_panics: Vec::new(),
            hir_panics: Vec::new(),
            hir_functions: 0,
            hir_unexpected_missing: 0,
            hir_arena_violations: 0,
            javac: None,
            skipped_reason: None,
        }
    }

    fn diagnostic() -> DiagnosticRecord {
        DiagnosticRecord::from_diagnostic(
            &Diagnostic::new(
                DiagnosticKind::JExpectedSemicolon,
                text_size::TextRange::at(0.into(), 1.into()),
            ),
            DiagnosticStage::Parser,
        )
    }

    #[test]
    fn scan_scope_is_cache_relative_and_marks_directories() {
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("kotlin/compiler");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.kt");
        std::fs::write(&file, "fun f() {}").unwrap();

        assert_eq!(scan_scope(cache.path(), cache.path()), "");
        assert_eq!(scan_scope(cache.path(), &dir), "kotlin/compiler/");
        assert_eq!(scan_scope(cache.path(), &file), "kotlin/compiler/a.kt");
    }

    #[test]
    fn absolute_and_relative_scan_paths_use_the_same_allowlist_scope() {
        let cache = tempfile::tempdir_in(".").unwrap();
        let in_cache = PathBuf::from("kotlin/compiler");
        let dir = cache.path().join(&in_cache);
        std::fs::create_dir_all(&dir).unwrap();
        let absolute = dir.canonicalize().unwrap();

        for path in [in_cache, absolute] {
            let (cache_dir, scan_dir) = check_paths(cache.path(), Some(&path)).unwrap();
            assert!(scan_dir.starts_with(cache_dir.join("kotlin")));
            assert_eq!(scan_scope(&cache_dir, &scan_dir), "kotlin/compiler/");
        }
    }

    #[test]
    fn absolute_file_works_when_cache_root_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Standalone.java");
        std::fs::write(&file, "class Standalone {}").unwrap();
        let missing_cache = dir.path().join("absent-cache");

        let (cache_dir, scan_dir) = check_paths(&missing_cache, Some(&file)).unwrap();
        assert_eq!(cache_dir, missing_cache);
        assert_eq!(scan_dir, file.canonicalize().unwrap());
    }

    #[test]
    fn a_panicking_unit_is_isolated_as_a_panic() {
        let (project, unit) = project_and_unit(Language::Java, "class A {}");
        let panic = isolate_unit(&project, &unit, || panic!("parser blew up")).unwrap_err();
        assert_eq!(panic.path, "java/a.java");
        assert_eq!(panic.unit, "A.java");
        assert_eq!(panic.stage, "unit");
        assert!(panic.reason.contains("parser blew up"), "{}", panic.reason);

        let checked = isolate_unit(&project, &unit, || CheckedUnit {
            report: unit_report("A.java"),
            reconstructed: None,
        })
        .unwrap();
        assert_eq!(checked.report.name, "A.java");
    }

    #[test]
    fn unit_panics_count_as_panics_and_units() {
        let (project, unit) = project_and_unit(Language::Java, "class A {}");
        let panic = isolate_unit(&project, &unit, || panic!("boom")).unwrap_err();
        let mut report = project_report(vec![unit_report("B.java")]);
        report.unit_panics.push(panic);

        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &report);
        assert_eq!(totals.panics, 1);
        assert_eq!(totals.hir_panics, 0);
        assert_eq!(totals.units, 2);
        assert!(ensure_no_failures(&totals).is_err());
    }

    #[test]
    fn diagnostic_files_count_every_file_with_unsuppressed_diagnostics_once() {
        let mut first = unit_report("A.java");
        first.diagnostics = vec![diagnostic(), diagnostic()];
        let mut second = unit_report("B.java");
        second.diagnostics = vec![diagnostic()];
        let mut suppressed = unit_report("C.java");
        suppressed.diagnostics_suppressed = 3;
        let mut warning_only = unit_report("D.java");
        let range = text_size::TextRange::at(0.into(), 1.into());
        warning_only.diagnostics = diagnostic_records(
            &[
                Diagnostic::new(DiagnosticKind::JRedundantStrictfp, range),
                Diagnostic::new(DiagnosticKind::JMissingDeprecatedAnnotation, range),
            ],
            DiagnosticStage::SyntaxAnalysis,
        );

        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &project_report(vec![first, second]));
        accumulate_totals(&mut totals, &project_report(vec![suppressed]));
        accumulate_totals(&mut totals, &project_report(vec![warning_only]));
        accumulate_totals(&mut totals, &project_report(vec![unit_report("E.java")]));
        assert_eq!(totals.diagnostic_files, 2);
        assert_eq!(totals.diagnostic_error_files, 1);
        assert_eq!(totals.diagnostics, 5);
        assert!(ensure_no_failures(&totals).is_ok());
    }

    #[test]
    fn opt_in_diagnostics_count_apart_from_default_ones() {
        let range = text_size::TextRange::at(0.into(), 1.into());
        let opt_in = diagnostic_records(
            &[Diagnostic::new(DiagnosticKind::DanglingDocComment, range)],
            DiagnosticStage::SyntaxAnalysis,
        );
        assert!(!opt_in[0].enabled_by_default);

        let mut only_opt_in = unit_report("A.java");
        only_opt_in.diagnostics = opt_in.clone();
        let mut both = unit_report("B.java");
        both.diagnostics = opt_in;
        both.diagnostics.push(diagnostic());

        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &project_report(vec![only_opt_in]));
        assert_eq!(totals.diagnostic_files, 0);
        assert_eq!(totals.diagnostics, 0);
        assert_eq!(totals.opt_in_diagnostic_files, 1);
        assert_eq!(totals.opt_in_diagnostics, 1);

        accumulate_totals(&mut totals, &project_report(vec![both]));
        assert_eq!(totals.diagnostic_files, 1);
        assert_eq!(totals.diagnostic_error_files, 1);
        assert_eq!(totals.diagnostics, 1);
        assert_eq!(totals.opt_in_diagnostic_files, 2);
        assert_eq!(totals.opt_in_diagnostics, 2);
    }

    #[test]
    fn diagnostics_and_skipped_units_do_not_fail_the_check() {
        let totals = ReportTotals {
            diagnostics: 12,
            diagnostics_suppressed: 3,
            units_skipped: 5,
            ..ReportTotals::default()
        };
        assert!(ensure_no_failures(&totals).is_ok());
    }

    #[test]
    fn every_broken_invariant_fails_the_check() {
        let broken: [fn(&mut ReportTotals); 7] = [
            |t| t.panics = 1,
            |t| t.failed_units = 1,
            |t| t.read_errors = 1,
            |t| t.hir_panics = 1,
            |t| t.hir_unexpected_missing = 1,
            |t| t.hir_arena_violations = 1,
            |t| t.javac_false_positives = 1,
        ];
        for (i, break_it) in broken.iter().enumerate() {
            let mut totals = ReportTotals::default();
            break_it(&mut totals);
            assert!(ensure_no_failures(&totals).is_err(), "invariant {i}");
        }
    }

    /// Runs a check of `path` in the cache at `cache`, reporting to `json_out`.
    fn run_check(cache: &Path, path: Option<&Path>, json_out: &Path) -> Result<()> {
        check_in(
            cache,
            path,
            json_out,
            &cache.join("failures"),
            &Allowlist::default(),
            &JavacVerdicts::default(),
        )
    }

    #[test]
    fn a_whole_scan_refuses_a_cache_that_misses_a_source() {
        let cache = tempfile::tempdir().unwrap();
        std::fs::create_dir(cache.path().join("java")).unwrap();
        std::fs::write(cache.path().join("java/A.java"), "class A {}").unwrap();
        let report = cache.path().join("report.json");
        let err = run_check(cache.path(), None, &report).unwrap_err();
        assert!(format!("{err:#}").contains("corpus download"), "{err:#}");
        let absent = run_check(&cache.path().join("absent"), None, &report).unwrap_err();
        assert!(
            format!("{absent:#}").contains("corpus download"),
            "{absent:#}"
        );

        // A scan of one directory needs only that directory, and says that
        // the files may not be the pinned ones.
        let java = cache.path().join("java");
        let warning = unpinned_warning(cache.path(), &java).unwrap().unwrap();
        assert!(warning.contains("corpus download java"), "{warning}");
        assert_eq!(unpinned_warning(cache.path(), cache.path()).unwrap(), None);
        run_check(cache.path(), Some(Path::new("java")), &report).unwrap();
    }

    fn write_java(dir: &tempfile::TempDir, source: &str) -> CorpusProject {
        let file = dir.path().join("java/A.java");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, source).unwrap();
        extract_project(&file, dir.path())
    }

    fn javac_rejecting(path: &str, position: u32) -> JavacVerdicts {
        let sources = vlie_source_conformance_corpus::corpus::upstream_sources("java").unwrap();
        let manifest = JavacManifest::new(
            25,
            1,
            &sources,
            vec![javac::Rejection {
                path: path.to_string(),
                position: Some(position),
                key: "compiler.err.expected".to_string(),
            }],
        );
        let raw = serde_json::to_string(&manifest).unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), raw).unwrap();
        JavacManifest::load(file.path()).unwrap()
    }

    fn javac_outcome(source: &str, javac: &JavacVerdicts, allowlist: &Allowlist) -> JavacOutcome {
        let dir = tempfile::tempdir().unwrap();
        let report = check_project(write_java(&dir, source), allowlist, javac, None);
        report.javac.expect("a whole Java file is compared").outcome
    }

    #[test]
    fn javac_rejections_are_false_negatives_or_position_agreements() {
        let source = "class A { int y = ; }";
        let error_at = source.find(';').unwrap() as u32;
        assert_eq!(
            javac_outcome(
                "class A {}",
                &javac_rejecting("java/A.java", 5),
                &Allowlist::default()
            ),
            JavacOutcome::FalseNegative
        );
        assert_eq!(
            javac_outcome(
                source,
                &javac_rejecting("java/A.java", error_at),
                &Allowlist::default()
            ),
            JavacOutcome::Agree
        );
        assert_eq!(
            javac_outcome(
                source,
                &javac_rejecting("java/A.java", error_at + 500),
                &Allowlist::default()
            ),
            JavacOutcome::PositionMismatch
        );
    }

    #[test]
    fn javac_outcomes_accumulate_into_totals_and_only_false_positives_fail() {
        let outcomes = [
            (JavacOutcome::Agree, false),
            (JavacOutcome::AllowlistedFalsePositive, false),
            (JavacOutcome::FalseNegative, false),
            (JavacOutcome::PositionMismatch, false),
            (JavacOutcome::FalsePositive, true),
        ];
        let mut totals = ReportTotals::default();
        for (outcome, _) in outcomes {
            let mut report = project_report(vec![unit_report("A.java")]);
            report.javac = Some(javac::JavacComparison {
                outcome,
                vlie_position: None,
                javac_position: None,
                javac_key: None,
                allowlist_entry: None,
            });
            accumulate_totals(&mut totals, &report);
        }
        assert_eq!(totals.javac_compared, 5);
        assert_eq!(totals.javac_allowlisted, 1);
        assert_eq!(totals.javac_false_negatives, 1);
        assert_eq!(totals.javac_position_mismatches, 1);
        assert_eq!(totals.javac_false_positives, 1);
        for (outcome, fails) in outcomes {
            let mut totals = ReportTotals::default();
            let mut report = project_report(vec![unit_report("A.java")]);
            report.javac = Some(javac::JavacComparison {
                outcome,
                vlie_position: None,
                javac_position: None,
                javac_key: None,
                allowlist_entry: None,
            });
            accumulate_totals(&mut totals, &report);
            assert_eq!(ensure_no_failures(&totals).is_err(), fails, "{outcome:?}");
        }
    }

    #[test]
    fn unit_with_roundtrip_and_structural_failures_counts_once() {
        let mut unit = unit_report("A.java");
        unit.roundtrip_failure = Some("first diff at byte 3".to_string());
        unit.structural_failures = vec!["gap".to_string(), "overlap".to_string()];
        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &project_report(vec![unit]));
        assert_eq!(totals.failed_units, 1);
    }

    #[test]
    fn suppressed_diagnostics_accumulate_into_totals() {
        let mut unit = unit_report("A.java");
        unit.diagnostics_suppressed = 4;
        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &project_report(vec![unit]));
        assert_eq!(totals.diagnostics_suppressed, 4);
        assert_eq!(totals.diagnostics, 0);
    }
}

mod check_stack_size_tests {
    use vlie_source_conformance_corpus::corpus::check::write_stack_size_warning;

    #[test]
    fn stack_size_warning_writes_line_only_when_present() {
        let mut buf = Vec::new();
        write_stack_size_warning(None, &mut buf);
        assert!(buf.is_empty());

        write_stack_size_warning(Some("Ignoring VLIE_STACK_SIZE=8"), &mut buf);
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "Ignoring VLIE_STACK_SIZE=8\n"
        );
    }
}

mod unit {
    use rustc_hash::FxHashMap;
    use vlie_core::Language;
    use vlie_source_conformance_corpus::corpus::{
        check::report::{Allowlist, UnitReport},
        check::unit::{check_parse, check_unit, silent_error_nodes},
        check_common::{CorpusProject, SourceUnit},
    };

    pub(crate) fn project_and_unit(
        language: Language,
        source: &str,
    ) -> (CorpusProject, SourceUnit) {
        let unit = SourceUnit {
            name: "A.java".to_string(),
            source: source.to_string(),
            language,
        };
        let project = CorpusProject {
            path: "java/a.java".to_string(),
            language,
            units: Vec::new(),
            skipped_reason: None,
        };
        (project, unit)
    }

    pub(crate) fn run(
        project: &CorpusProject,
        unit: &SourceUnit,
        allowlist: &Allowlist,
    ) -> UnitReport {
        check_unit(project, unit, allowlist, &FxHashMap::default()).report
    }

    #[test]
    fn a_tree_that_loses_text_is_a_round_trip_failure_with_its_reconstruction() {
        let (_, unit) = project_and_unit(Language::Kotlin, "fun a() {}\nfun b() {}");
        // Parse a prefix of the source, as a lexer that dropped a token would.
        let parse = vlie_parse_queries::parse_kotlin(
            "fun a() {}\nfun b(",
            vlie_parse_queries::ParseMode::Full,
        );
        let parsed = check_parse(&unit, &parse);
        assert_eq!(
            parsed.roundtrip_failure.as_deref(),
            Some("first diff at byte 17")
        );
        assert_eq!(parsed.reconstructed.as_deref(), Some("fun a() {}\nfun b("));
    }

    #[test]
    fn unsupported_language_skips_the_whole_unit() {
        let (project, unit) = project_and_unit(Language::KotlinScript, "val x = 1");
        let report = run(&project, &unit, &Allowlist::default());
        assert!(
            report
                .skipped_reason
                .as_deref()
                .is_some_and(|r| r.starts_with("unsupported language"))
        );
        assert!(report.diagnostics.is_empty());
    }

    #[test]
    fn an_error_node_without_a_parse_error_is_a_failure_unless_listed() {
        assert!(silent_error_nodes(1, None, false).is_some());
        assert!(silent_error_nodes(1, None, true).is_none());
        assert!(silent_error_nodes(1, Some(4), false).is_none());
        assert!(silent_error_nodes(0, None, false).is_none());
    }
}

mod failures {
    use rustc_hash::FxHashMap;
    use std::path::Path;
    use vlie_core::Language;
    use vlie_source_conformance_corpus::corpus::{
        check::failures::{file_stem, record, save_all},
        check::report::UnitReport,
        check_common::{CorpusProject, SourceUnit},
    };

    fn project_and_unit(language: Language, source: &str) -> (CorpusProject, SourceUnit) {
        super::unit::project_and_unit(language, source)
    }

    fn fixture() -> (CorpusProject, SourceUnit) {
        let unit = SourceUnit {
            name: "dir/A.kt".to_string(),
            source: "fun a() {}".to_string(),
            language: Language::Kotlin,
        };
        let project = CorpusProject {
            path: "kotlin/box/a.kt".to_string(),
            language: Language::Kotlin,
            units: Vec::new(),
            skipped_reason: None,
        };
        (project, unit)
    }

    fn read(
        dir: &Path,
        project: &CorpusProject,
        unit: &SourceUnit,
        suffix: &str,
    ) -> Option<String> {
        let stem = file_stem(&project.path, &unit.name);
        std::fs::read_to_string(dir.join(format!("{stem}.{suffix}"))).ok()
    }

    #[test]
    fn saves_source_reconstruction_and_failures() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = fixture();
        let failures = ["first diff at byte 9".to_string(), "CONTIG x".to_string()];
        record(dir.path(), &project, &unit, Some("fun a() {"), &failures).unwrap();
        let read = |suffix| read(dir.path(), &project, &unit, suffix);
        assert_eq!(read("source").as_deref(), Some("fun a() {}"));
        assert_eq!(read("reconstructed").as_deref(), Some("fun a() {"));
        assert_eq!(
            read("failures.txt").as_deref(),
            Some("first diff at byte 9\nCONTIG x")
        );
    }

    #[test]
    fn a_later_structural_only_failure_drops_the_stale_reconstruction() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = fixture();
        record(
            dir.path(),
            &project,
            &unit,
            Some("x"),
            &["first diff".to_string()],
        )
        .unwrap();
        record(dir.path(), &project, &unit, None, &["CONTIG x".to_string()]).unwrap();
        assert_eq!(read(dir.path(), &project, &unit, "reconstructed"), None);
        assert_eq!(
            read(dir.path(), &project, &unit, "failures.txt").as_deref(),
            Some("CONTIG x")
        );
    }

    #[test]
    fn a_unit_that_passes_again_loses_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = fixture();
        record(
            dir.path(),
            &project,
            &unit,
            Some("x"),
            &["first diff".to_string()],
        )
        .unwrap();
        record(dir.path(), &project, &unit, None, &[]).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_passing_unit_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("failures");
        let (project, unit) = fixture();
        record(&target, &project, &unit, None, &[]).unwrap();
        assert!(!target.exists());
    }

    #[test]
    fn names_that_sanitize_alike_stay_apart() {
        assert_ne!(file_stem("a/b", "c"), file_stem("a_b", "c"));
        assert!(file_stem("a/b", "c").starts_with("a_b__c-"));
    }

    #[test]
    fn long_names_stay_within_file_name_limits() {
        let long = "d/".repeat(300);
        assert!(file_stem(&long, "A.java").len() < 200);
    }

    fn artifact_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn a_unit_failing_only_in_hir_gets_failure_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = project_and_unit(Language::Java, "class A {}");
        let project = CorpusProject {
            units: vec![unit],
            ..project
        };
        let mut report = hir_report("A.java");
        report
            .structural_failures
            .push("hir_unexpected_missing: m".to_string());
        save_all(dir.path(), &project, &[report], &FxHashMap::default());

        let names = artifact_names(dir.path());
        assert_eq!(names.len(), 2, "{names:?}");
        let failures = names.iter().find(|n| n.ends_with(".failures.txt")).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join(failures)).unwrap(),
            "hir_unexpected_missing: m"
        );
        assert!(names.iter().any(|n| n.ends_with(".source")));
    }

    #[test]
    fn a_round_trip_failure_saves_the_reconstruction_beside_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = project_and_unit(Language::Java, "class A {}");
        let project = CorpusProject {
            units: vec![unit],
            ..project
        };
        let mut report = hir_report("A.java");
        report.roundtrip_failure = Some("first diff at byte 9".to_string());
        let reconstructed = FxHashMap::from_iter([("A.java".to_string(), "class A {".to_string())]);
        save_all(dir.path(), &project, &[report], &reconstructed);
        assert_eq!(artifact_names(dir.path()).len(), 3);
    }

    fn hir_report(name: &str) -> UnitReport {
        UnitReport {
            name: name.to_string(),
            language: "java",
            diagnostics: Vec::new(),
            diagnostics_suppressed: 0,
            first_parse_error: None,
            parse_errors_allowlisted: false,
            error_nodes: 0,
            roundtrip_failure: None,
            structural_failures: Vec::new(),
            skipped_reason: None,
        }
    }
}

mod hir {
    use vlie_core::Language;
    use vlie_salsa::Db as _;
    use vlie_source_conformance_corpus::corpus::{
        check::hir::{
            catch_salsa_panic, check_hir, collect_function_specs, is_unwrapped_missing,
            project_database,
        },
        check_common::{CorpusProject, SourceUnit},
    };
    use vlie_syntax_kind::SyntaxKind;

    fn ptr(kind: SyntaxKind) -> vlie_hir_queries::CstPtr {
        vlie_hir_queries::CstPtr::from_file_range(
            text_size::TextRange::new(0.into(), 1.into()),
            kind,
            0.into(),
        )
    }

    #[test]
    fn missing_mapped_to_error_is_tolerated() {
        let error = ptr(SyntaxKind::ERROR);
        assert!(!is_unwrapped_missing(
            &vlie_hir_queries::Expr::Missing,
            Some(&error)
        ));
    }

    #[test]
    fn missing_without_source_is_a_failure() {
        assert!(is_unwrapped_missing(&vlie_hir_queries::Expr::Missing, None));
    }

    #[test]
    fn missing_mapped_to_non_error_is_a_failure() {
        let expression = ptr(SyntaxKind::KT_NAME_EXPR);
        assert!(is_unwrapped_missing(
            &vlie_hir_queries::Expr::Missing,
            Some(&expression)
        ));
    }

    #[test]
    fn catch_salsa_panic_isolates_unit_panic_and_propagates_cancellation() {
        let mut panics = Vec::new();
        let mut completed = Vec::new();
        for (idx, name) in ["First.java", "Second.java"].into_iter().enumerate() {
            match catch_salsa_panic(|| {
                if idx == 0 {
                    panic!("parse boom");
                }
                name
            }) {
                Ok(done) => completed.push(done),
                Err(reason) => panics.push((name, reason)),
            }
        }
        assert_eq!(panics, [("First.java", "parse boom".to_string())]);
        assert_eq!(completed, ["Second.java"]);

        let cancelled = std::panic::catch_unwind(|| {
            let _ = catch_salsa_panic(|| -> () {
                std::panic::resume_unwind(Box::new(vlie_salsa::Cancelled::PendingWrite));
            });
        });
        assert!(cancelled.unwrap_err().is::<vlie_salsa::Cancelled>());
    }

    #[test]
    fn primitive_in_value_position_maps_missing_to_cst_error() {
        let units = [SourceUnit {
            name: "C.java".into(),
            source: "class C { void m() { Object c = int; } }".into(),
            language: Language::Java,
        }];
        let (db, files) = project_database(&units);
        let sf = files[0].1;
        let file_id = sf.file_id(&db);
        let specs = collect_function_specs(&db, sf, Language::Java);
        assert_eq!(specs.len(), 1);
        let (_, item_loc, member_idx) = specs[0].clone();
        let func = vlie_hir_queries::FunctionLoc::of_member(&db, file_id, item_loc, member_idx);
        let result = vlie_hir_queries::function_body(&db, func);
        let missing_ptrs: Vec<_> = result
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Missing))
            .map(|(id, _)| result.source_map.expr_source(id).and_then(Option::as_ref))
            .collect();
        assert_eq!(missing_ptrs.len(), 1);
        assert_eq!(missing_ptrs[0].map(|p| p.kind()), Some(SyntaxKind::ERROR));
    }

    #[test]
    fn members_of_nested_classes_are_lowered() {
        for (language, source) in [
            (
                Language::Java,
                "class A { void a() {} class B { B() {} void b() {} interface C { default void c() {} } } }",
            ),
            (
                Language::Kotlin,
                "class A { fun a() {} class B { fun b() {} companion object { fun c() {} } } }\nfun d() {}",
            ),
        ] {
            let project = CorpusProject {
                path: "java/A.java".to_string(),
                language,
                units: vec![SourceUnit {
                    name: "A.java".to_string(),
                    source: source.to_string(),
                    language,
                }],
                skipped_reason: None,
            };
            let result = check_hir(&project);
            assert_eq!(result.function_count, 4, "{language:?}");
            assert!(result.panics.is_empty(), "{:?}", result.panics);
        }

        let project = CorpusProject {
            path: "kotlin/bundle.kt".into(),
            language: Language::Kotlin,
            units: vec![
                SourceUnit {
                    name: "A.java".into(),
                    source: "class A { B b() { return new B(); } }".into(),
                    language: Language::Java,
                },
                SourceUnit {
                    name: "ignored.kts".into(),
                    source: "fun skipped() {}".into(),
                    language: Language::KotlinScript,
                },
                SourceUnit {
                    name: "B.kt".into(),
                    source: "class B { fun a() = A() }".into(),
                    language: Language::Kotlin,
                },
            ],
            skipped_reason: None,
        };
        let (db, files) = project_database(&project.units);
        let members = db.workspace().unwrap().files(&db);
        assert_eq!(
            db.availability(),
            vlie_salsa::AvailabilityLevel::FullSemantic
        );
        assert_eq!(
            members.as_ref(),
            [vlie_core::FileId::new(0), vlie_core::FileId::new(1)]
        );
        assert_eq!(files.len(), 2);
        for ((unit, file), (index, path)) in files
            .iter()
            .zip([(0, "src/File0.java"), (2, "src/File1.kt")])
        {
            assert_eq!(unit.name, project.units[index].name);
            assert_eq!(file.path(&db).as_str(), path);
            assert_eq!(file.language(&db), unit.language);
            assert_eq!(file.content(&db).as_ref(), unit.source);
            assert_eq!(
                file.content_hash(&db),
                vlie_core::ContentHash::of(&unit.source)
            );
            assert!(db.lookup_file(file.file_id(&db)) == Some(*file));
        }
        let result = check_hir(&project);
        assert_eq!(result.function_count, 2);
        assert!(result.panics.is_empty(), "{:?}", result.panics);
        assert_eq!(result.unexpected_missing, 0);
        assert_eq!(result.arena_violations, 0);
    }

    #[test]
    fn java_recovery_forms_produce_no_unexpected_hir_missing() {
        let cases = [
            (
                "AnnotatedClassExpr.java",
                "class C { static void m() { Object o = @A int.class; o = @A int[].class; o = int @A [].class; o = int[] @A [].class; o = C @A [].class; o = @A C.class; } }",
                1,
            ),
            (
                "StaticFields.java",
                "class C { static int f; static int f() { return @A C.f; } public static void m() { int a = @A C.f; } }",
                2,
            ),
            (
                "MethodRefIntNew.java",
                "class C { void m() { Object s = consume(int::new); } }",
                1,
            ),
            (
                "UnnamedErrors.java",
                "class C { void m(Object o) { if (o instanceof _) {} if (o instanceof _(int x)) {} switch (o) { case _: default: } for (String s : _) {} } }",
                1,
            ),
            (
                "ParserRecovery.java",
                "class C { void t1(int e) { int i = switch (e) { case any; }; } void t2(int e) { switch (e) { case any; } } }",
                2,
            ),
        ];
        for (name, src, expected_functions) in cases {
            let project = CorpusProject {
                path: format!("java/{name}"),
                language: Language::Java,
                units: vec![SourceUnit {
                    name: name.to_string(),
                    source: src.to_string(),
                    language: Language::Java,
                }],
                skipped_reason: None,
            };
            let result = check_hir(&project);
            assert_eq!(
                result.function_count, expected_functions,
                "{name}: expected {expected_functions} lowered functions"
            );
            assert!(
                result.panics.is_empty(),
                "{name}: panics {:?}",
                result.panics
            );
            assert_eq!(
                result.unexpected_missing, 0,
                "{name}: {:?}",
                result.hir_unexpected_missing_failures
            );
            assert_eq!(
                result.arena_violations, 0,
                "{name}: {:?}",
                result.hir_arena_violation_failures
            );
        }
    }
}

mod javac {
    use vlie_source_conformance_corpus::corpus::{
        check::javac::{JavacManifest, JavacOutcome, JavacVerdicts, Rejection, VlieVerdict},
        upstream_sources,
    };

    fn verdicts(rejected: &[(&str, Option<u32>)]) -> JavacVerdicts {
        JavacManifest::new(
            25,
            0,
            &upstream_sources("java").unwrap(),
            rejected
                .iter()
                .map(|(path, position)| Rejection {
                    path: (*path).to_string(),
                    position: *position,
                    key: "compiler.err.expected".to_string(),
                })
                .collect(),
        )
        .into_verdicts()
    }

    fn vlie(first_error: Option<u32>) -> VlieVerdict {
        VlieVerdict {
            first_error,
            allowlisted: false,
        }
    }

    fn outcome(v: &JavacVerdicts, path: &str, verdict: VlieVerdict) -> JavacOutcome {
        v.compare(path, verdict).unwrap().outcome
    }

    #[test]
    fn both_accepting_agree() {
        let v = verdicts(&[]);
        assert_eq!(outcome(&v, "java/A.java", vlie(None)), JavacOutcome::Agree);
    }

    #[test]
    fn a_parse_error_on_an_accepted_file_is_a_false_positive() {
        let v = verdicts(&[]);
        assert_eq!(
            outcome(&v, "java/A.java", vlie(Some(3))),
            JavacOutcome::FalsePositive
        );
    }

    #[test]
    fn an_allowlisted_false_positive_is_never_a_false_positive() {
        let v = verdicts(&[]);
        let listed = VlieVerdict {
            first_error: Some(3),
            allowlisted: true,
        };
        assert_eq!(
            outcome(&v, "java/A.java", listed),
            JavacOutcome::AllowlistedFalsePositive
        );
    }

    #[test]
    fn no_parse_error_on_a_rejected_file_is_a_false_negative() {
        let v = verdicts(&[("java/A.java", Some(10))]);
        assert_eq!(
            outcome(&v, "java/A.java", vlie(None)),
            JavacOutcome::FalseNegative
        );
    }

    #[test]
    fn positions_within_fifty_bytes_agree_and_beyond_do_not() {
        let v = verdicts(&[("java/A.java", Some(100))]);
        for near in [50, 100, 150] {
            assert_eq!(
                outcome(&v, "java/A.java", vlie(Some(near))),
                JavacOutcome::Agree,
                "{near}"
            );
        }
        for far in [49, 151, 400] {
            assert_eq!(
                outcome(&v, "java/A.java", vlie(Some(far))),
                JavacOutcome::PositionMismatch,
                "{far}"
            );
        }
    }

    #[test]
    fn a_rejection_without_a_position_agrees_with_any_error() {
        let v = verdicts(&[("java/A.java", None)]);
        assert_eq!(
            outcome(&v, "java/A.java", vlie(Some(900))),
            JavacOutcome::Agree
        );
    }

    #[test]
    fn a_project_outside_the_java_cache_is_not_judged() {
        let v = verdicts(&[]);
        assert!(v.compare("/tmp/A.java", vlie(Some(1))).is_none());
        assert!(v.compare("kotlin/a.kt", vlie(None)).is_none());
    }

    #[test]
    fn a_manifest_of_another_number_of_files_is_reported() {
        let current = upstream_sources("java").unwrap();
        let verdicts = JavacManifest::new(25, 3, &current, vec![]).into_verdicts();
        assert_eq!(verdicts.coverage_warning(3), None);
        let warning = verdicts.coverage_warning(5).unwrap();
        assert!(warning.contains("judges 3 Java file(s)"), "{warning}");
        assert!(warning.contains("holds 5"), "{warning}");
    }

    #[test]
    fn parse_rejects_a_manifest_from_other_sources() {
        let current = upstream_sources("java").unwrap();
        let ok = JavacManifest::new(25, 3, &current, vec![]);
        let raw = serde_json::to_string(&ok).unwrap();
        assert!(JavacManifest::parse(&raw, &current).is_ok());

        let stale = raw.replace(current[0].git_ref, "0000000");
        let err = JavacManifest::parse(&stale, &current).unwrap_err();
        assert!(
            err.to_string().contains("different upstream sources"),
            "{err}"
        );
    }

    #[test]
    fn parse_rejects_malformed_and_foreign_manifests() {
        let current = upstream_sources("java").unwrap();
        assert!(JavacManifest::parse("{}", &current).is_err());
        assert!(JavacManifest::parse("[]", &current).is_err());

        let bad_path = JavacManifest::new(
            25,
            1,
            &current,
            vec![Rejection {
                path: "kotlin/a.kt".to_string(),
                position: None,
                key: "k".to_string(),
            }],
        );
        let raw = serde_json::to_string(&bad_path).unwrap();
        assert!(JavacManifest::parse(&raw, &current).is_err());
    }
}

mod report {
    use rustc_hash::FxHashSet;
    use std::fs;
    use vlie_source_conformance_corpus::corpus::check::report::{
        Allowlist, CorpusReport, ProjectReport, ReportTotals, UnitReport, render_report,
    };

    fn project(path: &str, units: Vec<UnitReport>, skipped: Option<&str>) -> ProjectReport {
        ProjectReport {
            path: path.to_string(),
            language: "java",
            units,
            unit_panics: Vec::new(),
            hir_panics: Vec::new(),
            hir_functions: 0,
            hir_unexpected_missing: 0,
            hir_arena_violations: 0,
            javac: None,
            skipped_reason: skipped.map(str::to_string),
        }
    }

    fn failing_unit(name: &str) -> UnitReport {
        UnitReport {
            name: name.to_string(),
            language: "java",
            diagnostics: Vec::new(),
            diagnostics_suppressed: 0,
            first_parse_error: None,
            parse_errors_allowlisted: false,
            error_nodes: 0,
            roundtrip_failure: Some("first diff at byte 3".to_string()),
            structural_failures: vec!["gap".to_string()],
            skipped_reason: None,
        }
    }

    fn rendered(projects: Vec<ProjectReport>) -> String {
        render_report(&CorpusReport {
            schema_version: 4,
            totals: ReportTotals::default(),
            projects,
        })
        .unwrap()
    }

    #[test]
    fn a_shortened_failure_list_says_how_many_it_leaves_out() {
        let failures = |count: usize| {
            let projects = (0..count)
                .map(|i| project(&format!("java/{i}.java"), vec![failing_unit("u")], None))
                .collect();
            rendered(projects)
        };
        // Two failures a unit: 20 units hold 40, of which 25 are listed.
        let text = failures(20);
        assert_eq!(text.lines().filter(|l| l.contains("java/")).count(), 25);
        assert!(text.contains("... and 15 more"), "{text}");
        assert!(!failures(12).contains("more"));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_named() {
        let text = rendered(vec![
            project("java/A.java", Vec::new(), Some("read error: denied")),
            project("java/B.java", Vec::new(), Some("kts-only-bundle")),
        ]);
        assert!(text.contains("java/A.java: read error: denied"), "{text}");
        assert!(!text.contains("java/B.java"), "{text}");
    }

    fn suppresses(
        allowlist: &Allowlist,
        path: &str,
        unit: Option<&str>,
        code: Option<&str>,
    ) -> bool {
        let entry = allowlist.find_entry(path, unit);
        entry.is_some_and(|entry| entry.suppresses(code))
    }

    fn allowlist_from_json(json: &str) -> Allowlist {
        Allowlist::parse(json).unwrap()
    }

    #[test]
    fn exact_match_suppresses_diagnostics() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [{"match": "kotlin/foo.kt", "suppress": ["diagnostics"], "reason": "test"}]
        }"#,
        );
        assert!(suppresses(&al, "kotlin/foo.kt", None, None));
        assert!(!suppresses(&al, "kotlin/bar.kt", None, None));
    }

    #[test]
    fn prefix_match_suppresses_diagnostics() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [{"match": {"prefix": "kotlin/compiler/testData/"}, "suppress": ["diagnostics"], "reason": "test"}]
        }"#,
        );
        assert!(suppresses(
            &al,
            "kotlin/compiler/testData/foo.kt",
            None,
            None
        ));
        assert!(!suppresses(&al, "kotlin/other/foo.kt", None, None));
    }

    #[test]
    fn exact_beats_prefix_regardless_of_order() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [
                {"match": {"prefix": "kotlin/"}, "suppress": ["diagnostics"], "reason": "prefix"},
                {"match": "kotlin/foo.kt", "suppress": ["diagnostics:K00001"], "reason": "exact"}
            ]
        }"#,
        );
        // The exact match narrows suppression to one diagnostic code.
        assert!(suppresses(&al, "kotlin/foo.kt", None, Some("K00001")));
        assert!(!suppresses(&al, "kotlin/foo.kt", None, None));
    }

    #[test]
    fn unit_filter_limits_suppression() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [{"match": "kotlin/foo.kt", "unit": "bar.kt", "suppress": ["diagnostics"], "reason": "test"}]
        }"#,
        );
        assert!(suppresses(&al, "kotlin/foo.kt", Some("bar.kt"), None));
        assert!(!suppresses(&al, "kotlin/foo.kt", Some("other.kt"), None));
        assert!(!suppresses(&al, "kotlin/foo.kt", None, None));
    }

    #[test]
    fn code_specific_suppression() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [{"match": "kotlin/foo.kt", "suppress": ["diagnostics:K01020"], "reason": "test"}]
        }"#,
        );
        assert!(suppresses(&al, "kotlin/foo.kt", None, Some("K01020")));
        assert!(!suppresses(&al, "kotlin/foo.kt", None, Some("K01021")));
        assert!(!suppresses(&al, "kotlin/foo.kt", None, None));
    }

    #[test]
    fn warn_stale_identifies_unused_entries() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [
                {"match": "kotlin/exists.kt", "suppress": ["diagnostics"], "reason": "test"},
                {"match": "kotlin/gone.kt", "suppress": ["diagnostics"], "reason": "test"}
            ]
        }"#,
        );
        let mut seen = FxHashSet::default();
        seen.insert("kotlin/exists.kt".to_string());
        assert_eq!(al.stale_entries(&seen, ""), ["kotlin/gone.kt"]);
    }

    #[test]
    fn stale_entries_ignore_paths_outside_a_scoped_scan() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [
                {"match": "java/a/Gone.java", "suppress": ["diagnostics"], "reason": "test"},
                {"match": "kotlin/b/gone.kt", "suppress": ["diagnostics"], "reason": "test"},
                {"match": "kotlin/bx/gone.kt", "suppress": ["diagnostics"], "reason": "test"},
                {"match": {"prefix": "java/"}, "suppress": ["diagnostics"], "reason": "test"},
                {"match": {"prefix": "kotlin/b/"}, "suppress": ["diagnostics"], "reason": "test"},
                {"match": {"prefix": "kotlin/c/"}, "suppress": ["diagnostics"], "reason": "test"}
            ]
        }"#,
        );
        let seen = FxHashSet::from_iter(["kotlin/c/here.kt".to_string()]);

        // A directory scan reports only the entries under it.
        assert_eq!(
            al.stale_entries(&seen, "kotlin/b/"),
            ["kotlin/b/gone.kt", "prefix:kotlin/b/"]
        );
        assert_eq!(
            al.stale_entries(&seen, "kotlin/"),
            ["kotlin/b/gone.kt", "kotlin/bx/gone.kt", "prefix:kotlin/b/"]
        );
        // A prefix that covers the scanned directory is in scope too.
        assert_eq!(
            al.stale_entries(&FxHashSet::default(), "java/a/"),
            ["java/a/Gone.java", "prefix:java/"]
        );
        // A single-file scan reports only that file's own entries, never a
        // sibling file whose path merely shares a string prefix.
        let al_shared = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [
                {"match": "java/A.java", "suppress": ["diagnostics"], "reason": "test"},
                {"match": "java/A.java.java", "suppress": ["diagnostics"], "reason": "test"}
            ]
        }"#,
        );
        assert_eq!(
            al_shared.stale_entries(&FxHashSet::default(), "java/A.java"),
            ["java/A.java"]
        );
        assert_eq!(
            al.stale_entries(&FxHashSet::default(), "kotlin/b/gone.kt"),
            ["kotlin/b/gone.kt", "prefix:kotlin/b/"]
        );
        // The whole cache puts every entry in scope.
        assert_eq!(al.stale_entries(&seen, "").len(), 5);
    }

    /// REQ-3708: `Allowlist::load` returns an error (rather than calling
    /// `std::process::exit`) when an entry's `reason` is empty, whitespace-only,
    /// or omitted.
    #[test]
    fn load_rejects_missing_or_empty_reason_without_exiting() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("corpus-allowlist.json");

        assert!(Allowlist::load(&path).is_err());

        for bad in [
            r#"{"schema_version": 1, "entries": [{"match": "java/A.java", "suppress": ["diagnostics:K00001"], "reason": ""}]}"#,
            r#"{"schema_version": 1, "entries": [{"match": "java/A.java", "suppress": ["diagnostics:K00001"], "reason": "   "}]}"#,
            r#"{"schema_version": 1, "entries": [{"match": "java/A.java", "suppress": ["diagnostics:K00001"]}]}"#,
        ] {
            fs::write(&path, bad).unwrap();
            let err = Allowlist::load(&path).expect_err("empty or missing reason must error");
            assert!(format!("{err:#}").contains("reason"), "{bad}: {err:#}");
        }

        fs::write(
            &path,
            r#"{"schema_version": 1, "entries": [{"match": "java/A.java", "suppress": ["diagnostics:K00001"], "reason": "known grammar divergence"}]}"#,
        )
        .unwrap();
        let loaded = Allowlist::load(&path).expect("valid allowlist must load");
        assert!(suppresses(&loaded, "java/A.java", None, Some("K00001")));
    }
}

mod stored {
    use vlie_source_conformance_corpus::corpus::check::report::{
        CorpusReport, ProjectReport, ReportTotals, UnitReport,
    };
    use vlie_source_conformance_corpus::corpus::check::{
        REPORT_SCHEMA_VERSION, stored::StoredReport,
    };

    #[test]
    fn rejects_input_that_is_not_a_report() {
        for raw in ["{}", "[]", "null", r#"{"schema_version":4,"foo":1}"#] {
            assert!(StoredReport::parse(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn rejects_an_unsupported_schema_version() {
        let raw = r#"{"schema_version":99,"totals":{"read_errors":0,"panics":0,"failed_units":0,"hir_unexpected_missing":0,"hir_arena_violations":0},"projects":[]}"#;
        let err = StoredReport::parse(raw).unwrap_err().to_string();
        assert!(err.contains("schema_version 99"), "{err}");
    }

    #[test]
    fn rejects_a_report_that_covers_no_project() {
        let raw = r#"{"schema_version":4,"totals":{"read_errors":0,"panics":0,"failed_units":0,"hir_unexpected_missing":0,"hir_arena_violations":0},"projects":[]}"#;
        let err = StoredReport::parse(raw).unwrap_err().to_string();
        assert!(err.contains("no project"), "{err}");
    }

    #[test]
    fn loads_a_report_written_by_the_writer() {
        let report = CorpusReport {
            schema_version: REPORT_SCHEMA_VERSION,
            totals: ReportTotals {
                failed_units: 1,
                ..ReportTotals::default()
            },
            projects: vec![ProjectReport {
                path: "java/P.java".to_string(),
                language: "java",
                units: vec![UnitReport {
                    name: "u".to_string(),
                    language: "java",
                    diagnostics: Vec::new(),
                    diagnostics_suppressed: 0,
                    first_parse_error: None,
                    parse_errors_allowlisted: false,
                    error_nodes: 0,
                    roundtrip_failure: Some("lossy".to_string()),
                    structural_failures: Vec::new(),
                    skipped_reason: None,
                }],
                unit_panics: Vec::new(),
                hir_panics: Vec::new(),
                hir_functions: 0,
                hir_unexpected_missing: 0,
                hir_arena_violations: 0,
                javac: None,
                skipped_reason: None,
            }],
        };
        let json = serde_json::to_string_pretty(&report).unwrap();
        let stored = StoredReport::parse(&json).unwrap();
        assert_eq!(stored.totals.failed_units, 1);
        assert_eq!(
            stored.projects[0].units[0].roundtrip_failure.as_deref(),
            Some("lossy")
        );
    }
}

mod download {
    use std::process::Command;

    use std::fs;
    use std::path::{Path, PathBuf};
    use vlie_source_conformance_corpus::corpus::{
        UpstreamSource,
        download::{ensure_at_pins, install, is_current},
    };

    /// A Git repository that stands for the upstream one.
    struct Upstream(tempfile::TempDir);

    impl Upstream {
        fn new() -> Self {
            let upstream = Self(tempfile::tempdir().unwrap());
            upstream.git(&["init", "--quiet"]);
            upstream
        }

        fn git(&self, args: &[&str]) -> String {
            let output = Command::new("git")
                .args([
                    "-c",
                    "user.name=corpus",
                    "-c",
                    "user.email=corpus@example.org",
                ])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(self.0.path())
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_string()
        }

        /// Commits a tree of exactly `files` and returns the commit's hash.
        fn commit(&self, files: &[(&str, &str)]) -> &'static str {
            self.git(&["rm", "-r", "--quiet", "--ignore-unmatch", "."]);
            for (path, text) in files {
                let path = self.0.path().join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            self.git(&["add", "--all"]);
            self.git(&["commit", "--quiet", "-m", "pinned"]);
            self.git(&["rev-parse", "HEAD"]).leak()
        }

        fn url(&self) -> String {
            format!("file://{}", self.0.path().display())
        }
    }

    fn source(name: &'static str, commit: &'static str) -> UpstreamSource {
        UpstreamSource {
            repo: "owner/repo",
            name,
            git_ref: "v1",
            commit,
            paths: &["tests/data"],
            extension: "kt",
        }
    }

    /// The files under `dir`, relative to it, sorted.
    fn files(dir: &Path) -> Vec<String> {
        let mut files: Vec<String> = walkdir::WalkDir::new(dir)
            .into_iter()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.file_type().is_file())
            .map(|entry| {
                let relative = entry.path().strip_prefix(dir).unwrap();
                relative.to_string_lossy().replace('\\', "/")
            })
            .collect();
        files.sort();
        files
    }

    /// A cache directory in a directory of its own, for the staging beside it.
    fn cache() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("kotlin");
        (dir, cache)
    }

    const RECORD: &str = ".vlie-corpus-ref-owner-repo";

    /// REQ-8120: a new pin replaces every file of the old one.
    #[test]
    fn a_new_pin_drops_the_files_it_no_longer_has() {
        for name in ["", "named"] {
            let upstream = Upstream::new();
            let first = upstream.commit(&[("tests/data/a.kt", "a"), ("tests/data/b.kt", "b")]);
            let second = upstream.commit(&[("tests/data/b.kt", "b2"), ("tests/data/d/c.kt", "c")]);
            let (dir, cache) = cache();
            for commit in [first, second] {
                let source = source(name, commit);
                assert_eq!(install(&cache, &source, &upstream.url()).unwrap(), 2);
                assert!(is_current(&cache, &source));
            }

            assert!(!is_current(&cache, &source(name, first)));
            let root = cache.join(name).join("tests/data");
            assert_eq!(files(&root), ["b.kt", "d/c.kt"]);
            assert_eq!(fs::read_to_string(root.join("b.kt")).unwrap(), "b2");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    /// Only files of the declared extension under the declared paths come in,
    /// not those of a sibling whose name starts like a path.
    #[test]
    fn only_the_declared_paths_are_installed() {
        let upstream = Upstream::new();
        let commit = upstream.commit(&[
            ("tests/data/a.kt", "a"),
            ("tests/data/a.txt", ""),
            ("tests/data2/b.kt", "b"),
            ("other/tests/data/c.kt", "c"),
        ]);
        let (_dir, cache) = cache();
        assert_eq!(
            install(&cache, &source("", commit), &upstream.url()).unwrap(),
            1
        );
        assert_eq!(files(&cache), [RECORD, "tests/data/a.kt"]);
    }

    /// A commit the repository can't prove, a path the commit lacks and a
    /// damaged object each fail and leave the cache as it was.
    #[test]
    fn a_failed_download_leaves_the_cache_as_it_was() {
        let upstream = Upstream::new();
        let good = upstream.commit(&[("tests/data/a.kt", "a")]);
        let (dir, cache) = cache();
        install(&cache, &source("", good), &upstream.url()).unwrap();

        let moved = upstream.commit(&[("tests/moved/a.kt", "a")]);
        let damaged = upstream.commit(&[("tests/data/a.kt", "damaged")]);
        let blob = upstream.git(&["rev-parse", "HEAD:tests/data/a.kt"]);
        let object = upstream.0.path().join(".git/objects");
        let object = object.join(&blob[..2]).join(&blob[2..]);
        fs::remove_file(&object).unwrap();
        fs::write(&object, "not an object").unwrap();

        let absent = "0123456789012345678901234567890123456789";
        for commit in [absent, moved, damaged] {
            assert!(
                install(&cache, &source("", commit), &upstream.url()).is_err(),
                "{commit}"
            );
            assert!(is_current(&cache, &source("", good)));
            assert_eq!(files(&cache), [RECORD, "tests/data/a.kt"]);
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn replacing_one_source_keeps_its_neighbors() {
        let upstream = Upstream::new();
        let commit = upstream.commit(&[("tests/data/a.kt", "a")]);
        let (_dir, cache) = cache();
        fs::create_dir_all(cache.join("other")).unwrap();
        fs::write(cache.join("other/keep.kt"), "x").unwrap();
        install(&cache, &source("", commit), &upstream.url()).unwrap();
        install(&cache, &source("named", commit), &upstream.url()).unwrap();
        assert_eq!(
            files(&cache),
            [
                RECORD,
                "named/tests/data/a.kt",
                "other/keep.kt",
                "tests/data/a.kt"
            ]
        );
    }

    #[test]
    fn a_cache_without_the_pinned_files_is_refused() {
        let upstream = Upstream::new();
        let commit = upstream.commit(&[("tests/data/a.kt", "a")]);
        let (_dir, cache) = cache();
        let refusal = |source: UpstreamSource| {
            ensure_at_pins(&cache, "kotlin", &[source])
                .unwrap_err()
                .to_string()
        };
        let missing = refusal(source("", commit));
        assert!(missing.contains("names no revision"), "{missing}");
        assert!(missing.contains("corpus download kotlin"), "{missing}");

        install(&cache, &source("", commit), &upstream.url()).unwrap();
        ensure_at_pins(&cache, "kotlin", &[source("", commit)]).unwrap();
        let other = "0123456789012345678901234567890123456789";
        assert!(refusal(source("", other)).contains(&format!("names {commit}")));
        let paths = UpstreamSource {
            paths: &["tests/data", "tests/more"],
            ..source("", commit)
        };
        refusal(paths);

        fs::remove_dir_all(cache.join("tests/data")).unwrap();
        refusal(source("", commit));
    }
}

mod dump {
    use std::path::Path;
    use vlie_source_conformance_corpus::corpus::dump::{TOOL, parse_rejections, run_tool_at};

    fn tool() -> std::path::PathBuf {
        let root = std::env::var("CARGO_MANIFEST_DIR")
            .unwrap_or_else(|_| env!("CARGO_MANIFEST_DIR").to_owned());
        Path::new(&root).join("../../..").join(TOOL)
    }

    /// Runs the real tool over `files` (name, source) and returns its lines.
    fn run_over(files: &[(String, String)]) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let mut listing = String::new();
        for (name, source) in files {
            let path = dir.path().join(name);
            std::fs::write(&path, source).unwrap();
            listing.push_str(&format!("java/{name}\t{}\n", path.display()));
        }
        let out = run_tool_at(&tool(), &listing)
            .expect("the javac tool needs a JDK on PATH; see `cargo xtask corpus toolchains`");
        out.lines().map(str::to_string).collect()
    }

    #[test]
    fn the_tool_reports_every_rejection_of_a_large_batch() {
        let files: Vec<_> = (0..250)
            .map(|i| (format!("B{i}.java"), format!("class B{i} {{ int x = ; }}")))
            .collect();
        let lines = run_over(&files);
        assert_eq!(
            lines.len(),
            250,
            "javac stops reporting at 100 errors by default"
        );
    }

    #[test]
    fn the_tool_prints_the_earliest_error_as_a_utf8_byte_offset() {
        let files = vec![
            ("Ok.java".to_string(), "class Ok {}".to_string()),
            (
                // Two errors; `é` is two bytes and `€` three, so the byte
                // offset of the first `;` after `= ` differs from its char index.
                "Bad.java".to_string(),
                "class Bad { String s = \"é€\"; int x = ; int y = ; }".to_string(),
            ),
        ];
        let lines = run_over(&files);
        assert_eq!(lines.len(), 1, "{lines:?}");
        let source = &files[1].1;
        let expected = source.find("= ;").unwrap() + 2;
        let fields: Vec<_> = lines[0].split('\t').collect();
        assert_eq!(fields[0], "java/Bad.java");
        assert_eq!(fields[1], expected.to_string());
        assert!(fields[2].starts_with("compiler.err."), "{lines:?}");
    }

    #[test]
    fn parses_tool_lines() {
        let rejected =
            parse_rejections("java/A.java\t29\tcompiler.err.expected\njava/B.java\t-\tk\n")
                .unwrap();
        assert_eq!(rejected.len(), 2);
        assert_eq!(rejected[0].path, "java/A.java");
        assert_eq!(rejected[0].position, Some(29));
        assert_eq!(rejected[0].key, "compiler.err.expected");
        assert_eq!(rejected[1].position, None);
    }

    #[test]
    fn rejects_malformed_tool_lines() {
        assert!(parse_rejections("java/A.java\t29\n").is_err());
        assert!(parse_rejections("java/A.java\tx\tk\n").is_err());
    }
}

mod toolchains {
    use std::path::PathBuf;
    use vlie_source_conformance_corpus::corpus::toolchains::{
        JDK_MAJORS, Jdk, Merged, first_installed, first_installed_gradle, merge,
    };

    fn jdks() -> Vec<Jdk> {
        vec![
            Jdk {
                major: 17,
                vendor: "temurin",
                home: PathBuf::from("/m/17"),
            },
            Jdk {
                major: 21,
                vendor: "temurin",
                home: PathBuf::from("/m/21"),
            },
        ]
    }

    /// REQ-7053, BUG-0988: a major the first vendor can't install comes from
    /// the next, as JDK 8 comes from Zulu on macOS on Apple silicon, where
    /// Temurin builds none.
    #[test]
    fn a_major_the_first_vendor_lacks_comes_from_the_next() {
        let mut tried = Vec::new();
        let vendor = first_installed(8, |tool| {
            tried.push(tool.to_string());
            tool != "java@temurin-8"
        });
        assert_eq!(vendor, Some("zulu"));
        assert_eq!(tried, ["java@temurin-8", "java@zulu-8"]);
        assert_eq!(first_installed(17, |_| true), Some("temurin"));
        assert_eq!(first_installed(9, |_| false), None);
    }

    /// REQ-7053, BUG-0988: each entry names the vendor its JDK came from, so
    /// a build that asks for a vendor matches only the JDK that has it.
    #[test]
    fn an_entry_names_its_jdks_vendor() {
        let zulu = [Jdk {
            major: 8,
            vendor: "zulu",
            home: PathBuf::from("/m/8"),
        }];
        let merged = merge(None, &zulu, |_| true).unwrap();
        assert!(
            merged
                .text
                .contains("<provides><version>8</version><vendor>zulu</vendor></provides>"),
            "{}",
            merged.text
        );
    }

    /// REQ-7053, BUG-0988: the versions installed cover every version a
    /// corpus build's toolchain asks for, as measured on the corpus at the
    /// commits `projects.rs` pins: 8 (httpcomponents-client,
    /// httpcomponents-core, reactor-core), 11 (pcap4j's `[9,12)`,
    /// concurrency-limits, testcontainers-java), 24 (error-prone's compiler,
    /// junit-pioneer) and the rest.
    #[test]
    fn every_version_a_corpus_build_asks_for_is_installed() {
        for major in [8, 11, 17, 21, 24, 25, 26, 27] {
            assert!(JDK_MAJORS.contains(&major), "{major} is missing");
        }
    }

    fn versions(merged: &Merged) -> Vec<u32> {
        merged.added.iter().map(|j| j.major).collect()
    }

    #[test]
    fn a_missing_file_is_written_with_every_jdk() {
        let merged = merge(None, &jdks(), |_| true).unwrap();
        assert_eq!(versions(&merged), [17, 21]);
        let doc = roxmltree::Document::parse(&merged.text).unwrap();
        let homes: Vec<&str> = doc
            .descendants()
            .filter(|n| n.has_tag_name("jdkHome"))
            .filter_map(|n| n.text())
            .collect();
        assert_eq!(homes, ["/m/17", "/m/21"]);
    }

    /// A version the user already names with a JDK that exists keeps the
    /// user's entry alone, and the user's other content stays byte for byte.
    #[test]
    fn a_users_entry_for_a_version_is_kept_and_not_duplicated() {
        let user = "<?xml version=\"1.0\"?>\n<!-- mine -->\n<toolchains xmlns=\"http://maven.apache.org/TOOLCHAINS/1.1.0\">\n  <toolchain>\n    <type>jdk</type>\n    <provides><version>17</version><vendor>zulu</vendor></provides>\n    <configuration><jdkHome>/opt/zulu17</jdkHome></configuration>\n  </toolchain>\n  <toolchain><type>netbeans</type></toolchain>\n</toolchains>\n";
        let merged = merge(Some(user), &jdks(), |_| true).unwrap();
        assert_eq!(versions(&merged), [21]);
        assert!(!merged.text.contains("/m/17"));
        let added = "\n  <toolchain>\n    <type>jdk</type>\n    <provides><version>21</version><vendor>temurin</vendor></provides>\n    <configuration><jdkHome>/m/21</jdkHome></configuration>\n  </toolchain>\n";
        assert_eq!(merged.text.replacen(added, "", 1), user);
    }

    /// An entry whose JDK is gone is kept, reported, and shadowed by a new
    /// entry placed before it, because Maven takes the first match.
    #[test]
    fn a_stale_entry_is_reported_and_shadowed() {
        let user = "<toolchains><toolchain><type>jdk</type><provides><version>21</version></provides><configuration><jdkHome>/gone/21</jdkHome></configuration></toolchain></toolchains>";
        let merged = merge(Some(user), &jdks(), |p| !p.starts_with("/gone")).unwrap();
        assert_eq!(versions(&merged), [17, 21]);
        assert_eq!(merged.stale, [("21".to_string(), "/gone/21".to_string())]);
        assert!(merged.text.contains("/gone/21"));
        assert!(merged.text.find("/m/21").unwrap() < merged.text.find("/gone/21").unwrap());
    }

    #[test]
    fn a_file_naming_every_version_is_left_unchanged() {
        let user = "<toolchains>\n<toolchain><type>jdk</type><provides><version>17</version></provides><configuration><jdkHome>/a</jdkHome></configuration></toolchain>\n<toolchain><type>jdk</type><provides><version>21</version></provides><configuration><jdkHome>/b</jdkHome></configuration></toolchain>\n</toolchains>\n";
        let merged = merge(Some(user), &jdks(), |_| true).unwrap();
        assert!(merged.added.is_empty());
        assert_eq!(merged.text, user);
    }

    #[test]
    fn an_empty_element_gets_children() {
        let merged = merge(Some("<toolchains/>\n"), &jdks(), |_| true).unwrap();
        let doc = roxmltree::Document::parse(&merged.text).unwrap();
        assert_eq!(
            doc.root_element()
                .children()
                .filter(|n| n.has_tag_name("toolchain"))
                .count(),
            2
        );
    }

    /// The start tag ends at its own `>`, not at one inside an attribute, and
    /// an empty element closes with the name it opened with.
    #[test]
    fn entries_go_after_the_whole_start_tag() {
        for user in [
            "<toolchains note=\"a>b\">\r\n</toolchains>\r\n",
            "<toolchains note='a>b'/>",
            "<t:toolchains xmlns:t=\"urn:t\"/>",
            "<!-- <toolchains> -->\n<toolchains\n  a=\"/\" ></toolchains>",
        ] {
            let merged = merge(Some(user), &jdks(), |_| true).unwrap();
            let doc = roxmltree::Document::parse(&merged.text)
                .unwrap_or_else(|e| panic!("{user}: {e}\n{}", merged.text));
            let root = doc.root_element();
            let added = root.children().filter(|n| n.has_tag_name("toolchain"));
            assert_eq!(added.count(), 2, "{}", merged.text);
            let before = roxmltree::Document::parse(user).unwrap();
            let attributes = |node: roxmltree::Node<'_, '_>| -> Vec<String> {
                node.attributes().map(|a| a.value().to_string()).collect()
            };
            assert_eq!(attributes(root), attributes(before.root_element()));
        }
    }

    /// A comment inside a value doesn't hide the entry that holds it.
    #[test]
    fn a_commented_entry_still_provides_its_version() {
        let user = "<toolchains><toolchain><type><!-- t -->jdk</type><provides><version><!-- LTS --> 17 </version></provides><configuration><jdkHome><!-- h -->/opt/17</jdkHome></configuration></toolchain></toolchains>";
        let merged = merge(Some(user), &jdks(), |_| true).unwrap();
        assert_eq!(versions(&merged), [21]);
    }

    #[test]
    fn a_file_that_is_no_toolchains_file_is_refused() {
        assert!(merge(Some("<settings/>"), &jdks(), |_| true).is_err());
        assert!(merge(Some("<toolchains>"), &jdks(), |_| true).is_err());
    }

    /// REQ-7053: Gradle 8.14.2 is tried first through mise and falls back to
    /// `gradle@8` when the pinned patch cannot be installed.
    #[test]
    fn gradle_8_toolchain_tries_pinned_version_then_major_fallback() {
        let mut tried = Vec::new();
        let chosen = first_installed_gradle(|tool| {
            tried.push(tool.to_string());
            tool != "gradle@8.14.2"
        });
        assert_eq!(chosen, Some("gradle@8"));
        assert_eq!(tried, ["gradle@8.14.2", "gradle@8"]);
        assert_eq!(first_installed_gradle(|_| true), Some("gradle@8.14.2"));
        assert_eq!(first_installed_gradle(|_| false), None);
    }
}

mod detached_completion {
    use clap::Parser;
    use std::process::ExitCode;
    use vlie_source_conformance_corpus::cli::{Cli, Command, finish_check_corpus};

    #[test]
    fn detached_completion_records_every_status() {
        let Command::CheckCorpus(args) =
            Cli::parse_from(["vlie-corpus", "check-corpus", "--detached-child"]).command
        else {
            panic!("expected check-corpus");
        };
        for (result, code) in [
            (Ok(0), 0),
            (Ok(1), 1),
            (Ok(2), 2),
            (Err(anyhow::anyhow!("failed")), 1),
        ] {
            let mut log = Vec::new();
            assert_eq!(
                finish_check_corpus(&args, result, &mut log).unwrap(),
                ExitCode::from(code)
            );
            assert!(
                String::from_utf8(log)
                    .unwrap()
                    .ends_with(&format!("check-corpus exit: {code}\n"))
            );
        }
    }
}
