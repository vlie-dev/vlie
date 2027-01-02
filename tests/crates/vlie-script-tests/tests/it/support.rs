// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A small workspace and one-line runs over it.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use vlie_core::{FileId, Language};
use vlie_salsa::{Db as _, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_script::{
    Analysis, Arguments, Attached, CodeActionMode, Invocation, Limits, OverlayDiagnostics,
    OverlayError, RunOutput, Script, ScriptError, Snapshot, StagedChange, StagedSnapshot,
};
use vlie_test_mocks::TestDb;

/// The workspace root every test file is below.
pub const ROOT: &str = "/w";

/// One diagnostic per file, whose fix is offered only when asked for.
pub struct OnePerFile;

impl Analysis for OnePerFile {
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>> {
        let record = |&file: &FileId| {
            let path = db.lookup_file(file)?.path(db);
            let fixes = match fixes {
                CodeActionMode::Omit => serde_json::json!([]),
                CodeActionMode::Include => {
                    serde_json::json!([{"id": "fix-it", "title": "Fix it", "edit": {}}])
                }
            };
            Some(serde_json::json!({
                "file": path.strip_prefix("/w/"), "severity": "error", "code": "J1",
                "message": "wrong", "codeActions": fixes,
                "range": {"start": {"line": 0, "character": 0},
                          "end": {"line": 0, "character": 5}},
            }))
        };
        Some(files.iter().filter_map(record).collect())
    }

    fn overlay_diagnostics(
        &self,
        overlays: &[(std::path::PathBuf, Arc<str>)],
        paths: Option<&dyn Fn(&str) -> bool>,
        _: Arc<vlie_salsa::CallCancellation>,
    ) -> Result<OverlayDiagnostics, OverlayError> {
        let mut diagnostics = Vec::new();
        let mut text_sources = Vec::new();
        for (path, text) in overlays {
            let path = path.to_string_lossy().into_owned();
            if path.starts_with("..") {
                return Err(OverlayError::Invalid(
                    "overlay path escapes workspace root".to_owned(),
                ));
            }
            text_sources.push((path.clone(), "overlay".to_owned()));
            if paths.is_none_or(|matches| matches(&path)) {
                diagnostics.push(serde_json::json!({
                    "file": path,
                    "severity": "error",
                    "code": "J1",
                    "message": if text.is_empty() { "wrong".to_owned() } else { format!("overlay: {text}") },
                    "codeActions": [{"id": "overlay-fix", "title": "Fix overlay", "edit": {}}],
                    "range": {"start": {"line": 0, "character": 0},
                              "end": {"line": 0, "character": 5}},
                }));
            }
        }
        Ok(OverlayDiagnostics {
            diagnostics,
            text_sources,
        })
    }

    fn staged_snapshot(
        &self,
        base: &VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<vlie_salsa::CallCancellation>,
    ) -> Result<StagedSnapshot, OverlayError> {
        test_staged_snapshot(base, changes, cancellation)
    }
}

/// Test-only helper that rebuilds an isolated `VlieDatabase` from `base` via
/// `rebuild_into` and applies `changes` without touching disk.
pub fn test_staged_snapshot(
    base: &VlieDatabase,
    changes: &[StagedChange],
    cancellation: Arc<vlie_salsa::CallCancellation>,
) -> Result<StagedSnapshot, OverlayError> {
    use salsa::Setter as _;

    let mut draft = vlie_salsa::AnalysisDraft::from_workspace(base);
    let db = draft.database_mut();
    db.set_call(Some(cancellation));
    let mut ids: Vec<FileId> = db
        .workspace()
        .map(|ws| ws.files(db).to_vec())
        .unwrap_or_default();
    let mut next_id = ids
        .iter()
        .map(|id| id.index().saturating_add(1))
        .max()
        .unwrap_or(0);
    let mut path_to_id: rustc_hash::FxHashMap<String, FileId> = ids
        .iter()
        .filter_map(|&id| {
            let sf = db.lookup_file(id)?;
            Some((sf.path(db).to_string(), id))
        })
        .collect();
    let mut checked = Vec::new();
    let mut vfs_changes = Vec::new();

    for change in changes {
        match change {
            StagedChange::Edit {
                path,
                new_path,
                text,
            } => {
                let logical = vlie_core::logical_path(path).to_string();
                let new_logical = vlie_core::logical_path(new_path).to_string();
                let lang = language_of(new_path);
                if new_logical == logical {
                    if let Some(&id) = path_to_id.get(&logical) {
                        vfs_changes.push(VfsChange::modify(
                            id,
                            Arc::clone(text),
                            salsa::Durability::LOW,
                        ));
                        checked.push(id);
                    }
                } else {
                    if let Some(old_id) = path_to_id.remove(&logical) {
                        vfs_changes.push(VfsChange::delete(old_id));
                        ids.retain(|id| *id != old_id);
                    }
                    let id = FileId::new(next_id);
                    next_id = next_id.saturating_add(1);
                    vfs_changes.push(VfsChange::create(
                        id,
                        Arc::clone(text),
                        lang,
                        new_logical.clone().into(),
                        salsa::Durability::LOW,
                    ));
                    ids.push(id);
                    path_to_id.insert(new_logical, id);
                    checked.push(id);
                }
            }
            StagedChange::Delete(path) => {
                let logical = vlie_core::logical_path(path).to_string();
                if let Some(old_id) = path_to_id.remove(&logical) {
                    vfs_changes.push(VfsChange::delete(old_id));
                    ids.retain(|id| *id != old_id);
                }
            }
            StagedChange::Create { path, text } => {
                let logical = vlie_core::logical_path(path).to_string();
                let id = FileId::new(next_id);
                next_id = next_id.saturating_add(1);
                vfs_changes.push(VfsChange::create(
                    id,
                    Arc::clone(text),
                    language_of(path),
                    logical.clone().into(),
                    salsa::Durability::LOW,
                ));
                ids.push(id);
                path_to_id.insert(logical, id);
                checked.push(id);
            }
        }
    }

    if !vfs_changes.is_empty() {
        apply_vfs_changes(db, &vfs_changes);
    }
    if let Some(ws) = db.workspace() {
        ws.set_files(db).to(Arc::from(ids));
    }
    Ok(StagedSnapshot {
        db: draft,
        analysis: None,
        checked,
        inputs: None,
    })
}

fn language_of(path: &std::path::Path) -> Language {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("kt") => Language::Kotlin,
        Some("kts") => Language::KotlinScript,
        _ => Language::Java,
    }
}

/// A database of `files`, each a workspace path and its text.
pub fn workspace(files: &[(&str, &str)]) -> TestDb {
    workspace_in(TestDb::new(), files)
}

/// [`workspace`] in `db`, which holds no file yet.
pub fn workspace_in(mut db: TestDb, files: &[(&str, &str)]) -> TestDb {
    for (path, text) in files {
        let language = if path.ends_with(".kt") {
            Language::Kotlin
        } else {
            Language::Java
        };
        db.add_file_at(&format!("{ROOT}/{path}"), text, language);
    }
    db.seal_workspace();
    db
}

pub fn snapshot(db: &VlieDatabase) -> Snapshot {
    Snapshot {
        db: db.clone(),
        root: ROOT.into(),
        analysis: Arc::new(OnePerFile),
        scripts: vlie_script::packaged_scripts(Vec::new),
    }
}

/// Runs `script` with `args` under `limits`.
pub fn run_with(
    db: &VlieDatabase,
    script: &Script,
    args: &[(&str, &str)],
    limits: Limits,
) -> RunOutput {
    let args: Vec<(String, String)> = args
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    let invocation = Invocation {
        script,
        arguments: Arguments::Text(&args),
        limits,
        attached: Attached::Diagnostics,
    };
    vlie_script::run(invocation, &AtomicBool::new(false), &mut || snapshot(db))
}

/// A call of the inline script `script` under `limits`.
pub fn invocation(script: &Script, limits: Limits) -> Invocation<'_> {
    Invocation {
        script,
        arguments: Arguments::Text(&[]),
        limits,
        attached: Attached::Nothing,
    }
}

/// The text of the result, or why there is none.
pub fn text(output: RunOutput) -> Result<String, ScriptError> {
    output.result.map(|result| result.text)
}

/// The result of the inline script `source`.
pub fn eval(db: &VlieDatabase, source: &str) -> Result<String, ScriptError> {
    text(run_with(
        db,
        &Script::text("inline", source),
        &[],
        Limits::default(),
    ))
}

/// The result of the inline script `source` as a JSON value.
pub fn json(db: &VlieDatabase, source: &str) -> serde_json::Value {
    let text = eval(db, source).unwrap_or_else(|e| panic!("{source}\n{e}"));
    serde_json::from_str(&text).expect("a result is JSON")
}
