// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rules that every workflow and every local action keeps. A new one is
//! checked without being named here.

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result};
use regex::Regex;
use serde_json::Value;

use crate::support::repo_root;

const SETUP_MISE: &str = ".github/actions/setup-mise/action.yml";

/// A workflow or a local action.
struct Definition {
    path: String,
    value: Value,
}

/// A step, with the place to name in a failure.
struct Step<'a> {
    place: String,
    path: &'a str,
    value: &'a Value,
}

impl Step<'_> {
    fn text(&self, key: &str) -> &str {
        self.value[key].as_str().unwrap_or_default()
    }

    fn uses(&self, action: &str) -> bool {
        self.text("uses")
            .split_once('@')
            .is_some_and(|(name, _)| name == action)
    }
}

impl Definition {
    fn steps(&self) -> Vec<Step<'_>> {
        let jobs = self.value["jobs"].as_object().into_iter().flatten();
        let jobs = jobs.map(|(name, job)| (name.as_str(), &job["steps"]));
        jobs.chain([("runs", &self.value["runs"]["steps"])])
            .flat_map(|(job, steps)| {
                let steps = steps.as_array().into_iter().flatten().enumerate();
                steps.map(move |(index, value)| Step {
                    place: format!("{} {job} step {}", self.path, index + 1),
                    path: &self.path,
                    value,
                })
            })
            .collect()
    }

    fn jobs(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.value["jobs"].as_object().into_iter().flatten()
    }
}

fn yaml_files(directory: &Path, found: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "node_modules") {
                yaml_files(&path, found)?;
            }
        } else if path.extension().is_some_and(|extension| extension == "yml") {
            found.push(path.to_str().context("a UTF-8 path")?.to_owned());
        }
    }
    Ok(())
}

fn definitions() -> Result<Vec<Definition>> {
    let root = repo_root()?;
    let mut files = Vec::new();
    for directory in ["workflows", "actions"] {
        yaml_files(&root.join(".github").join(directory), &mut files)?;
    }
    files.sort();
    assert!(files.len() > 30, "only {} files", files.len());
    let prefix = format!("{}/", root.display());
    files
        .into_iter()
        .map(|file| {
            let value = oneyaml::from_str(&fs::read_to_string(&file)?)
                .with_context(|| file.clone())?;
            let path = file.strip_prefix(&prefix).unwrap_or(&file).to_owned();
            Ok(Definition { path, value })
        })
        .collect()
}

/// The commands of a script, with continued lines joined and comments left out.
fn commands(script: &str) -> Vec<String> {
    script
        .replace("\\\n", " ")
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#') && !line.starts_with("echo "))
        .map(str::to_owned)
        .collect()
}

/// Collects what `check` finds in every step, and fails with all of it.
fn every_step(rule: &str, check: impl Fn(&Step<'_>) -> Vec<String>) -> Result<()> {
    let definitions = definitions()?;
    let problems: Vec<_> = definitions
        .iter()
        .flat_map(Definition::steps)
        .flat_map(|step| {
            let found = check(&step);
            found.into_iter().map(move |what| format!("{}: {what}", step.place))
        })
        .collect();
    assert!(problems.is_empty(), "{rule}:\n{}", problems.join("\n"));
    Ok(())
}

/// How long an artifact is kept, in days, by the start of its name.
fn retention(name: &str) -> Option<u64> {
    const KEPT: &[(u64, &[&str])] = &[
        // Read by other jobs of the same run, or of one on the same day.
        (
            1,
            &[
                "nextest-",
                "${{ steps.exact.outputs.name }}",
                "cache-use-",
                "release-binaries-${{ matrix.system }}",
            ],
        ),
        // Between the parts of a release, which can wait for an approval.
        (
            7,
            &[
                "unsigned-", "binary-", "xtask-", "vlie-", "linux-packages-", "debug-binaries",
            ],
        ),
        (
            14,
            &[
                "ci-report", "nightly-", "corpus-", "oracle-", "lsp-", "kotlin-probes-", "memory-",
            ],
        ),
        (90, &["release-report", "verification-"]),
    ];
    KEPT.iter()
        .find(|(_, names)| names.iter().any(|start| name.starts_with(start)))
        .map(|(days, _)| *days)
}

/// Without `overwrite`, a repeated job can't replace what its first attempt
/// uploaded, and fails.
#[test]
fn an_upload_replaces_its_artifact_and_says_how_long_it_is_kept() -> Result<()> {
    every_step("artifact uploads", |step| {
        if !step.uses("actions/upload-artifact") {
            return Vec::new();
        }
        let with = &step.value["with"];
        let mut problems = Vec::new();
        if with["overwrite"] != true {
            problems.push("no `overwrite: true`".to_owned());
        }
        let days = with["retention-days"].as_u64();
        let name = with["name"].as_str().unwrap_or_default();
        match (days, retention(name)) {
            (None, _) => problems.push("no `retention-days`".to_owned()),
            (Some(days), Some(expected)) if days != expected => {
                problems.push(format!("{name} is kept {days} days, not {expected}"));
            }
            _ => {}
        }
        problems
    })
}

#[test]
fn cargo_uses_the_lock_file() -> Result<()> {
    let call = Regex::new(
        r"\bcargo (?:\+\S+ )?(build|test|run|check|clippy|doc|nextest|xtask|fetch|metadata|install|package|publish|deny (?:check|list))\b",
    )?;
    let unlocked = |script: &str| -> Vec<String> {
        commands(script)
            .into_iter()
            .filter(|line| call.is_match(line) && !line.contains("--locked"))
            .collect()
    };
    every_step("cargo without --locked", |step| unlocked(step.text("run")))?;

    let text = fs::read_to_string(repo_root()?.join("mise.toml"))?;
    let config: toml::Table = toml::from_str(&text)?;
    let tasks = config["tasks"].as_table().context("the tasks")?;
    for (name, task) in tasks {
        let run = task.get("run").map(ToString::to_string).unwrap_or_default();
        assert_eq!(unlocked(&run), [""; 0], "mise task {name}");
    }
    Ok(())
}

/// The action gives each install its token and its time limit.
#[test]
fn only_one_action_installs_mise_and_its_tools() -> Result<()> {
    every_step("tools installed without setup-mise", |step| {
        if step.path == SETUP_MISE {
            return Vec::new();
        }
        let mut problems = Vec::new();
        for action in ["jdx/mise-action", "actions/setup-node", "actions/setup-python"] {
            if step.uses(action) {
                problems.push(action.to_owned());
            }
        }
        let install = |line: &String| line.contains("mise install") || line.contains("mise use");
        problems.extend(commands(step.text("run")).into_iter().filter(install));
        problems
    })?;

    let definitions = definitions()?;
    let action = definitions
        .iter()
        .find(|definition| definition.path == SETUP_MISE)
        .context("the action")?;
    let steps = action.steps();
    let install = steps
        .iter()
        .find(|step| step.text("run").contains(" install "))
        .context("the install step")?;
    assert_eq!(
        install.value["env"]["MISE_GITHUB_TOKEN"],
        "${{ github.token }}"
    );
    assert!(install.text("run").contains("tools/attempt.sh"));
    for definition in &definitions {
        let text = definition.value.to_string();
        let tokens = text.matches("MISE_GITHUB_TOKEN").count();
        let expected = usize::from(definition.path == SETUP_MISE);
        assert_eq!(tokens, expected, "{} names the token", definition.path);
    }
    Ok(())
}

#[test]
fn a_workflow_started_by_hand_limits_its_runs() -> Result<()> {
    for definition in definitions()? {
        let on = &definition.value["on"];
        if on.get("workflow_dispatch").is_some() || *on == "workflow_dispatch" {
            let group = &definition.value["concurrency"];
            assert!(!group.is_null(), "{} has no concurrency", definition.path);
        }
    }
    Ok(())
}

#[test]
fn every_job_has_a_time_limit() -> Result<()> {
    for definition in definitions()? {
        for (name, job) in definition.jobs() {
            assert!(
                job["uses"].is_string() || job["timeout-minutes"].is_number(),
                "{} {name} has no timeout-minutes",
                definition.path
            );
        }
    }
    Ok(())
}

#[test]
fn actions_are_pinned_by_commit() -> Result<()> {
    let pinned = Regex::new(r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")?;
    every_step("actions without a commit", |step| {
        let uses = step.text("uses");
        if uses.is_empty() || uses.starts_with("./") || pinned.is_match(uses) {
            return Vec::new();
        }
        vec![uses.to_owned()]
    })
}

/// A file comes through `tools/download.sh` with its checksum, or from the
/// API of GitHub with a token, and an image has a digest.
#[test]
fn downloads_are_pinned_and_limited() -> Result<()> {
    let fetch = Regex::new(r"(?:^|[\s;&|(])(?:curl|wget|Invoke-WebRequest|iwr)\s")?;
    let bounded = Regex::new(
        r"(?:^|[\s;&|(])(?:rustup toolchain install|apt-get (?:update|install)|git fetch|npm ci|docker pull)\b",
    )?;
    let image = Regex::new(r"\bdocker (?:run|pull)\b")?;
    every_step("downloads", |step| {
        commands(step.text("run"))
            .into_iter()
            .filter(|line| {
                fetch.is_match(line)
                    || (bounded.is_match(line) && !line.contains("attempt.sh"))
                    || (image.is_match(line) && !line.contains("@sha256:"))
            })
            .collect()
    })
}

/// What a pull request or a merge group saves, no other run can read, and it
/// counts against the quota of all. The first job of a run saves the two that
/// its later jobs restore.
#[test]
fn only_main_saves_caches() -> Result<()> {
    every_step("caches saved off main", |step| {
        let mut problems = Vec::new();
        let condition = step.text("if");
        let shared = [
            "steps.runner.outputs",
            "steps.jdk.outputs",
            "steps.gold.outputs",
        ];
        if step.uses("actions/cache/save")
            && step.path != ".github/actions/setup-xtask/action.yml"
            && !condition.contains("github.ref == 'refs/heads/main'")
            && !shared.iter().any(|step| condition.contains(step))
        {
            problems.push(format!("saves with the condition `{condition}`"));
        }
        if step.uses("actions/cache") {
            problems.push("restores and saves in one step".to_owned());
        }
        if step.uses("Swatinem/rust-cache") {
            let save = &step.value["with"]["save-if"];
            if !save.to_string().contains("refs/heads/main") {
                problems.push("rust-cache saves everywhere".to_owned());
            }
        }
        problems
    })
}

/// An expression in a script is pasted into it before the shell reads it.
#[test]
fn a_script_holds_no_text_of_the_event() -> Result<()> {
    let text = Regex::new(r"\$\{\{[^}]*(?:github\.event|github\.head_ref|inputs\.)[^}]*\}\}")?;
    every_step("expressions in scripts", |step| {
        let found = text.find_iter(step.text("run"));
        found.map(|found| found.as_str().to_owned()).collect()
    })
}

/// Every archive a lock file names has a checksum.
#[test]
fn locked_tools_have_checksums() -> Result<()> {
    let root = repo_root()?;
    let mut locks = vec![root.join("mise.lock")];
    for parent in ["editors", "tests/toolchains"] {
        for entry in fs::read_dir(root.join(parent))? {
            locks.push(entry?.path().join("mise.lock"));
        }
    }
    let mut checked = 0;
    for lock in locks.iter().filter(|lock| lock.is_file()) {
        let text = fs::read_to_string(lock)?;
        for entry in text.split("\n\n").filter(|entry| entry.contains("\nurl = ")) {
            checked += 1;
            let checksum = entry
                .lines()
                .any(|line| line.starts_with("checksum = \"sha256:") || line.starts_with("checksum = \"sha512:"));
            assert!(checksum, "{}: {entry}", lock.display());
        }
    }
    assert!(checked > 50, "only {checked} archives");
    Ok(())
}
