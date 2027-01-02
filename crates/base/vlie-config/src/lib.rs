// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-user configuration directory, daemon schema, defaults, and
//! shared build argument validation (SPC-0770).
//!
//! The user's own configuration, `config.toml` in
//! [`user_config_dir`]: how Vlie runs on this machine, for every
//! project. It also supplies analysis defaults when no project configuration
//! file is found.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The user file is optional and unknown keys fail loading | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::the_file_is_optional_and_a_misspelled_key_is_an_error` |
//! | Environment values override daemon settings | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::daemon_keys_load_and_environment_overrides_each` |
//! | Every daemon log level loads and can be overridden. | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::all_daemon_log_levels_load_and_override` |
//! | Syntax errors name the position without quoting build property values. | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::a_parse_error_names_the_position_and_never_a_property_value` |
//! | Wrong user setting types report their full keys. | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::wrong_user_key_types_identify_the_configured_key` |
//! | Invalid UTF-8 and a directory in place of the user file report its path. | error path that no source file can reach | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::unreadable_user_files_report_the_input_path` |
//! | Invalid numeric, boolean and level overrides leave file values in force and name the variable. | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::invalid_environment_values_keep_the_file_settings` |
//! | Non-Unicode address overrides leave the lower layer in force. | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::invalid_address_overrides_keep_the_lower_layer` |
//! | Defaults, aliases, and invalid overrides preserve the enabled, address and idle policy. | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::daemon_defaults_aliases_and_invalid_overrides` |
//! | Memory budgets accept zero and unsigned values, and invalid values warn. | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::memory_budget_environment_overrides_file` |
//! | Legacy idle and opt-out values preserve their meaning. | configuration, project-model or command-line parsing | REQ-0763 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::legacy_idle_and_opt_out_values_keep_their_meaning` |
//! | Init-script paths end in a file name on both path syntaxes. | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-config-tests/tests/it/sync.rs::init_script_paths_name_files_on_either_platform` |
//! | Build argument names, values, and relative paths enforce portable syntax. | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-config-tests/tests/it/sync.rs::build_arguments_reject_ambiguous_names_and_nul_values` |
//! | Long Bazel package paths enforce the final recursive wildcard rule. | property over generated input | REQ-9521 | `tests/crates/vlie-config-tests/tests/it/sync.rs::long_bazel_package_paths_preserve_final_wildcard_rules` |
//! | Bazel target patterns accept supported package, target and repository forms. | configuration, project-model or command-line parsing | REQ-9521 | `tests/crates/vlie-config-tests/tests/it/sync.rs::accepts_valid_bazel_target_patterns` |
//! | Malformed Bazel target patterns are refused. | configuration, project-model or command-line parsing | REQ-9521 | `tests/crates/vlie-config-tests/tests/it/sync.rs::rejects_invalid_bazel_target_patterns` |
//! | An unusable user file leaves the defaults in force and warns once. | an error path that no source file can reach | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::an_unusable_user_file_leaves_the_defaults_and_warns_once` |
//! | A user without a configuration directory has the defaults. | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::a_user_without_a_configuration_directory_has_the_defaults` |
//! | A parse error counts lines and characters. | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::a_parse_error_counts_lines_and_characters` |
//! | Generated configurations preserve valid user settings. | property over generated input | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::generated_user_configs_preserve_their_settings` |
//! | Generated unknown keys are errors even with valid settings beside them. | property over generated input | REQ-3316 | `tests/crates/vlie-config-tests/tests/it/configuration.rs::generated_unknown_user_keys_are_rejected` |
//! | File and memory sources distinguish valid UTF-8, absence and read errors. | error path that no source file can reach | REQ-3316 | `tests/crates/vlie-test-mocks-tests/tests/it/ports.rs::config_source_contract_holds_for_mock_and_disk_adapter` |
//! | The value of a project default is left to the project configuration. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-config-tests/tests/it/configuration.rs::a_project_default_is_left_to_the_project_configuration` |
//! | A workspace path is relative on either platform. | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-config-tests/tests/it/sync.rs::a_workspace_path_is_relative_on_either_platform` |
//! | A refused target pattern gives its reason. | configuration, project-model or command-line parsing | REQ-9521 | `tests/crates/vlie-config-tests/tests/it/sync.rs::a_refused_target_pattern_gives_its_reason` |
//!
//! The values of the project defaults are left out: the crate that owns the
//! project schema validates them.

use std::error::Error as _;
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use vlie_core::{Platform, user_config_dir_in};

/// Build argument validation shared by workspace configuration and the CLI.
pub mod sync;

pub use vlie_core::user_config_dir;

/// The file's name in the user configuration directory.
pub const USER_CONFIG_FILE_NAME: &str = "config.toml";

/// The daemon settings from the user configuration. The file loader accepts
/// project-default tables as well; unknown top-level and daemon keys are errors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UserConfig {
    /// The background daemon.
    pub daemon: DaemonConfig,
    /// Whether to check for newer releases (enabled by default).
    pub release_check: Option<bool>,
}

/// The `[daemon]` table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DaemonConfig {
    /// How many seconds the daemon stays without a connected client.
    pub idle_timeout_secs: Option<u64>,
    /// Automatic daemon use.
    pub enabled: Option<bool>,
    /// Memory budget in MiB.
    pub max_memory_mb: Option<u64>,
    /// Remote endpoint.
    pub address: Option<String>,
    /// Explicit log level.
    pub log_level: Option<LogLevel>,
}

/// Supported daemon log levels.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// All events.
    Trace,
    /// Debug events and above.
    Debug,
    /// Informational events and above.
    Info,
    /// Warnings and errors.
    Warn,
    /// Errors only.
    Error,
    /// No events.
    Off,
}

impl LogLevel {
    /// Tracing filter corresponding to the level.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
            Self::Off => "off",
        }
    }
}

/// A user configuration read or parse failure.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("failed to read {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// The message never quotes the line of the error, which may hold the
    /// secret value of a build property.
    #[error("failed to parse {path}: {message}")]
    Toml { path: PathBuf, message: String },
}

/// What `error` says of `text`, and where, without the line that its own
/// display quotes.
fn toml_message(text: &str, error: &toml::de::Error) -> String {
    let Some(span) = error.span() else {
        // Deserializing the filtered table has no source span. Its display
        // still identifies the nested key without quoting a source line.
        return error.to_string().trim_end().to_owned();
    };
    let before = text.get(..span.start).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before.chars().rev().take_while(|c| *c != '\n').count() + 1;
    format!(
        "TOML parse error at line {line}, column {column}: {}",
        error.message()
    )
}

/// Source of UTF-8 user configuration text at the selected path.
pub trait ConfigSource {
    /// Read the path, preserving I/O error kinds, including `NotFound` for
    /// an absent file and `InvalidData` for invalid UTF-8.
    ///
    /// # Errors
    /// Returns an I/O error when the source cannot be read as UTF-8.
    fn read_to_string(&self, path: &Path) -> io::Result<String>;
}

/// Reads user configuration from the operating system's filesystem.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileConfigSource;

impl ConfigSource for FileConfigSource {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        fs::read_to_string(path)
    }
}

/// Loads the user configuration from the directory that the environment `var`
/// reads gives, or the default when the user has none.
///
/// # Errors
///
/// Fails when the file can't be read or parsed.
pub fn load(var: impl Fn(&str) -> Option<OsString>) -> Result<UserConfig, ConfigError> {
    load_from(var, &FileConfigSource)
}

/// Resolve and load user configuration through a supplied text source. The
/// same schema and defaults apply independently of how the text is obtained.
///
/// # Errors
/// Fails when the source can't be read or the text can't be parsed.
pub fn load_from(
    var: impl Fn(&str) -> Option<OsString>,
    source: &dyn ConfigSource,
) -> Result<UserConfig, ConfigError> {
    let Some(dir) = user_config_dir_in(Platform::current(), var) else {
        return Ok(UserConfig::default());
    };
    let path = dir.join(USER_CONFIG_FILE_NAME);
    match source.read_to_string(&path) {
        Ok(text) => parse_user_config(&text).map_err(|error| ConfigError::Toml {
            path,
            message: toml_message(&text, &error),
        }),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(UserConfig::default()),
        Err(source) => Err(ConfigError::Io { path, source }),
    }
}

/// Top-level keys delegated to the project configuration parser. The project
/// crate verifies this list against its deserialization schema.
pub const PROJECT_CONFIG_KEYS: &[&str] = &[
    "schema_version",
    "project",
    "sync",
    "lint",
    "analysis",
    "compiler",
    "extensions",
    "starlark",
    "format",
    "refactor",
];

// Project defaults are validated by vlie-sync-dispatch when selected for a workspace.
fn parse_user_config(text: &str) -> Result<UserConfig, toml::de::Error> {
    let mut table: toml::Table = toml::from_str(text)?;
    for key in PROJECT_CONFIG_KEYS {
        table.remove(*key);
    }
    toml::Value::Table(table).try_into()
}

/// Default idle timeout in seconds.
pub const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 600;

impl DaemonConfig {
    /// Loads the user file and applies the environment, both of which `var`
    /// reads. `warn` gets each problem that leaves a lower layer in force.
    pub fn effective(var: impl Fn(&str) -> Option<OsString>, warn: impl FnMut(String)) -> Self {
        Self::effective_from(var, &FileConfigSource, warn)
    }

    /// Apply the user configuration from a supplied source and the
    /// environment to daemon settings. Unusable inputs warn and leave the
    /// corresponding lower layer in force.
    pub fn effective_from(
        var: impl Fn(&str) -> Option<OsString>,
        source: &dyn ConfigSource,
        mut warn: impl FnMut(String),
    ) -> Self {
        let config = load_from(&var, source).unwrap_or_else(|error| {
            let message = error
                .source()
                .map_or_else(|| error.to_string(), |source| format!("{error}: {source}"));
            warn(format!("ignoring the user configuration: {message}"));
            UserConfig::default()
        });
        config.daemon.with_environment(var, warn)
    }

    fn with_environment(
        mut self,
        var: impl Fn(&str) -> Option<OsString>,
        mut warn: impl FnMut(String),
    ) -> Self {
        for (key, alias, slot) in [
            (
                "VLIE_DAEMON_IDLE_TIMEOUT_SECS",
                Some("VLIE_DAEMON_IDLE_SECS"),
                &mut self.idle_timeout_secs,
            ),
            ("VLIE_DAEMON_MAX_MEMORY_MB", None, &mut self.max_memory_mb),
        ] {
            let setting = var(key).map(|value| (key, value)).or_else(|| {
                let alias = alias?;
                var(alias).map(|value| (alias, value))
            });
            if let Some((name, value)) = setting
                && !value.is_empty()
            {
                match value.to_str().and_then(|value| value.trim().parse().ok()) {
                    Some(value) => *slot = Some(value),
                    None => warn(format!("ignoring {name}: expected a whole number")),
                }
            }
        }
        if let Some(value) = var("VLIE_DAEMON_ENABLED") {
            match value.to_str() {
                Some("true" | "1") => self.enabled = Some(true),
                Some("false" | "0") => self.enabled = Some(false),
                _ => warn("ignoring VLIE_DAEMON_ENABLED: expected true or false".into()),
            }
        }
        let address = var("VLIE_DAEMON_ADDRESS")
            .map(|value| ("VLIE_DAEMON_ADDRESS", value))
            .or_else(|| var("VLIE_DAEMON_ADDR").map(|value| ("VLIE_DAEMON_ADDR", value)));
        if let Some((name, value)) = address {
            match value.into_string() {
                Ok(value) => self.address = Some(value),
                Err(_) => warn(format!("ignoring {name}: expected UTF-8")),
            }
        }
        if let Some(value) = var("VLIE_DAEMON_LOG_LEVEL") {
            match value.to_str() {
                Some("trace") => self.log_level = Some(LogLevel::Trace),
                Some("debug") => self.log_level = Some(LogLevel::Debug),
                Some("info") => self.log_level = Some(LogLevel::Info),
                Some("warn") => self.log_level = Some(LogLevel::Warn),
                Some("error") => self.log_level = Some(LogLevel::Error),
                Some("off") => self.log_level = Some(LogLevel::Off),
                _ => warn("ignoring VLIE_DAEMON_LOG_LEVEL: invalid log level".into()),
            }
        }
        if var("VLIE_NO_DAEMON").is_some_and(|value| !value.is_empty() && value != "0") {
            self.enabled = Some(false);
        }
        self.enabled.get_or_insert(true);
        self.idle_timeout_secs
            .get_or_insert(DEFAULT_IDLE_TIMEOUT_SECS);
        self
    }
}
