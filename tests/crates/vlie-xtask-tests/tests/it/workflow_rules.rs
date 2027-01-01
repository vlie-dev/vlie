// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rules that every workflow and every local action keeps. A new one is
//! checked without being named here.

use std::collections::{BTreeMap, BTreeSet};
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
            let value =
                oneyaml::from_str(&fs::read_to_string(&file)?).with_context(|| file.clone())?;
            let path = file.strip_prefix(&prefix).unwrap_or(&file).to_owned();
            Ok(Definition { path, value })
        })
        .collect()
}

/// A composite action receives configuration through inputs from its caller.
/// GitHub rejects the action before any of its steps run if it uses an
/// unavailable context, even when the caller uses continue-on-error.
#[test]
fn composite_actions_use_only_available_contexts() -> Result<()> {
    let expression = Regex::new(r"\$\{\{([^}]*)\}\}")?;
    let unavailable = Regex::new(r"(?i)(?:^|[^.\w])(?:vars|secrets)\b")?;
    let mut problems = Vec::new();
    for definition in definitions()? {
        if definition.value["runs"]["using"] != "composite" {
            continue;
        }
        let text = definition.value.to_string();
        for captures in expression.captures_iter(&text) {
            if unavailable.is_match(&captures[1]) {
                problems.push(format!("{}: {}", definition.path, &captures[0]));
            }
        }
        for step in definition.steps() {
            let condition = step.text("if");
            if !condition.contains("${{") && unavailable.is_match(condition) {
                problems.push(format!("{}: {condition}", step.place));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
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
            found
                .into_iter()
                .map(move |what| format!("{}: {what}", step.place))
        })
        .collect();
    assert!(problems.is_empty(), "{rule}:\n{}", problems.join("\n"));
    Ok(())
}

/// A script, with the place to name in a failure.
struct Script {
    place: String,
    /// The file that holds it, from the root of the repository.
    path: String,
    text: String,
}

/// Every script of the automation: the steps, each command of a `mise` task,
/// and the files in `tools/`.
fn scripts() -> Result<Vec<Script>> {
    let root = repo_root()?;
    let mut scripts = Vec::new();
    for definition in definitions()? {
        for step in definition.steps() {
            scripts.push(Script {
                text: step.text("run").to_owned(),
                path: definition.path.clone(),
                place: step.place,
            });
        }
    }
    let mut configurations = vec!["mise.toml".to_owned(), "grammars/mise.toml".to_owned()];
    for parent in ["editors", "tests/toolchains"] {
        for entry in fs::read_dir(root.join(parent))? {
            let name = entry?.file_name();
            configurations.push(format!("{parent}/{}/mise.toml", name.to_string_lossy()));
        }
    }
    configurations.sort();
    for path in configurations {
        let Ok(text) = fs::read_to_string(root.join(&path)) else {
            continue;
        };
        let configuration: toml::Table = toml::from_str(&text).with_context(|| path.clone())?;
        let tasks = configuration.get("tasks").and_then(toml::Value::as_table);
        for (name, task) in tasks.into_iter().flatten() {
            let commands = ["run", "run_windows"]
                .into_iter()
                .filter_map(|key| task.get(key));
            for command in commands.flat_map(task_commands) {
                scripts.push(Script {
                    place: format!("{path} task {name}"),
                    path: path.clone(),
                    text: command.to_owned(),
                });
            }
        }
    }
    for entry in fs::read_dir(root.join("tools"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "sh") {
            let name = path.file_name().context("a script")?.to_string_lossy();
            let name = format!("tools/{name}");
            scripts.push(Script {
                place: name.clone(),
                path: name,
                text: fs::read_to_string(&path)?,
            });
        }
    }
    Ok(scripts)
}

/// The commands of a task: its `run` is one or a list of them.
fn task_commands(run: &toml::Value) -> Vec<&str> {
    match run {
        toml::Value::Array(commands) => commands.iter().flat_map(task_commands).collect(),
        command => command.as_str().into_iter().collect(),
    }
}

/// Collects the commands that `breaks` a rule, and fails with all of them.
fn every_command(rule: &str, breaks: impl Fn(&Script, &str) -> bool) -> Result<()> {
    let mut problems = Vec::new();
    for script in scripts()? {
        for command in commands(&script.text) {
            if breaks(&script, &command) {
                problems.push(format!("{}: {command}", script.place));
            }
        }
    }
    assert!(problems.is_empty(), "{rule}:\n{}", problems.join("\n"));
    Ok(())
}

/// How long an artifact may be kept, in days, by the start of its name.
fn retention(name: &str) -> Option<&'static [u64]> {
    const KEPT: &[(&[u64], &[&str])] = &[
        // Read by other jobs of the same run, or of one on the same day.
        (
            &[1],
            &[
                "${{ steps.exact.outputs.name }}",
                "cache-use-",
                "compiler-subjects",
                "compiler-cache-delta-v1-",
                "${{ steps.delta.outputs.name }}",
                "release-binaries-",
            ],
        ),
        // Between the parts of a release, which can wait for an approval.
        (
            &[7],
            &[
                "binary-",
                "coverage-part-",
                "${{ matrix.part }}",
                "coverage-plan",
                "build-info",
                "debug-binaries",
                "linux-packages",
                "pgo-compare",
                "server-archives",
                "unsigned-",
                "vlie-",
                "vscode-packages",
                "windows-binaries",
                "xtask-",
                // The whole distribution of a release or its preparation.
                "${{ steps.bundle.outputs.artifact }}",
            ],
        ),
        (
            &[14],
            &[
                "ci-report",
                "corpus-",
                "coverage-group-",
                "coverage-report",
                "fuzz-crash-",
                "kotlin-probes-",
                "lsp-",
                "memory-",
                "nightly-",
                "oracle-",
            ],
        ),
        // The reports that later runs compare with.
        (
            &[90],
            &["${{ inputs.keep }}", "release-report", "verification-"],
        ),
        // A night, and a release.
        (
            &[14, 90],
            &[
                "first-use-timings",
                "first-use-checks",
                "${{ inputs.checks-only && 'first-use-checks'",
            ],
        ),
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
            (_, None) => problems.push(format!("{name} has no place in `retention`")),
            (Some(days), Some(expected)) if !expected.contains(&days) => {
                problems.push(format!("{name} is kept {days} days, not {expected:?}"));
            }
            _ => {}
        }
        problems
    })?;
    // The compiler objects use the same artifact policy as other uploads.
    let upload = ".github/actions/save-compiler-cache/action.yml";
    let action: Value = oneyaml::from_str(&fs::read_to_string(repo_root()?.join(upload))?)?;
    let uploads = action["runs"]["steps"]
        .as_array()
        .context("cache delta steps")?;
    let delta = uploads
        .iter()
        .find(|step| step["with"]["name"] == "${{ steps.delta.outputs.name }}")
        .context("compiler cache delta upload")?;
    assert!(
        delta["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with("actions/upload-artifact@"))
    );
    assert_eq!(delta["with"]["name"], "${{ steps.delta.outputs.name }}");
    assert_eq!(delta["with"]["retention-days"], 1);
    assert_eq!(delta["with"]["overwrite"], true);
    Ok(())
}

#[test]
fn cargo_uses_the_lock_file() -> Result<()> {
    let call = Regex::new(
        r"\bcargo (?:\+\S+ )?(build|test|run|check|clippy|doc|nextest|xtask|fetch|metadata|install|package|publish|deny (?:check|fetch|list))\b",
    )?;
    every_command("cargo without --locked", |_, command| {
        // Each call of a line needs its own.
        let starts: Vec<_> = call.find_iter(command).map(|call| call.start()).collect();
        let ends = starts.iter().skip(1).copied().chain([command.len()]);
        starts
            .iter()
            .zip(ends)
            .any(|(start, end)| !command[*start..end].contains("--locked"))
    })
}

/// A command naming a test target must keep following it when its package
/// is divided. Cargo only rejects missing targets when their workflow runs.
#[test]
fn cargo_test_commands_name_existing_packages_and_targets() -> Result<()> {
    use vlie_xtask_verify::verify::graph::WorkspaceGraph;

    let root = repo_root()?;
    let graph = WorkspaceGraph::load(&root)?;
    let package = Regex::new(r"(?:^|\s)(?:-p|--package)(?:=|\s+)([a-zA-Z0-9_-]+)\b")?;
    let target = Regex::new(r"(?:^|\s)--test(?:=|\s+)([a-zA-Z0-9_-]+)\b")?;
    let command = Regex::new(r"\bcargo (?:\+\S+ )?(?:test|check|nextest (?:run|list|archive))\b")?;
    every_command(
        "cargo names a missing test package or target",
        |_, script| {
            if !command.is_match(script) {
                return false;
            }
            // Arguments after `--` are test filters, never Cargo targets.
            let cargo = script.split(" -- ").next().unwrap_or(script);
            let targets: Vec<_> = target
                .captures_iter(cargo)
                .map(|name| name[1].to_owned())
                .collect();
            package.captures_iter(cargo).any(|name| {
                let name = &name[1];
                !graph.all_packages.contains(name)
                    || targets.iter().any(|target| {
                        !graph
                            .integration_targets
                            .get(name)
                            .is_some_and(|targets| targets.contains(target))
                    })
            })
        },
    )
}

/// The action gives each install its token and its time limit.
#[test]
fn only_one_action_installs_mise_and_its_tools() -> Result<()> {
    every_step("tools installed without setup-mise", |step| {
        if step.path == SETUP_MISE {
            return Vec::new();
        }
        let mut problems = Vec::new();
        for action in [
            "jdx/mise-action",
            "actions/setup-node",
            "actions/setup-python",
        ] {
            if step.uses(action) {
                problems.push(action.to_owned());
            }
        }
        problems
    })?;
    let install = Regex::new(r"\bmise (?:-\S+ (?:\S+ )?)*(?:install|use|upgrade)\b")?;
    every_command("tools installed without setup-mise", |script, command| {
        script.path != SETUP_MISE && install.is_match(command)
    })?;

    let definitions = definitions()?;
    let action = definitions
        .iter()
        .find(|definition| definition.path == SETUP_MISE)
        .context("the action")?;
    let steps = action.steps();
    // One checksum for each kind of runner that a job can have.
    let mise = steps
        .iter()
        .find(|step| step.uses("jdx/mise-action"))
        .context("mise")?;
    let sums = mise.value["with"]["sha256"]
        .as_str()
        .context("the checksums")?;
    let sum = Regex::new(r#""((?:Linux|macOS|Windows)-(?:X64|ARM64))": "([0-9a-f]{64})""#)?;
    let sums: BTreeMap<_, _> = sum
        .captures_iter(sums)
        .map(|found| (found[2].to_owned(), found[1].to_owned()))
        .collect();
    let systems: BTreeSet<_> = sums.values().collect();
    assert_eq!((sums.len(), systems.len()), (6, 6), "{sums:?}");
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

/// mise builds a `cargo:` tool with Rust and `sccache`, and an `npm:` one with
/// Node.js. It refuses to install the tool before those, as `mise.toml`
/// configures them. A job that no pull request starts would fail only later.
#[test]
fn a_tool_is_installed_after_what_builds_it() -> Result<()> {
    fn lists<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    match value.as_str() {
                        Some(tools) if key == "tools" => found.push(tools),
                        _ => lists(value, found),
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| lists(item, found)),
            _ => {}
        }
    }
    fn missing(tools: &str) -> Vec<String> {
        let tools: Vec<_> = tools.split_whitespace().collect();
        let mut missing = Vec::new();
        for (index, tool) in tools.iter().enumerate() {
            let builders: &[&str] = match tool.split_once(':') {
                Some(("cargo", _)) => &["rust", "sccache"],
                Some(("npm", _)) => &["node"],
                _ => &[],
            };
            for builder in builders {
                if !tools[..index].contains(builder) {
                    missing.push(format!("{tool} needs {builder} before it"));
                }
            }
        }
        missing
    }
    assert_eq!(missing("rust sccache cargo:a node npm:b java"), [""; 0]);
    assert_eq!(
        missing("rust cargo:a sccache"),
        ["cargo:a needs sccache before it"]
    );
    assert_eq!(missing("npm:b node"), ["npm:b needs node before it"]);

    let mut problems = Vec::new();
    let mut built = 0;
    for definition in definitions()? {
        let mut found = Vec::new();
        lists(&definition.value, &mut found);
        for tools in found {
            built += tools.matches("cargo:").count() + tools.matches("npm:").count();
            let missing = missing(tools).into_iter();
            problems.extend(missing.map(|what| format!("{}: {what}", definition.path)));
        }
    }
    assert!(built > 1, "the scan finds the tools that mise builds");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// GitHub lists the workflows by name, so the start of a name puts those of one
/// kind together. The three pipelines come under their own names.
#[test]
fn a_workflow_is_named_after_its_group() -> Result<()> {
    const GROUPS: &[&str] = &[
        "Build",
        "Check",
        "Editor",
        "Maintenance",
        "Performance",
        "Release 1",
        "Release 2",
        "Release part",
        "Test",
    ];
    let own_name = Regex::new(r"github\.workflow == '([^']*)'")?;
    let mut names = BTreeSet::new();
    for definition in definitions()? {
        if !definition.path.starts_with(".github/workflows/") {
            continue;
        }
        let name = definition.value["name"].as_str().context("a name")?;
        let group = name.split_once(": ").map(|(group, _)| group);
        assert!(
            ["CI", "Nightly"].contains(&name) || group.is_some_and(|group| GROUPS.contains(&group)),
            "{} is named {name}, which starts with no group",
            definition.path
        );
        assert!(
            names.insert(name.to_owned()),
            "two workflows are named {name}"
        );
        // It tells a run of its own from a called one, and compares nothing
        // after a rename.
        let text = definition.value.to_string();
        for found in own_name.captures_iter(&text) {
            assert_eq!(&found[1], name, "{}", definition.path);
        }
    }
    Ok(())
}

/// GitHub shows a job of a called workflow as `<caller> / <job>`.
#[test]
fn a_job_has_a_name_that_reads_well_behind_its_caller() -> Result<()> {
    let definitions = definitions()?;
    let mut pipelines: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    for definition in &definitions {
        let mut names = BTreeSet::new();
        for (id, job) in definition.jobs() {
            let place = format!("{} {id}", definition.path);
            let name = job["name"]
                .as_str()
                .with_context(|| format!("{place} has no name"))?;
            assert!(names.insert(name), "{place}: two jobs are named {name}");
            let Some(called) = job["uses"].as_str() else {
                continue;
            };
            let callee = definitions
                .iter()
                .find(|callee| called.ends_with(&callee.path))
                .with_context(|| format!("{place} calls {called}"))?;
            for (id, job) in callee.jobs() {
                let inner = job["name"].as_str().unwrap_or_default();
                let repeats = inner.to_lowercase().starts_with(&name.to_lowercase());
                assert!(
                    !repeats || job["uses"].is_string(),
                    "{} {id}: {name} / {inner}",
                    callee.path
                );
            }
            // The same logical part has the same name in CI and at night.
            // One reusable workflow may serve several distinct parts.
            let pipeline = ["ci.yml", "nightly.yml"]
                .iter()
                .any(|file| definition.path.ends_with(&format!("/{file}")));
            if pipeline {
                let known = *pipelines.entry((called, id)).or_insert(name);
                assert_eq!(known, name, "{place}");
            }
        }
    }
    assert!(pipelines.len() > 10, "{pipelines:?}");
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
    // One of two limits, by an input.
    let either = Regex::new(r"^\$\{\{ [^&|]+(?:\|\| [^&|]+)?&& \d+ \|\| \d+ \}\}$")?;
    for definition in definitions()? {
        for (name, job) in definition.jobs() {
            let limit = &job["timeout-minutes"];
            assert!(
                job["uses"].is_string()
                    || limit.is_number()
                    || limit.as_str().is_some_and(|limit| either.is_match(limit)),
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
    // It has a list of checksums, but downloads that one too.
    let unpinned = Regex::new(r"\bsdkmanager\b")?;
    let bounded = Regex::new(
        r"(?:^|[\s;&|(])(?:rustup (?:toolchain install|component add|target add)|apt-get (?:update|install)|git (?:-\S+ \S+ )*(?:fetch|clone)|npm ci|mise run //\S+:install|docker pull|cargo fetch)\b",
    )?;
    let image = Regex::new(r"\bdocker (?:run|pull)\b")?;
    every_command("downloads", |script, command| {
        // It runs inside a container, which has no `attempt.sh`, and installs
        // the package under test.
        if script.path == "tools/check-linux-package.sh" {
            return false;
        }
        // The caller of a client's task limits it, since people run it too.
        let task = script.path.ends_with("/mise.toml");
        (fetch.is_match(command) && script.path != "tools/download.sh")
            || unpinned.is_match(command)
            || (bounded.is_match(command) && !task && !command.contains("attempt.sh"))
            || (image.is_match(command) && !command.contains("@sha256:"))
    })
}

/// `include_str!` builds a file from outside the crate into `xtask`, so the
/// cached one is stale when the file changes. The unit tests are no part of it.
#[test]
fn the_cached_xtask_is_keyed_by_every_file_it_is_built_from() -> Result<()> {
    let root = repo_root()?;
    let action = fs::read_to_string(root.join(".github/actions/setup-xtask/action.yml"))?;
    let include = Regex::new(r#"include_(?:str|bytes)!\(\s*"([^"]+)""#)?;
    let mut pending = vec![
        root.join("crates/tools/vlie-xtask-core/src"),
        root.join("crates/tools/vlie-xtask-verify/src"),
        root.join("crates/tools/vlie-xtask-release/src"),
        root.join("crates/tools/vlie-xtask/src"),
    ];
    let mut outside = Vec::new();
    while let Some(path) = pending.pop() {
        if path.file_stem().is_some_and(|name| name == "tests") {
            continue;
        }
        if path.is_dir() {
            for entry in fs::read_dir(&path)? {
                pending.push(entry?.path());
            }
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for found in include.captures_iter(&text) {
            let file = path.parent().context("a folder")?.join(&found[1]);
            let file = file
                .canonicalize()
                .with_context(|| file.display().to_string())?;
            let file = file.strip_prefix(root.canonicalize()?)?.to_owned();
            if !file.starts_with("crates/tools/vlie-xtask") {
                outside.push(file);
            }
        }
    }
    assert!(
        !outside.is_empty(),
        "the scan finds the smoke test's sources"
    );
    for file in outside {
        // The patterns of `hashFiles` have slashes on every system.
        let names: Option<Vec<_>> = file
            .components()
            .map(|part| part.as_os_str().to_str())
            .collect();
        let file = names.context("a name in UTF-8")?.join("/");
        let (folder, _) = file.rsplit_once('/').context("a folder")?;
        let keyed =
            action.contains(&format!("'{folder}/**'")) || action.contains(&format!("'{file}'"));
        assert!(keyed, "{file} is not in the key of the cached xtask");
    }
    Ok(())
}

/// The rules find a command however it is written.
#[test]
fn a_script_is_read_command_by_command() -> Result<()> {
    let run: toml::Table = toml::from_str("run = ['cargo test --locked', 'cargo test']")?;
    assert_eq!(
        task_commands(&run["run"]),
        ["cargo test --locked", "cargo test"]
    );
    let run: toml::Table = toml::from_str("run = 'cargo test'")?;
    assert_eq!(task_commands(&run["run"]), ["cargo test"]);
    assert_eq!(
        commands("# cargo\ngit \\\n  fetch\necho cargo"),
        ["git    fetch"]
    );
    let scripts = scripts()?;
    for path in [
        "mise.toml",
        "editors/vscode/mise.toml",
        "tools/install-bolt.sh",
    ] {
        assert!(scripts.iter().any(|script| script.path == path), "{path}");
    }
    Ok(())
}

/// REQ-9701: a project that the corpus doesn't list, such as a misspelled one,
/// is an error, and not a comparison that found nothing.
#[cfg(unix)]
#[test]
fn a_comparison_of_an_unknown_corpus_project_fails() -> Result<()> {
    let tasks: toml::Table = toml::from_str(&fs::read_to_string(repo_root()?.join("mise.toml"))?)?;
    let script = tasks["tasks"]["corpus-oracle"]["run"]
        .as_array()
        .and_then(|commands| commands.last()?.as_str())
        .context("the comparison of corpus-oracle")?;
    let dir = tempfile::tempdir()?;
    let programs = dir.path().join("target/release");
    fs::create_dir_all(&programs)?;
    vlie_test_support::write_executable(
        programs.join("vlie-corpus"),
        "#!/bin/sh\nif [ -n \"$LISTED\" ]; then echo \"$LISTED\"; else exit 1; fi\n",
    )?;
    vlie_test_support::write_executable(
        programs.join("vlie-oracle"),
        "#!/bin/sh\n[ \"$3\" = good ]\n",
    )?;
    for (listed, code) in [("good", 0), ("bad good", 1), ("", 1)] {
        let status = std::process::Command::new("sh")
            .args(["-c", script])
            .current_dir(dir.path())
            .env("LISTED", listed)
            .env("usage_project", "a")
            .status()?;
        assert_eq!(status.code(), Some(code), "{listed:?}");
    }
    Ok(())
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
            if save != false && save != "false" && !save.to_string().contains("refs/heads/main") {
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
        for entry in text
            .split("\n\n")
            .filter(|entry| entry.contains("\nurl = "))
        {
            checked += 1;
            let checksum = entry.lines().any(|line| {
                line.starts_with("checksum = \"sha256:") || line.starts_with("checksum = \"sha512:")
            });
            assert!(checksum, "{}: {entry}", lock.display());
        }
    }
    assert!(checked > 50, "only {checked} archives");
    Ok(())
}

/// `download-artifact` unpacks the only match of a pattern without its folder,
/// and a run may have no other artifact of a report's pattern, as a push to
/// `main` does. The reports are then found only when asked for by name.
#[test]
fn the_run_reports_download_the_coverage_reports_by_name() -> Result<()> {
    let definitions = definitions()?;
    for path in ["ci.yml", "nightly.yml", "release-prepare.yml"] {
        let workflow = definitions
            .iter()
            .find(|definition| definition.path.ends_with(&format!("workflows/{path}")))
            .context("a workflow")?;
        let steps = workflow.value["jobs"]["report"]["steps"]
            .as_array()
            .with_context(|| format!("{path} has no report steps"))?;
        let named = steps.iter().any(|step| {
            step["with"]["name"] == "coverage-report"
                && step["with"]["path"] == "${{ runner.temp }}/artifacts/coverage-report"
        });
        assert!(named, "{path}");
        for step in steps {
            let pattern = step["with"]["pattern"].as_str().unwrap_or_default();
            assert!(!pattern.contains("coverage-report"), "{path}: {pattern}");
        }
    }
    Ok(())
}

/// The report is advisory. The required verdict and coverage figures come
/// from the same subject test runs.
#[test]
fn coverage_report_is_advisory_and_the_verdict_uses_subject_parts() -> Result<()> {
    let definitions = definitions()?;
    let find = |path: &str| {
        definitions
            .iter()
            .find(|definition| definition.path.ends_with(path))
            .context("a workflow")
    };
    let required = &find("workflows/ci.yml")?.value["jobs"]["ci"]["needs"];
    let required = required.as_array().context("needs")?;
    assert!(
        !required.iter().any(|job| job == "coverage"),
        "{required:?}"
    );
    assert!(required.iter().any(|job| job == "build-and-test"));
    let tests = &find("workflows/build-and-test.yml")?.value["jobs"]["instrumented"];
    assert_eq!(tests["uses"], "./.github/workflows/coverage.yml");
    assert_eq!(tests["with"]["measure-only"], true);
    let coverage = find("workflows/coverage.yml")?;
    let report = &coverage.value["jobs"]["report"];
    assert_eq!(
        report["outputs"]["check"],
        "${{ steps.compare.outputs.coverage_check }}"
    );
    assert_eq!(
        report["outputs"]["status"],
        "${{ steps.compare.outputs.coverage_status }}"
    );
    let result = &coverage.value["jobs"]["coverage-result"];
    assert_eq!(result["needs"], "report");
    assert_eq!(
        result["name"],
        "${{ needs.report.outputs.check || 'Coverage: not comparable' }}"
    );
    assert!(
        result["if"]
            .as_str()
            .context("coverage result condition")?
            .contains("!inputs.measure-only")
    );
    let measure = &coverage.value["jobs"]["measure"];
    let measure_steps = measure["steps"].as_array().context("measure steps")?;
    let verdict = measure_steps
        .iter()
        .find(|step| step["name"] == "Verify the test verdict")
        .context("required verdict")?;
    assert_eq!(
        verdict["run"],
        "test \"$(cat \"$RUNNER_TEMP/test-verdict\")\" = passed"
    );
    assert_eq!(verdict["if"], "${{ always() && !cancelled() }}");
    let report_steps = report["steps"].as_array().context("report steps")?;
    assert!(
        report_steps
            .iter()
            .any(|step| step["with"]["name"] == "coverage-plan")
    );
    assert!(
        report_steps
            .iter()
            .any(|step| step["with"]["pattern"] == "coverage-part-*")
    );
    assert!(report_steps.iter().all(|step| {
        step["run"]
            .as_str()
            .is_none_or(|run| !run.contains("ci:coverage measure") && !run.contains("cargo "))
    }));
    let uploads: BTreeSet<_> = coverage
        .steps()
        .iter()
        .filter(|step| step.uses("actions/upload-artifact"))
        .filter_map(|step| step.value["with"]["path"].as_str())
        .collect();
    let allowed = BTreeSet::from([
        "${{ runner.temp }}/parts/",
        "${{ runner.temp }}/plan.json",
        "${{ runner.temp }}/report/",
    ]);
    assert_eq!(uploads, allowed);
    Ok(())
}
