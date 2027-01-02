// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Gradle run says about its own failure: the diagnostic text of the
//! model it wrote, hidden of credentials, the downloads it couldn't make, and
//! the root build's entry in the model that records both.

use std::borrow::Cow;
use std::path::Path;
use vlie_core::ProcessOutput;

use serde_json::Value;

use vlie_sync_core::config::{FailedBuild, ProjectConfig};
use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_core::{DownloadFailure, download, tool};

/// Hides the credentials in the errors the init script wrote into the raw
/// model at `path`, which holds what Gradle's exceptions said: the process
/// runner never saw that text. The file is rewritten, so that neither the
/// model read from it nor one a later sync recovers holds a credential.
///
/// # Errors
///
/// When the file holds a credential and can't be rewritten.
pub(super) fn sanitize_raw_model(path: &Path, options: &SyncOptions) -> Result<(), SyncError> {
    let Ok(text) = std::fs::read(path) else {
        return Ok(());
    };
    // A file that doesn't parse is removed by whatever reads it.
    let Ok(mut model) = serde_json::from_slice::<Value>(&text) else {
        return Ok(());
    };
    let mut hidden_any = false;
    let builds = model.get_mut("failed_builds").and_then(Value::as_array_mut);
    for build in builds.into_iter().flatten() {
        if let Some(Value::String(error)) = build.get_mut("error")
            && let Cow::Owned(hidden) = options.redactor().redact(error)
        {
            *error = hidden;
            hidden_any = true;
        }
    }
    if hidden_any {
        let written = serde_json::to_vec_pretty(&model).map_err(std::io::Error::from)?;
        std::fs::write(path, written)?;
    }
    Ok(())
}

/// The downloads `output` of a run that wrote a model couldn't make, each
/// warned about. A download can fail a build, or only drop a jar from a
/// lenient resolution, whose causes the init script prints.
pub(super) fn downloads(
    output: &ProcessOutput,
    root: &Path,
    options: &SyncOptions,
) -> Vec<DownloadFailure> {
    let dropped = String::from_utf8_lossy(&output.stderr).contains("vlie-cause: ");
    if output.success && !dropped {
        return Vec::new();
    }
    let failures = download::failures(BuildTool::Gradle, output, root, options);
    for failure in &failures {
        options.report_warn(&format!("Warning: {failure}"));
    }
    failures
}

/// The error of a run that gave no model.
pub(super) fn no_model(output: &ProcessOutput, root: &Path, options: &SyncOptions) -> SyncError {
    download::failure(BuildTool::Gradle, output, root, options)
        .unwrap_or_else(|| SyncError::GradleFailed(model_error_lines(output)))
}

fn model_error_lines(output: &ProcessOutput) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if let Some(start) = stderr.find("Dependency verification failed") {
        return stderr[start..]
            .lines()
            .take(20)
            .collect::<Vec<_>>()
            .join("\n");
    }
    tool::error_lines(BuildTool::Gradle, output)
}

/// The root build's entry in `raw`, made when it has none.
fn root_entry(raw: &mut ProjectConfig) -> Option<&mut FailedBuild> {
    let at = raw.failed_builds.iter().position(|build| build.path == ".");
    let at = at.unwrap_or_else(|| {
        raw.failed_builds.insert(
            0,
            FailedBuild {
                path: ".".into(),
                error: String::new(),
                unresolved_only: true,
                downloads: Vec::new(),
            },
        );
        0
    });
    raw.failed_builds.get_mut(at)
}

/// Records why the root build did not finish in `raw`'s entry for it. The
/// init script's own entry, which names what lenient resolution left out,
/// is the same build's, so both causes share one entry: the exit or
/// interruption first, then the unresolved dependencies.
pub(super) fn record_root_failure(raw: &mut ProjectConfig, error: String) {
    if let Some(root) = root_entry(raw) {
        root.error = if root.error.is_empty() {
            error
        } else {
            format!("{error}\n{}", root.error)
        };
        root.unresolved_only = false;
    }
}

/// Keeps the failed downloads in the model, for whoever reads it to show.
pub(super) fn record_downloads(raw: &mut ProjectConfig, downloads: Vec<DownloadFailure>) {
    if !downloads.is_empty()
        && let Some(root) = root_entry(raw)
    {
        root.downloads = downloads;
    }
}
