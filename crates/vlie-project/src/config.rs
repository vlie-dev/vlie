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

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use vlie_common::{Category, JavaVersion, KotlinVersion, ParseKotlinVersionError, Severity};
pub use vlie_config::{DEFAULT_IDLE_TIMEOUT_SECS, DaemonConfig, LogLevel, UserConfig};

use crate::format::{FormatConfigError, FormatSection, parse_section};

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
    pub lint: LintSection,
    pub analysis: AnalysisSection,
    pub extensions: ExtensionsSection,
    pub starlark: StarlarkSection,
    pub format: FormatSection,
    /// Whether this workspace attempted to set user-only daemon settings.
    pub daemon_ignored: bool,
}

/// The `[starlark]` table: repository rule directories and the budgets of one
/// script run. `None` keeps each setting's default.
///
/// A cloned repository brings its own `.vlie.toml`, so rule directories must
/// stay inside the project root and each script budget has a maximum no file
/// can pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StarlarkSection {
    /// Directories relative to the project root searched for `*.star` rules.
    /// `None` defaults to `[".vlie/rules"]`.
    pub rule_dirs: Option<Vec<PathBuf>>,
    /// The most ticks a run may take, host calls included.
    pub script_ticks: Option<u64>,
    /// The most MiB a run may allocate.
    pub script_heap_mb: Option<u64>,
    /// The most seconds a run may last.
    pub script_deadline_seconds: Option<u64>,
}

impl StarlarkSection {
    /// The configured rule directories, or the default `[".vlie/rules"]`
    /// when `[starlark].rule_dirs` is unset.
    #[must_use]
    pub fn effective_rule_dirs(&self) -> Vec<PathBuf> {
        match &self.rule_dirs {
            Some(dirs) => dirs.clone(),
            None => vlie_common::config_defaults::STARLARK_RULE_DIRS
                .iter()
                .map(PathBuf::from)
                .collect(),
        }
    }
}

/// The largest `[starlark].script_ticks`, a hundred times the default. A run
/// that uses it up takes minutes.
pub const MAX_SCRIPT_TICKS: u64 = 1_000_000_000;
/// The largest `[starlark].script_heap_mb`. The analysis shares the
/// process's memory with it.
pub const MAX_SCRIPT_HEAP_MB: u64 = 1024;
/// The largest `[starlark].script_deadline_seconds`, ten minutes. A caller
/// waits that long for a script that hangs.
pub const MAX_SCRIPT_DEADLINE_SECONDS: u64 = 600;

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

/// A per-code or per-category `.vlie.toml` setting: either a [`Severity`] or
/// `"off"` (disabled entirely). Distinct from `Severity` because "disabled"
/// is not a runtime severity a diagnostic can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleSetting {
    Severity(Severity),
    Off,
}

/// The `[lint]` table, including its `[lint.categories]`/`[lint.rules]`
/// subtables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LintSection {
    pub enabled: Option<bool>,
    /// `[lint].generated`: whether configurable diagnostics, lints and compiler
    /// warnings, also run on generated source. `None` leaves them off there.
    pub generated: Option<bool>,
    pub severity: Option<Severity>,
    pub categories: BTreeMap<Category, RuleSetting>,
    pub rules: BTreeMap<String, RuleSetting>,
}

/// A malformed `.vlie.toml`: unreadable file, invalid TOML syntax, or a
/// `[lint.*]`/`[project.*]` value that doesn't match its expected shape.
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
    #[error("unknown category {slug:?} in [lint.categories]")]
    UnknownCategory { slug: String },
    #[error(
        "invalid [lint.categories] value {raw:?} for {slug:?}: expected \"error\", \"warning\", \"information\", \"hint\", or \"off\""
    )]
    InvalidCategorySetting { slug: String, raw: String },
    #[error(
        "invalid [lint.rules] value {raw:?} for {code:?}: expected \"error\", \"warning\", \"information\", \"hint\", or \"off\""
    )]
    InvalidRuleSetting { code: String, raw: String },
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
    lint: RawLintSection,
    #[serde(default)]
    analysis: RawAnalysisSection,
    #[serde(default)]
    extensions: RawExtensionsSection,
    #[serde(default)]
    starlark: RawStarlarkSection,
    #[serde(default)]
    format: Option<toml::Value>,
    daemon: Option<toml::Value>,
}

#[derive(Debug, Deserialize, Default)]
struct RawStarlarkSection {
    rule_dirs: Option<Vec<String>>,
    script_ticks: Option<u64>,
    script_heap_mb: Option<u64>,
    script_deadline_seconds: Option<u64>,
}

/// Validates one `[starlark].rule_dirs` entry: must be a non-empty relative
/// path that stays inside the project root (no absolute prefix or `..`).
fn validate_rule_dir(raw: String) -> Result<PathBuf, ConfigError> {
    if raw.is_empty() {
        return Err(ConfigError::InvalidRuleDir {
            path: raw,
            reason: "path must not be empty",
        });
    }
    if raw.contains('\0') {
        return Err(ConfigError::InvalidRuleDir {
            path: raw,
            reason: "path must not contain NUL bytes",
        });
    }
    let has_windows_drive =
        raw.len() >= 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':';
    if Path::new(&raw).is_absolute()
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || has_windows_drive
    {
        return Err(ConfigError::InvalidRuleDir {
            path: raw,
            reason: "path must be relative to the project root",
        });
    }
    if raw.split(['/', '\\']).any(|segment| segment == "..")
        || Path::new(&raw).components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return Err(ConfigError::InvalidRuleDir {
            path: raw,
            reason: "path must stay within the project root",
        });
    }
    Ok(PathBuf::from(raw))
}

/// `value` when it is a budget `[starlark].{key}` may have.
fn script_budget(
    key: &'static str,
    value: Option<u64>,
    max: u64,
) -> Result<Option<u64>, ConfigError> {
    match value {
        Some(value) if value == 0 || value > max => {
            Err(ConfigError::InvalidScriptBudget { key, value, max })
        }
        value => Ok(value),
    }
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

#[derive(Debug, Deserialize, Default)]
struct RawLintSection {
    enabled: Option<bool>,
    generated: Option<bool>,
    severity: Option<String>,
    #[serde(default)]
    categories: BTreeMap<String, String>,
    #[serde(default)]
    rules: BTreeMap<String, String>,
}

fn parse_setting(raw: &str) -> Option<RuleSetting> {
    Some(match raw {
        "off" => RuleSetting::Off,
        "error" => RuleSetting::Severity(Severity::Error),
        "warning" => RuleSetting::Severity(Severity::Warning),
        "information" => RuleSetting::Severity(Severity::Information),
        "hint" => RuleSetting::Severity(Severity::Hint),
        _ => return None,
    })
}

/// Parses and validates the text of a `.vlie.toml` file. `path` is used only
/// to build error messages.
pub fn parse(content: &str, path: &Path) -> Result<Config, ConfigError> {
    let toml_error = |source| ConfigError::Toml {
        path: path.to_path_buf(),
        source: Box::new(source),
    };
    let schema_version = toml::from_str::<RawSchemaProbe>(content)
        .map_err(toml_error)?
        .schema_version;
    if let Some(found) = schema_version
        && found > SUPPORTED_SCHEMA_VERSION
    {
        return Err(ConfigError::UnsupportedSchemaVersion {
            found,
            supported: SUPPORTED_SCHEMA_VERSION,
        });
    }
    let raw: RawConfig = toml::from_str(content).map_err(toml_error)?;

    let kotlin_version = raw
        .project
        .kotlin_version
        .map(|raw| {
            raw.parse::<KotlinVersion>()
                .map_err(|source| ConfigError::InvalidKotlinVersion { raw, source })
        })
        .transpose()?;

    let severity = raw
        .lint
        .severity
        .map(|raw| match parse_setting(&raw) {
            Some(RuleSetting::Severity(severity)) => Ok(severity),
            _ => Err(ConfigError::InvalidGlobalSeverity { raw }),
        })
        .transpose()?;

    let mut categories = BTreeMap::new();
    for (slug, raw) in raw.lint.categories {
        let category = Category::from_slug(&slug)
            .ok_or_else(|| ConfigError::UnknownCategory { slug: slug.clone() })?;
        let Some(setting) = parse_setting(&raw) else {
            return Err(ConfigError::InvalidCategorySetting { slug, raw });
        };
        categories.insert(category, setting);
    }

    let mut rules = BTreeMap::new();
    for (code, raw) in raw.lint.rules {
        let Some(setting) = parse_setting(&raw) else {
            return Err(ConfigError::InvalidRuleSetting { code, raw });
        };
        rules.insert(code, setting);
    }

    if let Some(id) = raw
        .extensions
        .enable
        .iter()
        .chain(&raw.extensions.disable)
        .find(|id| !is_extension_id(id))
    {
        return Err(ConfigError::InvalidExtensionId { id: id.clone() });
    }

    let rule_dirs = raw
        .starlark
        .rule_dirs
        .map(|dirs| {
            dirs.into_iter()
                .map(validate_rule_dir)
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;

    let starlark = StarlarkSection {
        rule_dirs,
        script_ticks: script_budget("script_ticks", raw.starlark.script_ticks, MAX_SCRIPT_TICKS)?,
        script_heap_mb: script_budget(
            "script_heap_mb",
            raw.starlark.script_heap_mb,
            MAX_SCRIPT_HEAP_MB,
        )?,
        script_deadline_seconds: script_budget(
            "script_deadline_seconds",
            raw.starlark.script_deadline_seconds,
            MAX_SCRIPT_DEADLINE_SECONDS,
        )?,
    };
    let format = parse_section(raw.format.as_ref())?;

    Ok(Config {
        daemon_ignored: raw.daemon.is_some(),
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
        lint: LintSection {
            enabled: raw.lint.enabled,
            generated: raw.lint.generated,
            severity,
            categories,
            rules,
        },
        analysis: AnalysisSection {
            jobs: raw.analysis.jobs,
            memo_scale: raw.analysis.memo_scale,
            diet_trees: raw.analysis.diet_trees,
            memory_limit: raw.analysis.memory_limit,
        },
    })
}

/// Reads and parses `.vlie.toml` at `path`.
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let content = vlie_common::filesystem::check_workspace(path)
        .and_then(|()| fs::read_to_string(path))
        .map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    parse(&content, path)
}

/// Searches `start_dir` and its ancestors for [`CONFIG_FILE_NAME`], returning
/// the first match. Mirrors how `.gitignore`/`.editorconfig` lookup works —
/// nearest wins.
pub fn find_config_file(start_dir: &Path) -> Option<PathBuf> {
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
    None
}

/// Finds and loads `.vlie.toml` starting from `start_dir`, or returns
/// [`Config::default`] (fully permissive — no overrides) if none is found.
pub fn load_from(start_dir: &Path) -> Result<Config, ConfigError> {
    match find_config_file(start_dir) {
        Some(path) => load(&path),
        None => Ok(Config::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(content: &str) -> Result<Config, ConfigError> {
        parse(content, Path::new(".vlie.toml"))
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
            ConfigError::UnsupportedSchemaVersion {
                found: 2,
                supported: 1
            }
        ));
    }

    #[test]
    fn newer_schema_version_wins_over_a_changed_key_shape() {
        let err = parse_str("schema_version = 2\n[lint.rules]\nJ50001 = { level = \"off\" }\n")
            .unwrap_err();
        assert!(matches!(
            err,
            ConfigError::UnsupportedSchemaVersion {
                found: 2,
                supported: 1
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

    /// A budget is bounded at both ends: an untrusted workspace's file is
    /// read too, and zero would let nothing run.
    #[test]
    fn a_script_budget_stays_between_one_and_its_maximum() {
        let config = parse_str(
            "[starlark]\nscript_ticks = 5\nscript_heap_mb = 1024\nscript_deadline_seconds = 600\n",
        )
        .unwrap();
        assert_eq!(
            config.starlark,
            StarlarkSection {
                rule_dirs: None,
                script_ticks: Some(5),
                script_heap_mb: Some(MAX_SCRIPT_HEAP_MB),
                script_deadline_seconds: Some(MAX_SCRIPT_DEADLINE_SECONDS),
            }
        );
        for (line, bad) in [
            ("script_ticks = 0", "script_ticks"),
            ("script_ticks = 1000000001", "script_ticks"),
            ("script_heap_mb = 1025", "script_heap_mb"),
            ("script_deadline_seconds = 601", "script_deadline_seconds"),
        ] {
            assert!(
                matches!(
                    parse_str(&format!("[starlark]\n{line}\n")),
                    Err(ConfigError::InvalidScriptBudget { key, .. }) if key == bad
                ),
                "{line}"
            );
        }
    }

    /// REQ-8894: `[starlark].rule_dirs` parses relative directories, defaults
    /// to `[".vlie/rules"]`, and rejects empty, absolute, or escaping paths.
    #[test]
    fn starlark_rule_dirs_default_and_validation() {
        let default_cfg = parse_str("").unwrap();
        assert_eq!(default_cfg.starlark.rule_dirs, None);
        assert_eq!(
            default_cfg.starlark.effective_rule_dirs(),
            vec![PathBuf::from(".vlie/rules")]
        );

        let configured = parse_str(
            r#"
            [starlark]
            rule_dirs = [".vlie/rules", "tools/lint-rules"]
            "#,
        )
        .unwrap();
        assert_eq!(
            configured.starlark.effective_rule_dirs(),
            vec![
                PathBuf::from(".vlie/rules"),
                PathBuf::from("tools/lint-rules"),
            ]
        );

        let empty_list = parse_str("[starlark]\nrule_dirs = []\n").unwrap();
        assert_eq!(empty_list.starlark.rule_dirs, Some(Vec::new()));
        assert!(empty_list.starlark.effective_rule_dirs().is_empty());

        for bad in [
            "",
            "/etc/rules",
            "\\windows\\rules",
            "C:\\rules",
            "../outside",
            "a/../../outside",
            "a/../b",
            "..\\outside",
        ] {
            let toml_text = format!("[starlark]\nrule_dirs = [{bad:?}]\n");
            let err = parse_str(&toml_text).unwrap_err();
            assert!(
                matches!(err, ConfigError::InvalidRuleDir { ref path, .. } if path == bad),
                "expected InvalidRuleDir for {bad:?}, got {err:?}"
            );
        }

        assert!(matches!(
            parse_str("[starlark]\nrule_dirs = \".vlie/rules\"\n").unwrap_err(),
            ConfigError::Toml { .. }
        ));
    }

    #[test]
    fn empty_file_parses_to_default() {
        assert_eq!(parse_str("").unwrap(), Config::default());
    }

    /// REQ-3424: the third level is spelled `information`, as the Language
    /// Server Protocol spells it.
    #[test]
    fn rule_setting_accepts_information() {
        assert_eq!(
            parse_setting("information"),
            Some(RuleSetting::Severity(Severity::Information))
        );
        assert_eq!(parse_setting("suggestion"), None);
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
        assert!(matches!(err, ConfigError::InvalidKotlinVersion { .. }));
    }

    #[test]
    fn parses_lint_global_tier() {
        let config = parse_str(
            r#"
            [lint]
            enabled = false
            severity = "warning"
            "#,
        )
        .unwrap();
        assert_eq!(config.lint.enabled, Some(false));
        assert_eq!(config.lint.severity, Some(Severity::Warning));
    }

    #[test]
    fn parses_lint_generated_toggle() {
        let on = parse_str("[lint]\ngenerated = true\n").unwrap();
        assert_eq!(on.lint.generated, Some(true));
        let off = parse_str("[lint]\ngenerated = false\n").unwrap();
        assert_eq!(off.lint.generated, Some(false));
        assert_eq!(parse_str("[lint]\n").unwrap().lint.generated, None);
    }

    #[test]
    fn rejects_a_non_boolean_lint_generated_toggle() {
        assert!(parse_str("[lint]\ngenerated = \"yes\"\n").is_err());
        assert!(parse_str("[lint]\ngenerated = 1\n").is_err());
    }

    #[test]
    fn rejects_off_as_global_severity() {
        let err = parse_str(
            r#"
            [lint]
            severity = "off"
            "#,
        )
        .unwrap_err();
        assert!(matches!(err, ConfigError::InvalidGlobalSeverity { .. }));
    }

    #[test]
    fn parses_lint_categories() {
        let config = parse_str(
            r#"
            [lint.categories]
            nullability = "off"
            exhaustiveness = "warning"
            "#,
        )
        .unwrap();
        assert_eq!(
            config.lint.categories.get(&Category::Nullability),
            Some(&RuleSetting::Off)
        );
        assert_eq!(
            config.lint.categories.get(&Category::Exhaustiveness),
            Some(&RuleSetting::Severity(Severity::Warning))
        );
    }

    #[test]
    fn rejects_unknown_category_slug() {
        let err = parse_str(
            r#"
            [lint.categories]
            not-a-real-category = "off"
            "#,
        )
        .unwrap_err();
        assert!(matches!(err, ConfigError::UnknownCategory { .. }));
    }

    #[test]
    fn rejects_invalid_category_setting() {
        let err = parse_str(
            r#"
            [lint.categories]
            nullability = "extremely-off"
            "#,
        )
        .unwrap_err();
        assert!(matches!(err, ConfigError::InvalidCategorySetting { .. }));
    }

    #[test]
    fn parses_lint_rules() {
        let config = parse_str(
            r#"
            [lint.rules]
            "J08001" = "warning"
            "K12012" = "off"
            "#,
        )
        .unwrap();
        assert_eq!(
            config.lint.rules.get("J08001"),
            Some(&RuleSetting::Severity(Severity::Warning))
        );
        assert_eq!(config.lint.rules.get("K12012"), Some(&RuleSetting::Off));
    }

    #[test]
    fn rejects_invalid_rule_setting() {
        let err = parse_str(
            r#"
            [lint.rules]
            "J08001" = "not-a-severity"
            "#,
        )
        .unwrap_err();
        assert!(matches!(err, ConfigError::InvalidRuleSetting { .. }));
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
    fn find_config_file_returns_none_when_absent() {
        let tmp = tempfile::TempDir::new().unwrap();
        assert_eq!(find_config_file(tmp.path()), None);
    }

    #[test]
    fn load_from_returns_default_when_no_file_found() {
        let tmp = tempfile::TempDir::new().unwrap();
        assert_eq!(load_from(tmp.path()).unwrap(), Config::default());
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
