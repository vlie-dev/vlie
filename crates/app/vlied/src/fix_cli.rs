// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CLI dispatch for `vlie fix` (`SPC-0750`, `SPC-0370`, `REQ-0732`).

use std::ffi::OsString;
use std::path::PathBuf;

use crate::project_cli;
use crate::streams::{emit, report};

/// Arguments unpacked from `Commands::Fix`.
pub(crate) struct FixCliArgs {
    pub target: Option<String>,
    pub fix: Option<String>,
    pub apply: bool,
    pub allow_dirty: bool,
    pub restore: Option<String>,
    pub discard: Option<String>,
    pub project_dir: PathBuf,
    pub config: Option<PathBuf>,
    pub quiet: bool,
    pub inject_stop: bool,
}

/// Run `vlie fix` and return the process exit code (`0`, `2`, or `3`).
///
/// Preview and missing-fix paths never trigger build-model sync or any other
/// filesystem write; only `--apply`, `--restore`, and `--discard` mutate disk.
pub(crate) fn run(args: &[OsString], cli: FixCliArgs) -> i32 {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let project_dir = if cli.project_dir.as_os_str() == "." {
        cwd.clone()
    } else {
        cwd.join(&cli.project_dir)
    };
    if let Some(run_id) = cli.restore {
        return match vlied::fix::run_restore(&project_dir, &run_id) {
            Ok(outcome) => {
                if !cli.quiet {
                    report(format_args!(
                        "Restored {} file(s) from run {run_id}.",
                        outcome.restored.len()
                    ));
                }
                if !outcome.skipped.is_empty() {
                    for path in &outcome.skipped {
                        report(format_args!(
                            "Skipped {} (modified after interruption).",
                            path.display()
                        ));
                    }
                    report(format_args!(
                        "Run `vlie fix --discard {run_id}` once resolved."
                    ));
                }
                0
            }
            Err(e) => {
                report(format_args!("vlie: {e}"));
                2
            }
        };
    }
    if let Some(run_id) = cli.discard {
        return match vlied::fix::run_discard(&project_dir, &run_id) {
            Ok(()) => {
                if !cli.quiet {
                    report(format_args!("Discarded transaction run {run_id}."));
                }
                0
            }
            Err(e) => {
                report(format_args!("vlie: {e}"));
                2
            }
        };
    }
    let Some(raw_target) = cli.target else {
        return vlie::cli::report_usage_error(args, "a target is required");
    };
    let Some(code_action_id) = cli.fix else {
        return vlie::cli::report_usage_error(args, "--fix <ID> is required");
    };
    let parsed_target = match vlied::fix::parse_target(&raw_target) {
        Ok(parsed) => parsed,
        Err(err) => return vlie::cli::report_usage_error(args, err.to_string()),
    };
    if !project_dir.is_dir() {
        return project_cli::report_failure(format_args!(
            "project directory {} is not a directory",
            project_dir.display()
        ));
    }
    let config = cli.config.map(|path| cwd.join(path));
    let request = vlied::fix::FixRequest {
        project_dir: &project_dir,
        config_path: config.as_deref(),
        cwd: &cwd,
        target: &parsed_target,
        code_action_id: &code_action_id,
        apply: cli.apply,
        allow_dirty: cli.allow_dirty,
        inject_stop: cli.inject_stop,
    };
    match vlied::fix::run_fix(&request, &mut |warning| {
        report(format_args!("warning: {warning}"));
    }) {
        Ok(vlied::fix::FixOutcome::Preview { diff }) => {
            if !diff.is_empty()
                && let Err(code) = emit(format_args!("{diff}"))
            {
                return code;
            }
            0
        }
        Ok(vlied::fix::FixOutcome::Applied { outcome }) => {
            if !cli.quiet {
                let total = outcome.replaced + outcome.created + outcome.moved + outcome.deleted;
                report(format_args!("Applied '{code_action_id}' to {total} file(s)."));
            }
            0
        }
        Err(err) => {
            report(format_args!("vlie: {err}"));
            err.exit_code()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_args(project_dir: PathBuf) -> FixCliArgs {
        FixCliArgs {
            target: Some("A.java".into()),
            fix: Some("fix.id".into()),
            apply: false,
            allow_dirty: false,
            restore: None,
            discard: None,
            project_dir,
            config: None,
            quiet: true,
            inject_stop: false,
        }
    }

    #[test]
    fn run_returns_exit_2_for_usage_and_non_directory_errors() {
        let dir = tempfile::tempdir().unwrap();
        let argv = [OsString::from("vlie"), OsString::from("fix")];

        // Missing target.
        let mut args = base_args(dir.path().to_path_buf());
        args.target = None;
        assert_eq!(run(&argv, args), 2);

        // Missing --fix.
        let mut args = base_args(dir.path().to_path_buf());
        args.fix = None;
        assert_eq!(run(&argv, args), 2);

        // Malformed target (1-indexed line cannot be zero).
        let mut args = base_args(dir.path().to_path_buf());
        args.target = Some("A.java:0:1".into());
        assert_eq!(run(&argv, args), 2);

        // Non-directory project_dir.
        let missing = dir.path().join("no-such-dir");
        let args = base_args(missing);
        assert_eq!(run(&argv, args), 2);
    }
}
