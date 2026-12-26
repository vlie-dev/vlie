// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Embedded Agent Skills installer, updater, uninstaller, and status checker
//! backed by a SHA-256 digest manifest (`REQ-6225`, `REQ-6226`).
//!
//! Each supported skills directory (such as `~/.cursor/skills/` or
//! `.agents/skills/`) carries a `.vlie-skills.manifest.json` file alongside the
//! installed `vlie-*` skill bundles. The manifest records every Vlie-managed
//! relative file path, its SHA-256 digest, and its skill version so updates
//! rewrite untouched files atomically, preserve user-modified and untracked
//! files with a warning, remove dropped untouched Vlie files, and leave
//! non-Vlie sibling skills untouched.

mod fs;
mod manifest;

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use thiserror::Error;

pub use self::manifest::MANIFEST_FILE_NAME;
pub use self::manifest::MANIFEST_SCHEMA_VERSION;
pub use self::manifest::ManifestFileEntry;
pub use self::manifest::SkillsManifest;
pub use self::manifest::manifest_path;
pub use self::manifest::read_manifest;
pub use self::manifest::sha256_hex;

use self::fs::ReplaceOutcome;
use self::fs::create_confined_file;
use self::fs::inspect_confined_target;
use self::fs::read_confined_regular_file_if_exists;
use self::fs::remove_confined_file;
use self::fs::replace_confined_file;
use self::fs::resolve_confined_path;
use self::fs::with_dir_lock;
use self::manifest::validate_relative_path;
use self::manifest::write_manifest;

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

/// Non-fatal warning emitted when a user-modified or untracked file is preserved.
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
    /// Relative POSIX paths skipped because the file on disk was untracked or user-modified.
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
    /// Relative POSIX paths preserved because they were untracked or modified locally.
    pub skipped: Vec<String>,
    /// Warnings describing preserved files.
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
    /// Relative POSIX paths of untouched manifest-tracked files removed from disk.
    pub removed: Vec<String>,
    /// Relative POSIX paths of locally modified tracked files preserved on disk.
    pub skipped: Vec<String>,
    /// Warnings describing preserved user-modified files.
    pub warnings: Vec<SkillWarning>,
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
    /// A symlink was encountered inside the skills directory where a real directory
    /// or regular file is required.
    #[error("symbolic link not allowed inside skills directory at `{}`", path.display())]
    SymlinkNotAllowed {
        /// Path of the offending symbolic link.
        path: PathBuf,
    },
    /// A managed skill destination or metadata file is not a regular file.
    #[error("expected a regular file at `{}`", path.display())]
    NotRegularFile {
        /// Path of the offending entry.
        path: PathBuf,
    },
    /// Another writer created, modified, or replaced a skill file concurrently.
    #[error("concurrent modification detected at `{}`", path.display())]
    Conflict {
        /// Path that changed concurrently.
        path: PathBuf,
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
/// zero changes on disk. Untracked pre-existing files (even with identical
/// bytes) and user-modified tracked files are preserved with a warning and are
/// never adopted or overwritten.
///
/// # Errors
/// Returns [`SkillsError`] when the existing manifest is malformed, a path
/// escapes confinement, a concurrent modification is detected, or an I/O
/// operation fails.
pub fn install(dir: &Path) -> Result<InstallReport, SkillsError> {
    install_bundle(dir, &embedded_bundle())
}

/// Installs `bundle` into `dir` and writes `.vlie-skills.manifest.json`.
///
/// # Errors
/// Returns [`SkillsError`] when a bundle or manifest path is invalid, an
/// existing manifest is malformed, a path escapes confinement, a concurrent
/// modification is detected, or an I/O operation fails.
pub fn install_bundle(dir: &Path, bundle: &SkillBundle<'_>) -> Result<InstallReport, SkillsError> {
    let report = reconcile_bundle_with_hook(dir, bundle, false, false, &mut |_| Ok(()))?;
    Ok(InstallReport {
        written: report.written,
        unchanged: report.unchanged,
        skipped: report.skipped,
        warnings: report.warnings,
        manifest_written: report.manifest_written,
    })
}

/// Updates Vlie's embedded Agent Skills in `dir`.
///
/// Untouched Vlie files are rewritten atomically in place. Tracked files whose
/// on-disk digest no longer matches `.vlie-skills.manifest.json` are preserved
/// with a warning unless `force` is `true`. Untracked files are never adopted
/// or overwritten, even when `force` is `true`. Untouched Vlie files recorded
/// in the manifest that the current binary no longer ships are deleted, leaving
/// non-Vlie sibling skills untouched.
///
/// # Errors
/// Returns [`SkillsError`] when the existing manifest is malformed, a path
/// escapes confinement, a concurrent modification is detected, or an I/O
/// operation fails.
pub fn update(dir: &Path, force: bool) -> Result<UpdateReport, SkillsError> {
    update_bundle(dir, &embedded_bundle(), force)
}

/// Updates `dir` to match `bundle`, preserving untracked files unconditionally
/// and preserving locally modified tracked files with a warning unless `force`
/// is `true`.
///
/// # Errors
/// Returns [`SkillsError`] when a bundle or manifest path is invalid, an
/// existing manifest is malformed, a path escapes confinement, a concurrent
/// modification is detected, or an I/O operation fails.
pub fn update_bundle(
    dir: &Path,
    bundle: &SkillBundle<'_>,
    force: bool,
) -> Result<UpdateReport, SkillsError> {
    reconcile_bundle_with_hook(dir, bundle, force, true, &mut |_| Ok(()))
}

fn reconcile_bundle_with_hook<H>(
    dir: &Path,
    bundle: &SkillBundle<'_>,
    force: bool,
    prune_dropped: bool,
    before_persist: &mut H,
) -> Result<UpdateReport, SkillsError>
where
    H: FnMut(&Path) -> io::Result<()>,
{
    for file in &bundle.files {
        validate_relative_path(file.path)?;
    }

    with_dir_lock(dir, true, false, || {
        let existing_manifest = read_manifest(dir)?;
        let mut working_manifest = existing_manifest.clone().unwrap_or_else(|| SkillsManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            version: bundle.version.to_owned(),
            files: BTreeMap::new(),
        });

        let mut desired_paths = BTreeSet::new();
        let mut report = UpdateReport::default();
        let mut any_skipped = false;

        for file in &bundle.files {
            desired_paths.insert(file.path);
            let stamped = stamp_skill_version(file.path, file.contents, bundle.version);
            let desired_sha = sha256_hex(stamped.as_bytes());
            let old_entry = existing_manifest
                .as_ref()
                .and_then(|manifest| manifest.files.get(file.path));

            let (_, exists) = inspect_confined_target(dir, file.path)?;

            if !exists {
                create_confined_file(dir, file.path, stamped.as_bytes(), |p| before_persist(p))?;
                report.written.push(file.path.to_owned());
                working_manifest.files.insert(
                    file.path.to_owned(),
                    ManifestFileEntry {
                        sha256: desired_sha,
                        version: bundle.version.to_owned(),
                    },
                );
                write_manifest(dir, &working_manifest)?;
                report.manifest_written = true;
                continue;
            }

            // An existing file not listed in the manifest is unmanaged user
            // content: never adopt it and never overwrite it, even with `force`.
            let Some(old_entry) = old_entry else {
                any_skipped = true;
                report.skipped.push(file.path.to_owned());
                report.warnings.push(SkillWarning {
                    path: file.path.to_owned(),
                    message: "untracked file already exists; keeping unmanaged copy".to_owned(),
                });
                continue;
            };

            let expected_sha = if force {
                None
            } else {
                Some(old_entry.sha256.as_str())
            };
            match replace_confined_file(dir, file.path, expected_sha, stamped.as_bytes(), |p| {
                before_persist(p)
            })? {
                ReplaceOutcome::AlreadyMatches => {
                    report.unchanged.push(file.path.to_owned());
                    let new_entry = ManifestFileEntry {
                        sha256: desired_sha,
                        version: bundle.version.to_owned(),
                    };
                    if working_manifest.files.get(file.path) != Some(&new_entry) {
                        working_manifest
                            .files
                            .insert(file.path.to_owned(), new_entry);
                    }
                }
                ReplaceOutcome::Replaced => {
                    report.written.push(file.path.to_owned());
                    working_manifest.files.insert(
                        file.path.to_owned(),
                        ManifestFileEntry {
                            sha256: desired_sha,
                            version: bundle.version.to_owned(),
                        },
                    );
                    write_manifest(dir, &working_manifest)?;
                    report.manifest_written = true;
                }
                ReplaceOutcome::ModifiedLocally => {
                    any_skipped = true;
                    report.skipped.push(file.path.to_owned());
                    report.warnings.push(SkillWarning {
                        path: file.path.to_owned(),
                        message: "file was modified locally; keeping user copy (pass --force to overwrite)".to_owned(),
                    });
                }
            }
        }

        if prune_dropped && let Some(old_manifest) = &existing_manifest {
            for (old_path, old_entry) in &old_manifest.files {
                if desired_paths.contains(old_path.as_str()) {
                    continue;
                }
                let target = resolve_confined_path(dir, old_path)?;
                match read_confined_regular_file_if_exists(dir, &target)? {
                    None => {
                        working_manifest.files.remove(old_path);
                    }
                    Some(disk_bytes) => {
                        let disk_sha = sha256_hex(&disk_bytes);
                        if disk_sha == old_entry.sha256 || force {
                            if remove_confined_file(dir, old_path)? {
                                report.removed.push(old_path.clone());
                            }
                            working_manifest.files.remove(old_path);
                            write_manifest(dir, &working_manifest)?;
                            report.manifest_written = true;
                        } else {
                            any_skipped = true;
                            report.skipped.push(old_path.clone());
                            report.warnings.push(SkillWarning {
                                path: old_path.clone(),
                                message: "removed skill file was modified locally; keeping user copy (pass --force to delete)".to_owned(),
                            });
                        }
                    }
                }
            }
        }

        let final_version = if any_skipped {
            existing_manifest
                .as_ref()
                .map_or_else(|| bundle.version.to_owned(), |m| m.version.clone())
        } else {
            bundle.version.to_owned()
        };
        working_manifest.version = final_version;

        let should_write_final_manifest = match &existing_manifest {
            None => !working_manifest.files.is_empty() || !any_skipped,
            Some(previous) => previous != &working_manifest,
        };
        if should_write_final_manifest {
            write_manifest(dir, &working_manifest)?;
            report.manifest_written = true;
        }

        Ok(report)
    })
}

/// Removes untouched Vlie files recorded in `.vlie-skills.manifest.json`,
/// prunes now-empty directories created for them strictly inside `dir`, and
/// deletes the manifest itself.
///
/// Locally modified tracked files are preserved with a warning so user edits
/// are never destroyed. Non-Vlie sibling skills and unrelated files are left
/// untouched.
///
/// # Errors
/// Returns [`SkillsError`] when the manifest is malformed, contains an unsafe
/// path, encounters a symlink or non-regular file, or a filesystem removal
/// fails.
pub fn uninstall(dir: &Path) -> Result<UninstallReport, SkillsError> {
    with_dir_lock(dir, false, true, || {
        let Some(mut manifest) = read_manifest(dir)? else {
            return Ok(UninstallReport::default());
        };

        let mut report = UninstallReport::default();
        let entries: Vec<(String, ManifestFileEntry)> = manifest
            .files
            .iter()
            .map(|(path, entry)| (path.clone(), entry.clone()))
            .collect();

        for (rel_path, entry) in entries {
            let target = resolve_confined_path(dir, &rel_path)?;
            match read_confined_regular_file_if_exists(dir, &target)? {
                None => {
                    let _ = remove_confined_file(dir, &rel_path)?;
                    manifest.files.remove(&rel_path);
                    write_manifest(dir, &manifest)?;
                }
                Some(disk_bytes) => {
                    if sha256_hex(&disk_bytes) == entry.sha256 {
                        if remove_confined_file(dir, &rel_path)? {
                            report.removed.push(rel_path.clone());
                        }
                        manifest.files.remove(&rel_path);
                        write_manifest(dir, &manifest)?;
                    } else {
                        report.skipped.push(rel_path.clone());
                        report.warnings.push(SkillWarning {
                            path: rel_path,
                            message: "file was modified locally; keeping user copy".to_owned(),
                        });
                    }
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
    })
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
fn compare_versions(installed: &str, binary: &str) -> Ordering {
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
    fn validate_relative_path_rejects_traversal_reserved_and_metadata_paths() {
        assert!(validate_relative_path("vlie-cli/SKILL.md").is_ok());
        assert!(validate_relative_path("vlie-cli/references/exit-codes.md").is_ok());
        for bad in [
            "",
            ".vlie-skills.manifest.json",
            ".vlie-skills.lock",
            "/etc/passwd",
            "../outside.md",
            "vlie-cli/../escape.md",
            "vlie-cli/./SKILL.md",
            "vlie-cli\\SKILL.md",
            "vlie-cli/",
            "vlie-cli//SKILL.md",
            "C:vlie-cli/SKILL.md",
            "vlie-cli/CON.md",
            "vlie-cli/nul",
            "vlie-cli/SKILL.md ",
            "vlie-cli/SKILL.md.",
        ] {
            assert!(
                validate_relative_path(bad).is_err(),
                "expected `{bad}` to be rejected"
            );
        }
    }

    #[test]
    fn compare_versions_follows_semver_precedence() {
        assert_eq!(compare_versions("0.0.3", "0.0.4"), Ordering::Less);
        assert_eq!(compare_versions("0.0.4", "0.0.3"), Ordering::Greater);
        assert_eq!(compare_versions("0.0.3-pre-alpha", "0.0.3"), Ordering::Less);
        assert_eq!(
            compare_versions("0.0.3", "0.0.3-pre-alpha"),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("0.0.3-alpha.2", "0.0.3-alpha.10"),
            Ordering::Less
        );
        assert_eq!(
            compare_versions("0.0.3+build1", "0.0.3+build2"),
            Ordering::Equal
        );
    }

    #[test]
    fn concurrent_modification_before_persist_returns_conflict_and_keeps_writer_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();

        let v1 = SkillBundle {
            version: "0.0.3",
            files: vec![EmbeddedSkillFile {
                path: "vlie-cli/SKILL.md",
                contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# v1\n",
            }],
        };
        let v2 = SkillBundle {
            version: "0.0.4",
            files: vec![EmbeddedSkillFile {
                path: "vlie-cli/SKILL.md",
                contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.4\n---\n\n# v2\n",
            }],
        };
        install_bundle(dir, &v1).unwrap();

        let concurrent_edit =
            "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# concurrent user edit\n";
        let err = reconcile_bundle_with_hook(dir, &v2, false, true, &mut |target| {
            // Simulate another process replacing the target file after read
            // and before atomic rename.
            let sibling = target.with_extension("concurrent");
            std::fs::write(&sibling, concurrent_edit)?;
            std::fs::rename(&sibling, target)?;
            Ok(())
        })
        .unwrap_err();

        assert!(matches!(err, SkillsError::Conflict { .. }));
        assert_eq!(
            std::fs::read_to_string(dir.join("vlie-cli/SKILL.md")).unwrap(),
            concurrent_edit
        );
    }

    #[test]
    fn mid_install_failure_preserves_manifest_tracking_for_already_written_files() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();

        let bundle = SkillBundle {
            version: "0.0.3",
            files: vec![
                EmbeddedSkillFile {
                    path: "vlie-cli/SKILL.md",
                    contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# CLI\n",
                },
                EmbeddedSkillFile {
                    path: "vlie-mcp/SKILL.md",
                    contents: "---\nname: vlie-mcp\nvlie-skill-version: 0.0.3\n---\n\n# MCP\n",
                },
            ],
        };

        let mut calls = 0;
        let err = reconcile_bundle_with_hook(dir, &bundle, false, false, &mut |_| {
            calls += 1;
            if calls == 2 {
                return Err(io::Error::other("injected disk failure"));
            }
            Ok(())
        })
        .unwrap_err();

        assert!(matches!(err, SkillsError::Io { .. }));
        // The first file was written AND checkpointed into the manifest so it
        // is neither orphaned nor lost on recovery or uninstall.
        let manifest = read_manifest(dir).unwrap().expect("checkpointed manifest");
        assert!(manifest.files.contains_key("vlie-cli/SKILL.md"));
        assert!(!manifest.files.contains_key("vlie-mcp/SKILL.md"));

        // Re-running install recovers cleanly and finishes the second file.
        let recovered = install_bundle(dir, &bundle).unwrap();
        assert_eq!(recovered.written, vec!["vlie-mcp/SKILL.md".to_owned()]);
        assert_eq!(recovered.unchanged, vec!["vlie-cli/SKILL.md".to_owned()]);
        assert_eq!(
            status_bundle(dir, &bundle).unwrap(),
            SkillsStatus::Current {
                version: "0.0.3".to_owned(),
            }
        );
    }
}
