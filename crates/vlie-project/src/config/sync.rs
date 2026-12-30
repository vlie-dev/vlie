// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build sync configuration and its validation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vlie_config::sync::{
    valid_profile, valid_property, valid_variable, validate_bazel_target_pattern,
    validate_init_script,
};

use super::{ConfigError, InvalidSetting};

/// Build-tool settings shared by explicit and automatic sync.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct SyncSection {
    pub timeout_secs: Option<u64>,
    pub offline: Option<bool>,
    /// Variables, besides the allowed ones, that pass to the build tool.
    pub environment: Vec<String>,
    pub maven: MavenSyncSection,
    pub gradle: GradleSyncSection,
    pub bazel: BazelSyncSection,
}

/// Maven launcher, profile and user property settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct MavenSyncSection {
    /// Explicitly prefer Maven Daemon when installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daemon: Option<bool>,
    pub profiles: Vec<String>,
    pub properties: BTreeMap<String, String>,
}

/// Gradle project properties and workspace-relative init scripts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct GradleSyncSection {
    pub properties: BTreeMap<String, String>,
    pub init_scripts: Vec<PathBuf>,
}

/// Bazel target patterns limiting workspace import.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct BazelSyncSection {
    pub targets: Vec<String>,
}

/// Build tools whose sync configuration accepts named properties.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum BuildPropertyTool {
    /// Maven user properties (`-D`).
    Maven,
    /// Gradle project properties (`-P`).
    Gradle,
}

/// Just the table the build tool needs. Analysis and formatting keys are
/// validated by the full workspace configuration consumer.
#[derive(Deserialize)]
struct RawSyncConfig {
    #[serde(default)]
    sync: SyncSection,
}

fn parse_sync(content: &str, path: &Path) -> Result<SyncSection, ConfigError> {
    super::read_schema_version(content, path)?;
    let raw: RawSyncConfig = toml::from_str(content).map_err(|source| ConfigError::Toml {
        path: path.to_path_buf(),
        source: Box::new(source),
    })?;
    raw.sync
        .validate()
        .map_err(|setting| ConfigError::invalid(path, setting))?;
    Ok(raw.sync)
}

/// Load the build settings without requiring analysis-specific values to be valid.
pub(crate) fn load_sync(path: &Path) -> Result<SyncSection, ConfigError> {
    parse_sync(&super::read_config(path)?, path)
}

/// Find the nearest workspace configuration and load its build settings.
pub(crate) fn load_sync_from(root: &Path) -> Result<SyncSection, ConfigError> {
    match super::find_config_file(root) {
        Some(path) => load_sync(&path),
        None => Ok(SyncSection::default()),
    }
}

impl SyncSection {
    /// Access the named properties for the designated build tool.
    pub fn properties_mut(&mut self, tool: BuildPropertyTool) -> &mut BTreeMap<String, String> {
        match tool {
            BuildPropertyTool::Maven => &mut self.maven.properties,
            BuildPropertyTool::Gradle => &mut self.gradle.properties,
        }
    }

    /// Validate the values before they can become build arguments.
    ///
    /// # Errors
    /// Returns the invalid sync key and the reason its value is rejected.
    pub fn validate(&self) -> Result<(), InvalidSetting> {
        let invalid = |key, reason| InvalidSetting::InvalidSync { key, reason };
        if self
            .timeout_secs
            .is_some_and(|seconds| !(1..=u64::from(u32::MAX)).contains(&seconds))
        {
            return Err(invalid(
                "timeout_secs",
                "expected seconds from 1 to 4294967295",
            ));
        }
        if self.environment.iter().any(|name| !valid_variable(name)) {
            return Err(invalid(
                "environment",
                "expected environment variable names",
            ));
        }
        if self
            .maven
            .profiles
            .iter()
            .any(|profile| !valid_profile(profile))
        {
            return Err(invalid(
                "maven.profiles",
                "expected nonempty individual profile names",
            ));
        }
        for (key, properties) in [
            ("maven.properties", &self.maven.properties),
            ("gradle.properties", &self.gradle.properties),
        ] {
            if properties
                .iter()
                .any(|(name, value)| !valid_property(name, value))
            {
                return Err(invalid(
                    key,
                    "expected nonempty property names and valid argument values",
                ));
            }
        }
        for path in &self.gradle.init_scripts {
            let raw = path
                .to_str()
                .ok_or_else(|| invalid("gradle.init_scripts", "expected a Unicode path"))?;
            validate_init_script(raw).map_err(|reason| invalid("gradle.init_scripts", reason))?;
        }
        for pattern in &self.bazel.targets {
            validate_bazel_target_pattern(pattern).map_err(|reason| {
                InvalidSetting::InvalidBazelTarget {
                    pattern: pattern.clone(),
                    reason,
                }
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(content: &str) -> Result<crate::config::Config, ConfigError> {
        crate::config::parse(content, Path::new(".vlie.toml"))
    }

    #[test]
    fn sync_loads_its_table_without_validating_unrelated_settings() {
        let path = Path::new(".vlie.toml");
        let content = "[project]\njava_version = '17'\n[sync]\noffline = true\n";
        assert_eq!(parse_sync(content, path).unwrap().offline, Some(true));
        assert!(super::super::parse(content, path).is_err());
        assert!(matches!(
            parse_sync("[sync]\ntimeout_secs = 0", path),
            Err(ConfigError::Invalid {
                setting: InvalidSetting::InvalidSync {
                    key: "timeout_secs",
                    ..
                },
                ..
            })
        ));
        assert!(matches!(
            parse_sync("[sync]\noffline = 'yes'", path),
            Err(ConfigError::Toml { .. })
        ));
        assert!(matches!(
            parse_sync("schema_version = 999\n[sync]\noffline = true", path),
            Err(ConfigError::Invalid {
                setting: InvalidSetting::UnsupportedSchemaVersion { .. },
                ..
            })
        ));
        assert!(matches!(
            parse_sync("[sync", path),
            Err(ConfigError::Toml { .. })
        ));
    }

    #[test]
    fn sync_settings_parse_and_validate() {
        let config = parse_str(
            r#"
            [sync]
            timeout_secs = 42
            offline = true
            [sync.maven]
            daemon = true
            profiles = ["extra"]
            properties = { feature = "enabled" }
            [sync.gradle]
            properties = { feature = "enabled" }
            init_scripts = ["gradle/setup.gradle"]
            [sync.bazel]
            targets = ["//services/...", "-//services/legacy/..."]
        "#,
        )
        .unwrap();
        assert_eq!(config.sync.timeout_secs, Some(42));
        assert_eq!(config.sync.offline, Some(true));
        assert_eq!(config.sync.maven.daemon, Some(true));
        assert_eq!(config.sync.maven.profiles, ["extra"]);
        assert_eq!(config.sync.maven.properties["feature"], "enabled");
        assert_eq!(config.sync.gradle.properties["feature"], "enabled");
        assert_eq!(
            config.sync.gradle.init_scripts,
            [PathBuf::from("gradle/setup.gradle")]
        );
        assert_eq!(
            config.sync.bazel.targets,
            ["//services/...", "-//services/legacy/..."]
        );
        assert!(parse_str("[sync.maven]\ndaemon = 'yes'").is_err());
        assert_eq!(parse_str("").unwrap().sync.maven.daemon, None);
        let err = parse_str("[sync.bazel]\ntargets = ['//bad/*']").unwrap_err();
        assert!(
            matches!(err, ConfigError::Invalid { setting: InvalidSetting::InvalidBazelTarget { ref pattern, .. }, .. } if pattern == "//bad/*"),
            "{err:?}"
        );
        assert!(err.to_string().contains("//bad/*"), "{err}");
        for path in [
            "C:/setup.gradle",
            "\\setup.gradle",
            "..\\setup.gradle",
            "/setup.gradle",
            "gradle/",
            "gradle\\",
        ] {
            let text = format!("[sync.gradle]\ninit_scripts = [{path:?}]");
            assert!(matches!(
                parse_str(&text),
                Err(ConfigError::Invalid {
                    setting: InvalidSetting::InvalidSync {
                        key: "gradle.init_scripts",
                        ..
                    },
                    ..
                })
            ));
        }
        for (text, key) in [
            ("[sync]\ntimeout_secs = 0", "timeout_secs"),
            ("[sync]\ntimeout_secs = 9223372036854775807", "timeout_secs"),
            ("[sync.maven]\nprofiles = ['']", "maven.profiles"),
            (
                "[sync.gradle]\nproperties = { '' = 'value' }",
                "gradle.properties",
            ),
            (
                "[sync.gradle]\ninit_scripts = ['../setup.gradle']",
                "gradle.init_scripts",
            ),
        ] {
            assert!(
                matches!(parse_str(text), Err(ConfigError::Invalid { setting: InvalidSetting::InvalidSync { key: actual, .. }, .. }) if actual == key)
            );
        }
    }
}
