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
pub(crate) trait Maven {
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
pub(crate) fn warm_cache(maven: &mut impl Maven, project: &Path, goals: &[&str]) -> Result<()> {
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
pub(crate) fn run_offline(maven: &mut impl Maven, project: &Path, goals: &[&str]) -> Result<()> {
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

fn fill_sync_tests(maven: &mut impl Maven, root: &Path) -> Result<()> {
    let scratch = tempfile::Builder::new()
        .prefix("vlie-maven-repository-")
        .tempdir()?;
    let project = scratch.path().join("maven");
    vlie_xtask_core::filesystem::copy_tree(&root.join(SYNC_TEST_PROJECT), &project)?;
    warm_cache(maven, &project, SYNC_TEST_GOALS)?;
    run_offline(maven, &project, SYNC_TEST_GOALS)
}

/// A Maven that answers each run from a script and records its calls.
#[cfg(test)]
pub(crate) struct Scripted {
    pub(crate) answers: Vec<bool>,
    pub(crate) calls: Vec<(std::path::PathBuf, Vec<String>)>,
    pub(crate) sources: Vec<String>,
}

#[cfg(test)]
impl Scripted {
    pub(crate) fn new(answers: &[bool]) -> Self {
        Self {
            answers: answers.iter().rev().copied().collect(),
            calls: Vec::new(),
            sources: Vec::new(),
        }
    }
}

#[cfg(test)]
impl Maven for Scripted {
    fn run(&mut self, project: &Path, args: &[String]) -> Result<bool> {
        self.calls.push((project.to_path_buf(), args.to_vec()));
        if let Ok(source) = std::fs::read_to_string(project.join("src/main/java/example/App.java"))
        {
            self.sources.push(source);
        }
        self.answers.pop().context("a scripted answer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CACHE_GOALS: &[&str] = &["help:effective-pom", "install"];

    #[test]
    fn cache_falls_back_to_the_central_mirror() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("maven");
        let mut maven = Scripted::new(&[false, true]);
        warm_cache(&mut maven, &project, CACHE_GOALS).unwrap();
        let settings = directory.path().join("mirror-settings.xml");
        assert_eq!(maven.calls[0], (project.clone(), strings(CACHE_GOALS)));
        let mut mirrored = vec![
            "-s".to_owned(),
            settings.display().to_string(),
            "-U".to_owned(),
        ];
        mirrored.extend(strings(CACHE_GOALS));
        assert_eq!(maven.calls[1], (project.clone(), mirrored));
        let settings_text = std::fs::read_to_string(&settings).unwrap();
        assert!(settings_text.contains("<mirrorOf>central</mirrorOf>"));
        assert!(settings_text.contains("maven-central.storage-download.googleapis.com"));
        // A failure on the mirror too still fails the job.
        let mut failing = Scripted::new(&[false, false]);
        assert!(warm_cache(&mut failing, &project, CACHE_GOALS).is_err());
    }

    #[test]
    fn a_warm_cache_makes_no_mirror_request() {
        let directory = tempfile::tempdir().unwrap();
        let mut maven = Scripted::new(&[true]);
        warm_cache(&mut maven, &directory.path().join("maven"), CACHE_GOALS).unwrap();
        assert_eq!(maven.calls.len(), 1);
        assert!(!directory.path().join("mirror-settings.xml").exists());
    }

    #[test]
    fn the_sync_test_plugins_are_downloaded_and_then_proved_offline() {
        let root = vlie_xtask_core::workspace::workspace_root().unwrap();
        let mut maven = Scripted::new(&[true, true]);
        fill_sync_tests(&mut maven, &root).unwrap();
        assert_eq!(maven.calls[0].1, strings(SYNC_TEST_GOALS));
        assert_eq!(maven.calls[1].1[0], "-o");
        assert_eq!(&maven.calls[1].1[1..], strings(SYNC_TEST_GOALS));
    }
}
