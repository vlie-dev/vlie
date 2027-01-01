// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_project_model::config::InvalidSetting;
use vlie_project_model::config::{Config, ConfigError, parse};

fn parse_str(content: &str) -> Result<Config, ConfigError> {
    parse(content, Path::new(".vlie.toml"))
}

#[test]
fn compiler_options_normalize_in_order() {
    let config = parse_str(
        r#"
        [compiler.java]
        preview = true
        nowarn = true
        werror = true
        lint = ["all", "-serial"]
        doclint = ["all/private", "-missing"]
        args = ["-Xlint:serial", "-XDfind=diamond,-local", "-XDforcePreview"]
        [compiler.kotlin]
        extra_warnings = true
        progressive = true
        nowarn = true
        werror = true
        args = ["-XXLanguage:+ContextParameters", "-XXLanguage:-ContextParameters"]
    "#,
    )
    .unwrap();
    assert_eq!(
        config.compiler.java.effective_args(),
        [
            "--enable-preview",
            "-nowarn",
            "-Werror",
            "-Xlint:all,-serial",
            "-Xdoclint:all/private,-missing",
            "-Xlint:serial",
            "-XDfind=diamond,-local",
            "-XDforcePreview"
        ]
    );
    assert_eq!(
        config.compiler.kotlin.effective_args(),
        [
            "-Wextra",
            "-progressive",
            "-nowarn",
            "-Werror",
            "-XXLanguage:+ContextParameters",
            "-XXLanguage:-ContextParameters"
        ]
    );
}

#[test]
fn compiler_options_default_to_no_flags() {
    for text in [
        "",
        "[compiler]",
        "[compiler.java]",
        "[compiler.kotlin]",
        "[compiler.java]\npreview = false\nlint = []\ndoclint = []\n[compiler.kotlin]\nextra_warnings = false",
    ] {
        let config = parse_str(text).unwrap();
        assert!(config.compiler.java.effective_args().is_empty(), "{text}");
        assert!(config.compiler.kotlin.effective_args().is_empty(), "{text}");
    }
}

#[test]
fn compiler_options_reject_non_analysis_flags() {
    for (text, key) in [
        (
            "[compiler.java]\nargs = ['-classpath', 'lib']",
            "compiler.java.args",
        ),
        (
            "[compiler.java]\nargs = ['--release=21']",
            "compiler.java.args",
        ),
        (
            "[compiler.java]\nargs = ['-processorpath']",
            "compiler.java.args",
        ),
        (
            "[compiler.java]\nargs = ['-XDanything']",
            "compiler.java.args",
        ),
        ("[compiler.java]\nlint = ['-d /tmp']", "compiler.java.lint"),
        ("[compiler.java]\ndoclint = ['']", "compiler.java.doclint"),
        ("[compiler.kotlin]\nargs = ['-d']", "compiler.kotlin.args"),
        (
            "[compiler.kotlin]\nargs = ['-XXLanguage:ContextParameters']",
            "compiler.kotlin.args",
        ),
        (
            "[compiler.kotlin]\nargs = ['-XXLanguage:+-']",
            "compiler.kotlin.args",
        ),
        (
            "[compiler.kotlin]\nargs = ['-Xplugin=plugin.jar']",
            "compiler.kotlin.args",
        ),
    ] {
        let error = parse_str(text).unwrap_err();
        assert!(
            matches!(error, ConfigError::Invalid {
            setting: InvalidSetting::InvalidCompilerOption { key: actual, .. }, ..
        } if actual == key),
            "{text}"
        );
        assert!(
            parse_str(text).unwrap_err().to_string().contains(key),
            "{text}"
        );
    }
}

#[test]
fn compiler_options_reject_wrong_types_with_full_keys() {
    for (text, key, expected) in [
        ("compiler = 1", "compiler", "a table"),
        ("[compiler]\njava = false", "compiler.java", "a table"),
        ("[compiler]\nkotlin = []", "compiler.kotlin", "a table"),
        (
            "[compiler.java]\npreview = 'true'",
            "compiler.java.preview",
            "a boolean",
        ),
        (
            "[compiler.java]\nnowarn = 0",
            "compiler.java.nowarn",
            "a boolean",
        ),
        (
            "[compiler.java]\nwerror = []",
            "compiler.java.werror",
            "a boolean",
        ),
        (
            "[compiler.java]\nlint = true",
            "compiler.java.lint",
            "an array of strings",
        ),
        (
            "[compiler.java]\nargs = [\n  '-Werror',\n  1,\n]",
            "compiler.java.args",
            "an array of strings",
        ),
        (
            "[compiler.java]\nlint = [\n  'all',\n  false,\n]",
            "compiler.java.lint",
            "an array of strings",
        ),
        (
            "[compiler.java]\ndoclint = [\n  'all',\n  1,\n]",
            "compiler.java.doclint",
            "an array of strings",
        ),
        (
            "[compiler.kotlin]\nargs = [\n  '-Wextra',\n  1,\n]",
            "compiler.kotlin.args",
            "an array of strings",
        ),
        (
            "[compiler.kotlin]\nprogressive = 1",
            "compiler.kotlin.progressive",
            "a boolean",
        ),
        (
            "[compiler.kotlin]\nextra_warnings = 'yes'",
            "compiler.kotlin.extra_warnings",
            "a boolean",
        ),
        (
            "[compiler.kotlin]\nnowarn = 1",
            "compiler.kotlin.nowarn",
            "a boolean",
        ),
        (
            "[compiler.kotlin]\nwerror = 'yes'",
            "compiler.kotlin.werror",
            "a boolean",
        ),
    ] {
        let document: toml::Value = toml::from_str(text).unwrap();
        let raw_value = key
            .split('.')
            .fold(&document, |value, field| value.get(field).unwrap())
            .to_string();
        let error = parse_str(text).unwrap_err();
        assert!(
            matches!(&error, ConfigError::Invalid {
            setting: InvalidSetting::InvalidCompilerType { key: actual, expected: actual_type, raw }, path,
        } if *actual == key && *actual_type == expected && raw == &raw_value && path == Path::new(".vlie.toml")),
            "{text}: {error}"
        );
        assert!(error.to_string().contains(key), "{text}: {error}");
    }
}

#[test]
fn compiler_options_ignore_unknown_fields() {
    let config = parse_str(
        r#"
        [compiler]
        unknown = true
        [compiler.java]
        unknown = [1, false]
        preview = true
        [compiler.kotlin]
        unknown = { value = 42 }
        progressive = true
        [compiler.other]
        args = [1]
    "#,
    )
    .unwrap();
    assert_eq!(config.compiler.java.effective_args(), ["--enable-preview"]);
    assert_eq!(config.compiler.kotlin.effective_args(), ["-progressive"]);
}
