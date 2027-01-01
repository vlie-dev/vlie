// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fills the local Maven repository before something builds offline.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

use vlie_xtask_core::process::find_on_path;

/// The project whose plugins the Maven sync tests of `vlie-sync-dispatch` build
/// with.
const SYNC_TEST_PROJECT: &str = "tests/crates/vlie-project-tests/tests/fixtures/maven-processor";

/// What the sync of those tests resolves: the model goals, and the compiler
/// plugin its capture build loads. There is nothing to compile without the
/// tests' processor, so the main compile is skipped.
const SYNC_TEST_GOALS: &[&str] = &[
    "help:effective-pom",
    "test-compile",
    "-Dmaven.main.skip=true",
    "dependency:tree",
    "dependency:list",
];

/// Maven Central rate-limits shared runner addresses. The mirror keeps
/// Central's repository id, so later offline runs accept the artifacts it
/// served.
const MIRROR_SETTINGS: &str = "<settings>
  <mirrors>
    <mirror>
      <id>central</id>
      <mirrorOf>central</mirrorOf>
      <url>https://maven-central.storage-download.googleapis.com/maven2</url>
    </mirror>
  </mirrors>
</settings>
";

/// Runs Maven in a project with the arguments; `false` when Maven fails.
pub trait Maven {
    /// Run Maven in `project` with `args`, returning the process success.
    fn run(&mut self, project: &Path, args: &[String]) -> Result<bool>;
}

pub(crate) struct Installed;

impl Maven for Installed {
    fn run(&mut self, project: &Path, args: &[String]) -> Result<bool> {
        let executable = find_on_path("mvn").context("Maven must be installed via mise")?;
        let status = Command::new(&executable)
            .arg("-B")
            .args(args)
            .current_dir(project)
            .status()
            .with_context(|| format!("starting {}", executable.display()))?;
        Ok(status.success())
    }
}

pub(crate) fn strings(goals: &[&str]) -> Vec<String> {
    goals.iter().map(|goal| (*goal).to_owned()).collect()
}

/// Runs the goals on Central, and on its mirror when Central refuses.
pub fn warm_cache(maven: &mut impl Maven, project: &Path, goals: &[&str]) -> Result<()> {
    if maven.run(project, &strings(goals))? {
        return Ok(());
    }
    let settings = project
        .parent()
        .context("the project has a parent directory")?
        .join("mirror-settings.xml");
    std::fs::write(&settings, MIRROR_SETTINGS)
        .with_context(|| format!("writing {}", settings.display()))?;
    // -U retries the downloads whose failure Maven has cached.
    let mut args = vec![
        "-s".to_owned(),
        settings.display().to_string(),
        "-U".to_owned(),
    ];
    args.extend(strings(goals));
    if !maven.run(project, &args)? {
        bail!("Maven failed on the Central mirror too");
    }
    Ok(())
}

/// Runs the goals offline, which the warmed cache has to allow.
pub fn run_offline(maven: &mut impl Maven, project: &Path, goals: &[&str]) -> Result<()> {
    let mut args = vec!["-o".to_owned()];
    args.extend(strings(goals));
    if !maven.run(project, &args)? {
        bail!("Maven failed offline: the cache is incomplete");
    }
    Ok(())
}

/// Downloads the plugins of the Maven sync tests and proves that they are
/// enough to run offline.
pub fn run(root: &Path) -> Result<()> {
    fill_sync_tests(&mut Installed, root)
}

/// Warm the sync fixture using the supplied Maven execution adapter.
pub fn fill_sync_tests(maven: &mut impl Maven, root: &Path) -> Result<()> {
    let scratch = tempfile::Builder::new()
        .prefix("vlie-maven-repository-")
        .tempdir()?;
    let project = scratch.path().join("maven");
    vlie_xtask_core::filesystem::copy_tree(&root.join(SYNC_TEST_PROJECT), &project)?;
    warm_cache(maven, &project, SYNC_TEST_GOALS)?;
    run_offline(maven, &project, SYNC_TEST_GOALS)
}
