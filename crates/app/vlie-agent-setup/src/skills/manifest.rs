// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Digest manifest schema, SHA-256 hashing, and relative path validation for
//! embedded Agent Skills (`REQ-6225`, `REQ-6226`).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use serde::Deserialize;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;

use super::DirectoryStore;
use super::SkillStore;
use super::SkillsError;
use super::fs::LOCK_FILE_NAME;

/// Manifest file stored beside installed `vlie-*` skill directories.
pub const MANIFEST_FILE_NAME: &str = ".vlie-skills.manifest.json";

/// Current manifest JSON schema version.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Windows reserved device names rejected in portable relative skill paths.
const RESERVED_WINDOWS_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Per-file record inside `.vlie-skills.manifest.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFileEntry {
    /// Lowercase hexadecimal SHA-256 digest of the installed file bytes.
    pub sha256: String,
    /// Skill version that produced this file.
    pub version: String,
}

/// On-disk digest manifest tracking Vlie-managed skill files in one skills directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillsManifest {
    /// Manifest schema version (currently [`MANIFEST_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Vlie binary version of the skill bundle.
    pub version: String,
    /// Map from relative POSIX path to its recorded digest and version.
    pub files: BTreeMap<String, ManifestFileEntry>,
    /// Identifiers of the agents the skills were set up for. The files stay
    /// while one of them remains.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub agents: BTreeSet<String>,
}

/// Returns the manifest path `<dir>/.vlie-skills.manifest.json`.
#[must_use]
pub fn manifest_path(dir: &Path) -> PathBuf {
    dir.join(MANIFEST_FILE_NAME)
}

/// Computes the lowercase hexadecimal SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        write!(out, "{byte:02x}").expect("invariant: writing to String succeeds");
    }
    out
}

/// Reads and validates `.vlie-skills.manifest.json` from `dir`, returning
/// `Ok(None)` when the manifest does not exist.
///
/// # Errors
/// Returns [`SkillsError`] when the manifest is a symlink or non-regular file,
/// cannot be read, cannot be parsed, uses an unsupported schema version, or
/// lists an invalid relative path.
pub fn read_manifest(dir: &Path) -> Result<Option<SkillsManifest>, SkillsError> {
    read_store_manifest(&DirectoryStore::new(dir))
}

pub(super) fn read_store_manifest(
    store: &impl SkillStore,
) -> Result<Option<SkillsManifest>, SkillsError> {
    let path = manifest_path(store.root());
    let Some(bytes) = store.manifest()? else {
        return Ok(None);
    };
    let manifest: SkillsManifest =
        serde_json::from_slice(&bytes).map_err(|error| SkillsError::InvalidManifest {
            path: path.clone(),
            message: error.to_string(),
        })?;
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        return Err(SkillsError::UnsupportedManifestVersion {
            path,
            found: manifest.schema_version,
        });
    }
    for rel_path in manifest.files.keys() {
        validate_relative_path(rel_path)?;
    }
    Ok(Some(manifest))
}

pub(super) fn write_manifest(
    store: &impl SkillStore,
    manifest: &SkillsManifest,
) -> Result<(), SkillsError> {
    store.write_manifest(render_manifest(manifest).as_bytes())
}

/// The text of the manifest file.
pub(super) fn render_manifest(manifest: &SkillsManifest) -> String {
    let mut json =
        serde_json::to_string_pretty(manifest).expect("invariant: SkillsManifest serializes");
    json.push('\n');
    json
}

/// Validates that `rel_path` is a portable, confined relative POSIX path.
///
/// Rejects empty paths, reserved metadata files, absolute paths, traversal
/// segments, backslashes, NUL bytes, drive/ADS colons, trailing dots or spaces,
/// and Windows reserved device names.
///
/// # Errors
/// Returns [`SkillsError::InvalidPath`] when the path is unsafe.
pub fn validate_relative_path(rel_path: &str) -> Result<(), SkillsError> {
    if rel_path.is_empty()
        || rel_path == MANIFEST_FILE_NAME
        || rel_path == LOCK_FILE_NAME
        || rel_path.starts_with('/')
        || rel_path.ends_with('/')
        || rel_path.contains('\\')
        || rel_path.contains('\0')
        || rel_path.contains(':')
    {
        return Err(SkillsError::InvalidPath {
            rel_path: rel_path.to_owned(),
        });
    }
    for segment in rel_path.split('/') {
        if !is_safe_segment(segment) {
            return Err(SkillsError::InvalidPath {
                rel_path: rel_path.to_owned(),
            });
        }
    }
    Ok(())
}

fn is_safe_segment(segment: &str) -> bool {
    if segment.is_empty()
        || segment == "."
        || segment == ".."
        || segment.ends_with(' ')
        || segment.ends_with('.')
    {
        return false;
    }
    let stem = segment.split('.').next().unwrap_or(segment);
    if RESERVED_WINDOWS_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return false;
    }
    let mut components = Path::new(segment).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

/// Constructs a native path from a validated relative POSIX skill path.
pub(super) fn target_path(root: &Path, relative_path: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    path.extend(relative_path.split('/'));
    path
}
