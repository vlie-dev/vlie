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
pub fn plain(text: &str) -> String {
    anstream::adapter::strip_str(text).to_string()
}

/// The directory a command names: the current one for `.`.
pub fn resolve_dir(dir: PathBuf) -> PathBuf {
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
pub fn trust(revoke: Option<PathBuf>, grant: Option<PathBuf>) -> i32 {
    if let Some(dir) = grant {
        return match vlie_sync_dispatch::trust_workspace(&resolve_dir(dir)) {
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
            match vlie_sync_dispatch::revoke_workspace(&target) {
                Ok(true) => report(format_args!("Revoked trust for {}", target.display())),
                Ok(false) => report(format_args!(
                    "Workspace was not trusted: {}",
                    target.display()
                )),
                Err(e) => return report_failure(format_error_chain(&e)),
            }
        }
        None => match vlie_sync_dispatch::list_trusted_workspaces() {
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

/// How [`ensure_model_current`] reports an automatic sync on stderr.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SyncReporting {
    /// Suppress start, progress, and success lines (still reports warnings/hints).
    Silent,
    /// Print one start line and one end line (no build-tool progress lines).
    StartAndEnd,
    /// Print the start line, relay ANSI-stripped build-tool progress lines, and
    /// print the end line.
    FullProgress,
    /// Emit structured NDJSON records (`sync_started`, `sync_finished`,
    /// `unsynced_build`); when `quiet` is true, omit `sync_started` and
    /// successful `sync_finished` records.
    Agent { quiet: bool },
}

impl SyncReporting {
    /// Choose automatic-sync stderr reporting from CLI flags and terminal state.
    pub fn for_cli(quiet: bool, format: vlie::cli::OutputFormat, stderr_terminal: bool) -> Self {
        if format == vlie::cli::OutputFormat::Agent {
            Self::Agent { quiet }
        } else if quiet {
            Self::Silent
        } else if stderr_terminal {
            Self::FullProgress
        } else {
            Self::StartAndEnd
        }
    }

    fn suppresses_success(self) -> bool {
        matches!(self, Self::Silent | Self::Agent { quiet: true })
    }
}

/// Emit `message` as plain text or, under `--format agent`, as the JSON record
/// returned by `agent_record`.
fn report_sync_event(
    reporting: SyncReporting,
    message: &str,
    agent_record: impl FnOnce() -> serde_json::Value,
) {
    if matches!(reporting, SyncReporting::Agent { .. }) {
        report(format_args!("{}", agent_record()));
    } else {
        report(format_args!("{message}"));
    }
}

/// Check, before `vlie check` answers, that the model of `project_dir`
/// matches its build files, syncing a trusted build without a model or with edits
/// unless `no_sync` (REQ-0678). A sync that ran, failed or was answered from
/// the record of a failure is stated on standard error according to `reporting`,
/// as is what an incomplete model lacks, even when quiet (REQ-8661); a refusal
/// exits 2 (REQ-0757). Setting `cancel` stops a sync that runs.
pub fn ensure_model_current(
    project_dir: &Path,
    no_sync: bool,
    reporting: SyncReporting,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<vlie_sync_dispatch::ModelSyncOutcome, vlie_sync_dispatch::SyncError> {
    let mode = if no_sync {
        vlie_sync_dispatch::SyncCheckMode::NoSync
    } else {
        vlie_sync_dispatch::SyncCheckMode::AutoSyncIncludingFirst
    };
    // The sync `vlie check` starts keeps the capture choice of the last one.
    let mut options = vlie_sync_dispatch::SyncOptions::new(project_dir.to_path_buf())
        .capture_mode(vlie_sync_dispatch::sync::last_capture_mode(project_dir));
    if reporting == SyncReporting::FullProgress {
        options = options.with_progress(|line| report(format_args!("{}", plain(line))));
    }
    if !reporting.suppresses_success() {
        options = options.with_on_start(move |start| {
            let message = if start.first_sync {
                format!("vlie: syncing {} model…", start.build_tool)
            } else {
                format!(
                    "vlie: project model is stale; syncing {} model…",
                    start.build_tool
                )
            };
            report_sync_event(reporting, &message, || {
                serde_json::json!({
                    "schema_version": 1,
                    "kind": "sync_started",
                    "build_tool": start.build_tool,
                    "first_sync": start.first_sync,
                    "message": message,
                })
            });
        });
    }
    if let Some(cancel) = cancel {
        options = options.cancellable(Arc::clone(cancel));
    }
    let outcome = vlie_sync_dispatch::ensure_model_current(project_dir, &options, mode)?;
    report_sync_outcome(project_dir, reporting, &outcome);
    Ok(outcome)
}

fn report_sync_outcome(
    project_dir: &Path,
    reporting: SyncReporting,
    outcome: &vlie_sync_dispatch::ModelSyncOutcome,
) {
    use vlie_sync_dispatch::ModelSyncOutcome;

    let fallback = || {
        if project_dir.join(".vlie/project.json").is_file() {
            "the last synced model"
        } else {
            "an incomplete classpath"
        }
    };
    match outcome {
        ModelSyncOutcome::Current | ModelSyncOutcome::NotSynced | ModelSyncOutcome::Skipped(_) => {}
        ModelSyncOutcome::UntrustedUnsynced { build_tool } => {
            let message = format!(
                "vlie: {build_tool} project has no synced model; run 'vlie sync --trust' \
                 to resolve its dependencies"
            );
            report_sync_event(reporting, &message, || {
                serde_json::json!({
                    "schema_version": 1,
                    "kind": "unsynced_build",
                    "build_tool": build_tool,
                    "message": message,
                })
            });
        }
        ModelSyncOutcome::Synced { .. } | ModelSyncOutcome::FirstSynced { .. }
            if reporting.suppresses_success() => {}
        ModelSyncOutcome::FirstSynced { modules } => {
            let message = format!("Synced {modules} module(s) to .vlie/project.json.");
            report_sync_event(reporting, &message, || {
                serde_json::json!({
                    "schema_version": 1,
                    "kind": "sync_finished",
                    "status": "ok",
                    "first_sync": true,
                    "modules": modules,
                    "message": message,
                })
            });
        }
        ModelSyncOutcome::Synced { modules } => {
            let message = format!(
                "Project model was stale; synced {modules} module(s) to .vlie/project.json."
            );
            report_sync_event(reporting, &message, || {
                serde_json::json!({
                    "schema_version": 1,
                    "kind": "sync_finished",
                    "status": "ok",
                    "first_sync": false,
                    "modules": modules,
                    "message": message,
                })
            });
        }
        ModelSyncOutcome::SyncFailed { error, .. } => {
            let plain_error = plain(error);
            let message = format!(
                "Warning: automatic sync failed ({plain_error}); answering from {}.",
                fallback()
            );
            report_sync_event(reporting, &message, || {
                serde_json::json!({
                    "schema_version": 1,
                    "kind": "sync_finished",
                    "status": "failed",
                    "error": plain_error,
                    "message": message,
                })
            });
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
}

/// State on standard error what keeps `config` from being complete.
pub fn report_incomplete(config: &vlie_sync_dispatch::ProjectConfig) {
    if let Some(incomplete) = config.incomplete_report() {
        report(format_args!("{}", plain(&incomplete)));
    }
}

/// The trailing sentence on `vlie check`'s `Cold run ...` summary line stating
/// whether a build-system sync ran before analysis.
pub fn sync_timing_note(outcome: &vlie_sync_dispatch::ModelSyncOutcome) -> &'static str {
    match outcome {
        vlie_sync_dispatch::ModelSyncOutcome::Skipped(_)
        | vlie_sync_dispatch::ModelSyncOutcome::NotSynced
        | vlie_sync_dispatch::ModelSyncOutcome::UntrustedUnsynced { .. }
        | vlie_sync_dispatch::ModelSyncOutcome::Current
        | vlie_sync_dispatch::ModelSyncOutcome::FailedSyncCached { .. } => "No build-system invocation.",
        vlie_sync_dispatch::ModelSyncOutcome::Synced { .. }
        | vlie_sync_dispatch::ModelSyncOutcome::FirstSynced { .. } => "Synced build model before check.",
        vlie_sync_dispatch::ModelSyncOutcome::SyncFailed { .. } => {
            "Build-model sync attempted and failed before check."
        }
    }
}

/// Format `err` together with its `std::error::Error::source` chain so
/// underlying filesystem or TOML parse causes are visible on stderr.
pub fn format_error_chain(err: &dyn std::error::Error) -> String {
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
pub fn report_failure(message: impl std::fmt::Display) -> i32 {
    report(format_args!("Error: {}", plain(&message.to_string())));
    FAILED_RUN
}

/// How `vlie sync` says to get past a trust refusal (REQ-0757).
const TRUST_REMEDY: &str = "run 'vlie sync --trust' to trust it";

/// Report the failed sync of a command that takes `--no-sync` and return its
/// exit status.
pub fn report_sync_failure(error: &vlie_sync_dispatch::SyncError) -> i32 {
    let remedy = format!("{TRUST_REMEDY}, or pass '--no-sync' to use the last synced model");
    report_refusable(error, &remedy)
}

/// Report a failed `vlie sync`, which has no way on without trust, and return
/// its exit status.
pub fn report_explicit_sync_failure(error: &vlie_sync_dispatch::SyncError) -> i32 {
    report_refusable(error, TRUST_REMEDY)
}

fn report_refusable(error: &vlie_sync_dispatch::SyncError, remedy: &str) -> i32 {
    if let Some(refusal) = error.refusal_message() {
        report(format_args!("{}; {remedy}", plain(&refusal)));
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
        use vlie_sync_dispatch::ModelSyncOutcome;

        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::Skipped(vlie_sync_dispatch::Freshness::Unknown)),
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
        let io_err = vlie_sync_dispatch::TrustError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "read-only config dir",
        ));
        assert_eq!(
            format_error_chain(&io_err),
            "trust list I/O error: read-only config dir"
        );

        let root_err = vlie_sync_dispatch::TrustError::InvalidRoot {
            path: PathBuf::from("/missing/workspace"),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "no such directory"),
        };
        assert_eq!(
            format_error_chain(&root_err),
            "cannot resolve workspace root `/missing/workspace`: no such directory"
        );
    }

    #[test]
    fn sync_reporting_for_cli_covers_format_quiet_and_tty_matrix() {
        use vlie::cli::OutputFormat;

        assert_eq!(
            SyncReporting::for_cli(false, OutputFormat::Agent, true),
            SyncReporting::Agent { quiet: false }
        );
        assert_eq!(
            SyncReporting::for_cli(true, OutputFormat::Agent, false),
            SyncReporting::Agent { quiet: true }
        );
        assert_eq!(
            SyncReporting::for_cli(true, OutputFormat::Text, true),
            SyncReporting::Silent
        );
        assert_eq!(
            SyncReporting::for_cli(false, OutputFormat::Text, true),
            SyncReporting::FullProgress
        );
        assert_eq!(
            SyncReporting::for_cli(false, OutputFormat::Text, false),
            SyncReporting::StartAndEnd
        );
        assert_eq!(
            SyncReporting::for_cli(false, OutputFormat::Json, false),
            SyncReporting::StartAndEnd
        );
    }

    #[test]
    fn format_error_chain_deduplicates_trailing_source_message() {
        #[derive(Debug)]
        struct Leaf(&'static str);
        impl std::fmt::Display for Leaf {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.0)
            }
        }
        impl std::error::Error for Leaf {}

        #[derive(Debug)]
        struct Wrapper {
            message: &'static str,
            source: Leaf,
        }
        impl std::fmt::Display for Wrapper {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.message)
            }
        }
        impl std::error::Error for Wrapper {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.source)
            }
        }

        let duplicate = Wrapper {
            message: "outer failed: inner cause",
            source: Leaf("inner cause"),
        };
        assert_eq!(format_error_chain(&duplicate), "outer failed: inner cause");

        let distinct = Wrapper {
            message: "outer failed",
            source: Leaf("inner cause"),
        };
        assert_eq!(format_error_chain(&distinct), "outer failed: inner cause");
    }
}
