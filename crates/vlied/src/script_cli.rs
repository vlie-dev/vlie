// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie run` and `vlie eval`: a script's result on stdout, everything else
//! on stderr (REQ-0778, REQ-0790).

use std::path::Path;
use std::sync::atomic::AtomicBool;

use vlie::cli::ScriptWorkspace as Target;
use vlie_script::{Arguments, Attached, RunOutput, Script, ScriptError};
use vlied::script::{ScriptLookupError, ScriptWorkspace};

use crate::project_cli::{ensure_model_current, report_failure, report_sync_failure, resolve_dir};
use crate::streams::{emit, report};

/// The exit status for a target that matches no declaration or several
/// (REQ-0729).
const TARGET_MISS: i32 = 3;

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
    if let Err(code) = check_root(&root) {
        return code;
    }
    let path = Path::new(name);
    let script = if path.extension().is_some_and(|e| e == SCRIPT_EXTENSION) {
        script_file(&root, path)
    } else {
        let found = vlied::script::packaged(&root, name, warn);
        found.map_err(|e: ScriptLookupError| report_failure(e))
    };
    match script {
        Ok(script) => evaluate(&root, target.no_sync, &script, args, options),
        Err(code) => code,
    }
}

/// Evaluates `code`.
pub(crate) fn eval(code: &str, target: Target, options: Options<'_>) -> i32 {
    let root = resolve_dir(target.root);
    match check_root(&root) {
        Ok(()) => evaluate(
            &root,
            target.no_sync,
            &Script::text("eval", code),
            &[],
            options,
        ),
        Err(code) => code,
    }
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
fn script_file(root: &Path, path: &Path) -> Result<Script, i32> {
    let unreadable = |e: std::io::Error| {
        report_failure(format_args!(
            "can't read the script {}: {e}",
            path.display()
        ))
    };
    let file = path.canonicalize().map_err(unreadable)?;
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
    script: &Script,
    args: &[(String, String)],
    options: Options<'_>,
) -> i32 {
    // An interrupt ends this process, so nothing cancels the run.
    let never = AtomicBool::new(false);
    // A script that only explores the API needs no workspace.
    let explored = vlied::script::explore(
        root,
        script,
        Arguments::Text(args),
        None,
        Attached::Nothing,
        &never,
    );
    if let Some(output) = explored {
        return report_output(output);
    }
    if let Err(e) = ensure_model_current(root, no_sync, options.quiet, options.format, None) {
        return report_sync_failure(&e);
    }
    let workspace = match ScriptWorkspace::open(root, options.config, &never, warn) {
        Ok(workspace) => workspace,
        Err(e) => return report_failure(crate::project_cli::format_error_chain(&e)),
    };
    let output = workspace.run(
        script,
        Arguments::Text(args),
        None,
        Attached::Nothing,
        &never,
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
