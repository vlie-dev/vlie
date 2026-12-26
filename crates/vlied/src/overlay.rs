// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated proposed-text checks shared by command frontends.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Setter as _;
use vlie_common::filesystem::{canonical_target, require_under};
use vlie_common::{ContentHash, FileId};
use vlie_salsa::{Db as _, DiagnosticsConfig, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_service::dependents::{ChangedFile, dependent_files};
use vlie_vfs::{ChangeKind, FileDurability, FileLanguage, ValidatedChange, Vfs};
use vlie_workspace::SourceLayout;

use crate::{
    CheckError, CheckOutcome, CheckRequest, CheckScope, LoadedCheckContext, Reporter,
    WorkspaceSession, compilation_reports_with_class_files, output, render_merged_files,
};

const MAX_TEXT: usize = 8 * 1024 * 1024;
const MAX_CALL: usize = 32 * 1024 * 1024;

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
    on_warning: &mut dyn FnMut(&str),
) -> Result<(crate::Loaded, crate::LoadTimings), CheckError> {
    let Some(call) = call else {
        return crate::load(
            request.project_dir,
            request.config_path,
            request.jobs_flag,
            request.min_severity,
            on_warning,
        )
        .map_err(CheckError::from);
    };
    let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        call.scoped(|| {
            vlie_common::cancellation::checkpoint();
            crate::load(
                request.project_dir,
                request.config_path,
                request.jobs_flag,
                request.min_severity,
                on_warning,
            )
        })
    }));
    let (loaded, timings) = match loaded {
        Ok(loaded) => loaded?,
        Err(payload) if call.is_cancelled() && crate::is_interruption(payload.as_ref()) => {
            return Err(vlie_analysis::DriverError::Cancelled.into());
        }
        Err(payload) => std::panic::resume_unwind(payload),
    };
    if call.is_cancelled() {
        return Err(vlie_analysis::DriverError::Cancelled.into());
    }
    Ok((loaded, timings))
}

/// Private workspace state constructed by [`build_staged_snapshot`] for
/// script reads after staging and `tx.check(paths)`.
pub(crate) struct StagedLoaded {
    pub(crate) db: VlieDatabase,
    pub(crate) vfs: Arc<Vfs>,
    pub(crate) config: DiagnosticsConfig,
    /// Declaring [`FileId`]s of staged files and their dependents in the
    /// working set.
    pub(crate) checked: Vec<FileId>,
}

/// Runs `work` inside `cancellation`'s scope, converting Salsa cancellations
/// and `vlie_common::cancellation::checkpoint()` unwinds into
/// `DriverError::Cancelled` so no cancellation unwind escapes as a panic.
fn run_cancellable<T>(
    cancellation: &Arc<crate::CallCancellation>,
    work: impl FnOnce() -> Result<T, CheckError>,
) -> Result<T, CheckError> {
    // Work runs on a private rebuilt database and returns owned data, so an
    // unwind leaves no shared state half-updated.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        cancellation.scoped(|| {
            vlie_common::cancellation::checkpoint();
            work()
        })
    }));
    match result {
        Ok(answer) => {
            if cancellation.is_cancelled() {
                Err(vlie_analysis::DriverError::Cancelled.into())
            } else {
                answer
            }
        }
        Err(payload) if crate::is_interruption(payload.as_ref()) => {
            Err(vlie_analysis::DriverError::Cancelled.into())
        }
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// Installs `text` at `path` into `(db, vfs)` using `layout`, adding a text
/// file directly if `path` lies outside discovered source roots.
fn apply_text_to_db(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    layout: &SourceLayout,
    path: &Path,
    text: &Arc<str>,
) -> io::Result<()> {
    let language = FileLanguage::from_path(path);
    if !matches!(
        language,
        FileLanguage::Java | FileLanguage::Kotlin | FileLanguage::KotlinScript
    ) {
        return Ok(());
    }
    let file = vfs.intern_file(path, language);
    let exists = db
        .workspace()
        .is_some_and(|workspace| workspace.files(db).contains(&file));
    vfs.set_overlay(file, Arc::clone(text));
    let change = ValidatedChange {
        file,
        new_content: Arc::clone(text),
        new_hash: ContentHash::of(text),
        kind: if exists {
            ChangeKind::Modified
        } else {
            ChangeKind::Created
        },
        language,
        path: vlie_common::logical_path(vfs.file_path(file)),
        durability: FileDurability::Low,
        undecodable: None,
    };
    vlie_workspace::apply_validated_changes(db, vfs, layout, vec![change]);
    let member = vfs.lookup(path).is_some_and(|id| {
        db.workspace()
            .is_some_and(|workspace| workspace.files(db).contains(&id))
    });
    if !member {
        vlie_workspace::add_text_file(db, vfs, path, language, Arc::clone(text))
            .ok_or_else(|| invalid("overlay workspace is unavailable"))?;
    }
    Ok(())
}

/// Removes `path` and every compilation view of it from `(db, vfs)`.
fn delete_path_from_db(db: &mut VlieDatabase, vfs: &mut Vfs, path: &Path) -> Option<Arc<str>> {
    let file = vfs.lookup(path)?;
    let before = db.lookup_file(file).map(|sf| Arc::clone(sf.content(db)));
    let ids = vfs.ids_of(file);
    let _ = vfs.remove_overlay(file);
    vfs.mark_deleted(file);
    for &id in &ids {
        if db.lookup_file(id).is_some() {
            apply_vfs_changes(db, &[VfsChange::delete(id)]);
        }
    }
    if let Some(workspace) = db.workspace() {
        let kept: Arc<[FileId]> = workspace
            .files(db)
            .iter()
            .copied()
            .filter(|id| !ids.contains(id))
            .collect();
        workspace.set_files(db).to(kept);
    }
    before
}

/// Applies `changes` onto `(db, vfs)` and returns the change records and
/// touched declaring file IDs for dependent-file selection.
fn apply_staged_changes(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    layout: &SourceLayout,
    changes: &[vlie_script::StagedChange],
) -> io::Result<(Vec<ChangedFile>, FxHashSet<FileId>)> {
    let mut changed_files = Vec::new();
    let mut touched = FxHashSet::default();
    for change in changes {
        match change {
            vlie_script::StagedChange::Edit {
                path,
                new_path,
                text,
            } if new_path == path => {
                let before = vfs
                    .lookup(path)
                    .and_then(|id| db.lookup_file(id))
                    .map(|sf| Arc::clone(sf.content(db)));
                apply_text_to_db(db, vfs, layout, path, text)?;
                if let Some(id) = vfs.lookup(path) {
                    touched.insert(vfs.file_of(id));
                }
                changed_files.push(ChangedFile {
                    path: vlie_common::logical_path(path),
                    before,
                    after: Some(Arc::clone(text)),
                });
            }
            vlie_script::StagedChange::Edit {
                path,
                new_path,
                text,
            } => {
                let before = delete_path_from_db(db, vfs, path);
                changed_files.push(ChangedFile {
                    path: vlie_common::logical_path(path),
                    before,
                    after: None,
                });
                apply_text_to_db(db, vfs, layout, new_path, text)?;
                if let Some(id) = vfs.lookup(new_path) {
                    touched.insert(vfs.file_of(id));
                }
                changed_files.push(ChangedFile {
                    path: vlie_common::logical_path(new_path),
                    before: None,
                    after: Some(Arc::clone(text)),
                });
            }
            vlie_script::StagedChange::Delete(path) => {
                let before = delete_path_from_db(db, vfs, path);
                changed_files.push(ChangedFile {
                    path: vlie_common::logical_path(path),
                    before,
                    after: None,
                });
            }
            vlie_script::StagedChange::Create { path, text } => {
                apply_text_to_db(db, vfs, layout, path, text)?;
                if let Some(id) = vfs.lookup(path) {
                    touched.insert(vfs.file_of(id));
                }
                changed_files.push(ChangedFile {
                    path: vlie_common::logical_path(path),
                    before: None,
                    after: Some(Arc::clone(text)),
                });
            }
        }
    }
    Ok((changed_files, touched))
}

/// Shared selection of touched files and their dependents within the workspace
/// working set (used by `--overlay`, staged snapshots, and layered overlays).
fn select_dependent_scope(
    db: &VlieDatabase,
    vfs: &Vfs,
    project_dir: &Path,
    files_indexed: &[FileId],
    config: DiagnosticsConfig,
    changed_files: &[ChangedFile],
    touched: &FxHashSet<FileId>,
) -> Vec<FileId> {
    let dependents = dependent_files(db, changed_files);
    let whole_workspace = dependents.whole_workspace_reason.is_some();
    let dependents: FxHashSet<_> = dependents.files.into_iter().collect();
    let working_set: FxHashSet<_> =
        crate::working_set_for_check(db, project_dir, files_indexed, config)
            .into_iter()
            .collect();
    files_indexed
        .iter()
        .copied()
        .filter(|id| {
            touched.contains(&vfs.file_of(*id))
                || (working_set.contains(id) && (whole_workspace || dependents.contains(id)))
        })
        .collect()
}

/// Build an isolated per-call overlay snapshot from the captured revision
/// `(base_db, base_vfs, layout)` with `changes` applied, without reading disk,
/// mutating the shared VFS, or writing persisted indexes (REQ-0665, REQ-0668).
pub(crate) fn build_staged_snapshot(
    base_db: &VlieDatabase,
    base_vfs: &Vfs,
    layout: &SourceLayout,
    project_root: &Path,
    changes: &[vlie_script::StagedChange],
    cancellation: &Arc<crate::CallCancellation>,
) -> Result<StagedLoaded, CheckError> {
    run_cancellable(cancellation, || {
        let mut db = base_db.rebuild_into(VlieDatabase::new());
        db.set_call(Some(Arc::clone(cancellation)));
        let mut vfs = Vfs::clone(base_vfs);
        let (changed_files, touched) = apply_staged_changes(&mut db, &mut vfs, layout, changes)?;
        let config = db
            .diagnostics_config()
            .ok_or_else(|| invalid("diagnostics configuration is unavailable"))?;
        let files_indexed = db
            .workspace()
            .map(|workspace| workspace.files(&db).to_vec())
            .unwrap_or_default();
        let mut checked: Vec<FileId> = select_dependent_scope(
            &db,
            &vfs,
            project_root,
            &files_indexed,
            config,
            &changed_files,
            &touched,
        )
        .into_iter()
        .map(|id| vfs.file_of(id))
        .collect();
        checked.sort_unstable();
        checked.dedup();
        Ok(StagedLoaded {
            db,
            vfs: Arc::new(vfs),
            config,
            checked,
        })
    })
}

/// Check explicit `overlays` layered on top of a staged snapshot `(staged_db,
/// staged_vfs)` without mutating disk or losing staged edits.
pub(crate) fn check_staged_overlays(
    staged_db: &VlieDatabase,
    staged_vfs: &Vfs,
    layout: &SourceLayout,
    settings: &crate::script::CheckSettings,
    overlays: &[(PathBuf, Arc<str>)],
    paths_filter: Option<&dyn Fn(&str) -> bool>,
    cancellation: &Arc<crate::CallCancellation>,
) -> Result<vlie_script::OverlayDiagnostics, CheckError> {
    if overlays.is_empty() {
        return Err(invalid("overlay checks require proposed files in a workspace").into());
    }
    let project_root = &settings.project_root;
    let buffers = validate(project_root, overlays)?;
    run_cancellable(cancellation, || {
        let mut db = staged_db.rebuild_into(VlieDatabase::new());
        db.set_call(Some(Arc::clone(cancellation)));
        let mut vfs = Vfs::clone(staged_vfs);
        let mut changed_files = Vec::new();
        let mut touched = FxHashSet::default();
        for (path, text) in &buffers {
            let before = vfs
                .lookup(path)
                .and_then(|id| db.lookup_file(id))
                .map(|sf| Arc::clone(sf.content(&db)));
            apply_text_to_db(&mut db, &mut vfs, layout, path, text)?;
            if let Some(id) = vfs.lookup(path) {
                touched.insert(vfs.file_of(id));
            }
            changed_files.push(ChangedFile {
                path: vlie_common::logical_path(path),
                before,
                after: Some(Arc::clone(text)),
            });
        }
        let config = db
            .diagnostics_config()
            .ok_or_else(|| invalid("diagnostics configuration is unavailable"))?;
        let files_indexed = db
            .workspace()
            .map(|workspace| workspace.files(&db).to_vec())
            .unwrap_or_default();
        let selected: Vec<FileId> = if let Some(matches_path) = paths_filter {
            files_indexed
                .iter()
                .copied()
                .filter(|id| {
                    let rel = crate::relativize(vfs.file_path(*id), project_root);
                    matches_path(&output::path_to_json_string(&rel))
                })
                .collect()
        } else {
            select_dependent_scope(
                &db,
                &vfs,
                project_root,
                &files_indexed,
                config,
                &changed_files,
                &touched,
            )
        };
        let units: Vec<_> = selected
            .into_iter()
            .filter_map(|id| db.lookup_file(id))
            .collect();
        let reports = vlie_analysis::diagnostics_for(
            &db,
            &units,
            &vlie_analysis::Schedule::LongestFirst,
            settings.jobs,
        )?;
        let formats = vlie_project::FormatConfigs::default();
        let reporter = Reporter {
            fixes: true,
            db: &db,
            vfs: &vfs,
            project_root,
            config,
            formats: &formats,
        };
        let mut completed = vlie_analysis::CompletedClassFiles::new();
        let mut found = Vec::new();
        for report in &reports {
            completed.record_report(&db, report);
            reporter.append(report, &mut found);
        }
        let compilation = compilation_reports_with_class_files(
            &db,
            project_root,
            found.iter().map(|(file, d)| (*file, d)),
            config,
            completed.into_diagnostics(&db),
            None,
        );
        let mut found = render_merged_files(&db, &vfs, found);
        found.extend(compilation);
        let mut text_sources: Vec<(String, String)> = buffers
            .iter()
            .map(|(path, _)| {
                (
                    output::path_to_json_string(&crate::relativize(path, project_root)),
                    vlie_lsp::session::TextSource::Overlay.name().to_owned(),
                )
            })
            .collect();
        text_sources.sort();
        text_sources.dedup();
        Ok(vlie_script::OverlayDiagnostics {
            diagnostics: output::json_objects(&found),
            text_sources,
        })
    })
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
        let (mut loaded, timings) =
            load_for_overlay(self.cancellation.as_ref(), request, &mut on_warning)?;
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
        for (path, text) in &buffers {
            let member = loaded.vfs.lookup(path).is_some_and(|id| {
                loaded
                    .db
                    .workspace()
                    .is_some_and(|workspace| workspace.files(&loaded.db).contains(&id))
            });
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
                loaded.config,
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
