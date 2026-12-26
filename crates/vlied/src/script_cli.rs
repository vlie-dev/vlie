// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie run` and `vlie eval`: a script's result on stdout, everything else
//! on stderr (REQ-0778, REQ-0790).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use vlie::cli::ScriptWorkspace as Target;
use vlie_script::{Arguments, Attached, RunOutput, Script, ScriptError};
use vlied::script::{ScriptLookupError, ScriptWorkspace};

use crate::project_cli::{ensure_model_current, report_failure, report_sync_failure, resolve_dir};
use crate::streams::{emit, report};

/// The exit status for a target that matches no declaration or several
/// (REQ-0729).
pub(crate) const TARGET_MISS: i32 = 3;

/// The extension of a script file, which tells a path from a name.
const SCRIPT_EXTENSION: &str = "star";

/// The global options the two commands follow.
#[derive(Copy, Clone)]
pub(crate) struct Options<'a> {
    pub(crate) config: Option<&'a Path>,
    pub(crate) quiet: bool,
    pub(crate) format: vlie::cli::OutputFormat,
}

/// Runs the script `name` names, a packaged one or a file.
pub(crate) fn run(
    name: &str,
    args: &[(String, String)],
    target: Target,
    options: Options<'_>,
) -> i32 {
    let root = resolve_dir(target.root);
    match prepare_run(name, &root, Path::new(".")) {
        Ok(script) => evaluate(
            &root,
            target.no_sync,
            target.base.as_deref(),
            &script,
            args,
            options,
        ),
        Err(code) => code,
    }
}

/// Evaluates `code`.
pub(crate) fn eval(code: &str, target: Target, options: Options<'_>) -> i32 {
    let root = resolve_dir(target.root);
    match prepare_eval(code, &root) {
        Ok(script) => evaluate(
            &root,
            target.no_sync,
            target.base.as_deref(),
            &script,
            &[],
            options,
        ),
        Err(code) => code,
    }
}

/// Prepare the script file or packaged script relative to its caller's directory.
pub(crate) fn prepare_run(name: &str, root: &Path, directory: &Path) -> Result<Script, i32> {
    check_root(root)?;
    let path = Path::new(name);
    if path.extension().is_some_and(|e| e == SCRIPT_EXTENSION) {
        script_file(root, path, directory)
    } else {
        vlied::script::packaged(root, name, warn).map_err(|e: ScriptLookupError| report_failure(e))
    }
}

/// Prepare an inline script after validating its workspace.
pub(crate) fn prepare_eval(code: &str, root: &Path) -> Result<Script, i32> {
    check_root(root)?;
    Ok(Script::text("eval", code))
}

fn warn(warning: &str) {
    report(format_args!("warning: {warning}"));
}

/// A missing or mistyped root would answer from an empty workspace.
fn check_root(root: &Path) -> Result<(), i32> {
    if root.is_dir() {
        return Ok(());
    }
    Err(report_failure(format_args!(
        "workspace directory {} is not a directory",
        root.display()
    )))
}

/// The script file at `path`. One that lies in an untrusted workspace came
/// with it, so it doesn't run (REQ-0792).
fn script_file(root: &Path, path: &Path, directory: &Path) -> Result<Script, i32> {
    let unreadable = |e: std::io::Error| {
        report_failure(format_args!(
            "can't read the script {}: {e}",
            path.display()
        ))
    };
    let file = directory.join(path).canonicalize().map_err(unreadable)?;
    let workspace = root.canonicalize().map_err(unreadable)?;
    if file.starts_with(&workspace) && !vlie_project::is_workspace_trusted(root) {
        return Err(report_failure(format_args!(
            "{} is in this workspace, which isn't trusted, so it doesn't run; run 'vlie sync \
             --trust' to trust it",
            path.display()
        )));
    }
    let text = vlie_workspace::read_source_file(&file).map_err(report_failure)?;
    Ok(Script::text(path.display().to_string(), text))
}

fn evaluate(
    root: &Path,
    no_sync: bool,
    base: Option<&str>,
    script: &Script,
    args: &[(String, String)],
    options: Options<'_>,
) -> i32 {
    let never = Arc::new(AtomicBool::new(false));
    if let Some(code) = explore(root, script, args, &never) {
        return code;
    }
    evaluate_workspace(root, no_sync, base, script, args, options, &never)
}

/// Run script exploration without a semantic workspace. A script needing a
/// workspace must be admitted to the batch lane before it is evaluated there.
pub(crate) fn explore(
    root: &Path,
    script: &Script,
    args: &[(String, String)],
    cancelled: &AtomicBool,
) -> Option<i32> {
    vlied::script::explore(
        root,
        script,
        Arguments::Text(args),
        None,
        Attached::Nothing,
        cancelled,
    )
    .map(report_output)
}

/// Evaluate a workspace-dependent script after admission to analysis.
pub(crate) fn evaluate_workspace(
    root: &Path,
    no_sync: bool,
    base: Option<&str>,
    script: &Script,
    args: &[(String, String)],
    options: Options<'_>,
    cancelled: &Arc<AtomicBool>,
) -> i32 {
    if let Err(e) = ensure_model_current(
        root,
        no_sync || base.is_some(),
        options.quiet,
        options.format,
        Some(cancelled),
    ) {
        return report_sync_failure(&e);
    }
    let workspace = match base {
        Some(reference) => {
            ScriptWorkspace::open_base(root, options.config, reference, cancelled, warn)
        }
        None => ScriptWorkspace::open(root, options.config, &[], cancelled, warn),
    };
    let workspace = match workspace {
        Ok(workspace) => workspace,
        Err(e) => return report_failure(crate::project_cli::format_error_chain(&e)),
    };
    let output = workspace.run(
        script,
        Arguments::Text(args),
        None,
        Attached::Nothing,
        cancelled,
    );
    report_output(output)
}

/// Writes a run's log and result, and returns the exit status.
fn report_output(output: RunOutput) -> i32 {
    for line in output.log.lines() {
        report(format_args!("{line}"));
    }
    match output.result {
        Ok(result) => match emit(format_args!("{}\n", result.text)) {
            Ok(()) => 0,
            Err(code) => code,
        },
        Err(e) => {
            let code = report_failure(&e);
            match e {
                ScriptError::Target { .. } => TARGET_MISS,
                _ => code,
            }
        }
    }
}
