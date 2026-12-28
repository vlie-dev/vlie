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
use smol_str::SmolStr;

use vlie_common::{
    Category, DiagnosticKind, JavaVersion, KotlinVersion, ParseKotlinVersionError, RuleParamSpec,
    RuleParamValue, Severity,
};
pub use vlie_config::{DEFAULT_IDLE_TIMEOUT_SECS, DaemonConfig, LogLevel, UserConfig};

use crate::format::{FormatConfigError, FormatSection, parse_section};

mod refactor;
mod rules;
mod starlark;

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
    pub lint: LintSection,
    pub analysis: AnalysisSection,
    pub extensions: ExtensionsSection,
    pub starlark: StarlarkSection,
    pub format: FormatSection,
    /// Workspace refactoring configuration.
    pub refactor: RefactorSection,
    /// Whether this workspace attempted to set user-only daemon settings.
    pub daemon_ignored: bool,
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
    /// Per-rule parameters from `[lint.rules."<code>"]` tables, keyed by rule
    /// code and then parameter name.
    pub rule_params: BTreeMap<SmolStr, BTreeMap<SmolStr, RuleParamValue>>,
}

impl LintSection {
    /// Returns `true` when every severity and enablement field matches `other`,
    /// ignoring per-rule parameters (`rule_params`).
    pub fn same_severity_config(&self, other: &Self) -> bool {
        let Self {
            enabled,
            generated,
            severity,
            categories,
            rules,
            rule_params: _,
        } = self;
        enabled == &other.enabled
            && generated == &other.generated
            && severity == &other.severity
            && categories == &other.categories
            && rules == &other.rules
    }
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
    lint: RawLintSection,
    #[serde(default)]
    analysis: RawAnalysisSection,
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

#[derive(Debug, Deserialize, Default)]
struct RawLintSection {
    enabled: Option<bool>,
    generated: Option<bool>,
    severity: Option<String>,
    #[serde(default)]
    categories: BTreeMap<String, String>,
    #[serde(default)]
    rules: BTreeMap<String, toml::Value>,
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
    parse_with_schema(content, path, |code| {
        DiagnosticKind::from_code(code).map(DiagnosticKind::params)
    })
}

fn parse_with_schema(
    content: &str,
    path: &Path,
    schema_lookup: impl Fn(&str) -> Option<&'static [RuleParamSpec]>,
) -> Result<Config, ConfigError> {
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
    let mut rule_params = BTreeMap::new();
    for (code, raw) in raw.lint.rules {
        rules::parse_rule_entry(code, raw, &schema_lookup, &mut rules, &mut rule_params)?;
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

    let starlark = starlark::parse_section(raw.starlark)?;
    let format = parse_section(raw.format.as_ref())?;

    Ok(Config {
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
        lint: LintSection {
            enabled: raw.lint.enabled,
            generated: raw.lint.generated,
            severity,
            categories,
            rules,
            rule_params,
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
