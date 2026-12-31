// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The states a script reads after staging edits: a private snapshot, or one
//! write turn of the database that owns the workspace (SPC-0330, SPC-0350).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Setter as _;
use vlie_common::{ContentHash, FileId};
use vlie_salsa::{Db as _, DiagnosticsConfig, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_service::dependents::{ChangedFile, dependent_files};
use vlie_vfs::{ChangeKind, FileDurability, FileLanguage, ValidatedChange, Vfs};
use vlie_workspace::{SourceLayout, TemporarySource, with_temporary_sources};

use super::{invalid, is_member, validate, workspace_members};
use crate::{
    CheckError, Reporter, compilation_reports_with_class_files, output, render_merged_files,
};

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
    // The work returns owned data. It runs on a private rebuilt database, or,
    // in `with_staged_turn`, on a shared one whose inputs
    // `with_temporary_sources` restores on unwind, so an unwind leaves no
    // state half-updated.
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
        path: vlie_common::logical_path(vfs.file_path(file)),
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

/// Removes `path` and every compilation view of it from `(db, vfs)`.
fn delete_path_from_db(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    members: &mut FxHashSet<FileId>,
    path: &Path,
) -> Option<Arc<str>> {
    let file = vfs.lookup(path)?;
    let before = db.lookup_file(file).map(|sf| Arc::clone(sf.content(db)));
    let ids = vfs.ids_of(file);
    let _ = vfs.remove_overlay(file);
    vfs.mark_deleted(file);
    for &id in &ids {
        members.remove(&id);
        if db.lookup_file(id).is_some() {
            apply_vfs_changes(db, &[VfsChange::delete(id)]);
        }
    }
    if let Some(workspace) = db.workspace() {
        let kept: Arc<[FileId]> = workspace
            .files(db)
            .iter()
            .copied()
            .filter(|id| members.contains(id))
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
    let mut members = workspace_members(db)?;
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
                apply_text_to_db(db, vfs, layout, &mut members, path, text)?;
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
                let before = delete_path_from_db(db, vfs, &mut members, path);
                changed_files.push(ChangedFile {
                    path: vlie_common::logical_path(path),
                    before,
                    after: None,
                });
                apply_text_to_db(db, vfs, layout, &mut members, new_path, text)?;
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
                let before = delete_path_from_db(db, vfs, &mut members, path);
                changed_files.push(ChangedFile {
                    path: vlie_common::logical_path(path),
                    before,
                    after: None,
                });
            }
            vlie_script::StagedChange::Create { path, text } => {
                apply_text_to_db(db, vfs, layout, &mut members, path, text)?;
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

/// What a write turn lends the script that reads its staged edits.
pub(crate) struct LentStaged {
    /// A handle on the database with the staged texts installed, which must
    /// be dropped before the turn ends.
    pub(crate) db: VlieDatabase,
    pub(crate) vfs: Arc<Vfs>,
    pub(crate) config: DiagnosticsConfig,
    /// As [`StagedLoaded::checked`].
    pub(crate) checked: Vec<FileId>,
}

/// The ids the turns of one run gave the paths its edits create. The file
/// table never hands an id out twice, so without this each turn would give a
/// created file another one, and the run's handles on it would not resolve.
pub(crate) type CreatedFiles = Arc<Mutex<FxHashMap<PathBuf, FileId>>>;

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
    let mut sources = Vec::new();
    let mut records = Vec::new();
    let mut written = Vec::new();
    let held = |path: &Path| {
        let file = vfs.file_of(vfs.lookup(path)?);
        Some((file, db.lookup_file(file)?))
    };
    let is_source = |path: &Path| {
        matches!(
            FileLanguage::from_path(path),
            FileLanguage::Java | FileLanguage::Kotlin | FileLanguage::KotlinScript
        )
    };
    for change in changes {
        let (removed, added) = match change {
            vlie_script::StagedChange::Edit {
                path,
                new_path,
                text,
            } if new_path == path => {
                if let Some((file, source)) = held(path) {
                    sources.push(TemporarySource::Edit {
                        file,
                        path: source.path(db).clone(),
                        text: Arc::clone(text),
                    });
                    records.push(ChangedFile {
                        path: vlie_common::logical_path(path),
                        before: Some(Arc::clone(source.content(db))),
                        after: Some(Arc::clone(text)),
                    });
                    written.push(path.as_path());
                }
                continue;
            }
            vlie_script::StagedChange::Edit {
                path,
                new_path,
                text,
            } => (Some(path), Some((new_path, text))),
            vlie_script::StagedChange::Delete(path) => (Some(path), None),
            vlie_script::StagedChange::Create { path, text } => (None, Some((path, text))),
        };
        if let Some(path) = removed
            && let Some((file, source)) = held(path)
        {
            sources.push(TemporarySource::Delete(file));
            records.push(ChangedFile {
                path: vlie_common::logical_path(path),
                before: Some(Arc::clone(source.content(db))),
                after: None,
            });
        }
        if let Some((path, text)) = added
            && is_source(path)
        {
            let logical = vlie_common::logical_path(path);
            sources.push(TemporarySource::Create {
                file: created.get(path).copied(),
                path: logical,
                text: Arc::clone(text),
            });
            records.push(ChangedFile {
                path: vlie_common::logical_path(path),
                before: None,
                after: Some(Arc::clone(text)),
            });
            written.push(path.as_path());
        }
    }
    (sources, records, written)
}

/// Installs `changes` in the database that owns `workspace`, calls `lend` once
/// with the result, and removes them again (REQ-0665, REQ-0668). `lend` must
/// drop what it is given before it returns or unwinds.
pub(crate) fn with_staged_turn(
    workspace: crate::script::gate::Gated<'_>,
    project_root: &Path,
    changes: &[vlie_script::StagedChange],
    cancellation: &Arc<crate::CallCancellation>,
    created: &CreatedFiles,
    lend: impl FnOnce(LentStaged),
) -> Result<(), CheckError> {
    let crate::script::gate::Gated {
        db,
        vfs,
        layout,
        config,
    } = workspace;
    run_cancellable(cancellation, || {
        let mut created = created.lock();
        let (sources, records, written) = temporary_sources(db, vfs, changes, &created);
        with_temporary_sources(db, vfs, layout, &sources, |db, vfs, _| {
            for source in &sources {
                if let TemporarySource::Create { path, .. } = source {
                    let native = vlie_common::path_from_logical(path.as_str());
                    if let Some(id) = vfs.lookup(&native) {
                        created.insert(native, vfs.file_of(id));
                    }
                }
            }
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
                vfs,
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
            let mut lent = db.clone();
            lent.set_call(Some(Arc::clone(cancellation)));
            lend(LentStaged {
                db: lent,
                vfs: Arc::new(vfs.clone()),
                config,
                checked,
            });
        })
        .map_err(|error| CheckError::from(invalid(&error.to_string())))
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
        let mut members = workspace_members(&db)?;
        for (path, text) in &buffers {
            let before = vfs
                .lookup(path)
                .and_then(|id| db.lookup_file(id))
                .map(|sf| Arc::clone(sf.content(&db)));
            apply_text_to_db(&mut db, &mut vfs, layout, &mut members, path, text)?;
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
        let reporter = Reporter {
            fixes: true,
            db: &db,
            vfs: &vfs,
            project_root,
            config,
            formats: &settings.formats,
        };
        let (found, completed) = reporter.collect_reports(&reports);
        let working_set = crate::working_set_of(project_root);
        let compilation = compilation_reports_with_class_files(
            &db,
            project_root,
            found.iter().map(|(file, d)| (*file, d)),
            completed.into_diagnostics(&db),
            None,
            &working_set,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staged_file_membership_work_is_linear_for_existing_edits() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let mut changes = Vec::new();
        for index in 0..16 {
            let (path, before, after) = if index % 2 == 0 {
                (
                    root.join(format!("J{index}.java")),
                    format!("class J{index} {{}}"),
                    format!("class J{index} {{ int x = 1; }}"),
                )
            } else {
                (
                    root.join(format!("K{index}.kt")),
                    format!("class K{index}"),
                    format!("class K{index} {{ val x = 1 }}"),
                )
            };
            std::fs::write(&path, before).unwrap();
            changes.push(vlie_script::StagedChange::Edit {
                path: path.clone(),
                new_path: path,
                text: Arc::from(after),
            });
        }
        let new_path = root.join("New.java");
        changes.push(vlie_script::StagedChange::Create {
            path: new_path.clone(),
            text: Arc::from("class New {}"),
        });
        changes.push(vlie_script::StagedChange::Edit {
            path: new_path.clone(),
            new_path: new_path.clone(),
            text: Arc::from("class New { int x = 1; }"),
        });
        let recreated = root.join("J0.java");
        changes.push(vlie_script::StagedChange::Delete(recreated.clone()));
        changes.push(vlie_script::StagedChange::Create {
            path: recreated.clone(),
            text: Arc::from("class Recreated {}"),
        });
        let renamed = root.join("Renamed.kt");
        let old_name = root.join("K1.kt");
        changes.push(vlie_script::StagedChange::Edit {
            path: old_name.clone(),
            new_path: renamed.clone(),
            text: Arc::from("class Renamed"),
        });
        let (mut loaded, _) = crate::load(root, None, Some(1), None, &mut |_| {}).unwrap();
        super::super::MEMBERSHIP_LOOKUPS.with(|count| count.set(0));
        let (records, touched) =
            apply_staged_changes(&mut loaded.db, &mut loaded.vfs, &loaded.layout, &changes)
                .unwrap();
        // A rename records both the removal and the new physical path.
        assert_eq!(records.len(), changes.len() + 1);
        assert_eq!(touched.len(), 18);
        let source = loaded
            .db
            .lookup_file(loaded.vfs.lookup(&new_path).unwrap())
            .unwrap();
        assert_eq!(
            source.content(&loaded.db).as_ref(),
            "class New { int x = 1; }"
        );
        assert_eq!(loaded.db.workspace().unwrap().files(&loaded.db).len(), 17);
        let recreated_source = loaded
            .db
            .lookup_file(loaded.vfs.lookup(&recreated).unwrap())
            .unwrap();
        assert_eq!(
            recreated_source.content(&loaded.db).as_ref(),
            "class Recreated {}"
        );
        let renamed_source = loaded
            .db
            .lookup_file(loaded.vfs.lookup(&renamed).unwrap())
            .unwrap();
        assert_eq!(renamed_source.content(&loaded.db).as_ref(), "class Renamed");
        assert!(
            !loaded
                .db
                .workspace()
                .unwrap()
                .files(&loaded.db)
                .iter()
                .any(|&id| loaded.vfs.file_path(id) == old_name)
        );
        assert!(super::super::MEMBERSHIP_LOOKUPS.with(std::cell::Cell::get) <= 2 * changes.len());
    }

    #[test]
    fn staged_overlay_fixes_use_the_explicit_format_configuration() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let source = "import static p.Single.VALUE;\n\nclass A { Single s; int n = VALUE; }\n";
        std::fs::create_dir(root.join("p")).unwrap();
        std::fs::write(
            root.join("p/Single.java"),
            "package p; public class Single { public static final int VALUE = 1; }",
        )
        .unwrap();
        let path = root.join("A.java");
        std::fs::write(&path, "class A {}").unwrap();
        std::fs::write(
            root.join(".vlie.toml"),
            "[format.java]\nstatic_imports = \"last\"\n",
        )
        .unwrap();
        let explicit = root.join("explicit.toml");
        std::fs::write(&explicit, "[format.java]\nstatic_imports = \"first\"\n").unwrap();
        std::fs::create_dir(root.join(".vlie")).unwrap();
        let model = serde_json::json!({"version": 2,
            "model_features": vlie_project::MODEL_FEATURES, "build_files": {},
            "modules": [{"id": ":app", "path": ".", "source_roots": [
                {"path": ".", "kind": "source", "language": "java"}],
                "dependencies": []}]});
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        let (loaded, _) = crate::load(root, Some(&explicit), Some(1), None, &mut |_| {}).unwrap();
        let cancellation = Arc::<crate::CallCancellation>::default();
        let staged = build_staged_snapshot(
            &loaded.db,
            &loaded.vfs,
            &loaded.layout,
            root,
            &[vlie_script::StagedChange::Create {
                path: root.join("Staged.java"),
                text: Arc::from("class Staged {}"),
            }],
            &cancellation,
        )
        .unwrap();
        let settings = crate::script::CheckSettings {
            project_root: root.to_path_buf(),
            config_path: Some(explicit.clone()),
            formats: vlie_project::FormatConfigs::new(Some(&explicit)).unwrap(),
            jobs: loaded.jobs,
            is_base: false,
            editor: None,
            unsaved_paths: Arc::from([]),
        };
        let outcome = check_staged_overlays(
            &staged.db,
            &staged.vfs,
            &loaded.layout,
            &settings,
            &[(path.clone(), Arc::from(source))],
            Some(&|path| path == "A.java"),
            &cancellation,
        )
        .unwrap();
        let edit = outcome
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic["file"] == "A.java")
            .flat_map(|diagnostic| diagnostic["fixes"].as_array().into_iter().flatten())
            .find(|fix| fix["title"] == "Import 'p.Single'")
            .unwrap_or_else(|| panic!("{:?}", outcome.diagnostics));
        assert!(
            edit["edit"].to_string().contains(r"\n\nimport p.Single;"),
            "{edit}"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "class A {}");
        assert!(!root.join("Staged.java").exists());
    }

    /// A query that panicked on another thread stays a panic, and counts as a
    /// cancellation only when the call was cancelled.
    #[test]
    fn a_propagated_panic_is_raised_again() {
        let propagate = || -> Result<(), CheckError> {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
        };
        let call = Arc::<crate::CallCancellation>::default();
        let raised = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_cancellable(&call, propagate)
        }));
        assert!(raised.is_err_and(|payload| payload.is::<salsa::Cancelled>()));
        call.cancel();
        assert!(run_cancellable(&call, propagate).is_err());
    }
}
