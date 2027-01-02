// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether the installed skills match the manifest and this binary.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use super::DirectoryStore;
use super::ManifestFileEntry;
use super::SkillBundle;
use super::SkillInstallation;
use super::SkillStore;
use super::SkillsError;
use super::embedded_bundle;
use super::manifest::read_store_manifest;
use super::manifest::sha256_hex;
use super::manifest::validate_relative_path;
use super::stamp_skill_version;

/// Installation status of Vlie's Agent Skills in one skills directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillsStatus {
    /// No `.vlie-skills.manifest.json` exists in the directory.
    NotInstalled,
    /// Installed files match both the manifest and the current binary bundle.
    Current {
        /// Installed skill bundle version.
        version: String,
    },
    /// Installed files are untouched relative to the manifest, but are older
    /// than or differ in content from the current binary bundle.
    Outdated {
        /// Version recorded in `.vlie-skills.manifest.json`.
        installed_version: String,
        /// Version shipped by the current binary.
        binary_version: String,
    },
    /// Installed files are untouched relative to the manifest, and were
    /// installed by a newer version of Vlie than the running binary.
    Newer {
        /// Version recorded in `.vlie-skills.manifest.json`.
        installed_version: String,
        /// Version shipped by the current binary.
        binary_version: String,
    },
    /// One or more manifest-tracked files were modified or removed on disk.
    Modified {
        /// Version recorded in `.vlie-skills.manifest.json`.
        installed_version: String,
        /// Version shipped by the current binary.
        binary_version: String,
        /// Relative POSIX paths whose on-disk contents differ from the manifest or are missing.
        modified_files: Vec<String>,
    },
}

impl fmt::Display for SkillsStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("not installed"),
            Self::Current { version } => write!(f, "current (v{version})"),
            Self::Outdated {
                installed_version,
                binary_version,
            } => {
                if installed_version == binary_version {
                    write!(
                        f,
                        "outdated (installed v{installed_version} differs from binary v{binary_version})"
                    )
                } else {
                    write!(
                        f,
                        "outdated (installed v{installed_version} < binary v{binary_version})"
                    )
                }
            }
            Self::Newer {
                installed_version,
                binary_version,
            } => write!(
                f,
                "newer (installed v{installed_version} > binary v{binary_version})"
            ),
            Self::Modified { modified_files, .. } => {
                write!(f, "modified ({})", modified_files.join(", "))
            }
        }
    }
}

/// Inspects the installation status of Vlie's embedded Agent Skills in `dir`.
///
/// # Errors
/// Returns [`SkillsError`] when the manifest is malformed, contains an unsafe
/// path, encounters a symlink or non-regular file, or an I/O error prevents
/// reading a tracked file.
pub fn status(dir: &Path) -> Result<SkillsStatus, SkillsError> {
    status_bundle(dir, &embedded_bundle())
}

/// Inspects the installation status of `dir` against `bundle`.
///
/// # Errors
/// Returns [`SkillsError`] when a path is invalid, the manifest is malformed,
/// encounters a symlink or non-regular file, or an I/O error prevents reading a
/// tracked file.
pub fn status_bundle(dir: &Path, bundle: &SkillBundle<'_>) -> Result<SkillsStatus, SkillsError> {
    SkillInstallation::new(&DirectoryStore::new(dir)).status(bundle)
}

pub(super) fn status_store(
    store: &impl SkillStore,
    bundle: &SkillBundle<'_>,
) -> Result<SkillsStatus, SkillsError> {
    let Some(manifest) = read_store_manifest(store)? else {
        return Ok(SkillsStatus::NotInstalled);
    };

    let mut modified_files = Vec::new();
    for (rel_path, entry) in &manifest.files {
        match store.read(rel_path)? {
            Some(bytes) if sha256_hex(&bytes) == entry.sha256 => {}
            _ => modified_files.push(rel_path.clone()),
        }
    }

    if !modified_files.is_empty() {
        return Ok(SkillsStatus::Modified {
            installed_version: manifest.version,
            binary_version: bundle.version.to_owned(),
            modified_files,
        });
    }

    let mut expected_files = BTreeMap::new();
    for file in &bundle.files {
        validate_relative_path(file.path)?;
        let stamped = stamp_skill_version(file.path, file.contents, bundle.version);
        expected_files.insert(
            file.path.to_owned(),
            ManifestFileEntry {
                sha256: sha256_hex(stamped.as_bytes()),
                version: bundle.version.to_owned(),
            },
        );
    }

    match compare_versions(&manifest.version, bundle.version) {
        Ordering::Less => Ok(SkillsStatus::Outdated {
            installed_version: manifest.version,
            binary_version: bundle.version.to_owned(),
        }),
        Ordering::Greater => Ok(SkillsStatus::Newer {
            installed_version: manifest.version,
            binary_version: bundle.version.to_owned(),
        }),
        Ordering::Equal => {
            if manifest.files == expected_files {
                Ok(SkillsStatus::Current {
                    version: manifest.version,
                })
            } else {
                Ok(SkillsStatus::Outdated {
                    installed_version: manifest.version,
                    binary_version: bundle.version.to_owned(),
                })
            }
        }
    }
}

/// Compares two SemVer 2.0.0 version strings (ignoring optional `+build`
/// metadata), falling back to lexical ordering for non-SemVer strings.
pub(super) fn compare_versions(installed: &str, binary: &str) -> Ordering {
    match (
        semver::Version::parse(installed),
        semver::Version::parse(binary),
    ) {
        (Ok(a), Ok(b)) => a.cmp_precedence(&b),
        _ => installed.cmp(binary),
    }
}
