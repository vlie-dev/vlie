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
