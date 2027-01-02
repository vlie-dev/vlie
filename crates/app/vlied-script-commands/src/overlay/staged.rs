// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated draft states for script reads after staging edits (SPC-0330, SPC-0350).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::{ContentHash, FileId};
use vlie_ide_invalidation::dependents::{ChangedFile, dependent_files};
use vlie_salsa::{AnalysisDraft, Db as _, DiagnosticsConfig, VlieDatabase};
use vlie_vfs::{ChangeKind, FileDurability, FileLanguage, ValidatedChange, Vfs};
use vlie_workspace::{SourceLayout, TemporarySource, stage_temporary_sources};

use super::{invalid, is_member, validate, workspace_members};
use crate::{
    CheckError, Reporter, compilation_reports_with_class_files, output, render_merged_files,
};

/// Private workspace state constructed by [`build_staged_snapshot`] for
/// script reads after staging and `tx.check(paths)`.
pub struct StagedLoaded {
    pub db: AnalysisDraft,
    pub vfs: Arc<Vfs>,
    pub config: DiagnosticsConfig,
    pub sources: Vec<TemporarySource>,
    /// Declaring [`FileId`]s of staged files and their dependents in the
    /// working set.
    pub checked: Vec<FileId>,
}

/// Runs `work` inside `cancellation`'s scope, converting Salsa cancellations
/// and `vlie_runtime::cancellation::checkpoint()` unwinds into
/// `DriverError::Cancelled` so no cancellation unwind escapes as a panic.
pub fn run_cancellable<T>(
    cancellation: &Arc<crate::CallCancellation>,
    work: impl FnOnce() -> Result<T, CheckError>,
) -> Result<T, CheckError> {
    // The work returns owned data. Its draft is dropped on every exit,
    // leaving the workspace inputs unaffected.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        cancellation.scoped(|| {
            vlie_runtime::cancellation::checkpoint();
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
            // Salsa says this of a query that waited for one that panicked.
            // Without a cancellation behind it, the panic goes on.
            let panicked = matches!(
                payload.downcast_ref::<salsa::Cancelled>(),
                Some(salsa::Cancelled::PropagatedPanic)
            );
            if panicked && !cancellation.is_cancelled() {
                std::panic::resume_unwind(payload);
            }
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
    members: &mut FxHashSet<FileId>,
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
    let exists = is_member(members, file);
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
        path: vlie_core::logical_path(vfs.file_path(file)),
        durability: FileDurability::Low,
        undecodable: None,
    };
    let summary = vlie_workspace::apply_validated_changes(db, vfs, layout, vec![change]);
    members.extend(summary.added);
    if !exists && !is_member(members, file) {
        let added = vlie_workspace::add_text_file(db, vfs, path, language, Arc::clone(text))
            .ok_or_else(|| invalid("overlay workspace is unavailable"))?;
        members.insert(added);
    }
    Ok(())
}

/// Shared selection of touched files and their dependents within the workspace
/// working set (used by `--overlay`, staged snapshots, and layered overlays).
pub(super) fn select_dependent_scope(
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
pub fn build_staged_snapshot(
    base_db: &VlieDatabase,
    base_vfs: &Vfs,
    layout: &SourceLayout,
    project_root: &Path,
    changes: &[vlie_script::StagedChange],
    cancellation: &Arc<crate::CallCancellation>,
) -> Result<StagedLoaded, CheckError> {
    with_staged_turn(
        &crate::script::gate::Gated {
            db: base_db,
            vfs: base_vfs,
            layout,
        },
        project_root,
        changes,
        cancellation,
        &CreatedFiles::default(),
        |staged| staged,
    )
}

/// The ids the turns of one run gave the paths its edits create. The file
/// table never hands an id out twice, so without this each turn would give a
/// created file another one, and the run's handles on it would not resolve.
pub type CreatedFiles = Arc<Mutex<FxHashMap<PathBuf, FileId>>>;

/// The temporary sources `changes` stand for, with the change records that
/// select dependents and the paths that hold text afterwards. A rename is a
/// delete and a create, so the new path is placed as
/// [`build_staged_snapshot`] places it.
fn temporary_sources<'a>(
    db: &VlieDatabase,
    vfs: &Vfs,
    changes: &'a [vlie_script::StagedChange],
    created: &FxHashMap<PathBuf, FileId>,
) -> (Vec<TemporarySource>, Vec<ChangedFile>, Vec<&'a Path>) {
    enum PathState {
        /// Existed in base `db` and has been modified or recreated with `text`.
        Edited {
            file: FileId,
            before: Arc<str>,
            after: Arc<str>,
        },
        /// Existed in base `db` and is currently deleted.
        Deleted { file: FileId, before: Arc<str> },
        /// Did not exist in base `db` and is currently created with `text`.
        Created { after: Arc<str> },
        /// Did not exist in base `db` and was created then deleted/moved away.
        Absent,
    }

    let held = |path: &Path| {
        let file = vfs.file_of(vfs.lookup(path)?);
        let source = db.lookup_file(file)?;
        Some((file, Arc::clone(source.content(db))))
    };
    let is_source = |path: &Path| {
        matches!(
            FileLanguage::from_path(path),
            FileLanguage::Java | FileLanguage::Kotlin | FileLanguage::KotlinScript
        )
    };

    let mut order: Vec<&'a Path> = Vec::new();
    let mut states: FxHashMap<&'a Path, PathState> = FxHashMap::default();
    let ensure_order =
        |order: &mut Vec<&'a Path>, states: &FxHashMap<&'a Path, PathState>, path: &'a Path| {
            if !states.contains_key(path) {
                order.push(path);
            }
        };
    let apply_delete =
        |order: &mut Vec<&'a Path>, states: &mut FxHashMap<&'a Path, PathState>, path: &'a Path| {
            ensure_order(order, states, path);
            match states.get_mut(path) {
                Some(state @ PathState::Edited { .. }) => {
                    let PathState::Edited { file, before, .. } =
                        std::mem::replace(state, PathState::Absent)
                    else {
                        unreachable!()
                    };
                    *state = PathState::Deleted { file, before };
                }
                Some(PathState::Deleted { .. } | PathState::Absent) => {}
                Some(state @ PathState::Created { .. }) => {
                    *state = PathState::Absent;
                }
                None => {
                    if let Some((file, before)) = held(path) {
                        states.insert(path, PathState::Deleted { file, before });
                    } else {
                        states.insert(path, PathState::Absent);
                    }
                }
            }
        };
    let apply_write = |order: &mut Vec<&'a Path>,
                       states: &mut FxHashMap<&'a Path, PathState>,
                       path: &'a Path,
                       text: &Arc<str>,
                       require_held: bool| {
        if !is_source(path) {
            return;
        }
        ensure_order(order, states, path);
        match states.get_mut(path) {
            Some(PathState::Edited { after, .. } | PathState::Created { after }) => {
                *after = Arc::clone(text);
            }
            Some(state @ PathState::Deleted { .. }) => {
                let PathState::Deleted { file, before } =
                    std::mem::replace(state, PathState::Absent)
                else {
                    unreachable!()
                };
                *state = PathState::Edited {
                    file,
                    before,
                    after: Arc::clone(text),
                };
            }
            Some(state @ PathState::Absent) => {
                if !require_held {
                    *state = PathState::Created {
                        after: Arc::clone(text),
                    };
                }
            }
            None => {
                if let Some((file, before)) = held(path) {
                    states.insert(
                        path,
                        PathState::Edited {
                            file,
                            before,
                            after: Arc::clone(text),
                        },
                    );
                } else if !require_held {
                    states.insert(
                        path,
                        PathState::Created {
                            after: Arc::clone(text),
                        },
                    );
                }
            }
        }
    };

    for change in changes {
        match change {
            vlie_script::StagedChange::Edit {
                path,
                new_path,
                text,
            } if new_path == path => {
                apply_write(&mut order, &mut states, path.as_path(), text, true);
            }
            vlie_script::StagedChange::Edit {
                path,
                new_path,
                text,
            } => {
                apply_delete(&mut order, &mut states, path.as_path());
                apply_write(&mut order, &mut states, new_path.as_path(), text, false);
            }
            vlie_script::StagedChange::Delete(path) => {
                apply_delete(&mut order, &mut states, path.as_path());
            }
            vlie_script::StagedChange::Create { path, text } => {
                apply_write(&mut order, &mut states, path.as_path(), text, false);
            }
        }
    }

    let mut sources = Vec::new();
    let mut records = Vec::new();
    let mut written = Vec::new();
    for path in order {
        let Some(state) = states.remove(path) else {
            continue;
        };
        match state {
            PathState::Edited {
                file,
                before,
                after,
            } => {
                let base_path = db
                    .lookup_file(file)
                    .map(|sf| sf.path(db).clone())
                    .unwrap_or_else(|| vlie_core::logical_path(path));
                sources.push(TemporarySource::Edit {
                    file,
                    path: base_path,
                    text: Arc::clone(&after),
                });
                records.push(ChangedFile {
                    path: vlie_core::logical_path(path),
                    before: Some(before),
                    after: Some(after),
                });
                written.push(path);
            }
            PathState::Deleted { file, before } => {
                sources.push(TemporarySource::Delete(file));
                records.push(ChangedFile {
                    path: vlie_core::logical_path(path),
                    before: Some(before),
                    after: None,
                });
            }
            PathState::Created { after } => {
                let logical = vlie_core::logical_path(path);
                sources.push(TemporarySource::Create {
                    file: created.get(path).copied(),
                    path: logical,
                    text: Arc::clone(&after),
                });
                records.push(ChangedFile {
                    path: vlie_core::logical_path(path),
                    before: None,
                    after: Some(after),
                });
                written.push(path);
            }
            PathState::Absent => {}
        }
    }
    (sources, records, written)
}

/// Builds the staged draft for one admitted workspace revision and lends it
/// to the script. Neither the owning database nor its VFS receives trial edits.
pub fn with_staged_turn<T>(
    workspace: &crate::script::gate::Gated<'_>,
    project_root: &Path,
    changes: &[vlie_script::StagedChange],
    cancellation: &Arc<crate::CallCancellation>,
    created: &CreatedFiles,
    lend: impl FnOnce(StagedLoaded) -> T,
) -> Result<T, CheckError> {
    let crate::script::gate::Gated { db, vfs, layout } = *workspace;
    run_cancellable(cancellation, || {
        let mut created = created.lock();
        let (sources, records, written) = temporary_sources(db, vfs, changes, &created);
        let mut draft = AnalysisDraft::from_workspace(db);
        draft
            .database_mut()
            .set_call(Some(Arc::clone(cancellation)));
        let (vfs, _) = stage_temporary_sources(&mut draft, vfs, layout, &sources)
            .map_err(|error| CheckError::from(invalid(&error.to_string())))?;
        for source in &sources {
            if let TemporarySource::Create { path, .. } = source {
                let native = vlie_core::path_from_logical(path.as_str());
                if let Some(id) = vfs.lookup(&native) {
                    created.insert(native, vfs.file_of(id));
                }
            }
        }
        drop(created);
        let db = draft.database();
        let config = db
            .diagnostics_config()
            .ok_or_else(|| invalid("diagnostics configuration is unavailable"))?;
        let touched: FxHashSet<FileId> = written
            .iter()
            .filter_map(|path| vfs.lookup(path))
            .map(|id| vfs.file_of(id))
            .collect();
        let files_indexed = db
            .workspace()
            .map(|workspace| workspace.files(db).to_vec())
            .unwrap_or_default();
        let mut checked: Vec<FileId> = select_dependent_scope(
            db,
            &vfs,
            project_root,
            &files_indexed,
            config,
            &records,
            &touched,
        )
        .into_iter()
        .map(|id| vfs.file_of(id))
        .collect();
        checked.sort_unstable();
        checked.dedup();
        Ok(lend(StagedLoaded {
            db: draft,
            vfs: Arc::new(vfs),
            config,
            checked,
            sources,
        }))
    })
}

/// A distinct explicit-overlay source state above a staged revision. Its
/// query answers can serve every check of those same overlays.
pub(crate) struct OverlayLayer {
    buffers: Vec<(PathBuf, Arc<str>)>,
    draft: AnalysisDraft,
    vfs: Vfs,
}

/// Check explicit `overlays` layered on top of a staged snapshot `(staged_db,
/// staged_vfs)` without mutating disk or losing staged edits.
pub fn check_staged_overlays(
    staged_db: &VlieDatabase,
    staged_vfs: &Vfs,
    layout: &SourceLayout,
    settings: &crate::script::CheckSettings,
    overlays: &[(PathBuf, Arc<str>)],
    paths_filter: Option<&dyn Fn(&str) -> bool>,
    cancellation: &Arc<crate::CallCancellation>,
) -> Result<vlie_script::OverlayDiagnostics, CheckError> {
    check_staged_overlays_cached(
        &crate::script::gate::Gated {
            db: staged_db,
            vfs: staged_vfs,
            layout,
        },
        settings,
        overlays,
        paths_filter,
        cancellation,
        &mut None,
    )
}

pub(crate) fn check_staged_overlays_cached(
    staged: &crate::script::gate::Gated<'_>,
    settings: &crate::script::CheckSettings,
    overlays: &[(PathBuf, Arc<str>)],
    paths_filter: Option<&dyn Fn(&str) -> bool>,
    cancellation: &Arc<crate::CallCancellation>,
    layer: &mut Option<OverlayLayer>,
) -> Result<vlie_script::OverlayDiagnostics, CheckError> {
    if overlays.is_empty() {
        return Err(invalid("overlay checks require proposed files in a workspace").into());
    }
    let crate::script::gate::Gated {
        db: staged_db,
        vfs: staged_vfs,
        layout,
    } = *staged;
    let project_root = &settings.project_root;
    let buffers = validate(project_root, overlays)?;
    run_cancellable(cancellation, || {
        let changed_files: Vec<_> = buffers
            .iter()
            .map(|(path, text)| ChangedFile {
                path: vlie_core::logical_path(path),
                before: staged_vfs
                    .lookup(path)
                    .and_then(|id| staged_db.lookup_file(id))
                    .map(|sf| Arc::clone(sf.content(staged_db))),
                after: Some(Arc::clone(text)),
            })
            .collect();
        let same_texts = buffers.iter().all(|(path, text)| {
            staged_vfs.lookup(path).is_some_and(|id| {
                let views = staged_vfs.ids_of(id);
                !views.is_empty()
                    && views.iter().all(|&id| {
                        staged_db
                            .lookup_file(id)
                            .is_some_and(|source| source.content(staged_db) == text)
                    })
            })
        });
        let (db, vfs) = if same_texts {
            (staged_db, staged_vfs)
        } else {
            if layer
                .as_ref()
                .is_none_or(|cached| cached.buffers != buffers)
            {
                let mut draft = AnalysisDraft::from_workspace(staged_db);
                let db = draft.database_mut();
                db.set_call(Some(Arc::clone(cancellation)));
                let mut vfs = staged_vfs.clone();
                let mut members = workspace_members(db)?;
                for (path, text) in &buffers {
                    apply_text_to_db(db, &mut vfs, layout, &mut members, path, text)?;
                }
                *layer = Some(OverlayLayer {
                    buffers: buffers.clone(),
                    draft,
                    vfs,
                });
            }
            let cached = layer
                .as_ref()
                .ok_or_else(|| invalid("missing overlay state"))?;
            (cached.draft.database(), &cached.vfs)
        };
        let touched = buffers
            .iter()
            .filter_map(|(path, _)| vfs.lookup(path))
            .map(|id| vfs.file_of(id))
            .collect();
        let config = db
            .diagnostics_config()
            .ok_or_else(|| invalid("diagnostics configuration is unavailable"))?;
        let files_indexed = db
            .workspace()
            .map(|workspace| workspace.files(db).to_vec())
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
                db,
                vfs,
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
            db,
            &units,
            &vlie_analysis::Schedule::LongestFirst,
            settings.jobs,
        )?;
        let reporter = Reporter {
            actions: Some(vlied_edit_commands::diagnostic_actions::for_report),
            db,
            vfs,
            project_root,
            config,
            formats: &settings.formats,
        };
        let (found, completed) = reporter.collect_reports(&reports);
        let working_set = crate::working_set_of(project_root);
        let compilation = compilation_reports_with_class_files(
            db,
            project_root,
            found.iter().map(|(file, d)| (*file, d)),
            completed.into_diagnostics(db),
            None,
            &working_set,
        );
        let mut found = render_merged_files(db, vfs, found);
        found.extend(compilation);
        let mut text_sources: Vec<(String, String)> = buffers
            .iter()
            .map(|(path, _)| {
                (
                    output::path_to_json_string(&crate::relativize(path, project_root)),
                    vlie_lsp_protocol::text_source::TextSource::Overlay
                        .name()
                        .to_owned(),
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
