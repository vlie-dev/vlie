// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A small workspace and one-line runs over it.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use vlie_common::{FileId, Language};
use vlie_salsa::{TestDb, VlieDatabase};
use vlie_script::{
    Analysis, Arguments, Attached, Fixes, Invocation, Limits, OverlayDiagnostics, OverlayError,
    RunOutput, Script, ScriptError, Snapshot,
};

/// The workspace root every test file is below.
pub const ROOT: &str = "/w";

/// One diagnostic per file, whose fix is offered only when asked for.
pub struct OnePerFile;

impl Analysis for OnePerFile {
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: Fixes,
    ) -> Option<Vec<serde_json::Value>> {
        let record = |&file: &FileId| {
            let path = db.lookup_file(file)?.path(db);
            let fixes = match fixes {
                Fixes::Omit => serde_json::json!([]),
                Fixes::Include => {
                    serde_json::json!([{"id": "fix-it", "title": "Fix it", "edit": {}}])
                }
            };
            Some(serde_json::json!({
                "file": path.strip_prefix("/w/"), "severity": "error", "code": "J1",
                "message": "wrong", "fixes": fixes,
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
                    "fixes": [{"id": "overlay-fix", "title": "Fix overlay", "edit": {}}],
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
}

/// A database of `files`, each a workspace path and its text.
pub fn workspace(files: &[(&str, &str)]) -> TestDb {
    let mut db = TestDb::new();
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
