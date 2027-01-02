// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{JavaVersion, KotlinVersion};
use vlie_diagnostics::{Category, DiagnosticGroup, DiagnosticKind, Severity};
use vlie_gold::annotations::Expectation;
use vlie_gold::header::{CstMode, FixtureHeader};

fn at(code: &str, line: usize, column: usize) -> Expectation {
    Expectation {
        code: code.to_string(),
        line,
        column: Some(column),
        condition: None,
    }
}

#[test]
fn a_fixture_without_a_header_parses_to_the_empty_header() {
    let header = FixtureHeader::parse("class A {}\n").unwrap();
    assert_eq!(header, FixtureHeader::default());
}

#[test]
fn cst_header_selects_one_or_both_parse_modes() {
    for (value, mode) in [
        ("full", CstMode::Full),
        ("diet", CstMode::Diet),
        ("both", CstMode::Both),
    ] {
        let header = FixtureHeader::parse(&format!("//! cst: {value}\n")).unwrap();
        assert_eq!(header.cst, Some(mode));
    }
    assert!(FixtureHeader::parse("//! cst: fast\n").is_err());
    assert!(FixtureHeader::parse("//! cst: full\n//! cst: diet\n").is_err());
}

#[test]
fn positions_add_up_across_lines_and_sort() {
    let source = "//! at: J21006@4:9, J21006@2:3\n//! at: J05002@1:1\nclass A {}\n";
    let header = FixtureHeader::parse(source).unwrap();
    assert_eq!(
        header.at,
        vec![at("J05002", 1, 1), at("J21006", 2, 3), at("J21006", 4, 9)]
    );
    assert_eq!(header.line_count, 2);
}

#[test]
fn tests_names_a_code_and_condition() {
    let header =
        FixtureHeader::parse("//! tests: J05002 same-name-in-different-bodies\n//! expect: none\n")
            .unwrap();
    assert_eq!(
        header.tests,
        vec![(
            "J05002".to_string(),
            "same-name-in-different-bodies".to_string()
        )]
    );
}

#[test]
fn enable_names_default_off_diagnostics_once() {
    let header = FixtureHeader::parse("//! enable: J50002, K29001 J50002\nclass A {}\n").unwrap();
    assert_eq!(
        header.enable,
        [
            DiagnosticKind::UnusedLocalVariable,
            DiagnosticKind::KUnusedVariable
        ]
    );
}

#[test]
fn enable_rejects_codes_it_cant_turn_on() {
    for code in ["J50999", "J50001", "J08001", "J29001"] {
        let source = format!("//! enable: {code}\nclass A {{}}\n");
        assert!(FixtureHeader::parse(&source).is_err(), "{code}");
    }
}

#[test]
fn disable_names_configurable_diagnostics_once() {
    let header = FixtureHeader::parse("//! disable: K46001, K29001 K46001\n").unwrap();
    assert_eq!(
        header.disable,
        [
            DiagnosticKind::KPlatformTypeCoercion,
            DiagnosticKind::KUnusedVariable
        ]
    );
    for source in [
        "//! disable: K46999\n",
        "//! disable: K24001\n",
        "//! enable: K29001\n//! disable: K29001\n",
    ] {
        assert!(FixtureHeader::parse(source).is_err(), "{source}");
    }
}

#[test]
fn lint_headers_state_settings_by_path() {
    let header = FixtureHeader::parse(
        "//! lint-exclude: gen/** **/Old.java\n\
         //! lint-override: src/test/** unused=off unused-code=hint J50002=warning\n\
         //! lint-override: src/** J50002=off\nclass A {}\n",
    )
    .unwrap();
    assert_eq!(header.lint_exclude, ["gen/**", "**/Old.java"]);
    let [test, all] = &header.lint_overrides[..] else {
        panic!("{:?}", header.lint_overrides);
    };
    let unused = DiagnosticGroup::parse("unused").unwrap();
    assert_eq!(test.levels.groups, [(unused, None)].into());
    assert_eq!(
        test.levels.categories,
        [(Category::UnusedCode, Some(Severity::Hint))].into()
    );
    let code = "J50002".to_string();
    assert_eq!(
        test.levels.rules,
        [(code.clone(), Some(Severity::Warning))].into()
    );
    assert_eq!(all.levels.rules, [(code, None)].into());
    assert_eq!(
        header.path_lints().settings_for("a/Old.java"),
        vlie_diagnostics::PathSettings::Excluded
    );
}

#[test]
fn lint_headers_reject_what_names_nothing() {
    for line in [
        "lint-exclude: a[",
        "lint-override: a/**",
        "lint-override: a/** J50001",
        "lint-override: a/** J50001=loud",
        "lint-override: a/** nothing=off",
        "lint-override: a/** J08001=off",
    ] {
        let source = format!("//! {line}\nclass A {{}}\n");
        assert!(FixtureHeader::parse(&source).is_err(), "{line}");
    }
}

#[test]
fn expect_none_states_no_diagnostic() {
    let header = FixtureHeader::parse("//! expect: none\nclass A {}\n").unwrap();
    assert!(header.expect_none);
}

#[test]
fn kotlin_features_are_separate_from_javac_options() {
    let header = FixtureHeader::parse(
        "//! options: -XXLanguage:+ForbidParenthesizedLhsInAssignments -nowarn\n",
    )
    .unwrap();
    assert_eq!(header.options, ["-nowarn"]);
    assert_eq!(
        header.kotlin_args,
        ["-XXLanguage:+ForbidParenthesizedLhsInAssignments"]
    );
    for invalid in ["+Unknown", "ForbidParenthesizedLhsInAssignments", "-"] {
        assert!(FixtureHeader::parse(&format!("//! options: -XXLanguage:{invalid}")).is_err());
    }
}

#[test]
fn test_modules_names_build_modules() {
    let header = FixtureHeader::parse("//! test-modules: :a-test, :b-test\n").unwrap();
    assert_eq!(header.test_modules, [":a-test", ":b-test"]);
    let error = FixtureHeader::parse("//! test-modules: test\n").unwrap_err();
    assert!(error.message.contains("names build modules"), "{error}");
}

#[test]
fn no_stdlib_modules_names_modules() {
    let header = FixtureHeader::parse("//! no-stdlib-modules: commonMain, commonTest\n").unwrap();
    assert_eq!(header.no_stdlib_modules, ["commonMain", "commonTest"]);
    assert!(FixtureHeader::parse("//! no-stdlib-modules:\n").is_err());
}

#[test]
fn kotlin_output_names_module_and_archive() {
    let header =
        FixtureHeader::parse("//! kotlin-output: jvm Main.jar\n//! kotlin-output: jvm Test.jar\n")
            .unwrap();
    assert_eq!(
        header.kotlin_outputs,
        [
            ("jvm".to_string(), "Main.jar".to_string()),
            ("jvm".to_string(), "Test.jar".to_string())
        ]
    );
    for value in [
        "jvm",
        "jvm Main",
        "jvm classpath/Main.jar",
        "jvm Main.jar spare",
        "jvm Main.jar\n//! kotlin-output: other Main.jar",
    ] {
        assert!(FixtureHeader::parse(&format!("//! kotlin-output: {value}\n")).is_err());
    }
}

#[test]
fn kotlin_module_name_is_an_explicit_compilation_input() {
    let header = FixtureHeader::parse("//! kotlin-module-name: core-lib\n").unwrap();
    assert_eq!(header.kotlin_module_name.as_deref(), Some("core-lib"));
    assert!(header.options.is_empty());
    assert!(FixtureHeader::parse("//! kotlin-module-name:\n").is_err());
    assert!(
        FixtureHeader::parse("//! kotlin-module-name: core\n//! kotlin-module-name: lib\n")
            .is_err()
    );
}

#[test]
fn kotlin_compiler_names_one_release() {
    let header = FixtureHeader::parse("//! kotlin-compiler: 2.4.20\n").unwrap();
    assert_eq!(header.kotlin_compiler.as_deref(), Some("2.4.20"));
    assert!(FixtureHeader::parse("//! kotlin-compiler: newest\n").is_err());
    assert!(
        FixtureHeader::parse("//! kotlin-compiler: 2.4.20\n//! kotlin-compiler: 2.4.21\n").is_err()
    );
}

#[test]
fn wextra_is_a_kotlin_argument() {
    let header = FixtureHeader::parse("//! options: -Wextra -nowarn\n").unwrap();
    assert_eq!(header.options, ["-nowarn"]);
    assert_eq!(header.kotlin_args, ["-Wextra"]);
}

#[test]
fn javac_deprecation_warnunchecked_and_jsr305_annotations_options_are_accepted() {
    let header = FixtureHeader::parse(
        "//! options: -deprecation -warnunchecked -Xjsr305-annotations=strict,under-migration:warn\n",
    )
    .unwrap();
    assert_eq!(header.options, ["-deprecation", "-warnunchecked"]);
    assert_eq!(
        header.kotlin_args,
        ["-Xjsr305-annotations=strict,under-migration:warn"]
    );
}

#[test]
fn levels_verdicts_and_origin_are_read() {
    let source = "//! release: 17\n//! language-version: 2.1\n//! verdict: javac 25.0.5 reject h=00 compiler.err.expected@3:5\n//! from: upstream/T.java\n";
    let header = FixtureHeader::parse(source).unwrap();
    assert_eq!(header.release, Some(JavaVersion(17)));
    assert_eq!(header.language_version, Some(KotlinVersion::new(2, 1)));
    let verdict = header.verdict.unwrap();
    assert!(!verdict.accepts);
    assert_eq!(verdict.diagnostics[0].key, "compiler.err.expected");
    assert_eq!(verdict.diagnostics[0].line, 3);
    assert_eq!(header.from.as_deref(), Some("upstream/T.java"));
}

#[test]
fn varies_records_a_nonempty_description_once() {
    let header = FixtureHeader::parse("//! varies: nested generic receiver\n").unwrap();
    assert_eq!(header.varies.as_deref(), Some("nested generic receiver"));
    assert!(FixtureHeader::parse("//! varies:\n").is_err());
    assert!(FixtureHeader::parse("//! varies: a\n//! varies: b\n").is_err());
}

#[test]
fn a_header_ends_at_the_first_other_line() {
    let source = "class A {}\n//! expect: none\n";
    assert!(!FixtureHeader::parse(source).unwrap().expect_none);
}

#[test]
fn a_key_that_states_nothing_is_rejected() {
    for key in [
        "expect",
        "at",
        "tests",
        "cst",
        "release",
        "source",
        "preview",
        "language-version",
        "api-version",
        "kotlin-compiler",
        "kotlin-module-name",
        "verdict",
        "types",
        "from",
        "varies",
        "class-output",
        "module-source-path",
        "xlint",
        "workspace-classpath",
        "compilation",
        "enable",
        "disable",
        "lint-exclude",
        "lint-override",
        "processors",
        "options",
        "module-options",
        "test-modules",
        "no-stdlib-modules",
        "kotlin-output",
    ] {
        for value in ["", " ", " , ,"] {
            let source = format!("//! {key}:{value}\nclass A {{}}\n");
            assert!(FixtureHeader::parse(&source).is_err(), "{source:?}");
        }
    }
    assert!(FixtureHeader::parse("//! module-options: :app\n").is_err());
}

#[test]
fn a_repeated_single_valued_key_is_rejected() {
    for line in [
        "expect: none",
        "preview: true",
        "class-output: none",
        "module-source-path: none",
        "types: recorded",
        "workspace-classpath: no-jdk",
        "from: upstream/T.java",
    ] {
        let once = format!("//! {line}\n");
        assert!(FixtureHeader::parse(&once).is_ok(), "{once:?}");
        let error = FixtureHeader::parse(&once.repeat(2)).unwrap_err();
        assert_eq!(error.line, 2, "{line}: {error}");
    }
}

#[test]
fn an_unknown_classpath_fault_names_the_known_ones() {
    let error = FixtureHeader::parse("//! workspace-classpath: missing\n").unwrap_err();
    assert!(error.message.contains("`no-stdlib`"), "{error}");
}

#[test]
fn malformed_lines_are_rejected_with_their_line() {
    for (source, line) in [
        ("//! expect: J21006@1:1\n", 1),
        ("//! at: J21006\n", 1),
        ("//! at: J99999@1:1\n", 1),
        ("//! at: J21006@0:1\n", 1),
        ("//! release: seventeen\n", 1),
        ("//! release: 17\n//! release: 21\n", 2),
        ("//! verdict: javac 25.0.5 maybe h=00\n", 1),
        (
            "//! verdict: javac 25.0.5 accept h=00\n//! verdict: javac 25.0.5 accept h=00\n",
            2,
        ),
        ("//! expected: none\n", 1),
        ("//! no colon\n", 1),
    ] {
        let error = FixtureHeader::parse(source).unwrap_err();
        assert_eq!(error.line, line, "{source:?}: {error}");
    }
}

#[test]
fn processor_header_names_a_loaded_bundled_extension() {
    let source = "//! processors: lombok\nclass C {}\n";
    let header = FixtureHeader::parse(source).unwrap();
    assert_eq!(header.processors, ["lombok"]);
    let error = FixtureHeader::parse("//! processors: lombok,unknown\n").unwrap_err();
    assert_eq!(error.line, 1);
    assert!(
        error
            .message
            .contains("no bundled extension has the id \"unknown\"")
    );
}
