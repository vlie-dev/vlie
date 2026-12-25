// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The user's own configuration, `config.toml` in
//! [`vlie_common::user_config_dir`]: how Vlie runs on this machine, for every
//! project. What a project's analysis does is `.vlie.toml`'s alone.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::Deserialize;

use crate::config::ConfigError;

/// The file's name in the user configuration directory.
pub const USER_CONFIG_FILE_NAME: &str = "config.toml";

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
        ] {
            fs::write(dir.path().join(USER_CONFIG_FILE_NAME), text).unwrap();
            let loaded = load_in(dir.path()).ok();
            let found = loaded.map(|config| config.daemon.idle_timeout_secs);
            assert_eq!(found, idle, "{text:?}");
        }
    }
}
