// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Effective-POM and initial lifecycle model extraction.

use std::path::Path;
use std::process::Command;

use super::build::ModelLifecycle;
use super::pom::{ReactorProject, parse_reactor};
use super::reactor::reactor_poms;
use super::{DEPENDENCY_LIST, NO_BUILD_CACHE, VERIFICATION_SKIPS, maven_run};
use vlie_sync_core::download::{self, DownloadFailure};
use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_core::tool;

struct RemoveOnDrop(std::path::PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A usable reactor and any failure Maven reported while producing it.
pub(super) struct ModelRun {
    pub(super) reactor: Vec<ReactorProject>,
    pub(super) failure: Option<String>,
    /// The downloads the run couldn't make.
    pub(super) downloads: Vec<DownloadFailure>,
}

/// The reactor's modules, in reactor order, from the one Maven run at `root`
/// that reads the model (REQ-9518): `help:effective-pom`, then the plugin
/// executions `lifecycle` calls for without main javac (REQ-9511,
/// REQ-9523), then `dependency:tree` and `dependency:list`,
/// which write each module's dependency tree and then its dependencies with
/// their scope and file to one report. The tree resolves no archive, so it is
/// written for a module whose list fails on an unbuilt reactor sibling. Maven
/// runs every task one module at a time, so a phase that fails on a parent
/// skips the reads of every module below it, and those modules write no
/// report.
///
/// # Errors
///
/// What [`maven_run`] gives, and, when Maven can't describe the reactor, a
/// network failure (REQ-1140) or [`SyncError::MavenFailed`] with the first
/// relevant lines Maven reported (REQ-1142).
pub(super) fn run(
    mvn: &Path,
    root: &Path,
    lifecycle: &ModelLifecycle,
    options: &SyncOptions,
) -> Result<ModelRun, SyncError> {
    let output_path = root.join(".vlie/effective-pom.xml");
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::remove_file(&output_path).ok();
    // Clear any stale per-module dependency reports left by a previously
    // interrupted run so `-DappendOutput=true` never merges stale data.
    for module in reactor_poms(root) {
        let _ = std::fs::remove_file(module.dir.join(DEPENDENCY_LIST));
    }
    let _cleanup = RemoveOnDrop(output_path.clone());
    let mut args = vec![
        "help:effective-pom".to_string(),
        format!("-Doutput={}", output_path.display()),
    ];
    let phase = match lifecycle {
        ModelLifecycle::Generate => {
            // Stop at `process-test-sources` (before `test-compile`), skipping only
            // main javac: test source generators wired to `${maven.test.skip}` still
            // execute, and running before `dependency:list` ensures `generate-sources`
            // runs even when `dependency:list` fails on missing test-jars or zips.
            Some("process-test-sources")
        }
        ModelLifecycle::ResolveSiblings => Some("compile"),
        ModelLifecycle::Skip => None,
    };
    if let Some(phase) = phase {
        args.extend([phase.to_string(), "-Dmaven.main.skip=true".to_string()]);
    }
    args.extend([
        "dependency:tree".to_string(),
        "-Dscope=test".to_string(),
        "-DoutputType=text".to_string(),
        "dependency:list".to_string(),
        "-DappendOutput=true".to_string(),
        "-DincludeScope=test".to_string(),
        "-DoutputAbsoluteArtifactFilename=true".to_string(),
        format!("-DoutputFile={DEPENDENCY_LIST}"),
    ]);
    // `-fn` plus verification-plugin skips: a failing check or plugin on one
    // module must not block downstream modules from generating sources.
    args.extend(VERIFICATION_SKIPS.iter().map(|s| (*s).to_string()));
    args.extend([
        NO_BUILD_CACHE.to_string(),
        "-fn".to_string(),
        "-q".to_string(),
    ]);
    let output = maven_run(&mut Command::new(mvn), &args, root, options)?;
    let xml = std::fs::read_to_string(&output_path).ok();
    drop(_cleanup);
    let projects = xml.as_deref().map(parse_reactor).unwrap_or_default();
    if projects.is_empty() {
        return Err(
            download::failure(BuildTool::Maven, &output, root, options).unwrap_or_else(|| {
                let message = tool::error_lines(BuildTool::Maven, &output);
                let message = if message.trim().is_empty() {
                    "Maven exited without writing a readable effective POM; run `mvn help:effective-pom` in the project root to inspect the Maven error".to_string()
                } else {
                    message
                };
                SyncError::MavenFailed(message)
            }),
        );
    }
    let failure = tool::maven_failure(&output);
    let downloads = if failure.is_some() {
        download::failures(BuildTool::Maven, &output, root, options)
    } else {
        Vec::new()
    };
    for download in &downloads {
        options.report_warn(&format!("Warning: {download}"));
    }
    Ok(ModelRun {
        reactor: projects,
        failure,
        downloads,
    })
}
