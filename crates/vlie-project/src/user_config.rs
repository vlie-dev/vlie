// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The user's own configuration, `config.toml` in
//! [`vlie_common::user_config_dir`]: how Vlie runs on this machine, for every
//! project. What a project's analysis does is `.vlie.toml`'s alone.

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::Deserialize;

use crate::config::ConfigError;

/// The file's name in the user configuration directory.
pub const USER_CONFIG_FILE_NAME: &str = "config.toml";

/// Overrides the user configuration's `[daemon] max_memory_mb`.
pub const MAX_MEMORY_VAR: &str = "VLIE_DAEMON_MAX_MEMORY_MB";

/// The user configuration. A key it doesn't know is an error, so a misspelled
/// one doesn't go unnoticed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UserConfig {
    /// The background daemon.
    pub daemon: DaemonConfig,
}

/// The `[daemon]` table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DaemonConfig {
    /// How many seconds the daemon stays without a connected client.
    pub idle_timeout_secs: Option<u64>,
    /// The resident memory, in MiB, the daemon keeps itself within by
    /// hibernating idle sessions. Zero turns the budget off.
    pub max_memory_mb: Option<u64>,
}

impl DaemonConfig {
    /// Let `variable`, the value of [`MAX_MEMORY_VAR`], override
    /// `max_memory_mb`. An empty one says nothing. Returns what to report
    /// about a value that is no number of MiB, which changes nothing.
    pub fn override_max_memory_mb(&mut self, variable: Option<&OsStr>) -> Option<String> {
        let value = variable.filter(|value| !value.is_empty())?;
        match value.to_str().and_then(|value| value.trim().parse().ok()) {
            Some(mb) => {
                self.max_memory_mb = Some(mb);
                None
            }
            None => Some(format!(
                "ignoring {MAX_MEMORY_VAR}={value:?}, which is no whole number of MiB"
            )),
        }
    }
}

/// Loads the user configuration, or the default when the user has none.
///
/// # Errors
///
/// Fails when the file can't be read or parsed.
pub fn load() -> Result<UserConfig, ConfigError> {
    match vlie_common::user_config_dir() {
        Some(dir) => load_in(&dir),
        None => Ok(UserConfig::default()),
    }
}

fn load_in(dir: &Path) -> Result<UserConfig, ConfigError> {
    let path = dir.join(USER_CONFIG_FILE_NAME);
    match fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).map_err(|source| ConfigError::Toml {
            path,
            source: Box::new(source),
        }),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(UserConfig::default()),
        Err(source) => Err(ConfigError::Io { path, source }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_overrides_the_memory_budget() {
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
            let mut config = DaemonConfig {
                max_memory_mb: configured,
                ..DaemonConfig::default()
            };
            let warning = config.override_max_memory_mb(variable.map(OsStr::new));
            assert_eq!(
                (config.max_memory_mb, warning.is_some()),
                (effective, warns),
                "{variable:?} over {configured:?}"
            );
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
            ("[daemon]\nidle_timeout = 30\n", None),
            ("[deamon]\nidle_timeout_secs = 30\n", None),
            ("[daemon]\nidle_timeout_secs = -1\n", None),
            ("[daemon]\nmax_memory_mb = 2048\n", Some(None)),
            ("[daemon]\nmax_memory = 2048\n", None),
        ] {
            fs::write(dir.path().join(USER_CONFIG_FILE_NAME), text).unwrap();
            let loaded = load_in(dir.path()).ok();
            let found = loaded.map(|config| config.daemon.idle_timeout_secs);
            assert_eq!(found, idle, "{text:?}");
        }
    }
}
