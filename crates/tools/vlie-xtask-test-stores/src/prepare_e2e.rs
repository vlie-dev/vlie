// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Populates the pinned Maven cache before an editor runs offline.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::maven_repository::{Maven, installed_maven, run_offline, warm_cache};
use vlie_xtask_core::filesystem::OsFiles;
use vlie_xtask_core::filesystem::effects::FileSystem;

const MODEL_GOALS: &[&str] = &[
    "help:effective-pom",
    "process-test-sources",
    "-Dmaven.main.skip=true",
    "dependency:tree",
    "dependency:list",
];
const GOALS: &[&str] = &[
    "help:effective-pom",
    "dependency:tree",
    "dependency:list",
    "install",
];

const BROKEN: &str = "int broken = \"wrong\";";
const FIXED: &str = "int broken = 1;";

/// Prepare the editor fixture or selected model project for offline Maven.
///
/// # Errors
/// Reports scratch preparation, fixture, Maven, or environment-update errors.
pub fn run(root: &Path, model_project: Option<&Path>) -> Result<()> {
    let e2e = root.join("editors/vscode/test/e2e");
    let cache_hit = std::env::var("VLIE_E2E_CACHE_HIT").as_deref() == Ok("true");
    let github_env = std::env::var_os("GITHUB_ENV").map(PathBuf::from);
    let scratch = tempfile::Builder::new()
        .prefix("vlie-e2e-cache-")
        .tempdir()?;
    prepare(
        &mut OsFiles,
        &mut installed_maven(),
        Preparation {
            e2e: &e2e,
            model_project,
            cache_hit,
            github_env: github_env.as_deref(),
            scratch: scratch.path(),
        },
    )
}

/// Inputs to the Maven fixture preparation workflow.
#[derive(Copy, Clone)]
pub struct Preparation<'a> {
    /// Root of the shared editor fixture tree.
    pub e2e: &'a Path,
    /// An alternative model-only fixture, when requested.
    pub model_project: Option<&'a Path>,
    /// Whether the editor fixture cache is already present.
    pub cache_hit: bool,
    /// The environment file used by later workflow steps, if any.
    pub github_env: Option<&'a Path>,
    /// Fresh scratch directory for the project copy.
    pub scratch: &'a Path,
}

/// Prepare a fixture with the supplied filesystem, Maven runner and cache policy.
///
/// # Errors
/// Returns a fixture, Maven preparation, offline verification or environment error.
pub fn prepare(
    files: &mut dyn FileSystem,
    maven: &mut impl Maven,
    inputs: Preparation<'_>,
) -> Result<()> {
    let project = inputs.scratch.join("maven");
    if let Some(model) = inputs.model_project {
        files.copy_tree(model, &project)?;
        warm_cache(files, maven, &project, MODEL_GOALS)?;
        return run_offline(files, maven, &project, MODEL_GOALS);
    }
    files.copy_tree(&inputs.e2e.join("maven"), &project)?;
    let source = project.join("src/main/java/example/App.java");
    let fixed = files
        .read_text(&source)
        .with_context(|| format!("reading {}", source.display()))?
        .replace(BROKEN, FIXED);
    files
        .write(&source, fixed.as_bytes())
        .with_context(|| format!("writing {}", source.display()))?;
    if !inputs.cache_hit {
        warm_cache(files, maven, &project, GOALS)?;
    }
    run_offline(files, maven, &project, GOALS)?;
    if let Some(file) = inputs.github_env {
        // Applies to the server's own Maven subprocesses as well.
        files
            .append(file, b"MAVEN_ARGS=-o\n")
            .with_context(|| format!("writing {}", file.display()))?;
    }
    Ok(())
}
