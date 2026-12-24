// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An extension's `vlie-extension.toml` (ADR-0686, SPC-0330).
//!
//! The manifest is read as untrusted input before any of the extension's
//! Starlark runs: every key is checked, and an unknown one refuses the
//! extension, so a manifest written for a later API never half-loads.

use semver::{Version, VersionReq};
use serde::Deserialize;
use smol_str::SmolStr;
use vlie_ext_abi::API_VERSION;

/// [`API_VERSION`] in the form a manifest's `api` range is matched against.
const HOST_API: Version = Version::new(API_VERSION.major, API_VERSION.minor, API_VERSION.patch);

/// The additive Java API remains available to existing manifests.
const LEGACY_API: Version = Version::new(1, 5, 0);

/// The manifest's file name in an extension's directory.
pub const MANIFEST_FILE: &str = "vlie-extension.toml";

/// The largest `.star` file an extension may hold.
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

/// When an extension runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Enable {
    /// Where the compilation runs this annotation processor, by binary name.
    Processor(SmolStr),
    /// On every Java file.
    Always,
}

/// The library an extension models.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Library {
    /// Its Maven coordinate, `group:artifact`.
    pub coordinate: SmolStr,
    /// The versions of it the extension models.
    pub versions: VersionReq,
}

/// A validated manifest.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Manifest {
    pub id: SmolStr,
    pub version: Version,
    pub api: VersionReq,
    pub description: String,
    /// The entry `.star` file, a relative path inside the directory.
    pub entry: String,
    pub enable: Enable,
    pub library: Option<Library>,
    /// The configuration files a plugin reads, by bare file name, such as
    /// `lombok.config` (ADR-0687).
    pub config: Vec<SmolStr>,
    /// The keyword a configuration file's import line starts with, such as
    /// `import`, or `None` when the files import nothing (ADR-0688).
    pub config_import: Option<SmolStr>,
}

/// Why a manifest refuses its extension.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("the manifest isn't valid TOML for an extension: {0}")]
    Toml(String),
    #[error("id `{0}` isn't a lowercase name of letters, digits, `-` and `_`")]
    Id(String),
    #[error("`{key}` `{value}` isn't SemVer: {reason}")]
    Version {
        key: &'static str,
        value: String,
        reason: String,
    },
    #[error("it needs extension API {needs}, and this Vlie offers {API_VERSION} and 1.5.0")]
    Api { needs: String },
    #[error("kinds {0:?} name none this Vlie runs; it runs `plugin`")]
    Kinds(Vec<String>),
    #[error("entry `{0}` isn't a relative path to a `.star` file inside the extension")]
    Entry(String),
    #[error("[enable] must give a `processor` or `always = true`")]
    Enable,
    #[error("`library` `{0}` isn't a `group:artifact` coordinate")]
    Library(String),
    #[error("config file `{0}` isn't a bare file name")]
    Config(String),
    #[error("config_import `{0}` isn't one word of letters")]
    ConfigImport(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    extension: RawExtension,
    plugin: RawPlugin,
    enable: RawEnable,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExtension {
    id: String,
    version: String,
    api: String,
    kinds: Vec<String>,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPlugin {
    entry: String,
    #[serde(default)]
    config: Vec<String>,
    config_import: Option<String>,
}

/// Whether `name` is a file name with no directory: no separator, not `.`
/// or `..`, and short.
fn is_bare_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':', '\0'])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEnable {
    processor: Option<String>,
    #[serde(default)]
    always: bool,
    library: Option<String>,
    library_versions: Option<String>,
}

/// Whether `id` is a lowercase extension name.
pub fn is_extension_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn is_relative_star_path(path: &str) -> bool {
    path.ends_with(".star")
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

fn is_binary_name(name: &str) -> bool {
    !name.is_empty()
        && name.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        })
}

impl Manifest {
    /// Reads and validates `text`, refusing an extension whose API range
    /// excludes both [`API_VERSION`] and the supported Java API version 1.5.0.
    pub fn parse(text: &str) -> Result<Manifest, ManifestError> {
        let raw: RawManifest =
            toml::from_str(text).map_err(|e| ManifestError::Toml(e.message().to_string()))?;
        let ext = raw.extension;
        if !is_extension_id(&ext.id) {
            return Err(ManifestError::Id(ext.id));
        }
        let version = Version::parse(&ext.version).map_err(|e| ManifestError::Version {
            key: "version",
            value: ext.version.clone(),
            reason: e.to_string(),
        })?;
        let api = VersionReq::parse(&ext.api).map_err(|e| ManifestError::Version {
            key: "api",
            value: ext.api.clone(),
            reason: e.to_string(),
        })?;
        if !api.matches(&HOST_API) && !api.matches(&LEGACY_API) {
            return Err(ManifestError::Api { needs: ext.api });
        }
        if ext.kinds.iter().any(|k| k != "plugin") || ext.kinds.is_empty() {
            return Err(ManifestError::Kinds(ext.kinds));
        }
        if !is_relative_star_path(&raw.plugin.entry) {
            return Err(ManifestError::Entry(raw.plugin.entry));
        }
        let enable = match (raw.enable.processor, raw.enable.always) {
            (Some(processor), false) if is_binary_name(&processor) => {
                Enable::Processor(processor.into())
            }
            (None, true) => Enable::Always,
            _ => return Err(ManifestError::Enable),
        };
        let library = match (raw.enable.library, raw.enable.library_versions) {
            (None, None) => None,
            (Some(coordinate), versions) => {
                let mut parts = coordinate.split(':');
                let valid = matches!(
                    (parts.next(), parts.next(), parts.next()),
                    (Some(g), Some(a), None) if !g.is_empty() && !a.is_empty()
                );
                if !valid {
                    return Err(ManifestError::Library(coordinate));
                }
                let versions = match versions {
                    Some(v) => VersionReq::parse(&v).map_err(|e| ManifestError::Version {
                        key: "library_versions",
                        value: v.clone(),
                        reason: e.to_string(),
                    })?,
                    None => VersionReq::STAR,
                };
                Some(Library {
                    coordinate: coordinate.into(),
                    versions,
                })
            }
            (None, Some(_)) => return Err(ManifestError::Library(String::new())),
        };
        if let Some(bad) = raw.plugin.config.iter().find(|n| !is_bare_file_name(n)) {
            return Err(ManifestError::Config(bad.clone()));
        }
        if let Some(word) = &raw.plugin.config_import
            && (word.is_empty() || word.len() > 32 || !word.chars().all(|c| c.is_alphabetic()))
        {
            return Err(ManifestError::ConfigImport(word.clone()));
        }
        Ok(Manifest {
            config: raw.plugin.config.into_iter().map(SmolStr::from).collect(),
            config_import: raw.plugin.config_import.map(SmolStr::from),
            id: ext.id.into(),
            version,
            api,
            description: ext.description,
            entry: raw.plugin.entry,
            enable,
            library,
        })
    }

    /// The processor whose run enables the extension, if one does.
    pub fn processor(&self) -> Option<&str> {
        match &self.enable {
            Enable::Processor(p) => Some(p),
            Enable::Always => None,
        }
    }
}
