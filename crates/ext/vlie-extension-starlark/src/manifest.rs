// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An extension's `vlie-extension.toml` (ADR-0686, SPC-0330).
//!
//! The manifest is read as untrusted input before any of the extension's
//! Starlark runs: every key is checked, and an unknown one refuses the
//! extension, so a manifest written for a later API never half-loads. Each
//! kind an extension holds has its own table, which is there exactly when
//! `kinds` names it.

use std::collections::BTreeMap;

use semver::{Version, VersionReq};
use serde::Deserialize;
use smol_str::SmolStr;
use vlie_extension_abi::{API_VERSION, FilePrecondition, SCRIPT_API_VERSION};

use crate::args::{ArgDecl, ArgDeclError, ArgSchema, ArgType, is_one_line};

/// [`API_VERSION`] in the form a manifest's `api` range is matched against.
const HOST_API: Version = Version::new(API_VERSION.major, API_VERSION.minor, API_VERSION.patch);

/// The additive Java API remains available to existing manifests.
const LEGACY_API: Version = Version::new(1, 5, 0);

/// [`SCRIPT_API_VERSION`] in the form a `script_api` range is matched
/// against.
const HOST_SCRIPT_API: Version = Version::new(
    SCRIPT_API_VERSION.major,
    SCRIPT_API_VERSION.minor,
    SCRIPT_API_VERSION.patch,
);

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

/// What a manifest says about an extension's processor plugin.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PluginManifest {
    /// The entry `.star` file, a relative path inside the directory.
    pub entry: String,
    pub enable: Enable,
    pub library: Option<Library>,
    /// The configuration files the plugin reads, by bare file name, such as
    /// `lombok.config` (ADR-0687).
    pub config: Vec<SmolStr>,
    /// The keyword a configuration file's import line starts with, such as
    /// `import`, or `None` when the files import nothing (ADR-0688).
    pub config_import: Option<SmolStr>,
}

impl PluginManifest {
    /// The processor whose run enables the plugin, if one does.
    pub fn processor(&self) -> Option<&str> {
        match &self.enable {
            Enable::Processor(p) => Some(p),
            Enable::Always => None,
        }
    }
}

/// How settled a host call of the script API is, and so the least settled
/// call a script may make (REQ-0795).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stability {
    /// Changes only with the script API's major version once that is 1.
    Stable,
    /// May change with any minor version.
    Experimental,
}

impl Stability {
    /// The word its documentation marks a call with.
    pub fn as_str(self) -> &'static str {
        match self {
            Stability::Stable => "stable",
            Stability::Experimental => "experimental",
        }
    }
}

/// What a manifest says about an extension's script.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScriptManifest {
    /// The entry `.star` file, a relative path inside the directory.
    pub entry: String,
    /// The name the command line and MCP call it by.
    pub name: SmolStr,
    /// What it answers, in one line.
    pub description: String,
    pub args: ArgSchema,
    /// File preconditions for a transform; ordinary scripts have none.
    pub applies_to: Option<Vec<FilePrecondition>>,
}

/// A validated manifest, which holds at least one kind.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Manifest {
    pub id: SmolStr,
    pub version: Version,
    pub api: VersionReq,
    /// The versions of the script API its script is written for, or `None`
    /// for a script that needs only stable calls.
    pub script_api: Option<VersionReq>,
    pub description: String,
    /// The processor plugin, when `kinds` holds `plugin`.
    pub plugin: Option<PluginManifest>,
    /// The script, when `kinds` holds `script`.
    pub script: Option<ScriptManifest>,
    /// The transform, when `kinds` holds `transform`.
    pub transform: Option<ScriptManifest>,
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
    #[error("it needs script API {needs}, and this Vlie offers {SCRIPT_API_VERSION}")]
    ScriptApi { needs: String },
    #[error("kinds {0:?} must be unique and drawn from `plugin`, `script` and `transform`")]
    Kinds(Vec<String>),
    #[error("kinds hold `{kind}`, so the manifest needs a [{table}] table")]
    MissingTable {
        kind: &'static str,
        table: &'static str,
    },
    #[error("`{key}` is given, but kinds don't hold `{kind}`")]
    StrayKey {
        kind: &'static str,
        key: &'static str,
    },
    #[error("script name `{0}` isn't a lowercase name of letters, digits, `-` and `_`")]
    ScriptName(String),
    #[error("the script's description isn't one line of text")]
    ScriptDescription,
    #[error("invalid transform precondition `{0}`")]
    Precondition(String),
    #[error("[transform] must give `applies_to`")]
    MissingPreconditions,
    #[error("`applies_to` belongs in [transform]")]
    ScriptPreconditions,
    #[error("script and transform must have distinct names")]
    DuplicateScriptName,
    #[error(transparent)]
    Arg(#[from] ArgDeclError),
    #[error("entry `{0}` isn't a relative path to a `.star` file inside the extension")]
    Entry(String),
    #[error("[enable] must give a `processor` or `always = true`")]
    Enable,
    #[error("`library` `{0}` isn't a `group:artifact` coordinate")]
    Library(String),
    #[error("`library_versions` requires `library`")]
    LibraryVersionsWithoutLibrary,
    #[error("config file `{0}` isn't a bare file name")]
    Config(String),
    #[error("config_import `{0}` isn't one word of letters")]
    ConfigImport(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    extension: RawExtension,
    plugin: Option<RawPlugin>,
    enable: Option<RawEnable>,
    script: Option<RawScript>,
    transform: Option<RawScript>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExtension {
    id: String,
    version: String,
    api: String,
    script_api: Option<String>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScript {
    entry: String,
    name: String,
    description: String,
    #[serde(default)]
    args: BTreeMap<String, RawArg>,
    applies_to: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawArg {
    #[serde(rename = "type")]
    ty: String,
    values: Option<Vec<String>>,
    default: Option<serde_json::Value>,
    description: String,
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
pub(crate) fn is_extension_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn is_relative_star_path(path: &str) -> bool {
    path.ends_with(".star")
        && !path.starts_with('/')
        && !path.contains(['\\', ':', '\0'])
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

fn version_req(key: &'static str, value: &str) -> Result<VersionReq, ManifestError> {
    VersionReq::parse(value).map_err(|e| ManifestError::Version {
        key,
        value: value.to_owned(),
        reason: e.to_string(),
    })
}

/// The tables of `kind`, which must be there when `kinds` holds it and
/// absent when it doesn't.
fn of_kind<T>(
    held: bool,
    kind: &'static str,
    table: &'static str,
    value: Option<T>,
) -> Result<Option<T>, ManifestError> {
    match (held, value) {
        (true, None) => Err(ManifestError::MissingTable { kind, table }),
        (false, Some(_)) => Err(ManifestError::StrayKey { kind, key: table }),
        (_, value) => Ok(value),
    }
}

impl Enable {
    fn parse(processor: Option<String>, always: bool) -> Result<Enable, ManifestError> {
        match (processor, always) {
            (Some(processor), false) if is_binary_name(&processor) => {
                Ok(Enable::Processor(processor.into()))
            }
            (None, true) => Ok(Enable::Always),
            _ => Err(ManifestError::Enable),
        }
    }
}

impl Library {
    fn parse(
        coordinate: Option<String>,
        versions: Option<&str>,
    ) -> Result<Option<Library>, ManifestError> {
        let coordinate = match (coordinate, versions) {
            (Some(coordinate), _) => coordinate,
            (None, None) => return Ok(None),
            (None, Some(_)) => return Err(ManifestError::LibraryVersionsWithoutLibrary),
        };
        let mut parts = coordinate.split(':');
        let valid = matches!(
            (parts.next(), parts.next(), parts.next()),
            (Some(g), Some(a), None) if !g.is_empty() && !a.is_empty()
        );
        if !valid {
            return Err(ManifestError::Library(coordinate));
        }
        Ok(Some(Library {
            coordinate: coordinate.into(),
            versions: match versions {
                Some(versions) => version_req("library_versions", versions)?,
                None => VersionReq::STAR,
            },
        }))
    }
}

impl PluginManifest {
    fn parse(raw: RawPlugin, enable: RawEnable) -> Result<PluginManifest, ManifestError> {
        if !is_relative_star_path(&raw.entry) {
            return Err(ManifestError::Entry(raw.entry));
        }
        let library = Library::parse(enable.library, enable.library_versions.as_deref())?;
        let enable = Enable::parse(enable.processor, enable.always)?;
        if let Some(bad) = raw.config.iter().find(|n| !is_bare_file_name(n)) {
            return Err(ManifestError::Config(bad.clone()));
        }
        if let Some(word) = &raw.config_import
            && (word.is_empty() || word.len() > 32 || !word.chars().all(char::is_alphabetic))
        {
            return Err(ManifestError::ConfigImport(word.clone()));
        }
        Ok(PluginManifest {
            entry: raw.entry,
            enable,
            library,
            config: raw.config.into_iter().map(SmolStr::from).collect(),
            config_import: raw.config_import.map(SmolStr::from),
        })
    }
}

enum ScriptKind {
    Script,
    Transform,
}

impl ScriptManifest {
    fn parse(raw: RawScript, kind: ScriptKind) -> Result<ScriptManifest, ManifestError> {
        let applies_to = match (kind, raw.applies_to) {
            (ScriptKind::Transform, Some(entries)) => Some(
                entries
                    .into_iter()
                    .map(precondition)
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            (ScriptKind::Transform, None) => return Err(ManifestError::MissingPreconditions),
            (ScriptKind::Script, Some(_)) => return Err(ManifestError::ScriptPreconditions),
            (ScriptKind::Script, None) => None,
        };
        if !is_relative_star_path(&raw.entry) {
            return Err(ManifestError::Entry(raw.entry));
        }
        if !is_extension_id(&raw.name) {
            return Err(ManifestError::ScriptName(raw.name));
        }
        if !is_one_line(&raw.description) {
            return Err(ManifestError::ScriptDescription);
        }
        let args = raw
            .args
            .into_iter()
            .map(|(name, arg)| {
                let ty =
                    ArgType::parse(&arg.ty, arg.values).map_err(|reason| ArgDeclError::Type {
                        name: name.as_str().into(),
                        reason,
                    })?;
                ArgDecl::new(&name, ty, arg.default.as_ref(), &arg.description)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ScriptManifest {
            entry: raw.entry,
            name: raw.name.into(),
            description: raw.description,
            args: ArgSchema::new(args),
            applies_to,
        })
    }
}

fn precondition(value: String) -> Result<FilePrecondition, ManifestError> {
    if value.contains(['/', '*', '?', '[', ']', '{', '}', '\\', '\0']) {
        if value.starts_with('/')
            || value.contains(['\\', '\0'])
            || value.split('/').any(|segment| segment == "..")
        {
            return Err(ManifestError::Precondition(value));
        }
        globset::GlobBuilder::new(&value)
            .literal_separator(true)
            .build()
            .map_err(|_| ManifestError::Precondition(value.clone()))?;
        Ok(FilePrecondition::Glob(value.into()))
    } else if is_binary_name(&value) {
        Ok(FilePrecondition::Name(value.into()))
    } else {
        Err(ManifestError::Precondition(value))
    }
}

/// Whether `range` holds `host` or an earlier minor version in the same major
/// line whose stable calls `host` still offers.
fn admits_script_api_for(range: &VersionReq, host: &Version) -> bool {
    let first_minor = u64::from(host.major == 0);
    range.matches(host)
        || (first_minor..host.minor).any(|minor| range.matches(&Version::new(host.major, minor, 0)))
}

/// Whether `range` holds this script API version or an earlier minor one,
/// whose stable calls this version still offers.
fn admits_an_offered_script_api(range: &VersionReq) -> bool {
    admits_script_api_for(range, &HOST_SCRIPT_API)
}

impl Manifest {
    /// Reads and validates `text`, refusing an extension whose API range
    /// excludes both [`API_VERSION`] and the supported Java API version
    /// 1.5.0, one with a script whose range excludes [`API_VERSION`], or one
    /// whose script API range excludes every version this Vlie
    /// offers.
    ///
    /// # Errors
    ///
    /// Returns the first rule the manifest breaks.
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
        let api = version_req("api", &ext.api)?;
        let mut seen_kinds = std::collections::BTreeSet::new();
        let has_duplicate_kind = ext.kinds.iter().any(|k| !seen_kinds.insert(k.as_str()));
        if ext.kinds.is_empty()
            || has_duplicate_kind
            || ext
                .kinds
                .iter()
                .any(|k| k != "plugin" && k != "script" && k != "transform")
        {
            return Err(ManifestError::Kinds(ext.kinds));
        }
        let holds = |kind: &str| ext.kinds.iter().any(|k| k == kind);
        let (is_plugin, is_script, is_transform) =
            (holds("plugin"), holds("script"), holds("transform"));
        // Scripts came with API 2.0, and the 1.x adapter serves plugins alone.
        if !api.matches(&HOST_API) && (is_script || is_transform || !api.matches(&LEGACY_API)) {
            return Err(ManifestError::Api { needs: ext.api });
        }
        let plugin = of_kind(is_plugin, "plugin", "plugin", raw.plugin)?;
        let enable = of_kind(is_plugin, "plugin", "enable", raw.enable)?;
        let script = of_kind(is_script, "script", "script", raw.script)?;
        let transform = of_kind(is_transform, "transform", "transform", raw.transform)?;
        if !is_script && !is_transform && ext.script_api.is_some() {
            return Err(ManifestError::StrayKey {
                kind: "script` or `transform",
                key: "script_api",
            });
        }
        let script_api = ext
            .script_api
            .as_deref()
            .map(|range| version_req("script_api", range))
            .transpose()?;
        if let Some(range) = &script_api
            && !admits_an_offered_script_api(range)
        {
            return Err(ManifestError::ScriptApi {
                needs: range.to_string(),
            });
        }
        let script = script
            .map(|raw| ScriptManifest::parse(raw, ScriptKind::Script))
            .transpose()?;
        let transform = transform
            .map(|raw| ScriptManifest::parse(raw, ScriptKind::Transform))
            .transpose()?;
        if let (Some(script), Some(transform)) = (&script, &transform)
            && script.name == transform.name
        {
            return Err(ManifestError::DuplicateScriptName);
        }
        Ok(Manifest {
            id: ext.id.into(),
            version,
            api,
            script_api,
            description: ext.description,
            plugin: plugin
                .zip(enable)
                .map(|(plugin, enable)| PluginManifest::parse(plugin, enable))
                .transpose()?,
            script,
            transform,
        })
    }

    /// The host calls the script may make. Its author accepts this version's
    /// experimental ones with a `script_api` range that holds the version
    /// this Vlie offers (REQ-0795).
    pub fn script_stability(&self) -> Stability {
        match &self.script_api {
            Some(range) if range.matches(&HOST_SCRIPT_API) => Stability::Experimental,
            _ => Stability::Stable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offered_script_api_includes_minor_zero_for_major_one_and_excludes_zero_zero() {
        let host_v1 = Version::new(1, 2, 0);
        let req_1_0 = VersionReq::parse("=1.0.0").unwrap();
        assert!(admits_script_api_for(&req_1_0, &host_v1));

        let host_v0 = Version::new(0, 2, 0);
        let req_0_0 = VersionReq::parse("=0.0.0").unwrap();
        assert!(!admits_script_api_for(&req_0_0, &host_v0));
        let req_0_1 = VersionReq::parse("=0.1.0").unwrap();
        assert!(admits_script_api_for(&req_0_1, &host_v0));
    }
}
