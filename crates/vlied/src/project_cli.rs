// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The command-line verbs over the project model: `vlie sync`, `vlie trust`,
//! and the freshness check `vlie check` runs before it answers (REQ-0678,
//! REQ-0756). Each failed run exits 2, as REQ-0729 reserves 1 for a run that
//! found diagnostics.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::streams::{emit, report};

/// The exit status of a failed run: a usage, configuration, trust, sync or
/// internal error (REQ-0729).
const FAILED_RUN: i32 = 2;

/// `text` without terminal escape sequences. Build-tool text the sync relays
/// is the tool's own decoration, so a piped run never carries it (REQ-0736).
pub(crate) fn plain(text: &str) -> String {
    anstream::adapter::strip_str(text).to_string()
}

/// The directory a command names: the current one for `.`.
pub(crate) fn resolve_dir(dir: PathBuf) -> PathBuf {
    if dir.as_os_str() == "." {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    } else {
        dir
    }
}

/// Run `vlie trust`: list trusted roots, grant trust without a build, or
/// revoke trust for a root.
///
/// Listing reads the list where the user's configuration puts it and names
/// no workspace, so no configuration directory, or no list in it yet, is an
/// empty list and exits 0; only a list that can't be read or parsed fails.
/// Granting and revoking change the list for one workspace, so it fails with no
/// configuration directory and with a list that lies inside that workspace.
pub(crate) fn trust(revoke: Option<PathBuf>, grant: Option<PathBuf>) -> i32 {
    if let Some(dir) = grant {
        return match vlie_project::trust_workspace(&resolve_dir(dir)) {
            Ok(root) => {
                report(format_args!("Granted trust for {}", root.display()));
                0
            }
            Err(e) => report_failure(format_error_chain(&e)),
        };
    }
    match revoke {
        Some(dir) => {
            let target = resolve_dir(dir);
            match vlie_project::revoke_workspace(&target) {
                Ok(true) => report(format_args!("Revoked trust for {}", target.display())),
                Ok(false) => report(format_args!(
                    "Workspace was not trusted: {}",
                    target.display()
                )),
                Err(e) => return report_failure(format_error_chain(&e)),
            }
        }
        None => match vlie_project::list_trusted_workspaces() {
            Ok(workspaces) => {
                for entry in workspaces {
                    let line = emit(format_args!(
                        "{}\t{}\n",
                        entry.root.display(),
                        entry.trusted_at
                    ));
                    if let Err(code) = line {
                        return code;
                    }
                }
            }
            Err(e) => return report_failure(format_error_chain(&e)),
        },
    }
    0
}

/// Check, before `vlie check` answers, that the model of `project_dir`
/// matches its build files, syncing a trusted build without a model or with edits
/// unless `no_sync` (REQ-0678). A sync that ran, failed or was answered from
/// the record of a failure is stated on standard error, as is what an
/// incomplete model lacks, even under `quiet` (REQ-8661); a refusal exits 2
/// (REQ-0757). When `stderr_terminal` is true (and not `quiet` or `--format agent`),
/// the sync relays the same progress lines as `vlie sync`; otherwise it prints
/// one line when the sync starts and one when it ends (structured records in
/// `--format agent`). Setting `cancel` stops a sync that runs.
pub(crate) fn ensure_model_current(
    project_dir: &Path,
    no_sync: bool,
    quiet: bool,
    format: vlie::cli::OutputFormat,
    stderr_terminal: bool,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<vlie_project::ModelSyncOutcome, vlie_project::SyncError> {
    use vlie_project::ModelSyncOutcome;

    let mode = if no_sync {
        vlie_project::SyncCheckMode::NoSync
    } else {
        vlie_project::SyncCheckMode::AutoSyncIncludingFirst
    };
    // The sync `vlie check` starts keeps the capture choice of the last one.
    let mut options = vlie_project::SyncOptions::new(project_dir.to_path_buf())
        .capture_mode(vlie_project::sync::last_capture_mode(project_dir));
    if !quiet && format != vlie::cli::OutputFormat::Agent && stderr_terminal {
        options = options.with_progress(|line| report(format_args!("{}", plain(line))));
    }
    if !quiet {
        options = options.with_on_start(move |start| {
            let message = if start.first_sync {
                format!("vlie: syncing {} model…", start.build_tool)
            } else {
                format!(
                    "vlie: build files changed; syncing {} model…",
                    start.build_tool
                )
            };
            if format == vlie::cli::OutputFormat::Agent {
                report(format_args!(
                    "{}",
                    serde_json::json!({
                        "schema_version": 1,
                        "kind": "sync_started",
                        "build_tool": start.build_tool,
                        "first_sync": start.first_sync,
                        "message": message,
                    })
                ));
            } else {
                report(format_args!("{message}"));
            }
        });
    }
    if let Some(cancel) = cancel {
        options = options.cancellable(Arc::clone(cancel));
    }
    let outcome = vlie_project::ensure_model_current(project_dir, &options, mode)?;
    let fallback = || {
        if project_dir.join(".vlie/project.json").is_file() {
            "the last synced model"
        } else {
            "an incomplete classpath"
        }
    };
    match &outcome {
        ModelSyncOutcome::Current | ModelSyncOutcome::NotSynced | ModelSyncOutcome::Skipped(_) => {}
        ModelSyncOutcome::UntrustedUnsynced { build_tool } => {
            let message = format!(
                "vlie: {build_tool} project has no synced model; run 'vlie sync --trust' \
                 to resolve its dependencies"
            );
            if format == vlie::cli::OutputFormat::Agent {
                report(format_args!(
                    "{}",
                    serde_json::json!({
                        "schema_version": 1,
                        "kind": "unsynced_build",
                        "build_tool": build_tool,
                        "message": message,
                    })
                ));
            } else {
                report(format_args!("{message}"));
            }
        }
        ModelSyncOutcome::Synced { .. } | ModelSyncOutcome::FirstSynced { .. } if quiet => {}
        ModelSyncOutcome::FirstSynced { modules } => {
            let message = format!("Synced {modules} module(s) to .vlie/project.json.");
            if format == vlie::cli::OutputFormat::Agent {
                report(format_args!(
                    "{}",
                    serde_json::json!({
                        "schema_version": 1,
                        "kind": "sync_finished",
                        "status": "ok",
                        "first_sync": true,
                        "modules": modules,
                        "message": message,
                    })
                ));
            } else {
                report(format_args!("{message}"));
            }
        }
        ModelSyncOutcome::Synced { modules } => {
            let message =
                format!("Build files changed; synced {modules} module(s) to .vlie/project.json.");
            if format == vlie::cli::OutputFormat::Agent {
                report(format_args!(
                    "{}",
                    serde_json::json!({
                        "schema_version": 1,
                        "kind": "sync_finished",
                        "status": "ok",
                        "first_sync": false,
                        "modules": modules,
                        "message": message,
                    })
                ));
            } else {
                report(format_args!("{message}"));
            }
        }
        ModelSyncOutcome::SyncFailed { error, .. } => {
            let plain_error = plain(error);
            let message = format!(
                "Warning: automatic sync failed ({plain_error}); answering from {}.",
                fallback()
            );
            if format == vlie::cli::OutputFormat::Agent {
                report(format_args!(
                    "{}",
                    serde_json::json!({
                        "schema_version": 1,
                        "kind": "sync_finished",
                        "status": "failed",
                        "error": plain_error,
                        "message": message,
                    })
                ));
            } else {
                report(format_args!("{message}"));
            }
        }
        ModelSyncOutcome::FailedSyncCached { error, .. } => {
            report(format_args!(
                "Warning: previous sync failed for the current build files ({}); \
                 answering from {}.",
                plain(error),
                fallback()
            ));
        }
    }
    Ok(outcome)
}

/// State on standard error what keeps `config` from being complete.
pub(crate) fn report_incomplete(config: &vlie_project::ProjectConfig) {
    if let Some(incomplete) = config.incomplete_report() {
        report(format_args!("{}", plain(&incomplete)));
    }
}

/// The trailing sentence on `vlie check`'s `Cold run ...` summary line stating
/// whether a build-system sync ran before analysis.
pub(crate) fn sync_timing_note(outcome: &vlie_project::ModelSyncOutcome) -> &'static str {
    match outcome {
        vlie_project::ModelSyncOutcome::Skipped(_)
        | vlie_project::ModelSyncOutcome::NotSynced
        | vlie_project::ModelSyncOutcome::UntrustedUnsynced { .. }
        | vlie_project::ModelSyncOutcome::Current
        | vlie_project::ModelSyncOutcome::FailedSyncCached { .. } => "No build-system invocation.",
        vlie_project::ModelSyncOutcome::Synced { .. }
        | vlie_project::ModelSyncOutcome::FirstSynced { .. } => "Synced build model before check.",
        vlie_project::ModelSyncOutcome::SyncFailed { .. } => {
            "Build-model sync attempted and failed before check."
        }
    }
}

/// Format `err` together with its `std::error::Error::source` chain so
/// underlying filesystem or TOML parse causes are visible on stderr.
pub(crate) fn format_error_chain(err: &dyn std::error::Error) -> String {
    use std::fmt::Write as _;

    let mut out = err.to_string();
    let mut current = err.source();
    while let Some(cause) = current {
        let cause_text = cause.to_string();
        if !out.ends_with(&cause_text) {
            let _ = write!(out, ": {cause_text}");
        }
        current = cause.source();
    }
    out
}

/// Report a failed command and return its exit status.
pub(crate) fn report_failure(message: impl std::fmt::Display) -> i32 {
    report(format_args!("Error: {}", plain(&message.to_string())));
    FAILED_RUN
}

pub(crate) fn report_sync_failure(error: &vlie_project::SyncError) -> i32 {
    if let Some(refusal) = error.refusal_message() {
        report(format_args!("{}", plain(&refusal)));
        FAILED_RUN
    } else {
        report_failure(format_error_chain(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_timing_note_reflects_each_model_sync_outcome() {
        use vlie_project::ModelSyncOutcome;

        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::Skipped(vlie_project::Freshness::Unknown)),
            "No build-system invocation."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::NotSynced),
            "No build-system invocation."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::UntrustedUnsynced {
                build_tool: "Maven",
            }),
            "No build-system invocation."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::FirstSynced { modules: 2 }),
            "Synced build model before check."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::Current),
            "No build-system invocation."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::FailedSyncCached {
                error: "broken".into(),
                stale: Vec::new()
            }),
            "No build-system invocation."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::Synced { modules: 2 }),
            "Synced build model before check."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::SyncFailed {
                error: "broken".into(),
                stale: Vec::new()
            }),
            "Build-model sync attempted and failed before check."
        );
    }

    #[test]
    fn format_error_chain_includes_underlying_trust_error_sources() {
        let io_err = vlie_project::TrustError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "read-only config dir",
        ));
        assert_eq!(
            format_error_chain(&io_err),
            "trust list I/O error: read-only config dir"
        );

        let root_err = vlie_project::TrustError::InvalidRoot {
            path: PathBuf::from("/missing/workspace"),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "no such directory"),
        };
        assert_eq!(
            format_error_chain(&root_err),
            "cannot resolve workspace root `/missing/workspace`: no such directory"
        );
    }
}
