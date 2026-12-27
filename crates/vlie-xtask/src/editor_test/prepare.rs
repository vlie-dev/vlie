// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Populates the pinned Maven cache before an editor runs offline.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use super::{copy_tree, find_on_path, read};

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

const BROKEN: &str = "int broken = \"wrong\";";
const FIXED: &str = "int broken = 1;";

/// Runs Maven in a project with the arguments; `false` when Maven fails.
trait Maven {
    fn run(&mut self, project: &Path, args: &[String]) -> Result<bool>;
}

struct Installed;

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

fn strings(goals: &[&str]) -> Vec<String> {
    goals.iter().map(|goal| (*goal).to_owned()).collect()
}

/// Runs the goals on Central, and on its mirror when Central refuses.
fn warm_cache(maven: &mut impl Maven, project: &Path, goals: &[&str]) -> Result<()> {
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
fn run_offline(maven: &mut impl Maven, project: &Path, goals: &[&str]) -> Result<()> {
    let mut args = vec!["-o".to_owned()];
    args.extend(strings(goals));
    if !maven.run(project, &args)? {
        bail!("Maven failed offline: the cache is incomplete");
    }
    Ok(())
}

pub(super) fn run(root: &Path, model_project: Option<&Path>) -> Result<()> {
    let e2e = root.join("editors/vscode/test/e2e");
    let cache_hit = std::env::var("VLIE_E2E_CACHE_HIT").as_deref() == Ok("true");
    let github_env = std::env::var_os("GITHUB_ENV").map(PathBuf::from);
    prepare(&mut Installed, &e2e, model_project, cache_hit, github_env)
}

fn prepare(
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
    std::fs::write(&source, read(&source)?.replace(BROKEN, FIXED))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A Maven that answers each run from a script and records its calls.
    struct Scripted {
        answers: Vec<bool>,
        calls: Vec<(PathBuf, Vec<String>)>,
        sources: Vec<String>,
    }

    impl Scripted {
        fn new(answers: &[bool]) -> Self {
            Self {
                answers: answers.iter().rev().copied().collect(),
                calls: Vec::new(),
                sources: Vec::new(),
            }
        }
    }

    impl Maven for Scripted {
        fn run(&mut self, project: &Path, args: &[String]) -> Result<bool> {
            self.calls.push((project.to_path_buf(), args.to_vec()));
            if let Ok(source) =
                std::fs::read_to_string(project.join("src/main/java/example/App.java"))
            {
                self.sources.push(source);
            }
            Ok(self.answers.pop().expect("a scripted answer"))
        }
    }

    #[test]
    fn cache_falls_back_to_the_central_mirror() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("maven");
        let mut maven = Scripted::new(&[false, true]);
        warm_cache(&mut maven, &project, GOALS).unwrap();
        let settings = directory.path().join("mirror-settings.xml");
        assert_eq!(maven.calls[0], (project.clone(), strings(GOALS)));
        let mut mirrored = vec![
            "-s".to_owned(),
            settings.display().to_string(),
            "-U".to_owned(),
        ];
        mirrored.extend(strings(GOALS));
        assert_eq!(maven.calls[1], (project.clone(), mirrored));
        assert!(
            std::fs::read_to_string(&settings)
                .unwrap()
                .contains("<mirrorOf>central</mirrorOf>")
        );
        // A failure on the mirror too still fails the job.
        let mut failing = Scripted::new(&[false, false]);
        assert!(warm_cache(&mut failing, &project, GOALS).is_err());
    }

    #[test]
    fn the_model_cache_retries_using_the_mirror() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("maven");
        let mut maven = Scripted::new(&[false, true]);
        warm_cache(&mut maven, &project, MODEL_GOALS).unwrap();
        let settings = directory.path().join("mirror-settings.xml");
        assert!(
            std::fs::read_to_string(settings)
                .unwrap()
                .contains("maven-central.storage-download.googleapis.com")
        );
        assert_eq!(maven.calls[0].1, strings(MODEL_GOALS));
        assert_eq!(maven.calls[1].1[0], "-s");
        assert_eq!(maven.calls[1].1[2], "-U");
        assert_eq!(&maven.calls[1].1[3..], strings(MODEL_GOALS));
    }

    #[test]
    fn a_warm_cache_makes_no_mirror_request() {
        let directory = tempfile::tempdir().unwrap();
        let mut maven = Scripted::new(&[true]);
        warm_cache(&mut maven, &directory.path().join("maven"), GOALS).unwrap();
        assert_eq!(maven.calls.len(), 1);
        assert!(!directory.path().join("mirror-settings.xml").exists());
    }

    fn e2e_fixture() -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("maven/src/main/java/example");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("App.java"),
            format!("class App {{ {BROKEN} }}\n"),
        )
        .unwrap();
        directory
    }

    #[test]
    fn the_model_project_is_warmed_and_then_run_offline() {
        let model = e2e_fixture();
        let mut maven = Scripted::new(&[true, true]);
        let project = model.path().join("maven");
        prepare(&mut maven, model.path(), Some(&project), false, None).unwrap();
        assert_eq!(maven.calls[0].1, strings(MODEL_GOALS));
        assert_eq!(maven.calls[1].1[0], "-o");
        assert_eq!(&maven.calls[1].1[1..], strings(MODEL_GOALS));
    }

    #[test]
    fn the_project_is_fixed_warmed_and_run_offline_and_sets_maven_args() {
        let e2e = e2e_fixture();
        let github_env = e2e.path().join("github-env");
        let mut maven = Scripted::new(&[true, true]);
        prepare(
            &mut maven,
            e2e.path(),
            None,
            false,
            Some(github_env.clone()),
        )
        .unwrap();
        assert_eq!(maven.calls.len(), 2);
        assert_eq!(maven.calls[0].1, strings(GOALS));
        assert_eq!(maven.calls[1].1[0], "-o");
        assert_eq!(&maven.calls[1].1[1..], strings(GOALS));
        assert_eq!(
            std::fs::read_to_string(github_env).unwrap(),
            "MAVEN_ARGS=-o\n"
        );
        // Maven saw the fixed source, and the fixture keeps its defect.
        assert!(maven.sources.iter().all(|source| source.contains(FIXED)));
        let original = e2e.path().join("maven/src/main/java/example/App.java");
        assert!(std::fs::read_to_string(original).unwrap().contains(BROKEN));
    }

    #[test]
    fn a_cache_hit_skips_the_warm_up() {
        let e2e = e2e_fixture();
        let mut maven = Scripted::new(&[true]);
        prepare(&mut maven, e2e.path(), None, true, None).unwrap();
        assert_eq!(maven.calls.len(), 1);
        assert_eq!(maven.calls[0].1[0], "-o");
    }

    #[test]
    fn an_incomplete_cache_fails_the_offline_run() {
        let e2e = e2e_fixture();
        let mut maven = Scripted::new(&[true, false]);
        let error = prepare(&mut maven, e2e.path(), None, false, None).unwrap_err();
        assert!(error.to_string().contains("offline"));
    }
}
