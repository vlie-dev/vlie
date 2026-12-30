// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie run` and `vlie eval`: a script's result on stdout, everything else
//! on stderr (REQ-0778, REQ-0790).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie::cli::{
    EvaluationOptions, OutputFormat, ScriptWorkspace as Target, TransactionMode, TransactionVerify,
    TransformOptions,
};
use vlie_common::evaluation::{EvalMode, Verify};
use vlie_salsa::Db;
use vlie_script::{Arguments, Attached, RunOutput, Script, ScriptError};
use vlie_service::transaction::RefactoringTransaction;
use vlie_vfs::Vfs;
use vlie_workspace::write::{WriteError, WriteOptions};
use vlied::script::{ScriptCall, ScriptLookupError, ScriptWorkspace, evaluation_result};
use vlied::transaction::write_batch;

use crate::project_cli::{
    SyncReporting, ensure_model_current, report_failure, report_sync_failure, resolve_dir,
};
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
    pub(crate) format: OutputFormat,
    pub(crate) stderr_terminal: bool,
    pub(crate) evaluation: EvaluationOptions,
    pub(crate) transform: Option<&'a TransformOptions>,
    pub(crate) editor: Option<&'a Arc<vlie_lsp::session::SessionEndpoint>>,
}

/// Runs the script `name` names, a packaged one or a file.
pub(crate) fn run(
    name: &str,
    args: &[(String, String)],
    target: &Target,
    options: Options<'_>,
) -> i32 {
    let root = resolve_dir(target.root.clone());
    match prepare_run(name, &root, Path::new("."))
        .and_then(|script| configure(script, &root, target, options))
    {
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
pub(crate) fn eval(code: &str, target: &Target, options: Options<'_>) -> i32 {
    let root = resolve_dir(target.root.clone());
    match prepare_eval(code, &root).and_then(|script| configure(script, &root, target, options)) {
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

/// Check write authorization before running a script and select its mode.
pub(crate) fn configure(
    script: Script,
    root: &Path,
    target: &Target,
    options: Options<'_>,
) -> Result<Script, i32> {
    let evaluation = options.evaluation;
    let mode = match evaluation.mode {
        TransactionMode::ReadOnly => EvalMode::ReadOnly,
        TransactionMode::DryRun => EvalMode::DryRun,
        TransactionMode::Commit => EvalMode::Commit,
    };
    let verify = match evaluation.verify {
        TransactionVerify::None => Verify::None,
        TransactionVerify::ParseOk => Verify::ParseOk,
        TransactionVerify::NoNewErrors => Verify::NoNewErrors,
    };
    let transform_apply = options.transform.is_some_and(|transform| transform.apply);
    let transform_output = options
        .transform
        .is_some_and(|transform| transform.apply || transform.diff.is_some());
    if mode != EvalMode::ReadOnly && transform_output {
        return Err(report_failure(
            "--apply and --diff cannot be combined with a staging --mode",
        ));
    }
    if evaluation.allow_dirty && !transform_apply && mode != EvalMode::Commit {
        return Err(report_failure(
            "--allow-dirty requires --apply or --mode commit",
        ));
    }
    if target.base.is_some() && mode != EvalMode::ReadOnly {
        return Err(report_failure(
            "base is read_only and cannot stage transactions",
        ));
    }
    if mode == EvalMode::Commit && !vlie_project::is_workspace_trusted(root) {
        return Err(report_failure(
            "workspace is not trusted; run 'vlie trust --grant' to trust it",
        ));
    }
    // The transform runner admits returned ctx.edits through its semantic
    // gate. It needs the transform invocation even when tx is read-only.
    let script = if options.transform.is_some() && mode == EvalMode::ReadOnly {
        script
    } else {
        script.with_evaluation(mode, verify)
    };
    Ok(script.with_allow_dirty(evaluation.allow_dirty))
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
    let file = directory.join(path).canonicalize().map_err(|e| {
        report_failure(format_args!(
            "can't read the script {}: {e}",
            path.display()
        ))
    })?;
    let workspace = root.canonicalize().map_err(|e| {
        report_failure(format_args!(
            "cannot resolve workspace directory {}: {e}",
            root.display()
        ))
    })?;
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
    if let Some(code) = explore(root, script, args, options, &never) {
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
    options: Options<'_>,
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
    .filter(|output| {
        options.transform.is_none()
            || !output
                .result
                .as_ref()
                .is_ok_and(|result| result.transaction.is_some())
    })
    .map(|output| report_output(output, None, options))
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
        SyncReporting::for_cli(options.quiet, options.format, options.stderr_terminal),
        Some(cancelled),
    ) {
        return report_sync_failure(&e);
    }
    if base.is_none()
        && options.config.is_none()
        && script
            .evaluation()
            .is_some_and(|(mode, _)| mode == EvalMode::Commit)
        && let Some(editor) = options.editor
    {
        let call = vlied::script::ScriptCall {
            script,
            arguments: Arguments::Text(args),
            ticks: None,
            attached: Attached::Nothing,
            cancelled,
        };
        match vlied::run_script_with_editor(
            editor,
            root,
            vlie_lsp::session::TextSource::Overlay,
            call,
            &mut warn,
            &mut |_| {},
        ) {
            Ok(run) => {
                report_overlay_sources(root, run.unsaved.iter().map(|path| path.as_path()));
                return report_output(run.output, None, options);
            }
            Err(error) if error.can_fallback() => {}
            Err(error) => return report_failure(crate::project_cli::format_error_chain(&error)),
        }
    }
    let buffers = if script
        .evaluation()
        .is_some_and(|(mode, _)| mode == EvalMode::Commit)
    {
        options.editor.map_or_else(Vec::new, |editor| {
            let canonical_root = vlie_vfs::Vfs::canonical_path(root);
            editor
                .unsaved_buffers()
                .into_iter()
                .filter(|(path, _)| path.starts_with(&canonical_root))
                .collect()
        })
    } else {
        Vec::new()
    };
    report_overlay_sources(root, buffers.iter().map(|(path, _)| path.as_path()));
    let workspace = match base {
        Some(reference) => {
            ScriptWorkspace::open_base(root, options.config, reference, cancelled, warn)
        }
        None => ScriptWorkspace::open(root, options.config, &buffers, cancelled, warn),
    };
    let workspace = match workspace {
        Ok(workspace) => workspace,
        Err(e) => return report_failure(crate::project_cli::format_error_chain(&e)),
    };
    let workspace = match options.editor {
        Some(editor)
            if base.is_none()
                && script
                    .evaluation()
                    .is_some_and(|(mode, _)| mode == EvalMode::Commit) =>
        {
            workspace.with_editor(Arc::clone(editor))
        }
        _ => workspace,
    };
    let mut rendered = None;
    let output = workspace.run_with_transaction(
        ScriptCall {
            script,
            arguments: Arguments::Text(args),
            ticks: None,
            attached: Attached::Nothing,
            cancelled,
        },
        |db, vfs, tx, next_pass| {
            if let Some(transform) = options.transform {
                if cancelled.load(Ordering::Acquire) {
                    return Err(ScriptError::Cancelled);
                }
                if next_pass {
                    return Err(ScriptError::Raised(
                        "this transform requests another pass; CLI transforms require a single transaction".into(),
                    ));
                }
                rendered = Some(finish_transform(root, db, vfs, tx, transform, options.evaluation.allow_dirty)?);
            }
            Ok(())
        },
    );
    report_output(output, rendered, options)
}

/// Consume the exact physical transaction checked by the semantic gate.
fn finish_transform(
    root: &Path,
    db: &dyn Db,
    vfs: &Vfs,
    tx: &RefactoringTransaction,
    options: &TransformOptions,
    allow_dirty: bool,
) -> Result<String, ScriptError> {
    let root = Vfs::canonical_path(root);
    let raised = |error: &dyn std::error::Error| {
        ScriptError::Raised(crate::project_cli::format_error_chain(error))
    };
    if options.apply {
        let batch = vlied::transaction::to_write_batch_with_reader(db, tx, &vfs.disk_reader())
            .map_err(|error| raised(&error))?;
        let write_options = WriteOptions {
            allow_dirty,
            ..WriteOptions::default()
        };
        write_batch(&root, &batch, &write_options).map_err(|error| writer_error(&error))?;
        return Ok(String::new());
    }
    let diff = vlied::transaction::render_unified_diff(db, tx, Some(&root))
        .map_err(|error| raised(&error))?;
    if let Some(path) = &options.diff {
        vlie_common::filesystem::check_workspace(path).map_err(|error| raised(&error))?;
        let destination = Vfs::canonical_path(path);
        if vfs.lookup(&destination).is_some()
            || tx
                .creates
                .iter()
                .any(|(path, _)| destination == vlie_common::path_from_logical(path))
            || tx.moves.iter().any(|(file, name)| {
                db.lookup_file(*file).is_some_and(|source| {
                    destination
                        == vlie_common::path_from_logical(source.path(db).as_str())
                            .with_file_name(name)
                })
            })
        {
            return Err(ScriptError::Raised(format!(
                "diff destination {} is a source file",
                path.display()
            )));
        }
        vlie::atomic_output::write(path, diff.as_bytes()).map_err(|error| {
            ScriptError::Raised(format!("can't write diff {}: {error}", path.display()))
        })?;
        return Ok(String::new());
    }
    let chars = diff.chars().count();
    if chars > vlie_script::MAX_RESULT_CHARS {
        return Err(ScriptError::Raised(format!(
            "diff is {chars} characters, over the {}-character bound; use --diff FILE",
            vlie_script::MAX_RESULT_CHARS
        )));
    }
    Ok(diff)
}

/// Present the writer's refusal using CLI flag spelling and its complete cause chain.
fn writer_error(error: &WriteError) -> ScriptError {
    let message = crate::project_cli::format_error_chain(error);
    let message = match error {
        WriteError::DirtyFiles { .. }
        | WriteError::NotVersionControlled { .. }
        | WriteError::UntrustedWorkspace { .. } => message
            .rsplit_once("pass allow_dirty")
            .map(|(before, after)| format!("{before}pass --allow-dirty{after}"))
            .unwrap_or(message),
        _ => message,
    };
    ScriptError::Raised(message)
}

/// Report the divergent files read from editor buffers.
fn report_overlay_sources<'a>(root: &Path, paths: impl IntoIterator<Item = &'a Path>) {
    let root = vlie_vfs::Vfs::canonical_path(root);
    let mut relative: Vec<&Path> = paths
        .into_iter()
        .filter_map(|path| path.strip_prefix(&root).ok())
        .collect();
    relative.sort_unstable();
    for path in relative {
        report(format_args!("{}: text_source=overlay", path.display()));
    }
}

/// Writes a run's log and result, and returns the exit status.
fn report_output(output: RunOutput, rendered: Option<String>, options: Options<'_>) -> i32 {
    for line in output.log.lines() {
        report(format_args!("{line}"));
    }
    let transform_output = options
        .transform
        .is_some_and(|transform| transform.apply || transform.diff.is_some());
    if output.result.is_ok() {
        if let Some(diff) = rendered {
            return emit(format_args!("{diff}")).err().unwrap_or(0);
        }
        if transform_output {
            return report_failure("the script returned no edit set");
        }
    }
    if options.format == OutputFormat::Json && !transform_output {
        let value = vlie_mcp::bound_evaluation(
            evaluation_result(&output),
            options.evaluation.max_output_bytes.saturating_sub(1) as usize,
        );
        let status = if value["ok"] == true {
            0
        } else if matches!(output.result, Err(ScriptError::Target { .. })) {
            TARGET_MISS
        } else {
            2
        };
        return emit(format_args!("{value}\n")).err().unwrap_or(status);
    }
    if let Ok(result) = &output.result
        && result.transaction_report.is_some()
    {
        let value = vlie_mcp::bound_evaluation(
            evaluation_result(&output),
            options.evaluation.max_output_bytes.saturating_sub(1) as usize,
        );
        let status = value["tx"]["status"].as_str().unwrap_or_default();
        let diff = value["tx"]["diff"].as_str().unwrap_or_default();
        if let Some(error) = value["tx"]["error"].as_str() {
            report(format_args!("{error}"));
        }
        if let Some(introduced) = value["tx"]["diagnostics_delta"]["introduced"].as_array() {
            for diagnostic in introduced {
                report(format_args!("{}", vlied::output::text_of_json(diagnostic)));
            }
        }
        if value["truncated"] == true {
            report(format_args!("transaction output truncated"));
        }
        let code = if value["ok"] == true { 0 } else { 2 };
        return emit(format_args!("{}\n{status}\n{diff}", value["result"]))
            .err()
            .unwrap_or(code);
    }
    match output.result {
        Ok(result) if result.text.len() >= options.evaluation.max_output_bytes as usize => {
            report_failure("script result exceeds max-output-bytes")
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_diff_refuses_a_created_source_destination() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("New.java");
        let mut tx = RefactoringTransaction::new("Create file");
        tx.creates.push((
            vlie_common::logical_path(&path).to_string(),
            "class New {}".to_owned(),
        ));
        let options = TransformOptions {
            apply: false,
            diff: Some(path.clone()),
        };
        let error = finish_transform(
            &root,
            &vlie_salsa::VlieDatabase::new(),
            &Vfs::new(),
            &tx,
            &options,
            false,
        )
        .unwrap_err();
        assert!(error.to_string().contains("is a source file"), "{error}");
        assert!(!path.exists());
    }

    #[test]
    fn writer_refusals_name_the_cli_override_and_preserve_sources() {
        for error in [
            WriteError::DirtyFiles {
                paths: vec!["pass allow_dirty/A.java".into()],
            },
            WriteError::NotVersionControlled {
                workspace_root: ".".into(),
            },
            WriteError::UntrustedWorkspace {
                workspace_root: ".".into(),
            },
        ] {
            let message = writer_error(&error).to_string();
            assert!(message.contains("--allow-dirty"), "{message}");
            if matches!(error, WriteError::DirtyFiles { .. }) {
                assert!(message.contains("pass allow_dirty/A.java"), "{message}");
            }
        }
        let error = WriteError::UnsavedQuery {
            source: std::io::Error::other("the daemon did not answer in time"),
        };
        let message = writer_error(&error).to_string();
        assert!(
            message.contains("cannot check for unsaved editor changes"),
            "{message}"
        );
        assert!(
            message.contains("the daemon did not answer in time"),
            "{message}"
        );
    }

    fn test_eval_options(mode: TransactionMode, allow_dirty: bool) -> EvaluationOptions {
        EvaluationOptions {
            mode,
            verify: TransactionVerify::ParseOk,
            allow_dirty,
            max_output_bytes: 262_144,
        }
    }

    #[test]
    fn configure_refuses_invalid_flag_and_trust_combinations() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let base_target = Target {
            root: root.to_path_buf(),
            no_sync: true,
            base: None,
        };
        let apply_transform = TransformOptions {
            apply: true,
            diff: None,
        };
        let diff_transform = TransformOptions {
            apply: false,
            diff: Some(root.join("out.diff")),
        };

        // 1. --apply / --diff cannot be combined with a staging --mode.
        for transform in [&apply_transform, &diff_transform] {
            let options = Options {
                config: None,
                quiet: true,
                format: OutputFormat::Text,
                stderr_terminal: false,
                evaluation: test_eval_options(TransactionMode::DryRun, false),
                transform: Some(transform),
                editor: None,
            };
            assert_eq!(
                configure(Script::text("t", "1"), root, &base_target, options).unwrap_err(),
                2
            );
        }

        // 2. --allow-dirty requires --apply or --mode commit.
        let options = Options {
            config: None,
            quiet: true,
            format: OutputFormat::Text,
            stderr_terminal: false,
            evaluation: test_eval_options(TransactionMode::ReadOnly, true),
            transform: None,
            editor: None,
        };
        assert_eq!(
            configure(Script::text("t", "1"), root, &base_target, options).unwrap_err(),
            2
        );

        // 3. --base cannot be combined with a non-read-only --mode.
        let with_base = Target {
            root: root.to_path_buf(),
            no_sync: true,
            base: Some("HEAD".into()),
        };
        let options = Options {
            config: None,
            quiet: true,
            format: OutputFormat::Text,
            stderr_terminal: false,
            evaluation: test_eval_options(TransactionMode::DryRun, false),
            transform: None,
            editor: None,
        };
        assert_eq!(
            configure(Script::text("t", "1"), root, &with_base, options).unwrap_err(),
            2
        );

        // 4. --mode commit refuses an untrusted workspace.
        let options = Options {
            config: None,
            quiet: true,
            format: OutputFormat::Text,
            stderr_terminal: false,
            evaluation: test_eval_options(TransactionMode::Commit, false),
            transform: None,
            editor: None,
        };
        assert_eq!(
            configure(Script::text("t", "1"), root, &base_target, options).unwrap_err(),
            2
        );

        // Valid read-only configuration succeeds.
        let options = Options {
            config: None,
            quiet: true,
            format: OutputFormat::Text,
            stderr_terminal: false,
            evaluation: test_eval_options(TransactionMode::ReadOnly, false),
            transform: None,
            editor: None,
        };
        assert!(configure(Script::text("t", "1"), root, &base_target, options).is_ok());
    }

    #[test]
    fn report_output_maps_target_miss_to_exit_3_and_enforces_output_cap() {
        let base_options = Options {
            config: None,
            quiet: true,
            format: OutputFormat::Text,
            stderr_terminal: false,
            evaluation: EvaluationOptions {
                mode: TransactionMode::ReadOnly,
                verify: TransactionVerify::ParseOk,
                allow_dirty: false,
                max_output_bytes: 256,
            },
            transform: None,
            editor: None,
        };

        let target_miss = || RunOutput {
            log: String::new(),
            result: Err(ScriptError::Target {
                name: "target".into(),
                reason: "not found".into(),
            }),
        };
        assert_eq!(
            report_output(target_miss(), None, base_options),
            TARGET_MISS
        );
        let json_options = Options {
            format: OutputFormat::Json,
            ..base_options
        };
        assert_eq!(
            report_output(target_miss(), None, json_options),
            TARGET_MISS
        );

        let oversized = RunOutput {
            log: String::new(),
            result: Ok(vlie_script::RunResult {
                text: "x".repeat(256),
                ..vlie_script::RunResult::default()
            }),
        };
        assert_eq!(report_output(oversized, None, base_options), 2);
    }

    #[test]
    fn script_file_reports_unresolvable_workspace_root() {
        use std::io::Read as _;

        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("check.star");
        std::fs::write(&script, "1\n").unwrap();
        let missing_root = dir.path().join("missing-workspace");

        let (mut reader, writer) = std::io::pipe().unwrap();
        let result = {
            let _entered = vlie_lsp::logging::Scope::new(writer).context().enter();
            script_file(&missing_root, Path::new("check.star"), dir.path())
        };
        assert_eq!(result.unwrap_err(), 2);
        let mut stderr = String::new();
        reader.read_to_string(&mut stderr).unwrap();
        assert!(
            stderr.contains("cannot resolve workspace directory"),
            "{stderr}"
        );
    }
}
