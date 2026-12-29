// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `.vlie.toml` parsing — Salsa-free config model.
//!
//! Parsing lives here (a Salsa-free crate) rather than in `vlie-workspace` or
//! the `vlie` binary crate; turning a parsed [`Config`] into Salsa inputs
//! (`DiagnosticsConfig`, `LanguageVersions`) is a separate, Salsa-aware step
//! left to callers. See
//! `project/specs/SPC-0770-vlie-toml-configuration.md`
//! for the full loading architecture and schema this module implements.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use vlie_config::sync::validate_workspace_relative_path;

use vlie_common::{
    DiagnosticKind, JavaVersion, KotlinVersion, ParseKotlinVersionError, RuleParamSpec,
};
pub use vlie_config::{DEFAULT_IDLE_TIMEOUT_SECS, DaemonConfig, LogLevel, UserConfig};

use crate::format::{FormatConfigError, FormatSection, parse_section};

mod lint;
mod refactor;
mod rules;
mod starlark;
mod sync;

pub use sync::{
    BazelSyncSection, BuildPropertyTool, GradleSyncSection, MavenSyncSection, SyncSection,
};
pub(crate) use sync::{load_sync, load_sync_from};

use lint::parse_setting;
pub use lint::{LintSection, RuleSetting};
pub use refactor::{ExtractLocalSection, RefactorSection, RenameSection};
pub use starlark::{
    MAX_SCRIPT_DEADLINE_SECONDS, MAX_SCRIPT_HEAP_MB, MAX_SCRIPT_TICKS, StarlarkSection,
};

/// Warning for daemon settings found in a workspace configuration.
pub const WORKSPACE_DAEMON_WARNING: &str =
    "[daemon] in workspace configuration is ignored; use the user config.toml";

/// The config file name searched for upward from a starting directory.
pub const CONFIG_FILE_NAME: &str = ".vlie.toml";

/// The newest `.vlie.toml` schema version this build reads. A file without
/// `schema_version` is version `1`, whatever this maximum is.
pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;

/// A fully parsed and validated `.vlie.toml`. Every field is optional at the
/// TOML level — a missing key means "no override," not a default value baked
/// in here; callers decide what a missing value falls back to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// The declared top-level `schema_version`; `None` when the file omits it,
    /// which means version `1`.
    pub schema_version: Option<u32>,
    pub project: ProjectSection,
    pub sync: SyncSection,
    pub lint: LintSection,
    pub analysis: AnalysisSection,
    pub compiler: CompilerSection,
    pub extensions: ExtensionsSection,
    pub starlark: StarlarkSection,
    pub format: FormatSection,
    /// Workspace refactoring configuration.
    pub refactor: RefactorSection,
    /// Whether this workspace attempted to set user-only daemon settings.
    pub daemon_ignored: bool,
}

/// Compiler analysis options from the `[compiler]` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct CompilerSection {
    pub java: JavaCompilerConfig,
    pub kotlin: KotlinCompilerConfig,
}

/// Java analysis options from `[compiler.java]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct JavaCompilerConfig {
    pub args: Vec<String>,
    pub preview: Option<bool>,
    pub nowarn: Option<bool>,
    pub werror: Option<bool>,
    pub lint: Option<Vec<String>>,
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct KotlinCompilerConfig {
    pub args: Vec<String>,
    pub extra_warnings: Option<bool>,
    pub progressive: Option<bool>,
    pub nowarn: Option<bool>,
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
    flags.into_iter()
        .filter(|(enabled, _)| *enabled == Some(true))
        .map(|(_, flag)| flag.to_owned())
        .collect()
}

fn option_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn lint_group(group: &str) -> bool {
    option_name(group.strip_prefix('-').unwrap_or(group))
}

fn doclint_group(group: &str) -> bool {
    match group.split_once('/') {
        Some((group, access)) => lint_group(group) && matches!(access, "public" | "protected" | "package" | "private"),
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
        || arg.strip_prefix("-XXLanguage:").is_some_and(|feature| {
            feature.strip_prefix(['+', '-']).is_some_and(option_name)
        })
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
        validate_options("compiler.kotlin.args", &self.kotlin.args, kotlin_analysis_flag)
    }
}

/// The `[extensions]` table (ADR-0686): the extension ids to run on every
/// Java file and those never to run, which wins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtensionsSection {
    pub enable: Vec<String>,
    pub disable: Vec<String>,
}

/// The `[analysis]` table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnalysisSection {
    /// Worker threads for analysis. `Some(0)` means auto-detect, which is also
    /// what a missing key falls back to — recorded distinctly so a repo can pin
    /// "auto" explicitly against an environment that sets something else.
    pub jobs: Option<usize>,
    /// Multiplier on every query's memoization capacity. Default 1.
    ///
    /// A batch check analyzes each file once, so a bigger cache buys memory
    /// rather than speed there — measured, not assumed. Raise it for a workload
    /// that revisits files, where an evicted memo is genuinely recomputed.
    pub memo_scale: Option<usize>,
    /// How many diet trees stay in memory before the least recently used is
    /// dropped. Default 1,024; `0` keeps every tree.
    ///
    /// A closed file keeps its item tree whatever this is, so the cap bounds
    /// the memory of closed files and costs only a reparse when a dropped
    /// tree is needed again (REQ-9897).
    pub diet_trees: Option<usize>,
    /// Language-server resident memory limit in MiB. Zero disables the RSS checks.
    pub memory_limit: Option<usize>,
}

/// The `[project]` table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectSection {
    pub java_version: Option<JavaVersion>,
    pub kotlin_version: Option<KotlinVersion>,
}

/// A configuration file that can't be used. Every variant names the file.
/// Unknown keys are not an error — see the module docs.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse {path}: {source}")]
    Toml {
        path: PathBuf,
        #[source]
        source: Box<toml::de::Error>,
    },
    /// The file is well-formed TOML, but Vlie rejects one of its values.
    #[error("{path}: {setting}")]
    Invalid {
        path: PathBuf,
        #[source]
        setting: InvalidSetting,
    },
}

impl ConfigError {
    fn invalid(path: &Path, setting: InvalidSetting) -> Self {
        Self::Invalid {
            path: path.to_path_buf(),
            setting,
        }
    }
}

/// A rejected `[project.*]`, `[lint.*]` or other value, apart from where it
/// was written: a `.vlie.toml` (see [`ConfigError::Invalid`]) or the caller's
/// own sync settings.
#[derive(Debug, thiserror::Error)]
pub enum InvalidSetting {
    #[error("invalid {key}: {value:?} is not an allowed compiler analysis option")]
    InvalidCompilerOption { key: &'static str, value: String },
    #[error("invalid [sync].{key}: {reason}")]
    InvalidSync {
        key: &'static str,
        reason: &'static str,
    },
    #[error("invalid [sync].bazel.targets pattern {pattern:?}: {reason}")]
    InvalidBazelTarget {
        pattern: String,
        reason: &'static str,
    },
    #[error(
        "unsupported schema_version {found}: this Vlie reads schema version {supported} and older; upgrade Vlie to use this file"
    )]
    UnsupportedSchemaVersion { found: u32, supported: u32 },
    #[error("invalid [project].kotlin_version {raw:?}: {source}")]
    InvalidKotlinVersion {
        raw: String,
        #[source]
        source: ParseKotlinVersionError,
    },
    #[error(
        "invalid [lint].severity {raw:?}: expected \"error\", \"warning\", \"information\", or \"hint\""
    )]
    InvalidGlobalSeverity { raw: String },
    #[error(
        "invalid [lint.groups] value {raw:?} for {group:?}: expected \"error\", \"warning\", \"information\", \"hint\", or \"off\""
    )]
    InvalidGroupSetting { group: String, raw: String },
    #[error("unknown category {slug:?} in [lint.categories]")]
    UnknownCategory { slug: String },
    #[error(
        "invalid [lint.categories] value {raw:?} for {slug:?}: expected \"error\", \"warning\", \"information\", \"hint\", or \"off\""
    )]
    InvalidCategorySetting { slug: String, raw: String },
    #[error(
        "invalid [lint.rules] value {raw:?} for {code:?}: expected \"error\", \"warning\", \"information\", \"hint\", \"off\", or a table"
    )]
    InvalidRuleSetting { code: String, raw: String },
    #[error(
        "invalid [lint.rules.{code:?}].level value {raw:?}: expected \"error\", \"warning\", \"information\", \"hint\", or \"off\""
    )]
    InvalidRuleLevel { code: String, raw: String },
    #[error("invalid [lint.rules.{code:?}] parameter {param:?}: {reason}")]
    InvalidRuleParam {
        code: String,
        param: String,
        reason: String,
    },
    #[error(
        "invalid extension id {id:?} in [extensions]: expected lowercase letters, digits, \"-\" and \"_\""
    )]
    InvalidExtensionId { id: String },
    #[error("invalid [starlark].{key} {value}: expected a number from 1 to {max}")]
    InvalidScriptBudget {
        key: &'static str,
        value: u64,
        max: u64,
    },
    #[error("invalid [starlark].rule_dirs entry {path:?}: {reason}")]
    InvalidRuleDir { path: String, reason: &'static str },
    #[error(transparent)]
    Format(#[from] FormatConfigError),
}

/// Only the version key, read before the rest of the file so that a newer file
/// whose known keys changed shape still reports its version.
#[derive(Debug, Deserialize, Default)]
struct RawSchemaProbe {
    schema_version: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
struct RawConfig {
    #[serde(default)]
    project: RawProjectSection,
    #[serde(default)]
    sync: SyncSection,
    #[serde(default)]
    lint: lint::RawLintSection,
    #[serde(default)]
    analysis: RawAnalysisSection,
    #[serde(default)]
    compiler: CompilerSection,
    #[serde(default)]
    extensions: RawExtensionsSection,
    #[serde(default)]
    starlark: starlark::RawStarlarkSection,
    #[serde(default)]
    format: Option<toml::Value>,
    daemon: Option<toml::Value>,
    #[serde(default)]
    refactor: RefactorSection,
}

#[derive(Debug, Deserialize, Default)]
struct RawExtensionsSection {
    #[serde(default)]
    enable: Vec<String>,
    #[serde(default)]
    disable: Vec<String>,
}

/// Whether `id` can name an extension: lowercase letters, digits, `-` and
/// `_`, as an extension's manifest requires.
fn is_extension_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

#[derive(Debug, Deserialize, Default)]
struct RawAnalysisSection {
    jobs: Option<usize>,
    memo_scale: Option<usize>,
    diet_trees: Option<usize>,
    memory_limit: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
struct RawProjectSection {
    java_version: Option<u8>,
    kotlin_version: Option<String>,
}

/// Read the schema before deserializing keys, even when only one table is needed.
fn read_schema_version(content: &str, path: &Path) -> Result<Option<u32>, ConfigError> {
    let schema_version = toml::from_str::<RawSchemaProbe>(content)
        .map_err(|source| ConfigError::Toml {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?
        .schema_version;
    if let Some(found) = schema_version
        && found > SUPPORTED_SCHEMA_VERSION
    {
        return Err(ConfigError::invalid(
            path,
            InvalidSetting::UnsupportedSchemaVersion {
                found,
                supported: SUPPORTED_SCHEMA_VERSION,
            },
        ));
    }
    Ok(schema_version)
}

/// Parses and validates the text of a `.vlie.toml` file. `path` is used only
/// to name the file in errors.
pub fn parse(content: &str, path: &Path) -> Result<Config, ConfigError> {
    parse_with_schema(content, path, |code| {
        DiagnosticKind::from_code(code).map(DiagnosticKind::params)
    })
}

fn parse_with_schema(
    content: &str,
    path: &Path,
    schema_lookup: impl Fn(&str) -> Option<&'static [RuleParamSpec]>,
) -> Result<Config, ConfigError> {
    let schema_version = read_schema_version(content, path)?;
    let raw: RawConfig = toml::from_str(content).map_err(|source| ConfigError::Toml {
        path: path.to_path_buf(),
        source: Box::new(source),
    })?;
    interpret(schema_version, raw, &schema_lookup)
        .map_err(|setting| ConfigError::invalid(path, setting))
}

/// Validates the values of a well-formed file. It does not know the file, so
/// that `parse_with_schema` names it for every rejection.
fn interpret(
    schema_version: Option<u32>,
    raw: RawConfig,
    schema_lookup: &impl Fn(&str) -> Option<&'static [RuleParamSpec]>,
) -> Result<Config, InvalidSetting> {
    let kotlin_version = raw
        .project
        .kotlin_version
        .map(|raw| {
            raw.parse::<KotlinVersion>()
                .map_err(|source| InvalidSetting::InvalidKotlinVersion { raw, source })
        })
        .transpose()?;

    let lint = lint::parse_section(raw.lint, schema_lookup)?;

    if let Some(id) = raw
        .extensions
        .enable
        .iter()
        .chain(&raw.extensions.disable)
        .find(|id| !is_extension_id(id))
    {
        return Err(InvalidSetting::InvalidExtensionId { id: id.clone() });
    }

    let starlark = starlark::parse_section(raw.starlark)?;
    let format = parse_section(raw.format.as_ref())?;

    raw.sync.validate()?;
    raw.compiler.validate()?;
    Ok(Config {
        sync: raw.sync,
        compiler: raw.compiler,
        daemon_ignored: raw.daemon.is_some(),
        refactor: raw.refactor,
        schema_version,
        format,
        starlark,
        extensions: ExtensionsSection {
            enable: raw.extensions.enable,
            disable: raw.extensions.disable,
        },
        project: ProjectSection {
            java_version: raw.project.java_version.map(JavaVersion),
            kotlin_version,
        },
        lint,
        analysis: AnalysisSection {
            jobs: raw.analysis.jobs,
            memo_scale: raw.analysis.memo_scale,
            diet_trees: raw.analysis.diet_trees,
            memory_limit: raw.analysis.memory_limit,
        },
    })
}

/// Reads and parses the project or user configuration at `path`.
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let mut config = parse(&read_config(path)?, path)?;
    if user_config_path()
        .is_some_and(|user| std::path::absolute(path).is_ok_and(|absolute| absolute == user))
    {
        config.daemon_ignored = false;
    }
    Ok(config)
}

fn read_config(path: &Path) -> Result<String, ConfigError> {
    vlie_common::filesystem::check_workspace(path)
        .and_then(|()| fs::read_to_string(path))
        .map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })
}

/// The user configuration file path, whether or not the file exists.
pub fn user_config_path() -> Option<PathBuf> {
    vlie_config::user_config_dir().map(|dir| dir.join(vlie_config::USER_CONFIG_FILE_NAME))
}

/// Searches `start_dir` and its ancestors for [`CONFIG_FILE_NAME`], then
/// falls back to the user configuration file when accessible.
pub fn find_config_file(start_dir: &Path) -> Option<PathBuf> {
    find_config_file_with_user(start_dir, user_config_path())
}

fn find_config_file_with_user(start_dir: &Path, user: Option<PathBuf>) -> Option<PathBuf> {
    let mut dir = Some(start_dir);
    while let Some(d) = dir {
        if vlie_common::filesystem::check_workspace(d).is_err() {
            break;
        }
        let candidate = d.join(CONFIG_FILE_NAME);
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = d.parent();
    }
    user.filter(|path| vlie_common::filesystem::check_workspace(path).is_ok() && path.is_file())
}

/// Whether the workspace permits a release lookup. Invalid or inaccessible
/// configuration suppresses the lookup.
pub fn release_online(root: &Path, explicit: Option<&Path>) -> bool {
    let Ok(root) = std::path::absolute(root) else {
        return false;
    };
    if vlie_common::filesystem::check_workspace(&root).is_err() {
        return false;
    }
    let config = match explicit {
        Some(path) => load(path),
        None => load_from(&root),
    };
    config.is_ok_and(|config| config.sync.offline != Some(true))
}

/// Finds and loads configuration starting from `start_dir`, or returns
/// [`Config::default`] (fully permissive — no overrides) if none is found.
pub fn load_from(start_dir: &Path) -> Result<Config, ConfigError> {
    match find_config_file(start_dir) {
        Some(path) => load(&path),
        None => Ok(Config::default()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rename_options_are_validated_and_defaulted() {
        let defaults = super::Config::default().refactor.rename.options();
        assert!(defaults.rename_accessors);
        assert!(!defaults.rename_in_strings_and_comments);
        let path = std::path::Path::new(".vlie.toml");
        let parsed = super::parse(
            "[refactor.rename]\nrename_accessors = false\nrename_in_strings_and_comments = true",
            path,
        )
        .unwrap();
        let options = parsed.refactor.rename.options();
        assert!(!options.rename_accessors);
        assert!(options.rename_in_strings_and_comments);
        assert!(super::parse("[refactor.rename]\nrename_accessors = 1", path).is_err());
    }

    use super::*;

    #[test]
    fn user_configuration_keys_match_project_schema() {
        use serde::de::{Error as _, Visitor, value::Error};

        struct Fields<'a>(&'a mut Vec<&'static str>);
        impl<'de> serde::Deserializer<'de> for Fields<'_> {
            type Error = Error;

            fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
                Err(Error::custom("expected a struct"))
            }

            fn deserialize_struct<V: Visitor<'de>>(
                self,
                _: &'static str,
                fields: &'static [&'static str],
                _: V,
            ) -> Result<V::Value, Error> {
                self.0.extend_from_slice(fields);
                Err(Error::custom("captured schema fields"))
            }

            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map enum identifier ignored_any
            }
        }

        let mut keys = Vec::new();
        let _ = RawSchemaProbe::deserialize(Fields(&mut keys));
        let _ = RawConfig::deserialize(Fields(&mut keys));
        keys.retain(|key| *key != "daemon");
        keys.sort_unstable();
        let mut expected = vlie_config::PROJECT_CONFIG_KEYS.to_vec();
        expected.sort_unstable();
        assert_eq!(keys, expected);
    }

    fn parse_str(content: &str) -> Result<Config, ConfigError> {
        parse(content, Path::new(".vlie.toml"))
    }

    #[test]
    fn compiler_options_normalize_in_order() {
        let config = parse_str(r#"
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
        "#).unwrap();
        assert_eq!(config.compiler.java.effective_args(), [
            "--enable-preview", "-nowarn", "-Werror", "-Xlint:all,-serial",
            "-Xdoclint:all/private,-missing", "-Xlint:serial",
            "-XDfind=diamond,-local", "-XDforcePreview"
        ]);
        assert_eq!(config.compiler.kotlin.effective_args(), [
            "-Wextra", "-progressive", "-nowarn", "-Werror",
            "-XXLanguage:+ContextParameters", "-XXLanguage:-ContextParameters"
        ]);
    }

    #[test]
    fn compiler_options_default_to_no_flags() {
        for text in ["", "[compiler]", "[compiler.java]", "[compiler.kotlin]",
            "[compiler.java]\npreview = false\nlint = []\ndoclint = []\n[compiler.kotlin]\nextra_warnings = false"] {
            let config = parse_str(text).unwrap();
            assert!(config.compiler.java.effective_args().is_empty());
            assert!(config.compiler.kotlin.effective_args().is_empty());
        }
    }

    #[test]
    fn compiler_options_reject_non_analysis_flags_and_malformed_values() {
        for (text, key) in [
            ("[compiler.java]\nargs = ['-classpath', 'lib']", "compiler.java.args"),
            ("[compiler.java]\nargs = ['--release=21']", "compiler.java.args"),
            ("[compiler.java]\nargs = ['-processorpath']", "compiler.java.args"),
            ("[compiler.java]\nargs = ['-XDanything']", "compiler.java.args"),
            ("[compiler.java]\nlint = ['-d /tmp']", "compiler.java.lint"),
            ("[compiler.java]\ndoclint = ['']", "compiler.java.doclint"),
            ("[compiler.kotlin]\nargs = ['-d']", "compiler.kotlin.args"),
            ("[compiler.kotlin]\nargs = ['-XXLanguage:ContextParameters']", "compiler.kotlin.args"),
            ("[compiler.kotlin]\nargs = ['-XXLanguage:+-']", "compiler.kotlin.args"),
            ("[compiler.kotlin]\nargs = ['-Xplugin=plugin.jar']", "compiler.kotlin.args"),
        ] {
            let error = parse_str(text).unwrap_err();
            assert!(matches!(error, ConfigError::Invalid {
                setting: InvalidSetting::InvalidCompilerOption { key: actual, .. }, ..
            } if actual == key));
            assert!(parse_str(text).unwrap_err().to_string().contains(key));
        }
        for (text, key) in [
            ("[compiler.java]\npreview = 'true'", "preview"),
            ("[compiler.java]\nlint = true", "lint"),
            ("[compiler.kotlin]\nargs = [1]", "args"),
            ("[compiler.kotlin]\nprogressive = 1", "progressive"),
        ] {
            let error = parse_str(text).unwrap_err();
            assert!(matches!(&error, ConfigError::Toml { .. }));
            assert!(error.to_string().contains(key), "{error}");
        }
    }

    #[test]
    fn workspace_daemon_settings_are_ignored_even_when_invalid() {
        let config = parse_str("[daemon]\nenabled = false\nidle_timeout_secs = 'bad'").unwrap();
        assert!(config.daemon_ignored);
        assert!(!parse_str("").unwrap().daemon_ignored);
    }

    #[test]
    fn missing_schema_version_and_version_one_are_both_accepted() {
        assert_eq!(parse_str("").unwrap().schema_version, None);
        assert_eq!(
            parse_str("schema_version = 1\n").unwrap().schema_version,
            Some(1)
        );
    }

    #[test]
    fn newer_schema_version_is_rejected() {
        let err = parse_str("schema_version = 2\n[project]\njava_version = 21\n").unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                setting: InvalidSetting::UnsupportedSchemaVersion {
                    found: 2,
                    supported: 1
                },
                ..
            }
        ));
    }

    #[test]
    fn newer_schema_version_wins_over_a_changed_key_shape() {
        let err = parse_str("schema_version = 2\n[lint.rules]\nJ50001 = { level = \"off\" }\n")
            .unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                setting: InvalidSetting::UnsupportedSchemaVersion {
                    found: 2,
                    supported: 1
                },
                ..
            }
        ));
    }

    #[test]
    fn schema_version_must_be_an_unsigned_integer() {
        assert!(matches!(
            parse_str("schema_version = \"1\"\n").unwrap_err(),
            ConfigError::Toml { .. }
        ));
    }

    #[test]
    fn empty_file_parses_to_default() {
        assert_eq!(parse_str("").unwrap(), Config::default());
    }

    #[test]
    fn analysis_diet_trees_is_read() {
        let config = parse_str("[analysis]\ndiet_trees = 256\n").unwrap();
        assert_eq!(config.analysis.diet_trees, Some(256));
        assert_eq!(parse_str("").unwrap().analysis.diet_trees, None);
    }

    #[test]
    fn parses_project_section() {
        let config = parse_str(
            r#"
            [project]
            java_version = 17
            kotlin_version = "2.0"
            "#,
        )
        .unwrap();
        assert_eq!(config.project.java_version, Some(JavaVersion(17)));
        assert_eq!(
            config.project.kotlin_version,
            Some(KotlinVersion::new(2, 0))
        );
    }

    #[test]
    fn rejects_malformed_kotlin_version() {
        let err = parse_str(
            r#"
            [project]
            kotlin_version = "not-a-version"
            "#,
        )
        .unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                setting: InvalidSetting::InvalidKotlinVersion { .. },
                ..
            }
        ));
    }

    #[test]
    fn unknown_top_level_keys_are_ignored() {
        let config = parse_str(
            r#"
            [format]
            indent_size = 4

            [project]
            java_version = 17
            "#,
        )
        .unwrap();
        assert_eq!(config.project.java_version, Some(JavaVersion(17)));
    }

    #[test]
    fn malformed_toml_is_an_error() {
        let err = parse_str("this is not valid toml [[[").unwrap_err();
        assert!(matches!(err, ConfigError::Toml { .. }));
    }

    #[test]
    fn every_config_error_names_its_file() {
        let path = Path::new("repo/nested-module/.vlie.toml");
        let mut unnamed = Vec::new();
        for content in [
            "schema_version = 2",
            "[project]\nkotlin_version = 'bad'",
            "[lint]\nseverity = 'bad'",
            "[lint.groups]\nstyle = 'bad'",
            "[lint.categories]\nnosuch = 'warning'",
            "[lint.categories]\nnullability = 'bad'",
            "[lint.rules]\n'J50001' = 'bad'",
            "[lint.rules.'J50001']\nlevel = 'bad'",
            "[lint.rules.'J50001']\nunknown = true",
            "[extensions]\nenable = ['Bad Id']",
            "[starlark]\nscript_ticks = 0",
            "[starlark]\nrule_dirs = ['../outside']",
            "[format]\nindent_width = 0",
            "[sync]\ntimeout_secs = 0",
            "[sync.bazel]\ntargets = ['//bad/*']",
        ] {
            let message = parse(content, path).unwrap_err().to_string();
            if !message.contains(&path.display().to_string()) {
                unnamed.push(message);
            }
        }
        assert!(
            unnamed.is_empty(),
            "errors without their file: {unnamed:#?}"
        );
    }

    #[test]
    fn a_rejected_value_keeps_its_source_chain() {
        use std::error::Error as _;

        let error = parse_str("[project]\nkotlin_version = 'bad'").unwrap_err();
        let setting = error.source().unwrap();
        assert!(setting.is::<InvalidSetting>(), "{setting:?}");
        assert!(setting.source().unwrap().is::<ParseKotlinVersionError>());
    }

    #[test]
    fn a_sync_only_load_error_names_its_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join(CONFIG_FILE_NAME);
        let mut unnamed = Vec::new();
        for content in [
            "schema_version = 2",
            "[sync]\ntimeout_secs = 0",
            "[sync.bazel]\ntargets = ['//bad/*']",
        ] {
            fs::write(&path, content).unwrap();
            let message = load_sync(&path).unwrap_err().to_string();
            if !message.contains(&path.display().to_string()) {
                unnamed.push(message);
            }
        }
        assert!(
            unnamed.is_empty(),
            "errors without their file: {unnamed:#?}"
        );
    }

    #[test]
    fn find_config_file_searches_ancestors() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join(CONFIG_FILE_NAME), "").unwrap();
        let nested = tmp.path().join("a/b/c");
        std::fs::create_dir_all(&nested).unwrap();

        assert_eq!(
            find_config_file(&nested),
            Some(tmp.path().join(CONFIG_FILE_NAME))
        );
    }

    #[test]
    fn release_notice_respects_nearest_offline_configuration() {
        const SCOPE: &str = "VLIE_TEST_RELEASE_SCOPE";
        if let Some(root) = std::env::var_os(SCOPE) {
            let root = std::path::PathBuf::from(root);
            vlie_common::filesystem::install(root.clone(), Vec::new()).unwrap();
            assert!(super::release_online(&root, None));
            let outside = root.parent().unwrap().join(CONFIG_FILE_NAME);
            assert!(!super::release_online(&root, Some(&outside)));
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let parent = tmp.path().join(CONFIG_FILE_NAME);
        std::fs::write(&parent, "[sync]\noffline = true").unwrap();
        let nested = tmp.path().join("child");
        std::fs::create_dir(&nested).unwrap();
        assert!(!super::release_online(&nested, None));
        let child = nested.join(CONFIG_FILE_NAME);
        std::fs::write(&child, "[sync]\noffline = false").unwrap();
        assert!(super::release_online(&nested, None));
        assert!(!super::release_online(&nested, Some(&parent)));
        std::fs::write(&child, "[sync]\noffline = 1").unwrap();
        assert!(!super::release_online(&nested, None));
        std::fs::remove_file(child).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "config::tests::release_notice_respects_nearest_offline_configuration",
            ])
            .env(SCOPE, nested.canonicalize().unwrap())
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn find_config_file_returns_none_when_absent() {
        let tmp = tempfile::TempDir::new().unwrap();
        assert_eq!(find_config_file(tmp.path()), None);
        assert_eq!(load_from(tmp.path()).unwrap(), Config::default());
    }

    #[test]
    fn find_config_file_uses_user_file_after_ancestor_search() {
        let tmp = tempfile::TempDir::new().unwrap();
        let user = tmp.path().join("config.toml");
        fs::write(&user, "[project]\njava_version = 21").unwrap();
        // Keep the user path to check that an ancestor file supersedes it.
        assert_eq!(
            find_config_file_with_user(tmp.path(), Some(user.clone())),
            Some(user.clone())
        );
        let project = tmp.path().join(CONFIG_FILE_NAME);
        fs::write(&project, "").unwrap();
        assert_eq!(
            find_config_file_with_user(tmp.path(), Some(user)),
            Some(project)
        );
    }

    #[test]
    fn load_from_finds_and_parses_nearest_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(
            tmp.path().join(CONFIG_FILE_NAME),
            "[project]\njava_version = 21\n",
        )
        .unwrap();
        let nested = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&nested).unwrap();

        let config = load_from(&nested).unwrap();
        assert_eq!(config.project.java_version, Some(JavaVersion(21)));
    }

    #[test]
    fn load_surfaces_io_error_for_missing_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        let err = load(&tmp.path().join(CONFIG_FILE_NAME)).unwrap_err();
        assert!(matches!(err, ConfigError::Io { .. }));
    }
}
