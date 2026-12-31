// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated proposed-text checks shared by command frontends.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::FileId;
use vlie_common::filesystem::{canonical_target, require_under};
use vlie_salsa::Db as _;
use vlie_service::dependents::ChangedFile;

mod staged;
use staged::select_dependent_scope;
pub(crate) use staged::{
    CreatedFiles, LentStaged, build_staged_snapshot, check_staged_overlays, with_staged_turn,
};

use crate::{
    CheckError, CheckOutcome, CheckRequest, CheckScope, LoadedCheckContext, WorkspaceSession,
};

const MAX_TEXT: usize = 8 * 1024 * 1024;
const MAX_CALL: usize = 32 * 1024 * 1024;

#[cfg(test)]
thread_local! {
    static MEMBERSHIP_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn workspace_members(db: &vlie_salsa::VlieDatabase) -> io::Result<FxHashSet<FileId>> {
    let workspace = db
        .workspace()
        .ok_or_else(|| invalid("overlay workspace is unavailable"))?;
    Ok(workspace.files(db).iter().copied().collect())
}

fn is_member(members: &FxHashSet<FileId>, id: FileId) -> bool {
    #[cfg(test)]
    MEMBERSHIP_LOOKUPS.with(|count| count.set(count.get() + 1));
    members.contains(&id)
}

/// Read proposed UTF-8 texts from files or one standard-input stream, bounded by
/// the same byte budgets as the check entry point.
///
/// # Errors
/// Returns invalid input, read, or size errors.
pub fn read_overlays(
    root: &Path,
    directory: &Path,
    arguments: &[(PathBuf, PathBuf)],
    mut stdin: impl Read,
) -> io::Result<Vec<(PathBuf, Arc<str>)>> {
    if arguments.is_empty() {
        return Ok(Vec::new());
    }
    let root = root.canonicalize()?;
    let mut total = 0;
    let mut used_stdin = false;
    let mut buffers = Vec::new();
    for (path, file) in arguments {
        let path = validate_target(&root, path)?;
        let reader: Box<dyn Read> = if file == Path::new("-") {
            if used_stdin {
                return Err(invalid("--overlay may read stdin only once"));
            }
            used_stdin = true;
            Box::new(&mut stdin)
        } else {
            let path = directory.join(file);
            vlie_common::filesystem::check_read(&path)?;
            if !path.metadata()?.is_file() {
                return Err(invalid("overlay input must be a regular file or stdin"));
            }
            Box::new(std::fs::File::open(path)?)
        };
        let limit = MAX_TEXT.min(MAX_CALL - total);
        let mut bytes = Vec::new();
        reader.take((limit + 1) as u64).read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Err(invalid(
                "overlay text exceeds the 8 MiB per-file or 32 MiB total limit",
            ));
        }
        total += bytes.len();
        buffers.push((path, crate::read_source(bytes.as_slice())?));
    }
    Ok(buffers)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn source_path(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("java" | "kt")
    )
}

fn validate_target(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let target = canonical_target(&root.join(path))?;
    require_under(&target, std::iter::once(root))?;
    if !source_path(path) || !source_path(&target) || (target.exists() && !target.is_file()) {
        return Err(invalid("overlay target must be a .java or .kt file"));
    }
    Ok(target)
}

fn validate(root: &Path, buffers: &[(PathBuf, Arc<str>)]) -> io::Result<Vec<(PathBuf, Arc<str>)>> {
    let root = root.canonicalize()?;
    let mut total = 0;
    let mut paths = FxHashMap::default();
    let mut validated = Vec::new();
    for (path, text) in buffers {
        let target = validate_target(&root, path)?;
        if text.len() > MAX_TEXT || text.len() > MAX_CALL - total {
            return Err(invalid(
                "overlay text exceeds the 8 MiB per-file or 32 MiB total limit",
            ));
        }
        total += text.len();
        if let Some(&index) = paths.get(&target) {
            validated[index] = (target, Arc::clone(text));
        } else {
            paths.insert(target.clone(), validated.len());
            validated.push((target, Arc::clone(text)));
        }
    }
    Ok(validated)
}

fn load_for_overlay(
    call: Option<&Arc<crate::CallCancellation>>,
    request: CheckRequest<'_>,
    baseline_load: crate::BaselineLoad,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(crate::Loaded, crate::LoadTimings), CheckError> {
    let do_load = || {
        crate::load_with_baseline(
            request.project_dir,
            request.config_path,
            request.jobs_flag,
            request.min_severity,
            baseline_load,
            on_warning,
        )
        .map_err(CheckError::from)
    };
    let Some(call) = call else {
        return do_load();
    };
    crate::load::run_cancellable_load(call, do_load)
}

impl WorkspaceSession {
    /// Check proposed source buffers in a private, disk-based workspace. The
    /// working-set scope selects changed files and their dependents.
    ///
    /// # Errors
    /// Returns validation, configuration or analysis errors.
    pub fn check_overlays(
        &self,
        request: CheckRequest<'_>,
        buffers: &[(PathBuf, Arc<str>)],
        on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        self.check_overlays_with_filter(request, buffers, None, on_warning)
    }

    /// Check proposed source buffers in a private, disk-based workspace,
    /// optionally selecting files whose workspace-relative path satisfies
    /// `paths_filter` instead of the default changed-files-and-dependents
    /// scope.
    ///
    /// # Errors
    /// Returns validation, configuration or analysis errors.
    pub fn check_overlays_with_filter(
        &self,
        request: CheckRequest<'_>,
        buffers: &[(PathBuf, Arc<str>)],
        paths_filter: Option<&dyn Fn(&str) -> bool>,
        mut on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        if buffers.is_empty() || matches!(request.scope, CheckScope::Text(_)) {
            return Err(invalid("overlay checks require proposed files in a workspace").into());
        }
        let buffers = validate(request.project_dir, buffers)?;
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = crate::check_snapshot();
        let (mut loaded, timings) = load_for_overlay(
            self.cancellation.as_ref(),
            request,
            self.baseline_load(),
            &mut on_warning,
        )?;
        loaded.db.set_call(self.cancellation.clone());
        // Proposed texts must never update the checkout's persisted indexes.
        loaded.store = None;
        let mut changes = Vec::new();
        for (path, text) in &buffers {
            let before = loaded
                .vfs
                .lookup(path)
                .and_then(|id| loaded.db.lookup_file(id))
                .map(|file| Arc::clone(file.content(&loaded.db)));
            let before = match before {
                Some(text) => Some(text),
                None if path.exists() => Some(Arc::from(loaded.vfs.read_for_edit(path)?.text)),
                None => None,
            };
            changes.push(ChangedFile {
                path: vlie_common::logical_path(path),
                before,
                after: Some(Arc::clone(text)),
            });
        }
        crate::script::apply_buffers(&mut loaded, &buffers);
        // An explicitly proposed source may be outside the discovered source
        // roots. Give it a workspace input just as a standalone text gets one.
        let members = workspace_members(&loaded.db)?;
        for (path, text) in &buffers {
            let member = loaded
                .vfs
                .lookup(path)
                .is_some_and(|id| is_member(&members, id));
            if !member {
                vlie_workspace::add_text_file(
                    &mut loaded.db,
                    &mut loaded.vfs,
                    path,
                    vlie_vfs::FileLanguage::from_path(path),
                    Arc::clone(text),
                )
                .ok_or_else(|| invalid("overlay workspace is unavailable"))?;
            }
        }
        loaded.files_indexed = loaded
            .db
            .workspace()
            .map(|workspace| workspace.files(&loaded.db).to_vec())
            .unwrap_or_default();
        let selected = if let Some(matches_path) = paths_filter {
            Some(
                loaded
                    .files_indexed
                    .iter()
                    .copied()
                    .filter(|id| {
                        let rel =
                            crate::relativize(loaded.vfs.file_path(*id), &loaded.project_root);
                        matches_path(&crate::output::path_to_json_string(&rel))
                    })
                    .collect(),
            )
        } else if matches!(request.scope, CheckScope::WorkingSet) {
            let changed: FxHashSet<_> = buffers
                .iter()
                .filter_map(|(path, _)| loaded.vfs.lookup(path).map(|id| loaded.vfs.file_of(id)))
                .collect();
            Some(select_dependent_scope(
                &loaded.db,
                &loaded.vfs,
                request.project_dir,
                &loaded.files_indexed,
                crate::installed_diagnostics_config(&loaded.db),
                &changes,
                &changed,
            ))
        } else {
            None
        };
        let mut sources: Vec<_> = buffers
            .iter()
            .map(|(path, _)| {
                (
                    crate::relativize(path, &loaded.project_root),
                    vlie_lsp::session::TextSource::Overlay,
                )
            })
            .collect();
        if let Some(editor) = &self.editor {
            let proposed: FxHashSet<_> = buffers.iter().map(|(path, _)| path.as_path()).collect();
            sources.extend(
                editor
                    .unsaved_paths()
                    .into_iter()
                    .filter(|path| {
                        path.starts_with(&loaded.project_root) && !proposed.contains(path.as_path())
                    })
                    .map(|path| {
                        (
                            crate::relativize(&path, &loaded.project_root),
                            vlie_lsp::session::TextSource::Disk,
                        )
                    }),
            );
        }
        crate::run_loaded_check(
            &mut loaded,
            LoadedCheckContext {
                project_dir: request.project_dir,
                config_path: request.config_path,
                scope: request.scope,
                reporting: request.reporting,
                load_timings: &timings,
                warm: false,
                cancellation: self.cancellation.as_ref(),
                work_before: &work_before,
                checks_before: &checks_before,
                fallback_sources: sources,
                selected,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposed_file_membership_is_checked_once_per_buffer() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir(root.join("java")).unwrap();
        std::fs::create_dir(root.join("kotlin")).unwrap();
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(root.join(".vlie/project.json"), serde_json::json!({"version":2,"modules":[{"id":":app","path":".","dependencies":[],"source_roots":[{"path":"java","kind":"source","language":"java"},{"path":"kotlin","kind":"source","language":"kotlin"}]}]}).to_string()).unwrap();
        let mut buffers = Vec::new();
        for index in 0..16 {
            let (path, before, after) = if index % 2 == 0 {
                (
                    root.join(format!("java/J{index}.java")),
                    format!("class J{index} {{}}"),
                    format!("class J{index} {{ int x = 1; }}"),
                )
            } else {
                (
                    root.join(format!("kotlin/K{index}.kt")),
                    format!("class K{index}"),
                    format!("class K{index} {{ val x = 1 }}"),
                )
            };
            std::fs::write(&path, before).unwrap();
            buffers.push((path, Arc::from(after)));
        }
        buffers.push((root.join("New.java"), Arc::from("class New {}")));
        let request = CheckRequest {
            project_dir: root,
            config_path: None,
            jobs_flag: Some(1),
            scope: CheckScope::WorkingSet,
            min_severity: None,
            reporting: crate::CheckReporting {
                strict: false,
                measure: crate::Measure::default(),
                format: vlie::cli::OutputFormat::Json,
            },
        };
        MEMBERSHIP_LOOKUPS.with(|count| count.set(0));
        let result = WorkspaceSession::default()
            .check_overlays(request, &buffers, |_| {})
            .unwrap();
        assert_eq!(result.text_sources.len(), buffers.len());
        assert_eq!(result.files_indexed, buffers.len());
        assert!(!root.join("New.java").exists());
        assert!(MEMBERSHIP_LOOKUPS.with(std::cell::Cell::get) <= buffers.len());
    }

    #[test]
    fn overlay_limits_and_paths() {
        let root = tempfile::tempdir().unwrap();
        let max: Arc<str> = Arc::from(" ".repeat(MAX_TEXT));
        let mut entries: Vec<_> = (0..4)
            .map(|i| (PathBuf::from(format!("A{i}.kt")), Arc::clone(&max)))
            .collect();
        assert!(validate(root.path(), &entries).is_ok());
        entries.push((PathBuf::from("A4.java"), Arc::from(" ")));
        assert!(validate(root.path(), &entries).is_err());
        for path in ["../A.java", "A.txt", "A.kts"] {
            assert!(validate(root.path(), &[(PathBuf::from(path), Arc::from(""))]).is_err());
        }
        assert!(
            validate(
                root.path(),
                &[(PathBuf::from("A.java"), Arc::from(" ".repeat(MAX_TEXT + 1)))]
            )
            .is_err()
        );
    }

    #[test]
    fn overlay_last_proposal_for_a_path_wins() {
        let root = tempfile::tempdir().unwrap();
        let path = PathBuf::from("New.java");
        let inputs = [
            (path.clone(), Arc::from("first")),
            (path, Arc::from("second")),
        ];
        let validated = validate(root.path(), &inputs).unwrap();
        assert_eq!(validated.len(), 1);
        assert_eq!(validated[0].1.as_ref(), "second");
    }

    #[cfg(unix)]
    #[test]
    fn overlay_symlinks_cannot_escape_root() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("link")).unwrap();
        assert!(
            validate(
                root.path(),
                &[(PathBuf::from("link/New.java"), Arc::from(""))]
            )
            .is_err()
        );
    }

    #[test]
    fn overlay_load_honors_cancellation() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("A.java"), "class A {}").unwrap();
        let cancellation = Arc::new(crate::CallCancellation::default());
        cancellation.cancel();
        let mut session = WorkspaceSession::default();
        session.set_cancellation(Some(cancellation));
        let request = CheckRequest {
            project_dir: root.path(),
            config_path: None,
            jobs_flag: Some(1),
            scope: CheckScope::WorkingSet,
            min_severity: None,
            reporting: crate::CheckReporting {
                strict: false,
                measure: crate::Measure::default(),
                format: vlie::cli::OutputFormat::Json,
            },
        };
        let result = session.check_overlays(
            request,
            &[(PathBuf::from("A.java"), Arc::from("class A { int x = 1; }"))],
            |_| {},
        );
        assert!(matches!(
            result,
            Err(CheckError::Analysis(vlie_analysis::DriverError::Cancelled))
        ));
    }
}
