// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What one check analyzes.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_common::{FileId, Severity};
use vlie_salsa::{DiagnosticsConfig, VlieDatabase};
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace::{GitChangeKind, GitChangeScope, GitScope};

#[cfg(test)]
thread_local! {
    static PATH_TARGET_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The name every report gives source text read from standard input.
pub const STDIN_NAME: &str = "<stdin>";

/// Which Git change set a scoped check inspects.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ChangedMode {
    /// Working-tree and staged changes, including untracked files.
    WorkingTree,
    /// Staged (index) changes only.
    Staged,
}

/// The files a check analyzes.
#[derive(Copy, Clone, Debug)]
pub enum CheckScope<'a> {
    /// The workspace's working set (`--all`, or `--base` with no narrower scope).
    WorkingSet,
    /// Every workspace file under the given paths (`[PATHS...]`).
    Paths(&'a [PathBuf]),
    /// Edited files and their dependents, without whole-workspace fallback.
    Hook {
        /// Edited source paths.
        paths: &'a [PathBuf],
        /// Earlier source buffers supplied by the editor's hook.
        before: &'a [(PathBuf, Arc<str>)],
    },
    /// One file, with the whole workspace indexed for it to resolve against (`--file`).
    File(&'a Path),
    /// Source text that no file holds (`--stdin`).
    Text(&'a TextInput),
    /// Working-tree or staged changes relative to HEAD, plus their dependents.
    Changed {
        /// Whether to inspect the whole working tree or only the Git index.
        mode: ChangedMode,
        /// Whether the check ran a build-model sync before analyzing.
        synced: bool,
    },
    /// Files changed between `git merge-base HEAD <REF>` and HEAD, with no dependents.
    ChangedSince(&'a str),
}

/// The files `vlie check --watch` analyzes initially and on each change batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum WatchScope {
    /// Changed files and their dependents, recomputed on each change (default).
    #[default]
    Changed,
    /// The whole working set (`--all`).
    All,
    /// Every workspace file under the given paths (`[PATHS...]`).
    Paths(Vec<PathBuf>),
    /// One file (`--file`).
    File(PathBuf),
}

/// Summary of a scoped check's target selection for stderr reporting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckScopeReport {
    /// Analyzed changed files and their dependents.
    Changed {
        /// Distinct changed files still present in the workspace.
        changed_files: usize,
        /// Distinct dependent workspace files.
        dependents: usize,
    },
    /// Checked the whole workspace instead, for the stated reason.
    WholeWorkspaceFallback(String),
}

impl fmt::Display for CheckScopeReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CheckScopeReport::Changed {
                changed_files,
                dependents,
            } => {
                let file_word = if *changed_files == 1 { "file" } else { "files" };
                let dep_word = if *dependents == 1 {
                    "dependent"
                } else {
                    "dependents"
                };
                write!(
                    f,
                    "vlie: checked {changed_files} changed {file_word} and {dependents} \
                     {dep_word}; pass --all for the whole workspace"
                )
            }
            CheckScopeReport::WholeWorkspaceFallback(reason) => {
                write!(f, "vlie: checking whole workspace: {reason}")
            }
        }
    }
}

/// Source text to check as a single in-memory file.
#[derive(Debug)]
pub struct TextInput {
    /// Where the text is checked: a path named [`STDIN_NAME`], which no
    /// source file has because it has no source extension.
    pub path: PathBuf,
    pub language: FileLanguage,
    pub content: Arc<str>,
    pub surroundings: Surroundings,
}

/// What source text is checked against, besides the JDK.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Surroundings {
    /// The sources and classpath of the workspace at the project directory.
    Workspace,
    /// Nothing: the project directory lies in no workspace, so its files
    /// aren't read.
    Alone,
}

/// Reads all of `reader` as UTF-8 source text, without a byte order mark.
///
/// # Errors
/// Returns the read's error, or [`std::io::ErrorKind::InvalidData`] for bytes
/// that aren't UTF-8.
pub fn read_source(mut reader: impl Read) -> std::io::Result<Arc<str>> {
    let mut text = String::new();
    reader.read_to_string(&mut text)?;
    Ok(Arc::from(text.strip_prefix('\u{feff}').unwrap_or(&text)))
}

/// Decode raw Git blob bytes as UTF-8 text without a leading byte-order mark.
fn decode_git_blob(bytes: &[u8]) -> Arc<str> {
    let text = String::from_utf8_lossy(bytes);
    Arc::from(text.strip_prefix('\u{feff}').unwrap_or(&text))
}

/// The working-set files for a whole-workspace check, applying the
/// `--min-severity error` unbuilt-file skip when eligible.
pub(crate) fn working_set_targets(
    db: &VlieDatabase,
    working_set: &vlie_workspace::WorkingSet,
    files_indexed: &[FileId],
    config: DiagnosticsConfig,
) -> Vec<FileId> {
    let mut set = crate::in_working_set_with(db, working_set, files_indexed);
    // REQ-9760 strips every default-Error diagnostic on unbuilt
    // catch-all files. Under `--min-severity error` with no rule
    // promoted to Error, an unbuilt file can never emit a reported
    // diagnostic or trigger `-Werror`, so skipping it avoids lowering
    // and inferring platform-excluded trees (e.g. OpenJDK).
    if config.min_severity(db) == Some(Severity::Error)
        && !crate::promotes_non_error_to_error(db, config)
        && let Some(build) = db.default_build()
    {
        set.retain(|&id| build.builds(db, id));
    }
    set
}

/// Select files under `paths`, matching exact files from `files_indexed` and
/// directory subtrees from the working set so `vlie check .` at the project
/// root matches `vlie check --all`.
pub(crate) fn path_targets(
    db: &VlieDatabase,
    vfs: &Vfs,
    working_set: &vlie_workspace::WorkingSet,
    files_indexed: &[FileId],
    config: DiagnosticsConfig,
    paths: &[PathBuf],
) -> Vec<FileId> {
    let canonical: FxHashSet<PathBuf> = paths.iter().map(|p| Vfs::canonical_path(p)).collect();
    let working: FxHashSet<FileId> = working_set_targets(db, working_set, files_indexed, config)
        .into_iter()
        .collect();
    let matches = |path: &Path| {
        #[cfg(test)]
        PATH_TARGET_LOOKUPS.with(|count| count.set(count.get() + 1));
        canonical.contains(path)
    };
    files_indexed
        .iter()
        .copied()
        .filter(|&id| {
            let file_path = vfs.file_path(id);
            matches(file_path)
                || (working.contains(&id) && file_path.ancestors().skip(1).any(matches))
        })
        .collect()
}

/// Result of computing the Git change set and its dependent workspace files.
pub(crate) enum ChangedSelection {
    /// Scoped selection succeeded.
    Scoped {
        /// Selected file IDs (including all compilation views) in workspace order.
        files: Vec<FileId>,
        /// Distinct changed primary files still present in the workspace.
        changed_files: usize,
        /// Distinct dependent primary files.
        dependents: usize,
    },
    /// A whole-workspace fallback reason was encountered.
    WholeWorkspace(String),
}

/// Earlier buffers for a hook event when the agent did not supply them.
/// Only revert the edited files, keeping other working-tree changes in place.
pub(crate) fn hook_baseline_buffers(
    project: &Path,
    paths: &FxHashSet<PathBuf>,
) -> Option<Vec<(PathBuf, Arc<str>)>> {
    let git = GitScope::new(project).ok()?;
    let mut buffers = Vec::new();
    for change in git.changes(GitChangeScope::WorkingTree).ok()? {
        let path = Vfs::canonical_path(&git.root().join(&change.path));
        if !paths.contains(&path) {
            continue;
        }
        if let GitChangeKind::Renamed(old_path) = change.kind {
            let old = Vfs::canonical_path(&git.root().join(old_path));
            buffers.push((old, decode_git_blob(change.head.as_deref()?)));
            buffers.push((path, Arc::from("")));
        } else {
            let before = change
                .head
                .as_deref()
                .map_or_else(|| Arc::from(""), decode_git_blob);
            buffers.push((path, before));
        }
    }
    (!buffers.is_empty()).then_some(buffers)
}

/// Compute the changed files (relative to HEAD) and their workspace dependents,
/// intersected with the workspace's working set.
pub(crate) fn select_changed_and_dependents(
    db: &VlieDatabase,
    vfs: &Vfs,
    project_dir: &Path,
    working_set: &vlie_workspace::WorkingSet,
    files_indexed: &[FileId],
    config: DiagnosticsConfig,
    mode: ChangedMode,
) -> ChangedSelection {
    let git = match GitScope::new(project_dir) {
        Ok(git) => git,
        Err(reason) => return ChangedSelection::WholeWorkspace(reason.to_string()),
    };
    let git_scope = match mode {
        ChangedMode::WorkingTree => GitChangeScope::WorkingTree,
        ChangedMode::Staged => GitChangeScope::Staged,
    };
    let git_changes = match git.changes(git_scope) {
        Ok(changes) => changes,
        Err(reason) => return ChangedSelection::WholeWorkspace(reason.to_string()),
    };

    let mut changed_files = Vec::with_capacity(git_changes.len());
    let mut changed_primary_ids: FxHashSet<FileId> = FxHashSet::default();

    let lookup_current = |rel: &Path| {
        let abs = Vfs::canonical_path(&git.root().join(rel));
        let logical = vlie_common::logical_path(&abs);
        let current = vfs.lookup(&abs).and_then(|primary| {
            let sf = db.lookup_file(primary)?;
            Some((primary, sf.content(db).clone()))
        });
        (logical, current)
    };

    for change in git_changes {
        let head_text = change.head.as_deref().map(decode_git_blob);
        match change.kind {
            GitChangeKind::Added => {
                let (logical, current) = lookup_current(&change.path);
                if let Some((primary, after)) = current {
                    changed_primary_ids.insert(primary);
                    changed_files.push(vlie_service::ChangedFile {
                        path: logical,
                        before: None,
                        after: Some(after),
                    });
                }
            }
            GitChangeKind::Modified => {
                let (logical, current) = lookup_current(&change.path);
                if let Some((primary, after)) = current {
                    changed_primary_ids.insert(primary);
                    changed_files.push(vlie_service::ChangedFile {
                        path: logical,
                        before: head_text,
                        after: Some(after),
                    });
                } else {
                    changed_files.push(vlie_service::ChangedFile {
                        path: logical,
                        before: head_text,
                        after: None,
                    });
                }
            }
            GitChangeKind::Deleted => {
                let (logical, current) = lookup_current(&change.path);
                if let Some((primary, after)) = current {
                    changed_primary_ids.insert(primary);
                    changed_files.push(vlie_service::ChangedFile {
                        path: logical,
                        before: head_text,
                        after: Some(after),
                    });
                } else {
                    changed_files.push(vlie_service::ChangedFile {
                        path: logical,
                        before: head_text,
                        after: None,
                    });
                }
            }
            GitChangeKind::Renamed(old_rel) => {
                let old_abs = Vfs::canonical_path(&git.root().join(&old_rel));
                let old_logical = vlie_common::logical_path(&old_abs);
                changed_files.push(vlie_service::ChangedFile {
                    path: old_logical,
                    before: head_text,
                    after: None,
                });
                let (new_logical, current) = lookup_current(&change.path);
                if let Some((primary, after)) = current {
                    changed_primary_ids.insert(primary);
                    changed_files.push(vlie_service::ChangedFile {
                        path: new_logical,
                        before: None,
                        after: Some(after),
                    });
                }
            }
        }
    }

    let dependents = vlie_service::dependent_files(db, &changed_files);
    if let Some(reason) = dependents.whole_workspace_reason {
        return ChangedSelection::WholeWorkspace(reason.to_string());
    }

    let mut dependent_primary_ids: FxHashSet<FileId> = FxHashSet::default();
    for &dep_id in &dependents.files {
        let primary = vfs.file_of(dep_id);
        if !changed_primary_ids.contains(&primary) {
            dependent_primary_ids.insert(primary);
        }
    }

    let working: FxHashSet<FileId> = working_set_targets(db, working_set, files_indexed, config)
        .into_iter()
        .collect();
    let files: Vec<FileId> = files_indexed
        .iter()
        .copied()
        .filter(|&id| {
            working.contains(&id) && {
                let primary = vfs.file_of(id);
                changed_primary_ids.contains(&primary) || dependent_primary_ids.contains(&primary)
            }
        })
        .collect();

    let mut reported_changed: FxHashSet<FileId> = FxHashSet::default();
    let mut reported_dependents: FxHashSet<FileId> = FxHashSet::default();
    for &id in &files {
        let primary = vfs.file_of(id);
        if changed_primary_ids.contains(&primary) {
            reported_changed.insert(primary);
        } else {
            reported_dependents.insert(primary);
        }
    }

    ChangedSelection::Scoped {
        files,
        changed_files: reported_changed.len(),
        dependents: reported_dependents.len(),
    }
}

/// Select the workspace files to analyze for `scope` (for all non-`Text` scopes).
pub(crate) fn select_targets(
    db: &VlieDatabase,
    vfs: &Vfs,
    project_dir: &Path,
    files_indexed: &[FileId],
    config: DiagnosticsConfig,
    working_set: &vlie_workspace::WorkingSet,
    scope: CheckScope<'_>,
) -> (Vec<FileId>, Option<CheckScopeReport>) {
    match scope {
        CheckScope::WorkingSet | CheckScope::Text(_) => (
            working_set_targets(db, working_set, files_indexed, config),
            None,
        ),
        CheckScope::Hook { paths, before } => {
            let mut selected = path_targets(db, vfs, working_set, files_indexed, config, paths);
            if !before.is_empty() {
                let changes: Vec<_> = before
                    .iter()
                    .map(|(path, text)| vlie_service::ChangedFile {
                        path: vlie_common::logical_path(path),
                        before: Some(Arc::clone(text)),
                        after: vfs
                            .lookup(path)
                            .and_then(|id| db.lookup_file(id))
                            .map(|file| Arc::clone(file.content(db))),
                    })
                    .collect();
                let dependents = vlie_service::dependent_files(db, &changes);
                let working = working_set_targets(db, working_set, files_indexed, config);
                if dependents.whole_workspace_reason.is_some() {
                    selected.extend(working);
                } else {
                    let primary: FxHashSet<_> = dependents
                        .files
                        .into_iter()
                        .map(|id| vfs.file_of(id))
                        .collect();
                    selected.extend(
                        working
                            .into_iter()
                            .filter(|id| primary.contains(&vfs.file_of(*id))),
                    );
                }
                selected.sort_unstable();
                selected.dedup();
            }
            (selected, None)
        }
        CheckScope::Paths(paths) => (
            path_targets(db, vfs, working_set, files_indexed, config, paths),
            None,
        ),
        // A named file is analyzed whatever the working set, as an open file
        // is in the server (REQ-9907).
        CheckScope::File(wanted) => {
            let files = vfs
                .lookup(wanted)
                .map(|file| {
                    vfs.ids_of(file)
                        .into_iter()
                        .filter(|id| files_indexed.contains(id))
                        .collect()
                })
                .unwrap_or_default();
            (files, None)
        }
        CheckScope::Changed { mode, synced } => {
            if synced {
                return (
                    working_set_targets(db, working_set, files_indexed, config),
                    Some(CheckScopeReport::WholeWorkspaceFallback(
                        "project model was synced".to_owned(),
                    )),
                );
            }
            match select_changed_and_dependents(
                db,
                vfs,
                project_dir,
                working_set,
                files_indexed,
                config,
                mode,
            ) {
                ChangedSelection::Scoped {
                    files,
                    changed_files,
                    dependents,
                } => (
                    files,
                    Some(CheckScopeReport::Changed {
                        changed_files,
                        dependents,
                    }),
                ),
                ChangedSelection::WholeWorkspace(reason) => (
                    working_set_targets(db, working_set, files_indexed, config),
                    Some(CheckScopeReport::WholeWorkspaceFallback(reason)),
                ),
            }
        }
        CheckScope::ChangedSince(reference) => {
            let git = match GitScope::new(project_dir) {
                Ok(git) => git,
                Err(reason) => {
                    return (
                        working_set_targets(db, working_set, files_indexed, config),
                        Some(CheckScopeReport::WholeWorkspaceFallback(reason.to_string())),
                    );
                }
            };
            let changed_paths = match git.changed_since(reference) {
                Ok(paths) => paths,
                Err(reason) => {
                    return (
                        working_set_targets(db, working_set, files_indexed, config),
                        Some(CheckScopeReport::WholeWorkspaceFallback(reason.to_string())),
                    );
                }
            };
            let changed_set: FxHashSet<PathBuf> = changed_paths
                .into_iter()
                .map(|rel| Vfs::canonical_path(&git.root().join(rel)))
                .collect();
            let files = files_indexed
                .iter()
                .copied()
                .filter(|&id| changed_set.contains(vfs.file_path(id)))
                .collect();
            (files, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_scope_work_depends_on_path_depth_not_target_count() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let model = serde_json::json!({"version":2,"working_set":[":app"],"modules":[
            {"id":":app","path":".","source_roots":[{"path":"app","kind":"source","language":"java"}],"dependencies":[]},
            {"id":":lib","path":".","source_roots":[{"path":"lib","kind":"source","language":"java"}],"dependencies":[]}
        ]});
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        for (path, text) in [
            ("app/p/A.java", "package p; class A {}\n"),
            ("lib/q/B.java", "package q; class B {}\n"),
            ("lib/q/C.java", "package q; class C {}\n"),
        ] {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let (loaded, _) = crate::load(&root, None, Some(1), None, &mut |_| {}).unwrap();
        assert_eq!(loaded.files_indexed.len(), 3);
        let mut paths: Vec<_> = (0..64).map(|i| root.join(format!("missing{i}"))).collect();
        paths.extend([
            root.join("lib"),
            root.join("app"),
            root.join("lib/q/B.java"),
            root.join("app/."),
        ]);
        PATH_TARGET_LOOKUPS.with(|count| count.set(0));
        let selected = path_targets(
            &loaded.db,
            &loaded.vfs,
            &loaded.working_set,
            &loaded.files_indexed,
            crate::installed_diagnostics_config(&loaded.db),
            &paths,
        );
        let expected: Vec<_> = loaded
            .files_indexed
            .iter()
            .copied()
            .filter(|&id| {
                let path = loaded.vfs.file_path(id);
                path.ends_with("A.java") || path.ends_with("B.java")
            })
            .collect();
        assert_eq!(selected, expected);
        let depth: usize = loaded
            .files_indexed
            .iter()
            .map(|&id| loaded.vfs.file_path(id).ancestors().count())
            .sum();
        assert!(PATH_TARGET_LOOKUPS.with(std::cell::Cell::get) <= depth);
    }

    #[test]
    fn source_is_read_without_its_byte_order_mark() {
        let read = read_source(&b"\xEF\xBB\xBFclass A {}"[..]).expect("UTF-8");
        assert_eq!(&*read, "class A {}");
    }

    #[test]
    fn source_that_is_not_utf8_is_refused() {
        let error = read_source(&b"class \xFF"[..]).expect_err("not UTF-8");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn scope_report_formats_singular_and_plural() {
        assert_eq!(
            CheckScopeReport::Changed {
                changed_files: 12,
                dependents: 40,
            }
            .to_string(),
            "vlie: checked 12 changed files and 40 dependents; pass --all for the whole workspace"
        );
        assert_eq!(
            CheckScopeReport::Changed {
                changed_files: 1,
                dependents: 1,
            }
            .to_string(),
            "vlie: checked 1 changed file and 1 dependent; pass --all for the whole workspace"
        );
        assert_eq!(
            CheckScopeReport::Changed {
                changed_files: 1,
                dependents: 0,
            }
            .to_string(),
            "vlie: checked 1 changed file and 0 dependents; pass --all for the whole workspace"
        );
    }
}
