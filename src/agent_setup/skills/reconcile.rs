// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The decisions of an update and of an uninstall, taken once for the preview
//! and again, under the directory lock, for the write.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use super::FileDiff;
use super::MANIFEST_SCHEMA_VERSION;
use super::ManifestFileEntry;
use super::SkillBundle;
use super::SkillWarning;
use super::SkillsError;
use super::SkillsManifest;
use super::UninstallReport;
use super::UpdateReport;
use super::fs::ReplaceOutcome;
use super::fs::classify_replacement;
use super::fs::create_confined_file;
use super::fs::inspect_confined_target;
use super::fs::read_confined_regular_file_if_exists;
use super::fs::remove_confined_file;
use super::fs::replace_confined_file;
use super::fs::resolve_confined_path;
use super::manifest::manifest_path;
use super::manifest::read_manifest;
use super::manifest::render_manifest;
use super::manifest::sha256_hex;
use super::manifest::validate_relative_path;
use super::manifest::write_manifest;
use super::stamp_skill_version;
use crate::agent_setup::patch::ApplyMode;

/// How [`reconcile`] treats a directory.
#[derive(Copy, Clone)]
pub(super) struct Reconcile<'a> {
    /// Overwrite modified tracked files.
    pub force: bool,
    /// Delete tracked files the bundle no longer ships.
    pub prune: bool,
    pub mode: ApplyMode,
    /// Agents recorded as users of the installed skills.
    pub owners: &'a [&'a str],
    /// Exact raw-byte SHA-256 digests observed during the approved preview: no
    /// file is replaced or pruned unless its bytes still match.
    pub approved_digests: Option<&'a BTreeMap<PathBuf, String>>,
}

/// Brings `dir` to `bundle`. The caller holds the directory lock to write.
pub(super) fn reconcile<H>(
    dir: &Path,
    bundle: &SkillBundle<'_>,
    options: Reconcile<'_>,
    before_persist: &mut H,
) -> Result<UpdateReport, SkillsError>
where
    H: FnMut(&Path) -> io::Result<()>,
{
    for file in &bundle.files {
        validate_relative_path(file.path)?;
    }
    let Reconcile {
        force,
        prune,
        mode,
        owners,
        approved_digests,
    } = options;
    let write = mode == ApplyMode::Write;
    let existing_manifest = read_manifest(dir)?;
    let mut working_manifest = existing_manifest.clone().unwrap_or_else(|| SkillsManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        version: bundle.version.to_owned(),
        files: BTreeMap::new(),
        agents: BTreeSet::new(),
    });
    working_manifest
        .agents
        .extend(owners.iter().map(|owner| (*owner).to_owned()));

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

        let (target, exists) = inspect_confined_target(dir, file.path)?;

        if !exists {
            if write {
                create_confined_file(dir, file.path, stamped.as_bytes(), |p| before_persist(p))?;
            } else {
                report.changes.push(FileDiff {
                    path: target,
                    before: None,
                    after: Some(stamped),
                });
            }
            report.written.push(file.path.to_owned());
            working_manifest.files.insert(
                file.path.to_owned(),
                ManifestFileEntry {
                    sha256: desired_sha,
                    version: bundle.version.to_owned(),
                },
            );
            if write {
                write_manifest(dir, &working_manifest)?;
            }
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

        let expected_sha = match (approved_digests, force) {
            (Some(digests), _) => Some(
                digests
                    .get(&target)
                    .map_or(desired_sha.as_str(), String::as_str),
            ),
            (None, true) => None,
            (None, false) => Some(old_entry.sha256.as_str()),
        };
        let outcome = if write {
            replace_confined_file(dir, file.path, expected_sha, stamped.as_bytes(), |p| {
                before_persist(p)
            })?
        } else {
            let current = read_confined_regular_file_if_exists(dir, &target)?.unwrap_or_default();
            let outcome = classify_replacement(&current, expected_sha, stamped.as_bytes());
            if outcome == ReplaceOutcome::Replaced {
                report
                    .before_digests
                    .insert(target.clone(), sha256_hex(&current));
                report.changes.push(FileDiff {
                    path: target,
                    before: Some(String::from_utf8_lossy(&current).into_owned()),
                    after: Some(stamped),
                });
            }
            outcome
        };
        match outcome {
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
                if write {
                    write_manifest(dir, &working_manifest)?;
                }
                report.manifest_written = true;
            }
            ReplaceOutcome::ModifiedLocally => {
                any_skipped = true;
                report.skipped.push(file.path.to_owned());
                report.warnings.push(SkillWarning {
                    path: file.path.to_owned(),
                    message:
                        "file was modified locally; keeping user copy (pass --force to overwrite)"
                            .to_owned(),
                });
            }
        }
    }

    if prune && let Some(old_manifest) = &existing_manifest {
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
                        if write
                            && approved_digests.is_some_and(|digests| {
                                digests.get(&target).map(String::as_str) != Some(disk_sha.as_str())
                            })
                        {
                            return Err(SkillsError::Conflict { path: target });
                        }
                        if !write {
                            report.before_digests.insert(target.clone(), disk_sha);
                            report.changes.push(FileDiff {
                                path: target,
                                before: Some(String::from_utf8_lossy(&disk_bytes).into_owned()),
                                after: None,
                            });
                            report.removed.push(old_path.clone());
                        } else if remove_confined_file(
                            dir,
                            old_path,
                            Some(disk_sha.as_str()),
                            |p| before_persist(p),
                        )? {
                            report.removed.push(old_path.clone());
                        }
                        working_manifest.files.remove(old_path);
                        if write {
                            write_manifest(dir, &working_manifest)?;
                        }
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
        if write {
            write_manifest(dir, &working_manifest)?;
        }
        report.manifest_written = true;
    }
    if !write && report.manifest_written {
        report
            .changes
            .extend(manifest_change(dir, Some(&working_manifest))?);
    }

    Ok(report)
}

/// Takes `owners` off the manifest (all of them with `None`) and, when no
/// agent is left, removes the installed files and the manifest. The caller
/// holds the directory lock to write.
pub(super) fn remove_installed(
    dir: &Path,
    owners: Option<&[&str]>,
    mode: ApplyMode,
) -> Result<UninstallReport, SkillsError> {
    remove_installed_with_hook(dir, owners, mode, &mut |_| Ok(()))
}

pub(super) fn remove_installed_with_hook<H>(
    dir: &Path,
    owners: Option<&[&str]>,
    mode: ApplyMode,
    before_remove: &mut H,
) -> Result<UninstallReport, SkillsError>
where
    H: FnMut(&Path) -> io::Result<()>,
{
    let write = mode == ApplyMode::Write;
    let Some(mut manifest) = read_manifest(dir)? else {
        return Ok(UninstallReport::default());
    };

    let mut report = UninstallReport::default();
    if let Some(owners) = owners {
        let mut remaining = manifest.clone();
        remaining
            .agents
            .retain(|agent| !owners.contains(&agent.as_str()));
        if !remaining.agents.is_empty() {
            report.owners_left = remaining.agents.iter().cloned().collect();
            if remaining != manifest {
                if write {
                    write_manifest(dir, &remaining)?;
                } else {
                    report
                        .changes
                        .extend(manifest_change(dir, Some(&remaining))?);
                }
            }
            return Ok(report);
        }
    }
    let entries: Vec<(String, ManifestFileEntry)> = manifest
        .files
        .iter()
        .map(|(path, entry)| (path.clone(), entry.clone()))
        .collect();

    for (rel_path, entry) in entries {
        let target = resolve_confined_path(dir, &rel_path)?;
        match read_confined_regular_file_if_exists(dir, &target)? {
            None => {
                if write {
                    let _ = remove_confined_file(dir, &rel_path, None, |_| Ok(()))?;
                    manifest.files.remove(&rel_path);
                    write_manifest(dir, &manifest)?;
                }
            }
            Some(disk_bytes) => {
                let disk_sha = sha256_hex(&disk_bytes);
                if disk_sha == entry.sha256 {
                    if write {
                        if remove_confined_file(dir, &rel_path, Some(entry.sha256.as_str()), |p| {
                            before_remove(p)
                        })? {
                            report.removed.push(rel_path.clone());
                        }
                        manifest.files.remove(&rel_path);
                        write_manifest(dir, &manifest)?;
                    } else {
                        report.before_digests.insert(target.clone(), disk_sha);
                        report.changes.push(FileDiff {
                            path: target,
                            before: Some(String::from_utf8_lossy(&disk_bytes).into_owned()),
                            after: None,
                        });
                        report.removed.push(rel_path.clone());
                    }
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
    if !write {
        report.changes.extend(manifest_change(dir, None)?);
        report.manifest_removed = true;
        return Ok(report);
    }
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

/// The manifest's change to `after`, unless it already reads so.
fn manifest_change(
    dir: &Path,
    after: Option<&SkillsManifest>,
) -> Result<Option<FileDiff>, SkillsError> {
    let path: PathBuf = manifest_path(dir);
    let before = read_confined_regular_file_if_exists(dir, &path)?
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let after = after.map(render_manifest);
    Ok((before != after).then_some(FileDiff {
        path,
        before,
        after,
    }))
}
