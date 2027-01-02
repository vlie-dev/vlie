// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build sync configuration and its validation.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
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
///
/// Its `Debug` form names the properties and leaves out their values, which
/// may be secrets.
#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct MavenSyncSection {
    /// Explicitly prefer Maven Daemon when installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daemon: Option<bool>,
    pub profiles: Vec<String>,
    #[serde(deserialize_with = "property_table")]
    pub properties: BTreeMap<String, String>,
}

impl fmt::Debug for MavenSyncSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MavenSyncSection")
            .field("daemon", &self.daemon)
            .field("profiles", &self.profiles)
            .field("properties", &self.properties.keys())
            .finish()
    }
}

/// Gradle project properties and workspace-relative init scripts.
///
/// Its `Debug` form names the properties and leaves out their values, which
/// may be secrets.
#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct GradleSyncSection {
    #[serde(deserialize_with = "property_table")]
    pub properties: BTreeMap<String, String>,
    pub init_scripts: Vec<PathBuf>,
}

impl fmt::Debug for GradleSyncSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GradleSyncSection")
            .field("properties", &self.properties.keys())
            .field("init_scripts", &self.init_scripts)
            .finish()
    }
}

/// Read a table of build properties. serde's own error for a value of
/// another type quotes the value, which may be a secret, so this one names
/// the property at most.
fn property_table<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    let toml::Value::Table(table) = toml::Value::deserialize(deserializer)? else {
        return Err(D::Error::custom(
            "expected a table of property names and string values",
        ));
    };
    table
        .into_iter()
        .map(|(name, value)| match value {
            toml::Value::String(value) => Ok((name, value)),
            _ => Err(D::Error::custom(format!(
                "expected a string value for the property `{name}`"
            ))),
        })
        .collect()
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
    let raw: RawSyncConfig =
        toml::from_str(content).map_err(|error| ConfigError::toml(path, content, &error))?;
    raw.sync
        .validate()
        .map_err(|setting| ConfigError::invalid(path, setting))?;
    Ok(raw.sync)
}

/// Load the build settings without requiring analysis-specific values to be valid.
///
/// # Errors
/// Returns [`ConfigError`] when the file cannot be read or its `[sync]` section is invalid.
pub fn load_sync(path: &Path) -> Result<SyncSection, ConfigError> {
    load_sync_with(&crate::discovery::DiskWorkspaceSource, path)
}

/// Load sync settings using authorized workspace observations.
///
/// # Errors
/// Returns a configuration error if the file is unreadable or its sync settings are invalid.
pub fn load_sync_with(
    source: &dyn crate::discovery::WorkspaceSource,
    path: &Path,
) -> Result<SyncSection, ConfigError> {
    parse_sync(&super::read_config_from(source, path)?, path)
}

/// Find the nearest workspace configuration and load its build settings.
///
/// # Errors
/// Returns [`ConfigError`] when the discovered file cannot be read or its `[sync]` section is invalid.
pub fn load_sync_from(root: &Path) -> Result<SyncSection, ConfigError> {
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
