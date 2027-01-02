// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fills the local Maven repository before something builds offline.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use anyhow::{Context, Result, bail};

use vlie_xtask_core::filesystem::OsFiles;
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_core::process::find_on_path;

/// The project whose plugins the Maven sync tests of `vlie-sync-dispatch` build
/// with.
const SYNC_TEST_PROJECT: &str = "tests/crates/vlie-sync-maven-tests/tests/fixtures/maven-processor";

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
    ///
    /// # Errors
    /// Returns an error if Maven cannot be located or started.
    fn run(&mut self, files: &dyn FileSystem, project: &Path, args: &[OsString]) -> Result<bool>;
}

/// Maven command adapter for a selected executable and process runner.
pub struct CommandMaven<Run> {
    executable: Option<PathBuf>,
    execute: Run,
}

impl<Run: FnMut(&mut Command) -> std::io::Result<ExitStatus>> CommandMaven<Run> {
    /// Selects the executable and process effect for batch Maven commands.
    pub fn new(executable: Option<PathBuf>, execute: Run) -> Self {
        Self {
            executable,
            execute,
        }
    }
}

impl<Run: FnMut(&mut Command) -> std::io::Result<ExitStatus>> Maven for CommandMaven<Run> {
    fn run(&mut self, _: &dyn FileSystem, project: &Path, args: &[OsString]) -> Result<bool> {
        let executable = self
            .executable
            .as_deref()
            .context("Maven must be installed via mise")?;
        let mut command = Command::new(executable);
        command.arg("-B").args(args).current_dir(project);
        let status = (self.execute)(&mut command)
            .with_context(|| format!("starting {}", executable.display()))?;
        Ok(status.success())
    }
}

pub(crate) fn installed_maven() -> impl Maven {
    CommandMaven::new(find_on_path("mvn"), |command| command.status())
}

fn strings(goals: &[&str]) -> Vec<OsString> {
    goals.iter().map(|goal| OsString::from(*goal)).collect()
}

/// Runs the goals on Central, and on its mirror when Central refuses.
///
/// # Errors
/// Reports a process or settings-write error, or a failed mirror build.
pub fn warm_cache(
    files: &mut dyn FileSystem,
    maven: &mut impl Maven,
    project: &Path,
    goals: &[&str],
) -> Result<()> {
    if maven.run(files, project, &strings(goals))? {
        return Ok(());
    }
    let settings = project
        .parent()
        .context("the project has a parent directory")?
        .join("mirror-settings.xml");
    files
        .write(&settings, MIRROR_SETTINGS.as_bytes())
        .with_context(|| format!("writing {}", settings.display()))?;
    // -U retries the downloads whose failure Maven has cached.
    let mut args = vec![
        OsString::from("-s"),
        settings.into_os_string(),
        OsString::from("-U"),
    ];
    args.extend(strings(goals));
    if !maven.run(files, project, &args)? {
        bail!("Maven failed on the Central mirror too");
    }
    Ok(())
}

/// Runs the goals offline, which the warmed cache has to allow.
///
/// # Errors
/// Reports a process error or incomplete offline cache.
pub fn run_offline(
    files: &dyn FileSystem,
    maven: &mut impl Maven,
    project: &Path,
    goals: &[&str],
) -> Result<()> {
    let mut args = vec![OsString::from("-o")];
    args.extend(strings(goals));
    if !maven.run(files, project, &args)? {
        bail!("Maven failed offline: the cache is incomplete");
    }
    Ok(())
}

/// Downloads the plugins of the Maven sync tests and proves that they are
/// enough to run offline.
///
/// # Errors
/// Reports scratch preparation, download, or offline verification errors.
pub fn run(root: &Path) -> Result<()> {
    let scratch = tempfile::Builder::new()
        .prefix("vlie-maven-repository-")
        .tempdir()?;
    fill_sync_tests(&mut OsFiles, &mut installed_maven(), root, scratch.path())
}

/// Warm the sync fixture using the supplied Maven execution adapter.
///
/// # Errors
/// Reports fixture-copy, download, or offline verification errors.
pub fn fill_sync_tests(
    files: &mut dyn FileSystem,
    maven: &mut impl Maven,
    root: &Path,
    scratch: &Path,
) -> Result<()> {
    let project = scratch.join("maven");
    files.copy_tree(&root.join(SYNC_TEST_PROJECT), &project)?;
    warm_cache(files, maven, &project, SYNC_TEST_GOALS)?;
    run_offline(files, maven, &project, SYNC_TEST_GOALS)
}
