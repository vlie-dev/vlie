// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Discovery and loading of repository Starlark rule files (`SPC-0330`).
//!
//! Repository rules are plain `*.star` files under the directories listed in
//! `[starlark].rule_dirs` (defaulting to `[".vlie/rules"]`), loaded directly
//! from source with no manifest and no build step (`REQ-8894`, `REQ-1433`).
//! Bundled rule files come from the binary (`vlie_extension_starlark::BUNDLED_RULES`).

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use vlie_core::ContentHash;
use vlie_extension_starlark::{BUNDLED_RULES, LoadError, RuleModule};
use vlie_project_model::Config;
use walkdir::WalkDir;

use crate::extensions::{ExtensionTrust, read_regular_file};

/// Where a discovered Starlark rule file came from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum RuleOrigin {
    /// Compiled into the Vlie binary.
    Bundled,
    /// Discovered in the user's repository.
    User,
}

/// One discovered Starlark rule file, with its source text, content hash, and
/// origin.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiscoveredRuleFile {
    /// Path relative to the project root for user rules, or logical relative
    /// path for bundled rules.
    pub path: PathBuf,
    /// The UTF-8 Starlark source text.
    pub text: Arc<str>,
    /// Content hash of [`Self::text`].
    pub content_hash: ContentHash,
    /// Whether this rule file is bundled or user-supplied.
    pub origin: RuleOrigin,
}

/// A rule file or directory that could not be discovered or read, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedRuleFile {
    /// Path relative to the project root (or the configured directory path).
    pub path: PathBuf,
    /// Human-readable explanation of why the entry was refused.
    pub reason: String,
}

impl std::fmt::Display for RefusedRuleFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "rule file {} wasn't loaded: {}",
            self.path.display(),
            self.reason
        )
    }
}

/// The rule files discovered for a workspace, alongside refused and untrusted
/// entries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CollectedRuleFiles {
    /// Discovered rule files: bundled files first, then user files in
    /// `[starlark].rule_dirs` order, sorted by path within each directory.
    pub files: Vec<DiscoveredRuleFile>,
    /// Rule files or directories that failed safety or I/O checks.
    pub refused: Vec<RefusedRuleFile>,
    /// User rule file paths skipped because the workspace is untrusted.
    pub skipped: Vec<PathBuf>,
}

/// Collects bundled rule files and, for trusted workspaces, `*.star` files
/// under the directories listed in `config.starlark.effective_rule_dirs()`.
pub fn collect_rule_files_from_config(
    project_root: &Path,
    config: &Config,
    trust: ExtensionTrust,
) -> CollectedRuleFiles {
    collect_rule_files(project_root, &config.starlark.effective_rule_dirs(), trust)
}

/// Collects bundled rule files and walks each directory in `rule_dirs` in
/// order, returning `*.star` files sorted by relative path within each
/// directory.
///
/// Missing directories are ignored. Symbolic links along `rule_dirs` or
/// inside them (whether files or subdirectories) are refused. When `trust` is
/// [`ExtensionTrust::Untrusted`], user rule files are recorded in
/// [`CollectedRuleFiles::skipped`] without reading their contents.
pub fn collect_rule_files(
    project_root: &Path,
    rule_dirs: &[PathBuf],
    trust: ExtensionTrust,
) -> CollectedRuleFiles {
    let mut files = Vec::new();
    let mut refused = Vec::new();
    let mut skipped = Vec::new();

    for bundled in BUNDLED_RULES {
        files.push(DiscoveredRuleFile {
            path: PathBuf::from(bundled.path),
            text: Arc::from(bundled.source),
            content_hash: ContentHash::of(bundled.source),
            origin: RuleOrigin::Bundled,
        });
    }

    let mut seen = BTreeSet::new();
    let mut seen_refused = BTreeSet::new();
    for rule_dir in rule_dirs {
        if !is_safe_relative_dir(rule_dir) {
            refused.push(RefusedRuleFile {
                path: rule_dir.clone(),
                reason: "rule directory must be a relative path within the project root".into(),
            });
            continue;
        }
        let Some(full_dir) = resolve_trusted_dir(project_root, rule_dir, &mut refused) else {
            continue;
        };

        let mut discovered_paths = Vec::new();
        let mut dir_symlinks = Vec::new();
        for entry in WalkDir::new(&full_dir).follow_links(false) {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) => {
                    let rel = err
                        .path()
                        .and_then(|p| p.strip_prefix(project_root).ok())
                        .map_or_else(|| rule_dir.clone(), Path::to_path_buf);
                    refused.push(RefusedRuleFile {
                        path: rel,
                        reason: err.to_string(),
                    });
                    continue;
                }
            };
            let path = entry.path();
            let rel_path = path
                .strip_prefix(project_root)
                .map_or_else(|_| path.to_path_buf(), Path::to_path_buf);
            let is_star = path.extension().is_some_and(|ext| ext == "star");
            if entry.file_type().is_symlink() {
                dir_symlinks.push(rel_path);
                continue;
            }
            if entry.file_type().is_file() && is_star {
                discovered_paths.push((rel_path, path.to_path_buf()));
            }
        }

        dir_symlinks.sort();
        for rel_path in dir_symlinks {
            if seen_refused.insert(rel_path.clone()) {
                refused.push(RefusedRuleFile {
                    path: rel_path,
                    reason: "symbolic links may not be used inside rule directories".into(),
                });
            }
        }

        discovered_paths.sort_by(|a, b| a.0.cmp(&b.0));

        for (rel_path, abs_path) in discovered_paths {
            if !seen.insert(rel_path.clone()) {
                continue;
            }
            if trust == ExtensionTrust::Untrusted {
                skipped.push(rel_path);
                continue;
            }
            match read_regular_file(&abs_path) {
                Ok(text) => {
                    let content_hash = ContentHash::of(&text);
                    files.push(DiscoveredRuleFile {
                        path: rel_path,
                        text: Arc::from(text),
                        content_hash,
                        origin: RuleOrigin::User,
                    });
                }
                Err(reason) => refused.push(RefusedRuleFile {
                    path: rel_path,
                    reason,
                }),
            }
        }
    }

    CollectedRuleFiles {
        files,
        refused,
        skipped,
    }
}

/// Evaluates a discovered Starlark rule file in the sandboxed rule globals
/// with no manifest or build step (`REQ-1433`, `REQ-1399`).
///
/// # Errors
///
/// Returns [`LoadError`] if parsing, sandbox validation, or evaluation fails.
pub fn load_rule_file(file: &DiscoveredRuleFile) -> Result<RuleModule, LoadError> {
    RuleModule::load(&file.path.to_string_lossy(), &file.text)
}

fn is_safe_relative_dir(dir: &Path) -> bool {
    !dir.as_os_str().is_empty()
        && !dir.is_absolute()
        && !dir.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

/// Checks each path component of `rule_dir` under `project_root` without
/// following symbolic links. Returns `None` when the directory does not exist
/// (silent) or when a component is a symlink or non-directory (recorded in
/// `refused`).
fn resolve_trusted_dir(
    project_root: &Path,
    rule_dir: &Path,
    refused: &mut Vec<RefusedRuleFile>,
) -> Option<PathBuf> {
    let mut walked = project_root.to_path_buf();
    for component in rule_dir.components() {
        if matches!(component, Component::CurDir) {
            continue;
        }
        walked.push(component);
        let meta = match std::fs::symlink_metadata(&walked) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
            Err(err) => {
                refused.push(RefusedRuleFile {
                    path: rule_dir.to_path_buf(),
                    reason: format!("can't read {}: {err}", walked.display()),
                });
                return None;
            }
        };
        if meta.file_type().is_symlink() {
            refused.push(RefusedRuleFile {
                path: rule_dir.to_path_buf(),
                reason: format!(
                    "{} is a symbolic link, which rule directories may not use",
                    walked.display()
                ),
            });
            return None;
        }
    }
    let meta = match std::fs::symlink_metadata(&walked) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            refused.push(RefusedRuleFile {
                path: rule_dir.to_path_buf(),
                reason: format!("can't read {}: {err}", walked.display()),
            });
            return None;
        }
    };
    if !meta.file_type().is_dir() {
        refused.push(RefusedRuleFile {
            path: rule_dir.to_path_buf(),
            reason: format!("{} is not a directory", walked.display()),
        });
        return None;
    }
    Some(walked)
}
