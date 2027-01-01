// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Populates the pinned Maven cache before an editor runs offline.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::maven_repository::{Installed, Maven, run_offline, warm_cache};
use vlie_xtask_core::filesystem::copy_tree;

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
pub fn run(root: &Path, model_project: Option<&Path>) -> Result<()> {
    let e2e = root.join("editors/vscode/test/e2e");
    let cache_hit = std::env::var("VLIE_E2E_CACHE_HIT").as_deref() == Ok("true");
    let github_env = std::env::var_os("GITHUB_ENV").map(PathBuf::from);
    prepare(&mut Installed, &e2e, model_project, cache_hit, github_env)
}

/// Prepare a fixture with the supplied Maven command runner and cache policy.
pub fn prepare(
    maven: &mut impl Maven,
    e2e: &Path,
    model_project: Option<&Path>,
    cache_hit: bool,
    github_env: Option<PathBuf>,
) -> Result<()> {
    let scratch = tempfile::Builder::new()
        .prefix("vlie-e2e-cache-")
        .tempdir()?;
    let project = scratch.path().join("maven");
    if let Some(model) = model_project {
        copy_tree(model, &project)?;
        warm_cache(maven, &project, MODEL_GOALS)?;
        return run_offline(maven, &project, MODEL_GOALS);
    }
    copy_tree(&e2e.join("maven"), &project)?;
    let source = project.join("src/main/java/example/App.java");
    std::fs::write(
        &source,
        std::fs::read_to_string(&source)
            .with_context(|| format!("reading {}", source.display()))?
            .replace(BROKEN, FIXED),
    )
    .with_context(|| format!("writing {}", source.display()))?;
    if !cache_hit {
        warm_cache(maven, &project, GOALS)?;
    }
    // Prove the warmed cache can do the same operations without a network.
    run_offline(maven, &project, GOALS)?;
    // MAVEN_ARGS applies to the server's own Maven subprocesses as well.
    if let Some(file) = github_env {
        use std::io::Write as _;
        let mut env = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&file)
            .with_context(|| format!("opening {}", file.display()))?;
        env.write_all(b"MAVEN_ARGS=-o\n")?;
    }
    Ok(())
}
