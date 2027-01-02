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

use std::path::{Path, PathBuf};

use serde::Deserialize;
use vlie_config::sync::validate_workspace_relative_path;

pub use vlie_config::{DEFAULT_IDLE_TIMEOUT_SECS, DaemonConfig, LogLevel};
use vlie_core::{JavaVersion, KotlinVersion, ParseKotlinVersionError};
use vlie_diagnostics::{DiagnosticKind, InvalidGlob, RuleParamSpec};

use crate::format::{FormatConfigError, FormatSection, parse_section};

mod compiler;
mod lint;
mod refactor;
mod rules;
mod starlark;
mod sync;

pub use sync::{
    BazelSyncSection, BuildPropertyTool, GradleSyncSection, MavenSyncSection, SyncSection,
};
pub use sync::{load_sync, load_sync_from, load_sync_with};

use crate::discovery::{
    DiskPathIdentitySource, DiskWorkspaceSource, PathIdentitySource, WorkspaceSource,
};

pub use compiler::{CompilerSection, JavaCompilerConfig, KotlinCompilerConfig};
use lint::parse_setting;
pub use lint::{LintOverride, LintSection, RuleSetting};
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
    /// Compiler analysis options.
    pub compiler: CompilerSection,
    pub extensions: ExtensionsSection,
    pub starlark: StarlarkSection,
    pub format: FormatSection,
    /// Workspace refactoring configuration.
    pub refactor: RefactorSection,
    /// Whether this workspace attempted to set user-only daemon settings.
    pub daemon_ignored: bool,
    /// The folder of the file the configuration was [loaded](load) from, which
    /// the globs of `[lint]` are relative to. `None` with no file.
    pub folder: Option<PathBuf>,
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
    /// The file isn't well-formed TOML, or a key holds a value of another
    /// type. It names the position and never quotes the line there, which
    /// may hold the secret value of a build property.
    #[error("failed to parse {path}: TOML parse error at line {line}, column {column}: {message}")]
    Toml {
        /// The configuration file.
        path: PathBuf,
        /// The line of the error, from 1.
        line: usize,
        /// The column of the error in characters, from 1.
        column: usize,
        /// What is wrong there.
        message: String,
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
    /// What is wrong with `content`, the text of `path`, and where, without
    /// the source line that the parser's own message quotes.
    fn toml(path: &Path, content: &str, error: &toml::de::Error) -> Self {
        let start = error.span().map_or(0, |span| span.start);
        let before = content.get(..start).unwrap_or(content);
        let on_line = before.rsplit_once('\n').map_or(before, |(_, text)| text);
        Self::Toml {
            path: path.to_path_buf(),
            line: before.matches('\n').count() + 1,
            column: on_line.chars().count() + 1,
            message: error.message().to_owned(),
        }
    }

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
    /// A compiler configuration key has a TOML value of the wrong type.
    #[error("invalid {key}: {raw}, expected {expected}")]
    InvalidCompilerType {
        /// Full dotted configuration key.
        key: &'static str,
        /// The supplied TOML value.
        raw: String,
        /// The type required by the schema.
        expected: &'static str,
    },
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
    #[error("invalid [lint].baseline {path:?}: {reason}")]
    InvalidBaseline { path: String, reason: &'static str },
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
    #[error("in [lint].exclude: {0}")]
    InvalidLintExclude(#[source] InvalidGlob),
    /// An entry's own error, with its position in the file counted from one.
    #[error("in [[lint.overrides]] entry {entry}: {source}")]
    InvalidLintOverride {
        entry: usize,
        #[source]
        source: Box<InvalidSetting>,
    },
    #[error("in `files`: {0}")]
    InvalidOverrideFiles(#[source] InvalidGlob),
    #[error("`files` must hold at least one glob")]
    MissingOverrideFiles,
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
    compiler: Option<toml::Value>,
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
    if !content.contains("schema_version") {
        return Ok(None);
    }
    let schema_version = toml::from_str::<RawSchemaProbe>(content)
        .map_err(|error| ConfigError::toml(path, content, &error))?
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

pub fn parse_with_schema(
    content: &str,
    path: &Path,
    schema_lookup: impl Fn(&str) -> Option<&'static [RuleParamSpec]>,
) -> Result<Config, ConfigError> {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let schema_version = read_schema_version(content, path)?;
    let raw: RawConfig =
        toml::from_str(content).map_err(|error| ConfigError::toml(path, content, &error))?;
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
    let compiler = compiler::parse_section(raw.compiler.as_ref())?;
    Ok(Config {
        sync: raw.sync,
        compiler,
        daemon_ignored: raw.daemon.is_some(),
        folder: None,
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
    parse_loaded(&read_config(path)?, path, is_user_config(path))
}

/// Load a configuration from authorized workspace observations.
///
/// # Errors
/// Returns a configuration error for unreadable or invalid contents.
pub fn load_from_source(
    source: &dyn WorkspaceSource,
    identity: &dyn PathIdentitySource,
    path: &Path,
    user: Option<&Path>,
) -> Result<Config, ConfigError> {
    let is_user = user.is_some_and(|user| paths_refer_to_same_file_from(identity, path, user));
    parse_loaded(&read_config_from(source, path)?, path, is_user)
}

/// Parses the exact text read by a configuration consumer.
///
/// # Errors
/// Returns a configuration error for invalid contents.
pub fn parse_loaded(content: &str, path: &Path, is_user: bool) -> Result<Config, ConfigError> {
    let mut config = parse(content, path)?;
    if is_user {
        // The user configuration belongs to no project folder, so its globs
        // are relative to the project's.
        config.daemon_ignored = false;
    } else {
        config.folder = path.parent().map(Path::to_path_buf);
    }
    Ok(config)
}

pub(crate) fn is_user_config(path: &Path) -> bool {
    user_config_path().is_some_and(|user| paths_refer_to_same_file(path, &user))
}

pub fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    paths_refer_to_same_file_from(&DiskPathIdentitySource, a, b)
}

/// Compare configuration paths through the supplied identity observations.
pub fn paths_refer_to_same_file_from(
    identity: &dyn PathIdentitySource,
    a: &Path,
    b: &Path,
) -> bool {
    let norm = |p: &Path| {
        let resolved = identity
            .canonicalize(p)
            .or_else(|_| identity.absolute(p))
            .unwrap_or_else(|_| p.to_path_buf());
        crate::trust::strip_verbatim_prefix(&resolved)
    };
    norm(a) == norm(b)
}

const MAX_CONFIG_FILE_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) fn read_config(path: &Path) -> Result<String, ConfigError> {
    read_config_from(&DiskWorkspaceSource, path)
}

fn read_config_from(source: &dyn WorkspaceSource, path: &Path) -> Result<String, ConfigError> {
    source
        .read(path, MAX_CONFIG_FILE_BYTES)
        .and_then(|bytes| {
            String::from_utf8(bytes)
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
        })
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

pub fn find_config_file_with_user(start_dir: &Path, user: Option<PathBuf>) -> Option<PathBuf> {
    find_config_file_from(&DiskWorkspaceSource, start_dir, user)
}

/// Find the first accessible configuration using workspace observations.
pub fn find_config_file_from(
    source: &dyn WorkspaceSource,
    start_dir: &Path,
    user: Option<PathBuf>,
) -> Option<PathBuf> {
    config_candidates_from(source, start_dir, user).find(|candidate| source.is_file(candidate))
}

/// Every place outside `start_dir` that it can inherit its configuration
/// from, the preferred one first, whether or not a file is there. A directory
/// with a configuration of its own inherits none.
pub fn inherited_config_files(start_dir: &Path) -> Vec<PathBuf> {
    inherited_config_files_with_user(start_dir, user_config_path())
}

pub fn inherited_config_files_with_user(start_dir: &Path, user: Option<PathBuf>) -> Vec<PathBuf> {
    inherited_config_files_from(&DiskWorkspaceSource, start_dir, user)
}

/// Identify inherited configuration candidates using workspace observations.
pub fn inherited_config_files_from(
    source: &dyn WorkspaceSource,
    start_dir: &Path,
    user: Option<PathBuf>,
) -> Vec<PathBuf> {
    let mut candidates = workspace_config_candidates(source, start_dir);
    if candidates.next().is_some_and(|path| source.is_file(&path)) {
        return Vec::new();
    }
    candidates
        .chain(user.filter(|path| source.contains(path)))
        .collect()
}

/// The places discovery looks for a configuration, the preferred one first:
/// `start_dir` and its accessible ancestors, then the user's file.
pub fn config_candidates(start_dir: &Path, user: Option<PathBuf>) -> impl Iterator<Item = PathBuf> {
    config_candidates_from(&DiskWorkspaceSource, start_dir, user)
}

/// Enumerate configuration candidates using workspace observations.
pub fn config_candidates_from<'a>(
    source: &'a dyn WorkspaceSource,
    start_dir: &Path,
    user: Option<PathBuf>,
) -> impl Iterator<Item = PathBuf> + use<'a> {
    workspace_config_candidates(source, start_dir).chain(user.filter(|path| source.contains(path)))
}

fn workspace_config_candidates<'a>(
    source: &'a dyn WorkspaceSource,
    start_dir: &Path,
) -> impl Iterator<Item = PathBuf> + use<'a> {
    let start = source.absolute_path(start_dir).ok();
    std::iter::successors(start, |dir| dir.parent().map(Path::to_path_buf))
        .take_while(move |dir| source.contains(dir))
        .map(|dir| dir.join(CONFIG_FILE_NAME))
}

/// Whether the workspace permits a release lookup. Invalid or inaccessible
/// configuration suppresses the lookup.
pub fn release_online(root: &Path, explicit: Option<&Path>) -> bool {
    release_online_from(
        &DiskWorkspaceSource,
        &DiskPathIdentitySource,
        root,
        explicit,
        user_config_path().as_deref(),
    )
}

/// Check the release policy through authorized configuration observations.
pub fn release_online_from(
    source: &dyn WorkspaceSource,
    identity: &dyn PathIdentitySource,
    root: &Path,
    explicit: Option<&Path>,
    user: Option<&Path>,
) -> bool {
    let Ok(root) = identity.absolute(root) else {
        return false;
    };
    if !source.contains(&root) {
        return false;
    }
    let config = match explicit {
        Some(path) => load_from_source(source, identity, path, user),
        None => load_nearest_from(source, identity, &root, user),
    };
    config.is_ok_and(|config| config.sync.offline != Some(true))
}

/// Finds and loads configuration starting from `start_dir`, or returns
/// [`Config::default`] (fully permissive — no overrides) if none is found.
pub fn load_from(start_dir: &Path) -> Result<Config, ConfigError> {
    load_nearest_from(
        &DiskWorkspaceSource,
        &DiskPathIdentitySource,
        start_dir,
        user_config_path().as_deref(),
    )
}

/// Load the nearest accessible configuration using supplied observations.
///
/// # Errors
/// Returns a configuration error if the selected file is unreadable or invalid.
pub fn load_nearest_from(
    source: &dyn WorkspaceSource,
    identity: &dyn PathIdentitySource,
    start_dir: &Path,
    user: Option<&Path>,
) -> Result<Config, ConfigError> {
    match find_config_file_from(source, start_dir, user.map(Path::to_path_buf)) {
        Some(path) => load_from_source(source, identity, &path, user),
        None => Ok(Config::default()),
    }
}
