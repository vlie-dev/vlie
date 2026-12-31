// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The user's own configuration, `config.toml` in
//! [`user_config_dir`]: how Vlie runs on this machine, for every
//! project. It also supplies analysis defaults when no project configuration
//! file is found.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The user file is optional and unknown keys fail loading | configuration, project-model or command-line parsing | REQ-3316 | `tests::the_file_is_optional_and_a_misspelled_key_is_an_error` |
//! | Environment values override daemon settings | configuration, project-model or command-line parsing | REQ-3316 | `tests::daemon_keys_load_and_environment_overrides_each` |
//! | User roots are absolute | configuration, project-model or command-line parsing | REQ-3316 | `path::tests::user_config_dir_ignores_empty_and_relative_values` |
//! | A release lookup selects the latest version in each channel and shares the daily result without duplicate notices | a pure data structure or algorithm | REQ-0797 | `release::tests::release_notice_uses_channel_and_is_once_per_version` |
//! | Nightly builds are ignored and leave room for twenty versioned releases in the feed. | a pure data structure or algorithm | REQ-0797 | `release::tests::release_notice_ignores_nightly_builds_and_sees_past_them` |
//! | User and environment opt-outs prevent release lookups | configuration, project-model or command-line parsing | REQ-0797 | `release::tests::release_notice_opt_outs_are_absolute` |
//! | Upgrade notices identify common installation paths | a pure data structure or algorithm | REQ-0797 | `release::tests::release_notice_upgrade_commands` |
//! | Concurrent checks do not wait for the lookup, and a failed attempt is not retried that day | concurrency or cancellation | REQ-0797 | `release::tests::release_notice_concurrent_check_does_not_wait_for_network` |
//! | Every daemon log level loads and can be overridden. | configuration, project-model or command-line parsing | REQ-3316 | `tests::all_daemon_log_levels_load_and_override` |
//! | Syntax errors name the position without quoting build property values. | configuration, project-model or command-line parsing | REQ-3302 | `tests::a_parse_error_names_the_position_and_never_a_property_value` |
//! | Wrong user setting types report their full keys. | configuration, project-model or command-line parsing | REQ-3316 | `tests::wrong_user_key_types_identify_the_configured_key` |
//! | Invalid UTF-8 and a directory in place of the user file report its path. | error path that no source file can reach | REQ-3316 | `tests::unreadable_user_files_report_the_input_path` |
//! | Invalid numeric, boolean and level overrides leave file values in force and name the variable. | configuration, project-model or command-line parsing | REQ-3316 | `tests::invalid_environment_values_keep_the_file_settings` |
//! | Non-Unicode address overrides leave the lower layer in force. | configuration, project-model or command-line parsing | REQ-3316 | `tests::invalid_address_overrides_keep_the_lower_layer` |
//! | Defaults, aliases, and invalid overrides preserve the enabled, address and idle policy. | configuration, project-model or command-line parsing | REQ-3316 | `tests::daemon_defaults_aliases_and_invalid_overrides` |
//! | Memory budgets accept zero and unsigned values, and invalid values warn. | configuration, project-model or command-line parsing | REQ-3316 | `tests::memory_budget_environment_overrides_file` |
//! | Legacy idle and opt-out values preserve their meaning. | configuration, project-model or command-line parsing | REQ-0763 | `tests::legacy_idle_and_opt_out_values_keep_their_meaning` |
//! | The absolute XDG root takes precedence over home. | configuration, project-model or command-line parsing | REQ-3316 | `path::tests::user_config_dir_prefers_xdg_config_home` |
//! | An absent or unusable XDG root falls back to home. | configuration, project-model or command-line parsing | REQ-3316 | `path::tests::user_config_dir_falls_back_to_home_dot_config` |
//! | Windows falls back to USERPROFILE only when HOME is unusable. | configuration, project-model or command-line parsing | REQ-3316 | `path::tests::user_config_dir_uses_userprofile_on_windows_when_home_unset` |
//! | Explicit configuration wins over an ancestor, which wins over the user file. | configuration, project-model or command-line parsing | REQ-8853 | `../../tests/it/smoke.rs::configuration_discovery_check_precedence` |
//! | Formatting obeys the same precedence for both languages. | configuration, project-model or command-line parsing | REQ-8853 | `../../tests/it/smoke.rs::configuration_discovery_fmt_precedence` |
//! | Init-script paths end in a file name on both path syntaxes. | configuration, project-model or command-line parsing | REQ-1140 | `sync::tests::init_script_paths_name_files_on_either_platform` |
//! | Build argument names, values, and relative paths enforce portable syntax. | configuration, project-model or command-line parsing | REQ-1140 | `sync::tests::build_arguments_reject_ambiguous_names_and_nul_values` |
//! | Long Bazel package paths enforce the final recursive wildcard rule. | property over generated input | REQ-9521 | `sync::tests::long_bazel_package_paths_preserve_final_wildcard_rules` |
//! | Bazel target patterns accept supported package, target and repository forms. | configuration, project-model or command-line parsing | REQ-9521 | `sync::tests::accepts_valid_bazel_target_patterns` |
//! | Malformed Bazel target patterns are refused. | configuration, project-model or command-line parsing | REQ-9521 | `sync::tests::rejects_invalid_bazel_target_patterns` |
//! | A rejected notice can be delivered from the cache, with another lookup after one day. | a pure data structure or algorithm | REQ-0797 | `release::tests::failed_notice_delivery_reuses_the_cached_result` |
//! | A release lookup requires recording the attempt first. | error path that no source file can reach | REQ-0797 | `release::tests::release_state_failure_prevents_a_lookup` |
//! | A response at the byte limit is accepted and a longer one is refused even when its prefix is valid. | error path that no source file can reach | REQ-0797 | `release::tests::oversized_release_response_is_not_a_valid_prefix` |
//!
//! The daemon reader delegates workspace defaults to the project schema,
//! including newer schema-version errors. CLI and LSP integration tests
//! exercise selection, command-line overrides, and report delivery. The
//! release worker's real DNS, TLS, system clock and OS storage failures
//! are deliberately silent as it must preserve ordinary command outcomes.
//! Tests inject local response, lock and persistence failures without
//! external network access or changes to the process environment.

#[cfg(test)]
use vlie_test_support as _;

use std::error::Error as _;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

mod path;
/// Release notices and their user-scoped state.
pub mod release;
/// Build argument validation shared by workspace configuration and the CLI.
pub mod sync;

pub use path::user_config_dir;

/// The file's name in the user configuration directory.
pub const USER_CONFIG_FILE_NAME: &str = "config.toml";

/// The daemon settings from the user configuration. The file loader accepts
/// project-default tables as well; unknown top-level and daemon keys are errors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct UserConfig {
    /// The background daemon.
    pub daemon: DaemonConfig,
    /// Whether to check for newer releases (enabled by default).
    pub release_check: Option<bool>,
}

/// The `[daemon]` table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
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
#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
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
    let message = error.message();
    let Some(before) = text.get(..span.start) else {
        return message.to_owned();
    };
    let line = before.matches('\n').count() + 1;
    let column = before.chars().rev().take_while(|c| *c != '\n').count() + 1;
    format!("TOML parse error at line {line}, column {column}: {message}")
}

/// Loads the user configuration, or the default when the user has none.
///
/// # Errors
///
/// Fails when the file can't be read or parsed.
pub fn load() -> Result<UserConfig, ConfigError> {
    match user_config_dir() {
        Some(dir) => load_in(&dir),
        None => Ok(UserConfig::default()),
    }
}

fn load_in(dir: &Path) -> Result<UserConfig, ConfigError> {
    let path = dir.join(USER_CONFIG_FILE_NAME);
    match fs::read_to_string(&path) {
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

// Project defaults are validated by vlie-project when selected for a workspace.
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
    /// Loads the user file and applies the process environment.
    pub fn effective(mut warn: impl FnMut(String)) -> Self {
        let config = load().unwrap_or_else(|error| {
            let message = error
                .source()
                .map_or_else(|| error.to_string(), |source| format!("{error}: {source}"));
            warn(format!("ignoring the user configuration: {message}"));
            UserConfig::default()
        });
        config
            .daemon
            .with_environment(|key| std::env::var_os(key), warn)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_daemon_log_levels_load_and_override() {
        let dir = tempfile::tempdir().unwrap();
        for level in [
            LogLevel::Trace,
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error,
            LogLevel::Off,
        ] {
            let text = format!("[daemon]\nlog_level = '{}'\n", level.as_str());
            fs::write(dir.path().join(USER_CONFIG_FILE_NAME), text).unwrap();
            assert_eq!(load_in(dir.path()).unwrap().daemon.log_level, Some(level));
            let effective = DaemonConfig::default().with_environment(
                |name| (name == "VLIE_DAEMON_LOG_LEVEL").then(|| level.as_str().into()),
                |warning| panic!("{warning}"),
            );
            assert_eq!(effective.log_level, Some(level));
        }
    }

    #[test]
    fn a_parse_error_names_the_position_and_never_a_property_value() {
        let dir = tempfile::tempdir().unwrap();
        let text = "[sync.gradle.properties]\ntoken = \"hunter2\n";
        fs::write(dir.path().join(USER_CONFIG_FILE_NAME), text).unwrap();
        let error = load_in(dir.path()).unwrap_err();
        let shown = format!("{error} {error:?}");
        assert!(shown.contains("at line 2, column "), "{shown}");
        assert!(!shown.contains("hunter2"), "{shown}");
    }

    #[test]
    fn wrong_user_key_types_identify_the_configured_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(USER_CONFIG_FILE_NAME);
        for (text, key) in [
            ("[daemon]\nenabled = 12", "daemon.enabled"),
            (
                "[daemon]\nidle_timeout_secs = -1",
                "daemon.idle_timeout_secs",
            ),
            ("[daemon]\nmax_memory_mb = 'large'", "daemon.max_memory_mb"),
            ("[daemon]\naddress = false", "daemon.address"),
            ("[daemon]\nlog_level = 'verbose'", "daemon.log_level"),
            ("release_check = 1", "release_check"),
        ] {
            fs::write(&path, text).unwrap();
            let error = load_in(dir.path()).unwrap_err().to_string();
            assert!(error.contains(USER_CONFIG_FILE_NAME), "{error}");
            assert!(error.contains(key), "{key}: {error}");
        }
    }

    #[test]
    fn unreadable_user_files_report_the_input_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(USER_CONFIG_FILE_NAME);
        fs::write(&path, [0xff]).unwrap();
        assert!(matches!(
            load_in(dir.path()),
            Err(ConfigError::Io { path: failed, source })
                if failed == path && source.kind() == ErrorKind::InvalidData
        ));
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(
            matches!(load_in(dir.path()), Err(ConfigError::Io { path: failed, .. }) if failed == path)
        );
    }

    #[test]
    fn invalid_environment_values_keep_the_file_settings() {
        let lower = DaemonConfig {
            enabled: Some(false),
            idle_timeout_secs: Some(20),
            max_memory_mb: Some(1024),
            address: Some("unix:///file".into()),
            log_level: Some(LogLevel::Warn),
        };
        let mut warnings = Vec::new();
        let effective = lower.clone().with_environment(
            |key| match key {
                "VLIE_DAEMON_ENABLED" => Some("yes".into()),
                "VLIE_DAEMON_IDLE_TIMEOUT_SECS" => Some("18446744073709551616".into()),
                "VLIE_DAEMON_MAX_MEMORY_MB" => Some("-1".into()),
                "VLIE_DAEMON_LOG_LEVEL" => Some("warning".into()),
                _ => None,
            },
            |warning| warnings.push(warning),
        );
        assert_eq!(effective, lower);
        for key in [
            "VLIE_DAEMON_ENABLED",
            "VLIE_DAEMON_IDLE_TIMEOUT_SECS",
            "VLIE_DAEMON_MAX_MEMORY_MB",
            "VLIE_DAEMON_LOG_LEVEL",
        ] {
            assert_eq!(
                warnings
                    .iter()
                    .filter(|warning| warning.contains(key))
                    .count(),
                1
            );
        }
        assert_eq!(warnings.len(), 4);
    }

    #[test]
    fn invalid_address_overrides_keep_the_lower_layer() {
        // OsString can contain non-Unicode data on every supported platform.
        #[cfg(unix)]
        let invalid = {
            use std::os::unix::ffi::OsStringExt as _;
            OsString::from_vec(vec![0xff])
        };
        #[cfg(windows)]
        let invalid = {
            use std::os::windows::ffi::OsStringExt as _;
            OsString::from_wide(&[0xd800])
        };
        for key in ["VLIE_DAEMON_ADDRESS", "VLIE_DAEMON_ADDR"] {
            for lower in [None, Some("unix:///file".to_owned())] {
                let mut warnings = Vec::new();
                let config = DaemonConfig {
                    address: lower.clone(),
                    ..DaemonConfig::default()
                };
                let effective = config.with_environment(
                    |name| (name == key).then(|| invalid.clone()),
                    |warning| warnings.push(warning),
                );
                assert_eq!(effective.address, lower);
                assert_eq!(warnings, [format!("ignoring {key}: expected UTF-8")]);
            }
        }
    }

    #[test]
    fn daemon_keys_load_and_environment_overrides_each() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(USER_CONFIG_FILE_NAME),
            r#"[daemon]
enabled = false
idle_timeout_secs = 30
max_memory_mb = 512
address = "unix:///file"
log_level = "warn"
"#,
        )
        .unwrap();
        let config = load_in(dir.path()).unwrap().daemon;
        assert_eq!(config.enabled, Some(false));
        assert_eq!(config.idle_timeout_secs, Some(30));
        assert_eq!(config.max_memory_mb, Some(512));
        assert_eq!(config.address.as_deref(), Some("unix:///file"));
        assert_eq!(config.log_level, Some(LogLevel::Warn));
        let effective = config.with_environment(
            |key| match key {
                "VLIE_DAEMON_ENABLED" => Some("true".into()),
                "VLIE_DAEMON_IDLE_TIMEOUT_SECS" => Some("45".into()),
                "VLIE_DAEMON_IDLE_SECS" => Some("90".into()),
                "VLIE_DAEMON_MAX_MEMORY_MB" => Some("1024".into()),
                "VLIE_DAEMON_ADDRESS" => Some("unix:///env".into()),
                "VLIE_DAEMON_ADDR" => Some("unix:///alias".into()),
                "VLIE_DAEMON_LOG_LEVEL" => Some("debug".into()),
                _ => None,
            },
            |warning| panic!("{warning}"),
        );
        assert_eq!(effective.enabled, Some(true));
        assert_eq!(effective.idle_timeout_secs, Some(45));
        assert_eq!(effective.max_memory_mb, Some(1024));
        assert_eq!(effective.address.as_deref(), Some("unix:///env"));
        assert_eq!(effective.log_level, Some(LogLevel::Debug));
    }

    #[test]
    fn daemon_defaults_aliases_and_invalid_overrides() {
        let defaults =
            DaemonConfig::default().with_environment(|_| None, |warning| panic!("{warning}"));
        assert_eq!(defaults.enabled, Some(true));
        assert_eq!(defaults.idle_timeout_secs, Some(600));
        let mut warnings = Vec::new();
        let effective = defaults.with_environment(
            |key| match key {
                "VLIE_NO_DAEMON" => Some("1".into()),
                "VLIE_DAEMON_ENABLED" => Some("true".into()),
                "VLIE_DAEMON_IDLE_SECS" => Some("0".into()),
                "VLIE_DAEMON_ADDR" => Some("".into()),
                "VLIE_DAEMON_MAX_MEMORY_MB" => Some("-1".into()),
                "VLIE_DAEMON_LOG_LEVEL" => Some("invalid".into()),
                _ => None,
            },
            |warning| warnings.push(warning),
        );
        assert_eq!(effective.enabled, Some(false));
        assert_eq!(effective.idle_timeout_secs, Some(0));
        assert_eq!(effective.address.as_deref(), Some(""));
        assert_eq!(effective.max_memory_mb, None);
        assert_eq!(effective.log_level, None);
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn memory_budget_environment_overrides_file() {
        for (variable, configured, effective, warns) in [
            (None, None, None, false),
            (None, Some(2048), Some(2048), false),
            (Some("512"), Some(2048), Some(512), false),
            (Some(" 512 "), None, Some(512), false),
            (Some("0"), Some(2048), Some(0), false),
            (Some(""), Some(2048), Some(2048), false),
            (Some("2G"), Some(2048), Some(2048), true),
            (Some("-1"), None, None, true),
        ] {
            let config = DaemonConfig {
                max_memory_mb: configured,
                ..DaemonConfig::default()
            };
            let mut warnings = Vec::new();
            let result = config.with_environment(
                |key| {
                    if key == "VLIE_DAEMON_MAX_MEMORY_MB" {
                        variable.map(OsString::from)
                    } else {
                        None
                    }
                },
                |warning| warnings.push(warning),
            );
            assert_eq!(result.max_memory_mb, effective);
            assert_eq!(!warnings.is_empty(), warns);
        }
    }

    #[test]
    fn legacy_idle_and_opt_out_values_keep_their_meaning() {
        for (variable, configured, expected, warned) in [
            (None, None, 600, false),
            (None, Some(30), 30, false),
            (Some("5"), Some(30), 5, false),
            (Some("0"), None, 0, false),
            (Some(""), Some(30), 30, false),
            (Some("ten"), Some(30), 30, true),
            (Some("-1"), None, 600, true),
        ] {
            let config = DaemonConfig {
                idle_timeout_secs: configured,
                ..DaemonConfig::default()
            };
            let mut warnings = Vec::new();
            let effective = config.with_environment(
                |key| {
                    (key == "VLIE_DAEMON_IDLE_SECS")
                        .then(|| variable.map(OsString::from))
                        .flatten()
                },
                |warning| warnings.push(warning),
            );
            assert_eq!(effective.idle_timeout_secs, Some(expected));
            assert_eq!(!warnings.is_empty(), warned);
        }
        for (value, enabled) in [
            (None, true),
            (Some(""), true),
            (Some("0"), true),
            (Some("1"), false),
            (Some("true"), false),
        ] {
            let effective = DaemonConfig::default().with_environment(
                |key| {
                    (key == "VLIE_NO_DAEMON")
                        .then(|| value.map(OsString::from))
                        .flatten()
                },
                |warning| panic!("{warning}"),
            );
            assert_eq!(effective.enabled, Some(enabled));
        }
    }

    #[test]
    fn the_file_is_optional_and_a_misspelled_key_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_in(dir.path()).unwrap(), UserConfig::default());
        for (text, idle) in [
            ("", Some(None)),
            ("[daemon]\n", Some(None)),
            ("[daemon]\nidle_timeout_secs = 30\n", Some(Some(30))),
            (
                "[format]\nindent_width = 2\n[daemon]\nidle_timeout_secs = 30\n",
                Some(Some(30)),
            ),
            ("[daemon]\nidle_timeout = 30\n", None),
            ("[deamon]\nidle_timeout_secs = 30\n", None),
            ("[daemon]\nidle_timeout_secs = -1\n", None),
        ] {
            fs::write(dir.path().join(USER_CONFIG_FILE_NAME), text).unwrap();
            let loaded = load_in(dir.path()).ok();
            let found = loaded.map(|config| config.daemon.idle_timeout_secs);
            assert_eq!(found, idle, "{text:?}");
        }
    }
}
