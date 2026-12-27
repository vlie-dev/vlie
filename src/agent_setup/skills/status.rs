// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether the installed skills match the manifest and this binary.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use super::ManifestFileEntry;
use super::SkillBundle;
use super::SkillsError;
use super::embedded_bundle;
use super::fs::read_confined_regular_file_if_exists;
use super::fs::resolve_confined_path;
use super::manifest::read_manifest;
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
    let Some(manifest) = read_manifest(dir)? else {
        return Ok(SkillsStatus::NotInstalled);
    };

    let mut modified_files = Vec::new();
    for (rel_path, entry) in &manifest.files {
        let target = resolve_confined_path(dir, rel_path)?;
        match read_confined_regular_file_if_exists(dir, &target)? {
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
    match (parse_semver(installed), parse_semver(binary)) {
        (Some(a), Some(b)) => a
            .core
            .cmp(&b.core)
            .then_with(|| compare_prerelease(a.pre, b.pre)),
        _ => installed.cmp(binary),
    }
}

struct ParsedSemver<'a> {
    core: (u64, u64, u64),
    pre: Option<&'a str>,
}

fn parse_semver(raw: &str) -> Option<ParsedSemver<'_>> {
    let without_build = raw.split('+').next()?;
    let (core_str, pre) = match without_build.split_once('-') {
        Some((core, pre)) if !pre.is_empty() => (core, Some(pre)),
        Some(_) => return None,
        None => (without_build, None),
    };
    let mut parts = core_str.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(ParsedSemver {
        core: (major, minor, patch),
        pre,
    })
}

fn compare_prerelease(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        // A normal release has higher precedence than a pre-release.
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let mut a_ids = a.split('.');
            let mut b_ids = b.split('.');
            loop {
                match (a_ids.next(), b_ids.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(x), Some(y)) => {
                        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                            (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                            (Ok(_), Err(_)) => Ordering::Less,
                            (Err(_), Ok(_)) => Ordering::Greater,
                            (Err(_), Err(_)) => x.cmp(y),
                        };
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}
