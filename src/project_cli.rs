// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The command-line verbs over the project model: `vlie sync`, `vlie trust`,
//! and the freshness check `vlie check` runs before it answers (REQ-0678,
//! REQ-0756). Each failed run exits 2, as REQ-0729 reserves 1 for a run that
//! found diagnostics.

use std::path::{Path, PathBuf};

/// The exit status of a failed run: a usage, configuration, trust, sync or
/// internal error (REQ-0729).
const FAILED_RUN: i32 = 2;

/// The directory a command names: the current one for `.`.
pub(crate) fn resolve_dir(dir: PathBuf) -> PathBuf {
    if dir.as_os_str() == "." {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    } else {
        dir
    }
}

/// Run `vlie trust`: list the trusted roots, or revoke the trust of the
/// root of `revoke`.
///
/// Listing reads the list where the user's configuration puts it and names
/// no workspace, so no configuration directory, or no list in it yet, is an
/// empty list and exits 0; only a list that can't be read or parsed fails.
/// Revoking changes the list for one workspace, so it fails with no
/// configuration directory and with a list that lies inside that workspace.
pub(crate) fn trust(revoke: Option<PathBuf>) -> i32 {
    match revoke {
        Some(dir) => {
            let target = resolve_dir(dir);
            match vlie_project::revoke_workspace(&target) {
                Ok(true) => eprintln!("Revoked trust for {}", target.display()),
                Ok(false) => eprintln!("Workspace was not trusted: {}", target.display()),
                Err(e) => return report_failure(format_error_chain(&e)),
            }
        }
        None => match vlie_project::list_trusted_workspaces() {
            Ok(workspaces) => {
                for entry in workspaces {
                    println!("{}\t{}", entry.root.display(), entry.trusted_at);
                }
            }
            Err(e) => return report_failure(format_error_chain(&e)),
        },
    }
    0
}

/// Check, before `vlie check` answers, that the model of `project_dir`
/// matches its build files, syncing a trusted workspace whose files changed
/// unless `no_sync` (REQ-0678). A sync that ran, failed or was answered from
/// the record of a failure is stated on standard error, as is what an
/// incomplete model lacks, even under `quiet` (REQ-8661); a refusal exits 2
/// (REQ-0757).
pub(crate) fn ensure_model_current(
    project_dir: &Path,
    no_sync: bool,
    quiet: bool,
) -> Result<vlie_project::ModelSyncOutcome, vlie_project::SyncError> {
    use vlie_project::ModelSyncOutcome;

    let mode = if no_sync {
        vlie_project::SyncCheckMode::NoSync
    } else {
        vlie_project::SyncCheckMode::AutoSync
    };
    // The sync `vlie check` starts keeps the capture choice of the last one.
    let options = vlie_project::SyncOptions::new(project_dir.to_path_buf())
        .capture_mode(vlie_project::sync::last_capture_mode(project_dir));
    let outcome = vlie_project::ensure_model_current(project_dir, &options, mode)?;
    match &outcome {
        ModelSyncOutcome::Current | ModelSyncOutcome::NotSynced | ModelSyncOutcome::Skipped => {}
        ModelSyncOutcome::Synced { .. } if quiet => {}
        ModelSyncOutcome::Synced { modules } => {
            eprintln!("Build files changed; synced {modules} module(s) to .vlie/project.json.");
        }
        ModelSyncOutcome::SyncFailed { error } => {
            eprintln!(
                "Warning: automatic sync failed ({error}); answering from the last synced model."
            );
        }
        ModelSyncOutcome::FailedSyncCached { error } => {
            eprintln!(
                "Warning: previous sync failed for the current build files ({error}); \
                 answering from the last synced model."
            );
        }
    }
    // A model that fails to load is reported by the check that reads it.
    if let Ok(Some(model)) = vlie_project::load_project_config(project_dir)
        && !model.is_complete()
    {
        eprintln!("Warning: the synced model is incomplete:");
        report_incomplete(&model);
    }
    Ok(outcome)
}

/// State on standard error what keeps `config` from being complete: each
/// failed build, or build with unresolved dependencies, and its lines
/// (REQ-8661, REQ-8698).
pub(crate) fn report_incomplete(config: &vlie_project::ProjectConfig) {
    for failed in &config.failed_builds {
        if failed.unresolved_only {
            eprintln!(
                "  the build in {} left dependencies unresolved:",
                failed.path
            );
        } else {
            eprintln!("  the build in {} failed:", failed.path);
        }
        for line in failed.error.lines() {
            eprintln!("    {line}");
        }
    }
}

/// The trailing sentence on `vlie check`'s `Cold run ...` summary line stating
/// whether a build-system sync ran before analysis.
pub(crate) fn sync_timing_note(outcome: &vlie_project::ModelSyncOutcome) -> &'static str {
    match outcome {
        vlie_project::ModelSyncOutcome::Skipped
        | vlie_project::ModelSyncOutcome::NotSynced
        | vlie_project::ModelSyncOutcome::Current
        | vlie_project::ModelSyncOutcome::FailedSyncCached { .. } => "No build-system invocation.",
        vlie_project::ModelSyncOutcome::Synced { .. } => "Synced build model before check.",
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
    eprintln!("Error: {message}");
    FAILED_RUN
}

pub(crate) fn report_sync_failure(error: &vlie_project::SyncError) -> i32 {
    if let Some(refusal) = error.refusal_message() {
        eprintln!("{refusal}");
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
            sync_timing_note(&ModelSyncOutcome::Skipped),
            "No build-system invocation."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::NotSynced),
            "No build-system invocation."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::Current),
            "No build-system invocation."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::FailedSyncCached {
                error: "broken".into()
            }),
            "No build-system invocation."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::Synced { modules: 2 }),
            "Synced build model before check."
        );
        assert_eq!(
            sync_timing_note(&ModelSyncOutcome::SyncFailed {
                error: "broken".into()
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
