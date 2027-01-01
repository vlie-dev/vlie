// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compiler analysis option parsing and normalization.

use super::InvalidSetting;

/// Compiler analysis options from the `[compiler]` table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompilerSection {
    /// Java analysis options.
    pub java: JavaCompilerConfig,
    /// Kotlin analysis options.
    pub kotlin: KotlinCompilerConfig,
}

/// Java analysis options from `[compiler.java]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JavaCompilerConfig {
    /// Raw analysis flags appended after the typed flags.
    pub args: Vec<String>,
    /// Emits `--enable-preview` for `Some(true)`.
    /// `Some(false)` emits nothing and leaves synced flags intact.
    pub preview: Option<bool>,
    /// Emits `-nowarn` for `Some(true)`.
    /// `Some(false)` emits nothing and leaves synced flags intact.
    pub nowarn: Option<bool>,
    /// Emits `-Werror` for `Some(true)`.
    /// `Some(false)` emits nothing and leaves synced flags intact.
    pub werror: Option<bool>,
    /// Groups joined into `-Xlint:<groups>` when nonempty.
    pub lint: Option<Vec<String>>,
    /// Groups joined into `-Xdoclint:<groups>` when nonempty.
    pub doclint: Option<Vec<String>>,
}

impl JavaCompilerConfig {
    /// Typed options followed by the raw arguments.
    pub fn effective_args(&self) -> Vec<String> {
        let mut args = enabled_flags([
            (self.preview, "--enable-preview"),
            (self.nowarn, "-nowarn"),
            (self.werror, "-Werror"),
        ]);
        for (groups, flag) in [(&self.lint, "-Xlint"), (&self.doclint, "-Xdoclint")] {
            if let Some(groups) = groups.as_ref().filter(|groups| !groups.is_empty()) {
                args.push(format!("{flag}:{}", groups.join(",")));
            }
        }
        args.extend(self.args.iter().cloned());
        args
    }
}

/// Kotlin analysis options from `[compiler.kotlin]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KotlinCompilerConfig {
    /// Raw analysis flags appended after the typed flags.
    pub args: Vec<String>,
    /// Emits `-Wextra` for `Some(true)`.
    /// `Some(false)` emits nothing and leaves synced flags intact.
    pub extra_warnings: Option<bool>,
    /// Emits `-progressive` for `Some(true)`.
    /// `Some(false)` emits nothing and leaves synced flags intact.
    pub progressive: Option<bool>,
    /// Emits `-nowarn` for `Some(true)`.
    /// `Some(false)` emits nothing and leaves synced flags intact.
    pub nowarn: Option<bool>,
    /// Emits `-Werror` for `Some(true)`.
    /// `Some(false)` emits nothing and leaves synced flags intact.
    pub werror: Option<bool>,
}

impl KotlinCompilerConfig {
    /// Typed options followed by the raw arguments.
    pub fn effective_args(&self) -> Vec<String> {
        let mut args = enabled_flags([
            (self.extra_warnings, "-Wextra"),
            (self.progressive, "-progressive"),
            (self.nowarn, "-nowarn"),
            (self.werror, "-Werror"),
        ]);
        args.extend(self.args.iter().cloned());
        args
    }
}

fn enabled_flags<const N: usize>(flags: [(Option<bool>, &str); N]) -> Vec<String> {
    flags
        .into_iter()
        .filter(|(enabled, _)| *enabled == Some(true))
        .map(|(_, flag)| flag.to_owned())
        .collect()
}

fn option_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn lint_group(group: &str) -> bool {
    option_name(group.strip_prefix('-').unwrap_or(group))
}

fn doclint_group(group: &str) -> bool {
    match group.split_once('/') {
        Some((group, access)) => {
            lint_group(group) && matches!(access, "public" | "protected" | "package" | "private")
        }
        None => lint_group(group),
    }
}

fn java_analysis_flag(arg: &str) -> bool {
    if matches!(
        arg,
        "--enable-preview"
            | "-nowarn"
            | "-Werror"
            | "-Xlint"
            | "-Xdoclint"
            | "-XDforcePreview"
            | "-XDuseBeforeDeclarationWarning"
            | "-XDwarnOnAccessToMembers"
    ) {
        return true;
    }
    if let Some(groups) = arg.strip_prefix("-Xlint:") {
        return groups.split(',').all(lint_group);
    }
    if let Some(groups) = arg.strip_prefix("-Xdoclint:") {
        return groups.split(',').all(doclint_group);
    }
    arg.strip_prefix("-XDfind=").is_some_and(|modes| {
        modes.split(',').all(|mode| {
            matches!(
                mode.strip_prefix('-').unwrap_or(mode),
                "all" | "diamond" | "lambda" | "method" | "local"
            )
        })
    })
}

fn kotlin_analysis_flag(arg: &str) -> bool {
    matches!(arg, "-Wextra" | "-progressive" | "-nowarn" | "-Werror")
        || arg
            .strip_prefix("-XXLanguage:")
            .is_some_and(|feature| feature.strip_prefix(['+', '-']).is_some_and(option_name))
}

fn validate_options(
    key: &'static str,
    values: &[String],
    allowed: impl Fn(&str) -> bool,
) -> Result<(), InvalidSetting> {
    if let Some(value) = values.iter().find(|value| !allowed(value)) {
        return Err(InvalidSetting::InvalidCompilerOption {
            key,
            value: value.clone(),
        });
    }
    Ok(())
}

impl CompilerSection {
    fn validate(&self) -> Result<(), InvalidSetting> {
        validate_options("compiler.java.args", &self.java.args, java_analysis_flag)?;
        validate_options(
            "compiler.java.lint",
            self.java.lint.as_deref().unwrap_or_default(),
            lint_group,
        )?;
        validate_options(
            "compiler.java.doclint",
            self.java.doclint.as_deref().unwrap_or_default(),
            doclint_group,
        )?;
        validate_options(
            "compiler.kotlin.args",
            &self.kotlin.args,
            kotlin_analysis_flag,
        )
    }
}

/// Parse and validate the compiler table while retaining complete keys in
/// errors, including errors inside arrays spanning multiple lines.
pub(super) fn parse_section(
    value: Option<&toml::Value>,
) -> Result<CompilerSection, InvalidSetting> {
    let Some(table) = read_table(value, "compiler")? else {
        return Ok(CompilerSection::default());
    };
    let section = CompilerSection {
        java: parse_java(table.get("java"))?,
        kotlin: parse_kotlin(table.get("kotlin"))?,
    };
    section.validate()?;
    Ok(section)
}

fn parse_java(value: Option<&toml::Value>) -> Result<JavaCompilerConfig, InvalidSetting> {
    let Some(table) = read_table(value, "compiler.java")? else {
        return Ok(JavaCompilerConfig::default());
    };
    Ok(JavaCompilerConfig {
        args: read(table, "compiler.java.args", "an array of strings")?.unwrap_or_default(),
        preview: read(table, "compiler.java.preview", "a boolean")?,
        nowarn: read(table, "compiler.java.nowarn", "a boolean")?,
        werror: read(table, "compiler.java.werror", "a boolean")?,
        lint: read(table, "compiler.java.lint", "an array of strings")?,
        doclint: read(table, "compiler.java.doclint", "an array of strings")?,
    })
}

fn parse_kotlin(value: Option<&toml::Value>) -> Result<KotlinCompilerConfig, InvalidSetting> {
    let Some(table) = read_table(value, "compiler.kotlin")? else {
        return Ok(KotlinCompilerConfig::default());
    };
    Ok(KotlinCompilerConfig {
        args: read(table, "compiler.kotlin.args", "an array of strings")?.unwrap_or_default(),
        extra_warnings: read(table, "compiler.kotlin.extra_warnings", "a boolean")?,
        progressive: read(table, "compiler.kotlin.progressive", "a boolean")?,
        nowarn: read(table, "compiler.kotlin.nowarn", "a boolean")?,
        werror: read(table, "compiler.kotlin.werror", "a boolean")?,
    })
}

fn read_table<'a>(
    value: Option<&'a toml::Value>,
    key: &'static str,
) -> Result<Option<&'a toml::Table>, InvalidSetting> {
    value
        .map(|value| {
            value
                .as_table()
                .ok_or_else(|| invalid_type(key, value, "a table"))
        })
        .transpose()
}

fn read<T: serde::de::DeserializeOwned>(
    table: &toml::Table,
    key: &'static str,
    expected: &'static str,
) -> Result<Option<T>, InvalidSetting> {
    let field = key.rsplit('.').next().unwrap_or(key);
    table
        .get(field)
        .map(|value| {
            value
                .clone()
                .try_into()
                .map_err(|_| invalid_type(key, value, expected))
        })
        .transpose()
}

fn invalid_type(key: &'static str, value: &toml::Value, expected: &'static str) -> InvalidSetting {
    InvalidSetting::InvalidCompilerType {
        key,
        raw: value.to_string(),
        expected,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::{Config, ConfigError, parse};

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
}
