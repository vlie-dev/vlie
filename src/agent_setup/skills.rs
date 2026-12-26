// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Embedded Agent Skills installer, updater, uninstaller, and status checker
//! backed by a SHA-256 digest manifest (`REQ-6225`, `REQ-6226`).
//!
//! Each supported skills directory (such as `~/.cursor/skills/` or
//! `.agents/skills/`) carries a `.vlie-skills.manifest.json` file alongside the
//! installed `vlie-*` skill bundles. The manifest records every Vlie-managed
//! relative file path, its SHA-256 digest, and its skill version so updates
//! rewrite untouched files atomically, preserve user-modified files with a
//! warning unless `force` is set, remove files dropped by newer Vlie versions,
//! and leave non-Vlie sibling skills untouched.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io;
use std::io::Write as _;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::path::PathBuf;

use serde::Deserialize;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;
use thiserror::Error;

/// Manifest file stored beside installed `vlie-*` skill directories.
pub const MANIFEST_FILE_NAME: &str = ".vlie-skills.manifest.json";

/// Current manifest JSON schema version.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Version of the running `vlie` binary stamped into installed skill bundles.
pub const BINARY_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Raw skill files embedded at compile time from `skills/vlie-*/`.
const RAW_EMBEDDED_FILES: &[(&str, &str)] =
    include!(concat!(env!("OUT_DIR"), "/embedded_skills.rs"));

/// One embedded skill file (a `vlie-*/SKILL.md` or `vlie-*/references/*.md`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct EmbeddedSkillFile {
    /// Relative POSIX path under the skills directory (for example `vlie-cli/SKILL.md`).
    pub path: &'static str,
    /// UTF-8 file contents normalized with `\n` line endings.
    pub contents: &'static str,
}

/// Versioned collection of skill files installed together into a skills directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillBundle<'a> {
    /// Version string stamped into `SKILL.md` frontmatter and the manifest.
    pub version: &'a str,
    /// Relative paths and contents of the files shipped in this bundle.
    pub files: Vec<EmbeddedSkillFile>,
}

/// Returns the canonical skill bundle embedded in this binary, stamped with
/// [`BINARY_VERSION`].
#[must_use]
pub fn embedded_bundle() -> SkillBundle<'static> {
    let files = RAW_EMBEDDED_FILES
        .iter()
        .map(|&(path, contents)| EmbeddedSkillFile { path, contents })
        .collect();
    SkillBundle {
        version: BINARY_VERSION,
        files,
    }
}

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
}

/// Non-fatal warning emitted when a user-modified or unmanaged file is preserved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillWarning {
    /// Relative POSIX path of the affected file.
    pub path: String,
    /// Human-readable reason the file was kept untouched.
    pub message: String,
}

impl fmt::Display for SkillWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// Summary returned by [`install`] and [`install_bundle`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallReport {
    /// Relative POSIX paths newly written or updated on disk.
    pub written: Vec<String>,
    /// Relative POSIX paths already matching the bundle on disk.
    pub unchanged: Vec<String>,
    /// Relative POSIX paths skipped because the file on disk was modified by the user.
    pub skipped: Vec<String>,
    /// Warnings describing any preserved files.
    pub warnings: Vec<SkillWarning>,
    /// Whether `.vlie-skills.manifest.json` was created or updated.
    pub manifest_written: bool,
}

impl InstallReport {
    /// Returns `true` if any skill file or the manifest was written.
    #[must_use]
    pub fn changed(&self) -> bool {
        !self.written.is_empty() || self.manifest_written
    }
}

/// Summary returned by [`update`] and [`update_bundle`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateReport {
    /// Relative POSIX paths written or rewritten on disk.
    pub written: Vec<String>,
    /// Relative POSIX paths already matching the bundle on disk.
    pub unchanged: Vec<String>,
    /// Relative POSIX paths deleted because the current bundle no longer ships them.
    pub removed: Vec<String>,
    /// Relative POSIX paths preserved because they differed from the manifest and `force` was `false`.
    pub skipped: Vec<String>,
    /// Warnings describing preserved user-modified files.
    pub warnings: Vec<SkillWarning>,
    /// Whether `.vlie-skills.manifest.json` was created or updated.
    pub manifest_written: bool,
}

impl UpdateReport {
    /// Returns `true` if any file was written or removed, or the manifest changed.
    #[must_use]
    pub fn changed(&self) -> bool {
        !self.written.is_empty() || !self.removed.is_empty() || self.manifest_written
    }
}

/// Summary returned by [`uninstall`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UninstallReport {
    /// Relative POSIX paths of manifest-tracked files removed from disk.
    pub removed: Vec<String>,
    /// Whether `.vlie-skills.manifest.json` existed and was removed.
    pub manifest_removed: bool,
}

impl UninstallReport {
    /// Returns `true` if any file or the manifest was removed.
    #[must_use]
    pub fn changed(&self) -> bool {
        !self.removed.is_empty() || self.manifest_removed
    }
}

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
    /// Installed files are untouched relative to the manifest, but differ from
    /// the current binary bundle.
    Outdated {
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
                        "outdated (installed v{installed_version}, binary v{binary_version})"
                    )
                } else {
                    write!(
                        f,
                        "outdated (installed v{installed_version} < binary v{binary_version})"
                    )
                }
            }
            Self::Modified { modified_files, .. } => {
                write!(f, "modified ({})", modified_files.join(", "))
            }
        }
    }
}

/// Errors produced while installing, updating, uninstalling, or inspecting Agent Skills.
#[derive(Debug, Error)]
pub enum SkillsError {
    /// `.vlie-skills.manifest.json` could not be parsed as valid JSON.
    #[error("failed to parse skills manifest at `{}`: {message}", path.display())]
    InvalidManifest {
        /// Path to the malformed manifest file.
        path: PathBuf,
        /// Underlying JSON parse diagnostic.
        message: String,
    },
    /// `.vlie-skills.manifest.json` declares an unsupported `schema_version`.
    #[error(
        "unsupported skills manifest schema version {found} at `{}` (expected {MANIFEST_SCHEMA_VERSION})",
        path.display()
    )]
    UnsupportedManifestVersion {
        /// Path to the manifest file.
        path: PathBuf,
        /// Unsupported schema version found in the manifest.
        found: u32,
    },
    /// A manifest or bundle entry contains an unsafe or invalid relative path.
    #[error("invalid relative skill path `{rel_path}`")]
    InvalidPath {
        /// Offending relative path string.
        rel_path: String,
    },
    /// A filesystem read, write, rename, or delete operation failed.
    #[error("i/o error at `{}`", path.display())]
    Io {
        /// Path associated with the failed I/O operation.
        path: PathBuf,
        /// Underlying OS I/O error.
        #[source]
        source: io::Error,
    },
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

/// Stamps `vlie-skill-version: <version>` into a `SKILL.md` file's YAML
/// frontmatter. Non-`SKILL.md` files (such as `references/*.md`) are returned
/// unchanged.
#[must_use]
pub fn stamp_skill_version(rel_path: &str, contents: &str, version: &str) -> String {
    let is_skill_md = rel_path == "SKILL.md" || rel_path.ends_with("/SKILL.md");
    if !is_skill_md {
        return contents.to_owned();
    }
    let Some(after_open) = contents.strip_prefix("---\n") else {
        return contents.to_owned();
    };
    let Some((frontmatter, rest)) = split_frontmatter_end(after_open) else {
        return contents.to_owned();
    };

    let mut out = String::with_capacity(contents.len() + version.len() + 24);
    out.push_str("---\n");
    let mut replaced = false;
    for line in frontmatter.split_inclusive('\n') {
        if line.starts_with("vlie-skill-version:") {
            writeln!(out, "vlie-skill-version: {version}")
                .expect("invariant: writing to String succeeds");
            replaced = true;
        } else {
            out.push_str(line);
        }
    }
    if !replaced {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        writeln!(out, "vlie-skill-version: {version}")
            .expect("invariant: writing to String succeeds");
    }
    out.push_str(rest);
    out
}

fn split_frontmatter_end(after_open: &str) -> Option<(&str, &str)> {
    if after_open.starts_with("---\n") || after_open == "---" {
        return Some(("", after_open));
    }
    let mut offset = 0;
    for line in after_open.split_inclusive('\n') {
        let next = offset + line.len();
        let trimmed = line.strip_suffix('\n').unwrap_or(line);
        if trimmed == "---" {
            return Some((&after_open[..offset], &after_open[offset..]));
        }
        offset = next;
    }
    None
}

/// Installs Vlie's embedded Agent Skills into `dir` and writes
/// `.vlie-skills.manifest.json`.
///
/// Running `install` a second time into an already up-to-date directory makes
/// zero changes on disk. Pre-existing files whose contents differ from the
/// manifest (or are untracked) are preserved with a warning.
///
/// # Errors
/// Returns [`SkillsError`] when the existing manifest is malformed or an I/O
/// operation fails.
pub fn install(dir: &Path) -> Result<InstallReport, SkillsError> {
    install_bundle(dir, &embedded_bundle())
}

/// Installs `bundle` into `dir` and writes `.vlie-skills.manifest.json`.
///
/// # Errors
/// Returns [`SkillsError`] when a bundle or manifest path is invalid, an
/// existing manifest is malformed, or an I/O operation fails.
pub fn install_bundle(dir: &Path, bundle: &SkillBundle<'_>) -> Result<InstallReport, SkillsError> {
    let existing_manifest = read_manifest(dir)?;
    let mut new_files = existing_manifest
        .as_ref()
        .map_or_else(BTreeMap::new, |manifest| manifest.files.clone());

    let mut report = InstallReport::default();
    let mut any_skipped_for_bundle = false;

    for file in &bundle.files {
        validate_relative_path(file.path)?;
        let stamped = stamp_skill_version(file.path, file.contents, bundle.version);
        let desired_sha = sha256_hex(stamped.as_bytes());
        let target = join_relative(dir, file.path);

        match read_optional_bytes(&target)? {
            None => {
                atomic_write_file(&target, stamped.as_bytes())?;
                report.written.push(file.path.to_owned());
                new_files.insert(
                    file.path.to_owned(),
                    ManifestFileEntry {
                        sha256: desired_sha,
                        version: bundle.version.to_owned(),
                    },
                );
            }
            Some(disk_bytes) => {
                let disk_sha = sha256_hex(&disk_bytes);
                if disk_sha == desired_sha {
                    report.unchanged.push(file.path.to_owned());
                    new_files.insert(
                        file.path.to_owned(),
                        ManifestFileEntry {
                            sha256: desired_sha,
                            version: bundle.version.to_owned(),
                        },
                    );
                } else if existing_manifest
                    .as_ref()
                    .and_then(|manifest| manifest.files.get(file.path))
                    .is_some_and(|entry| entry.sha256 == disk_sha)
                {
                    atomic_write_file(&target, stamped.as_bytes())?;
                    report.written.push(file.path.to_owned());
                    new_files.insert(
                        file.path.to_owned(),
                        ManifestFileEntry {
                            sha256: desired_sha,
                            version: bundle.version.to_owned(),
                        },
                    );
                } else {
                    any_skipped_for_bundle = true;
                    report.skipped.push(file.path.to_owned());
                    report.warnings.push(SkillWarning {
                        path: file.path.to_owned(),
                        message: "existing file differs from Vlie manifest; keeping user copy"
                            .to_owned(),
                    });
                }
            }
        }
    }

    let manifest_version = if any_skipped_for_bundle {
        existing_manifest
            .as_ref()
            .map_or_else(|| bundle.version.to_owned(), |m| m.version.clone())
    } else {
        bundle.version.to_owned()
    };

    let new_manifest = SkillsManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        version: manifest_version,
        files: new_files,
    };

    if existing_manifest.as_ref() != Some(&new_manifest) {
        write_manifest(dir, &new_manifest)?;
        report.manifest_written = true;
    }

    Ok(report)
}

/// Updates Vlie's embedded Agent Skills in `dir`.
///
/// Untouched Vlie files are rewritten atomically in place. Files whose on-disk
/// digest no longer matches `.vlie-skills.manifest.json` are preserved with a
/// warning unless `force` is `true`. Vlie files recorded in the manifest that
/// the current binary no longer ships are deleted (unless user-modified and
/// `force` is `false`), leaving non-Vlie sibling skills untouched.
///
/// # Errors
/// Returns [`SkillsError`] when the existing manifest is malformed or an I/O
/// operation fails.
pub fn update(dir: &Path, force: bool) -> Result<UpdateReport, SkillsError> {
    update_bundle(dir, &embedded_bundle(), force)
}

/// Updates `dir` to match `bundle`, preserving user-modified files with a
/// warning unless `force` is `true`.
///
/// # Errors
/// Returns [`SkillsError`] when a bundle or manifest path is invalid, an
/// existing manifest is malformed, or an I/O operation fails.
pub fn update_bundle(
    dir: &Path,
    bundle: &SkillBundle<'_>,
    force: bool,
) -> Result<UpdateReport, SkillsError> {
    let existing_manifest = read_manifest(dir)?;
    let mut new_files = BTreeMap::new();
    let mut desired_paths = BTreeSet::new();
    let mut report = UpdateReport::default();
    let mut any_skipped = false;

    for file in &bundle.files {
        validate_relative_path(file.path)?;
        desired_paths.insert(file.path);
        let stamped = stamp_skill_version(file.path, file.contents, bundle.version);
        let desired_sha = sha256_hex(stamped.as_bytes());
        let target = join_relative(dir, file.path);
        let old_entry = existing_manifest
            .as_ref()
            .and_then(|manifest| manifest.files.get(file.path));

        match read_optional_bytes(&target)? {
            None => {
                atomic_write_file(&target, stamped.as_bytes())?;
                report.written.push(file.path.to_owned());
                new_files.insert(
                    file.path.to_owned(),
                    ManifestFileEntry {
                        sha256: desired_sha,
                        version: bundle.version.to_owned(),
                    },
                );
            }
            Some(disk_bytes) => {
                let disk_sha = sha256_hex(&disk_bytes);
                if disk_sha == desired_sha {
                    report.unchanged.push(file.path.to_owned());
                    new_files.insert(
                        file.path.to_owned(),
                        ManifestFileEntry {
                            sha256: desired_sha,
                            version: bundle.version.to_owned(),
                        },
                    );
                } else {
                    let is_untouched = old_entry.is_some_and(|entry| entry.sha256 == disk_sha);
                    if is_untouched || force {
                        atomic_write_file(&target, stamped.as_bytes())?;
                        report.written.push(file.path.to_owned());
                        new_files.insert(
                            file.path.to_owned(),
                            ManifestFileEntry {
                                sha256: desired_sha,
                                version: bundle.version.to_owned(),
                            },
                        );
                    } else {
                        any_skipped = true;
                        report.skipped.push(file.path.to_owned());
                        report.warnings.push(SkillWarning {
                            path: file.path.to_owned(),
                            message: "file was modified locally; keeping user copy (pass --force to overwrite)".to_owned(),
                        });
                        if let Some(entry) = old_entry {
                            new_files.insert(file.path.to_owned(), entry.clone());
                        }
                    }
                }
            }
        }
    }

    if let Some(old_manifest) = &existing_manifest {
        for (old_path, old_entry) in &old_manifest.files {
            if desired_paths.contains(old_path.as_str()) {
                continue;
            }
            let target = join_relative(dir, old_path);
            match read_optional_bytes(&target)? {
                None => {}
                Some(disk_bytes) => {
                    let disk_sha = sha256_hex(&disk_bytes);
                    if disk_sha == old_entry.sha256 || force {
                        remove_file_and_prune_parents(dir, &target)?;
                        report.removed.push(old_path.clone());
                    } else {
                        any_skipped = true;
                        report.skipped.push(old_path.clone());
                        report.warnings.push(SkillWarning {
                            path: old_path.clone(),
                            message: "removed skill file was modified locally; keeping user copy (pass --force to delete)".to_owned(),
                        });
                        new_files.insert(old_path.clone(), old_entry.clone());
                    }
                }
            }
        }
    }

    let manifest_version = if any_skipped {
        existing_manifest
            .as_ref()
            .map_or_else(|| bundle.version.to_owned(), |m| m.version.clone())
    } else {
        bundle.version.to_owned()
    };

    let new_manifest = SkillsManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        version: manifest_version,
        files: new_files,
    };

    if existing_manifest.as_ref() != Some(&new_manifest) {
        write_manifest(dir, &new_manifest)?;
        report.manifest_written = true;
    }

    Ok(report)
}

/// Removes only the files recorded in `.vlie-skills.manifest.json`, prunes
/// now-empty directories created for them inside `dir`, and deletes the
/// manifest itself. Non-Vlie sibling skills and unrelated files are left alone.
///
/// # Errors
/// Returns [`SkillsError`] when the manifest is malformed, contains an unsafe
/// path, or a filesystem removal fails.
pub fn uninstall(dir: &Path) -> Result<UninstallReport, SkillsError> {
    let Some(manifest) = read_manifest(dir)? else {
        return Ok(UninstallReport::default());
    };

    let mut report = UninstallReport::default();
    for rel_path in manifest.files.keys() {
        let target = join_relative(dir, rel_path);
        match std::fs::remove_file(&target) {
            Ok(()) => {
                report.removed.push(rel_path.clone());
                prune_empty_parents(dir, target.parent());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                prune_empty_parents(dir, target.parent());
            }
            Err(source) => {
                return Err(SkillsError::Io {
                    path: target,
                    source,
                });
            }
        }
    }

    let manifest_file = manifest_path(dir);
    match std::fs::remove_file(&manifest_file) {
        Ok(()) => {
            report.manifest_removed = true;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(SkillsError::Io {
                path: manifest_file,
                source,
            });
        }
    }

    Ok(report)
}

/// Inspects the installation status of Vlie's embedded Agent Skills in `dir`.
///
/// # Errors
/// Returns [`SkillsError`] when the manifest is malformed, contains an unsafe
/// path, or an I/O error prevents reading a tracked file.
pub fn status(dir: &Path) -> Result<SkillsStatus, SkillsError> {
    status_bundle(dir, &embedded_bundle())
}

/// Inspects the installation status of `dir` against `bundle`.
///
/// # Errors
/// Returns [`SkillsError`] when a path is invalid, the manifest is malformed,
/// or an I/O error prevents reading a tracked file.
pub fn status_bundle(dir: &Path, bundle: &SkillBundle<'_>) -> Result<SkillsStatus, SkillsError> {
    let Some(manifest) = read_manifest(dir)? else {
        return Ok(SkillsStatus::NotInstalled);
    };

    let mut modified_files = Vec::new();
    for (rel_path, entry) in &manifest.files {
        let target = join_relative(dir, rel_path);
        match read_optional_bytes(&target)? {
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

    if manifest.version != bundle.version || manifest.files != expected_files {
        return Ok(SkillsStatus::Outdated {
            installed_version: manifest.version,
            binary_version: bundle.version.to_owned(),
        });
    }

    Ok(SkillsStatus::Current {
        version: manifest.version,
    })
}

/// Reads and validates `.vlie-skills.manifest.json` from `dir`, returning
/// `Ok(None)` when the manifest does not exist.
///
/// # Errors
/// Returns [`SkillsError`] when the manifest cannot be read, cannot be parsed,
/// uses an unsupported schema version, or lists an invalid relative path.
pub fn read_manifest(dir: &Path) -> Result<Option<SkillsManifest>, SkillsError> {
    let path = manifest_path(dir);
    let Some(bytes) = read_optional_bytes(&path)? else {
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

fn write_manifest(dir: &Path, manifest: &SkillsManifest) -> Result<(), SkillsError> {
    let path = manifest_path(dir);
    let mut json =
        serde_json::to_string_pretty(manifest).expect("invariant: SkillsManifest serializes");
    json.push('\n');
    atomic_write_file(&path, json.as_bytes())
}

fn validate_relative_path(rel_path: &str) -> Result<(), SkillsError> {
    if rel_path.is_empty()
        || rel_path == MANIFEST_FILE_NAME
        || rel_path.starts_with('/')
        || rel_path.ends_with('/')
        || rel_path.contains('\\')
        || rel_path.contains('\0')
    {
        return Err(SkillsError::InvalidPath {
            rel_path: rel_path.to_owned(),
        });
    }
    for segment in rel_path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(SkillsError::InvalidPath {
                rel_path: rel_path.to_owned(),
            });
        }
    }
    Ok(())
}

fn join_relative(dir: &Path, rel_path: &str) -> PathBuf {
    let mut path = dir.to_path_buf();
    for segment in rel_path.split('/') {
        path.push(segment);
    }
    path
}

fn read_optional_bytes(path: &Path) -> Result<Option<Vec<u8>>, SkillsError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(SkillsError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn atomic_write_file(path: &Path, payload: &[u8]) -> Result<(), SkillsError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|source| SkillsError::Io {
        path: parent.to_path_buf(),
        source,
    })?;

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    let mut existing_mode = None;

    match std::fs::symlink_metadata(path) {
        Ok(metadata)
            if !metadata.is_file() && !metadata.is_dir() && !metadata.file_type().is_symlink() =>
        {
            return Err(SkillsError::Io {
                path: path.to_path_buf(),
                source: io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "skill destination is not a regular file",
                ),
            });
        }
        #[cfg(unix)]
        Ok(metadata) if metadata.is_file() => {
            let mode = metadata.permissions().mode() & 0o777;
            options.mode(mode);
            existing_mode = Some(mode);
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(SkillsError::Io {
                path: path.to_path_buf(),
                source: error,
            });
        }
        _ => {}
    }

    let mut temp = tempfile::Builder::new()
        .make_in(parent, |temp_path| options.open(temp_path))
        .map_err(|source| SkillsError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    temp.write_all(payload).map_err(|source| SkillsError::Io {
        path: temp.path().to_path_buf(),
        source,
    })?;
    #[cfg(unix)]
    if let Some(mode) = existing_mode {
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(mode))
            .map_err(|source| SkillsError::Io {
                path: temp.path().to_path_buf(),
                source,
            })?;
    }
    temp.as_file()
        .sync_all()
        .map_err(|source| SkillsError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;
    temp.persist(path).map_err(|error| SkillsError::Io {
        path: path.to_path_buf(),
        source: error.error,
    })?;
    sync_dir(parent);
    Ok(())
}

fn remove_file_and_prune_parents(root: &Path, target: &Path) -> Result<(), SkillsError> {
    match std::fs::remove_file(target) {
        Ok(()) => {
            prune_empty_parents(root, target.parent());
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            prune_empty_parents(root, target.parent());
            Ok(())
        }
        Err(source) => Err(SkillsError::Io {
            path: target.to_path_buf(),
            source,
        }),
    }
}

fn prune_empty_parents(root: &Path, mut current: Option<&Path>) {
    while let Some(dir) = current {
        if dir == root || !dir.starts_with(root) {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        current = dir.parent();
    }
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = std::fs::File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_bundle_includes_canonical_skills_with_binary_version() {
        let bundle = embedded_bundle();
        assert_eq!(bundle.version, BINARY_VERSION);
        let paths: Vec<&str> = bundle.files.iter().map(|file| file.path).collect();
        assert!(paths.contains(&"vlie-cli/SKILL.md"));
        assert!(paths.contains(&"vlie-cli/references/exit-codes.md"));
        assert!(paths.contains(&"vlie-mcp/SKILL.md"));
        assert!(paths.contains(&"vlie-mcp/references/transactions.md"));

        let expected_line = format!("vlie-skill-version: {BINARY_VERSION}");
        for file in &bundle.files {
            if file.path.ends_with("/SKILL.md") {
                assert!(
                    file.contents.lines().any(|line| line == expected_line),
                    "{} missing `{expected_line}`",
                    file.path
                );
                let stamped = stamp_skill_version(file.path, file.contents, BINARY_VERSION);
                assert_eq!(stamped, file.contents);
            }
        }
    }

    #[test]
    fn stamp_skill_version_updates_existing_or_inserts_frontmatter_field() {
        let with_version = "---\nname: vlie-cli\nvlie-skill-version: 0.0.1\n---\n\n# Body\n";
        assert_eq!(
            stamp_skill_version("vlie-cli/SKILL.md", with_version, "0.0.4"),
            "---\nname: vlie-cli\nvlie-skill-version: 0.0.4\n---\n\n# Body\n"
        );

        let without_version = "---\nname: vlie-cli\n---\n\n# Body\n";
        assert_eq!(
            stamp_skill_version("vlie-cli/SKILL.md", without_version, "0.0.4"),
            "---\nname: vlie-cli\nvlie-skill-version: 0.0.4\n---\n\n# Body\n"
        );

        let reference = "# Exit codes\n\nNo frontmatter here.\n";
        assert_eq!(
            stamp_skill_version("vlie-cli/references/exit-codes.md", reference, "0.0.4"),
            reference
        );
    }

    #[test]
    fn sha256_hex_matches_known_vector() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn validate_relative_path_rejects_traversal_and_manifest() {
        assert!(validate_relative_path("vlie-cli/SKILL.md").is_ok());
        assert!(validate_relative_path("vlie-cli/references/exit-codes.md").is_ok());
        for bad in [
            "",
            ".vlie-skills.manifest.json",
            "/etc/passwd",
            "../outside.md",
            "vlie-cli/../escape.md",
            "vlie-cli/./SKILL.md",
            "vlie-cli\\SKILL.md",
            "vlie-cli/",
            "vlie-cli//SKILL.md",
        ] {
            assert!(
                validate_relative_path(bad).is_err(),
                "expected `{bad}` to be rejected"
            );
        }
    }
}
