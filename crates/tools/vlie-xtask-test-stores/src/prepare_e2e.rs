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

pub fn run(root: &Path, model_project: Option<&Path>) -> Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maven_repository::{Scripted, strings};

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
