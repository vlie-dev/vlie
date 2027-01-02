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
mod reconcile;
mod status;
mod store;

use std::collections::BTreeMap;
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
pub use self::manifest::validate_relative_path;

use super::patch::ApplyMode;

pub use self::fs::LOCK_FILE_NAME;
use self::reconcile::Reconcile;
use self::reconcile::reconcile;
use self::reconcile::remove_installed;
pub use self::status::SkillsStatus;
pub use self::status::status;
pub use self::status::status_bundle;
pub use self::store::DirectoryStore;
pub use self::store::LockMode;
pub use self::store::ReplaceOutcome;
pub use self::store::SkillStore;

/// Version of the running `vlie` binary stamped into installed skill bundles.
pub const BINARY_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Raw skill files embedded at compile time from `skills/vlie-*/`.
const RAW_EMBEDDED_FILES: &[(&str, &str)] =
    include!(concat!(env!("OUT_DIR"), "/embedded_skills.rs"));

/// One embedded skill file (a `vlie-*/SKILL.md` or `vlie-*/references/*.md`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct EmbeddedSkillFile<'a> {
    /// Relative POSIX path under the skills directory (for example `vlie-cli/SKILL.md`).
    pub path: &'a str,
    /// UTF-8 file contents normalized with `\n` line endings.
    pub contents: &'a str,
}

/// Versioned collection of skill files installed together into a skills directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillBundle<'a> {
    /// Version string stamped into `SKILL.md` frontmatter and the manifest.
    pub version: &'a str,
    /// Relative paths and contents of the files shipped in this bundle.
    pub files: Vec<EmbeddedSkillFile<'a>>,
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

/// One file as it is and as a write would leave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiff {
    /// The file.
    pub path: PathBuf,
    /// Its text now, `None` when it is absent.
    pub before: Option<String>,
    /// Its text afterwards, `None` when it is deleted.
    pub after: Option<String>,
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
    /// Every file a write would create, rewrite or delete, filled only by a
    /// preview.
    pub changes: Vec<FileDiff>,
    /// Exact raw-byte SHA-256 digests of files previewed for replacement or
    /// removal, used to detect concurrent edits including non-UTF-8 changes.
    pub(super) before_digests: BTreeMap<PathBuf, String>,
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
    /// Agents the skills stay installed for.
    pub owners_left: Vec<String>,
    /// Every file a write would rewrite or delete, filled only by a preview.
    pub changes: Vec<FileDiff>,
    /// Exact raw-byte SHA-256 digests of files previewed for removal.
    pub(super) before_digests: BTreeMap<PathBuf, String>,
}

impl UninstallReport {
    /// Returns `true` if any file or the manifest was removed.
    #[must_use]
    pub fn changed(&self) -> bool {
        !self.removed.is_empty() || self.manifest_removed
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
    SkillInstallation::new(&DirectoryStore::new(dir)).install(bundle)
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
    SkillInstallation::new(&DirectoryStore::new(dir)).update(bundle, force)
}

/// Reports what [`apply_update`] would do to `dir` for the agents `owners`,
/// writing nothing: a directory without a manifest reports every file as
/// written.
///
/// # Errors
/// Returns [`SkillsError`] as [`update`] does.
pub fn preview_update(
    dir: &Path,
    force: bool,
    owners: &[&str],
) -> Result<UpdateReport, SkillsError> {
    preview_bundle_update(dir, &embedded_bundle(), force, owners)
}

/// Preview the update of an arbitrary skill bundle without writing files.
///
/// # Errors
/// Returns [`SkillsError`] as [`update_bundle`] does.
pub fn preview_bundle_update(
    dir: &Path,
    bundle: &SkillBundle<'_>,
    force: bool,
    owners: &[&str],
) -> Result<UpdateReport, SkillsError> {
    SkillInstallation::new(&DirectoryStore::new(dir)).preview_update(bundle, force, owners)
}

/// Writes what `approved`, a [`preview_update`] of the same arguments,
/// reported.
///
/// # Errors
/// Returns [`SkillsError::Conflict`], with nothing written, when the
/// directory changed since the preview, and otherwise as [`update`] does.
pub fn apply_update(
    dir: &Path,
    force: bool,
    owners: &[&str],
    approved: &UpdateReport,
) -> Result<UpdateReport, SkillsError> {
    apply_bundle_update(dir, &embedded_bundle(), force, owners, approved)
}

/// Apply the previously approved update of an arbitrary skill bundle.
///
/// # Errors
/// Returns [`SkillsError::Conflict`] when the directory changed since the
/// preview, and any error described by [`update_bundle`].
pub fn apply_bundle_update(
    dir: &Path,
    bundle: &SkillBundle<'_>,
    force: bool,
    owners: &[&str],
    approved: &UpdateReport,
) -> Result<UpdateReport, SkillsError> {
    SkillInstallation::new(&DirectoryStore::new(dir)).apply_update(bundle, force, owners, approved)
}

/// Removes untouched Vlie files recorded in `.vlie-skills.manifest.json`,
/// prunes now-empty directories created for them strictly inside `dir`, and
/// deletes the manifest itself. The directory's advisory lock file remains.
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
    SkillInstallation::new(&DirectoryStore::new(dir)).uninstall()
}

/// Reports what [`apply_uninstall`] would do to `dir`, writing nothing.
/// `owners` names the agents to take off the manifest (all with `None`); the
/// files go when none is left.
///
/// # Errors
/// Returns [`SkillsError`] as [`uninstall`] does.
pub fn preview_uninstall(
    dir: &Path,
    owners: Option<&[&str]>,
) -> Result<UninstallReport, SkillsError> {
    SkillInstallation::new(&DirectoryStore::new(dir)).preview_uninstall(owners)
}

/// Writes what `approved`, a [`preview_uninstall`] of the same arguments,
/// reported.
///
/// # Errors
/// Returns [`SkillsError::Conflict`], with nothing written, when the
/// directory changed since the preview, and otherwise as [`uninstall`] does.
pub fn apply_uninstall(
    dir: &Path,
    owners: Option<&[&str]>,
    approved: &UninstallReport,
) -> Result<UninstallReport, SkillsError> {
    SkillInstallation::new(&DirectoryStore::new(dir)).apply_uninstall(owners, approved)
}

/// Installs, updates, removes and reports skills through a confined storage
/// backend. The same decisions drive previews and approved writes.
pub struct SkillInstallation<'a, S> {
    store: &'a S,
}

impl<'a, S: SkillStore> SkillInstallation<'a, S> {
    /// Binds the installer to a directory's storage.
    #[must_use]
    pub fn new(store: &'a S) -> Self {
        Self { store }
    }

    /// The directory's status against the given skill bundle.
    ///
    /// # Errors
    /// Returns malformed manifest, invalid path, confinement or read errors.
    pub fn status(&self, bundle: &SkillBundle<'_>) -> Result<SkillsStatus, SkillsError> {
        status::status_store(self.store, bundle)
    }

    /// Installs the bundle, preserving untracked and locally modified files.
    ///
    /// # Errors
    /// Returns any error described by [`install_bundle`].
    pub fn install(&self, bundle: &SkillBundle<'_>) -> Result<InstallReport, SkillsError> {
        let report = self.write_bundle(bundle, false, false)?;
        Ok(InstallReport {
            written: report.written,
            unchanged: report.unchanged,
            skipped: report.skipped,
            warnings: report.warnings,
            manifest_written: report.manifest_written,
        })
    }

    /// Updates the bundle and prunes obsolete tracked files.
    ///
    /// # Errors
    /// Returns any error described by [`update_bundle`].
    pub fn update(
        &self,
        bundle: &SkillBundle<'_>,
        force: bool,
    ) -> Result<UpdateReport, SkillsError> {
        self.write_bundle(bundle, force, true)
    }

    fn write_bundle(
        &self,
        bundle: &SkillBundle<'_>,
        force: bool,
        prune: bool,
    ) -> Result<UpdateReport, SkillsError> {
        let options = Reconcile {
            force,
            prune,
            mode: ApplyMode::Write,
            owners: &[],
            approved_digests: None,
        };
        self.store.with_lock(LockMode::CreateDirectory, || {
            reconcile(self.store, bundle, options)
        })
    }

    /// Previews an update, writing nothing to storage.
    ///
    /// # Errors
    /// Returns any error described by [`preview_bundle_update`].
    pub fn preview_update(
        &self,
        bundle: &SkillBundle<'_>,
        force: bool,
        owners: &[&str],
    ) -> Result<UpdateReport, SkillsError> {
        let options = Reconcile {
            force,
            prune: true,
            mode: ApplyMode::DryRun,
            owners,
            approved_digests: None,
        };
        reconcile(self.store, bundle, options)
    }

    /// Applies an approved preview of an update under the directory's lock.
    ///
    /// # Errors
    /// Returns any error described by [`apply_bundle_update`].
    pub fn apply_update(
        &self,
        bundle: &SkillBundle<'_>,
        force: bool,
        owners: &[&str],
        approved: &UpdateReport,
    ) -> Result<UpdateReport, SkillsError> {
        let options = Reconcile {
            force,
            prune: true,
            mode: ApplyMode::Write,
            owners,
            approved_digests: Some(&approved.before_digests),
        };
        self.store.with_lock(LockMode::CreateDirectory, || {
            if self.preview_update(bundle, force, owners)? != *approved {
                return Err(SkillsError::Conflict {
                    path: self.store.root().to_path_buf(),
                });
            }
            let report = reconcile(self.store, bundle, options)?;
            self.check_applied(&approved.changes)?;
            Ok(report)
        })
    }

    /// Removes all installed, untouched skills owned by the directory.
    ///
    /// # Errors
    /// Returns any error described by [`uninstall`].
    pub fn uninstall(&self) -> Result<UninstallReport, SkillsError> {
        self.store.with_lock(LockMode::ExistingDirectory, || {
            remove_installed(self.store, None, ApplyMode::Write)
        })
    }

    /// Previews uninstalling the named owners, or all owners with `None`.
    ///
    /// # Errors
    /// Returns any error described by [`preview_uninstall`].
    pub fn preview_uninstall(
        &self,
        owners: Option<&[&str]>,
    ) -> Result<UninstallReport, SkillsError> {
        remove_installed(self.store, owners, ApplyMode::DryRun)
    }

    /// Applies an approved uninstall preview under the directory's lock.
    ///
    /// # Errors
    /// Returns any error described by [`apply_uninstall`].
    pub fn apply_uninstall(
        &self,
        owners: Option<&[&str]>,
        approved: &UninstallReport,
    ) -> Result<UninstallReport, SkillsError> {
        self.store.with_lock(LockMode::ExistingDirectory, || {
            if self.preview_uninstall(owners)? != *approved {
                return Err(SkillsError::Conflict {
                    path: self.store.root().to_path_buf(),
                });
            }
            let report = remove_installed(self.store, owners, ApplyMode::Write)?;
            self.check_applied(&approved.changes)?;
            Ok(report)
        })
    }

    /// Fails on the first file that doesn't hold what its change promised.
    fn check_applied(&self, changes: &[FileDiff]) -> Result<(), SkillsError> {
        for change in changes {
            let read = if change.path == manifest_path(self.store.root()) {
                self.store.manifest()
            } else if let Ok(relative) = change.path.strip_prefix(self.store.root())
                && let Some(relative) = relative.to_str()
            {
                let relative = relative.replace(std::path::MAIN_SEPARATOR, "/");
                self.store.read(&relative)
            } else {
                return Err(SkillsError::Conflict {
                    path: change.path.clone(),
                });
            };
            let bytes = read?;
            if bytes.as_deref() != change.after.as_deref().map(str::as_bytes) {
                return Err(SkillsError::Conflict {
                    path: change.path.clone(),
                });
            }
        }
        Ok(())
    }
}
