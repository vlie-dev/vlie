// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci exact-build`: one debug build for each commit.
//!
//! A run that builds a commit leaves an artifact named after everything the
//! build depends on. A later run of the same commit finds it and compiles
//! nothing: a repeated job, and a run on `main` after the merge queue. The test
//! archives are uploaded once and read from the run that made them.
//!
//! The name is no proof of the origin, as any run may upload an artifact. So a
//! build is taken only from a run that GitHub reports for the same commit, in
//! this repository, and from an event as trusted as the current one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;
use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_verify::verify::graph::WorkspaceGraph;
use vlie_xtask_verify::verify::jobs::{TestJobsArgs, plan_with_programs};

const PREFIX: &str = "debug-build-v2-";
/// What describes a build, in the artifact with its programs and in the one
/// that proves that all of them were uploaded.
const MANIFEST: &str = "build.json";
/// The artifacts of a build live for a day. Its test jobs must end before that.
const OLDEST: SignedDuration = SignedDuration::from_hours(18);
const PROGRAMS: [&str; 3] = ["vlie", "vlied", "xtask"];
/// What a build with the tests adds: the gold runners, and the program that
/// prepares the project of the determinism check.
const TEST_PROGRAMS: [&str; 1] = ["vlie-corpus"];
const GOLD_RUNNERS: [&str; 2] = ["layers", "diagnostics"];

#[derive(Args)]
pub(crate) struct ExactBuildArgs {
    #[command(subcommand)]
    command: ExactBuildCommand,
}

#[derive(Subcommand)]
enum ExactBuildCommand {
    /// Set the outputs `name`, and `run` when an earlier run has the build.
    Find(FindArgs),
    /// Check a downloaded build, and set the output `hit`.
    Restore(RestoreArgs),
    /// Build the programs, and with `--tests` the test archives and jobs.
    Make(MakeArgs),
}

#[derive(Args)]
struct FindArgs {
    /// The build has the tests.
    #[arg(long, env = "TESTS", action = clap::ArgAction::Set, default_value_t = false)]
    tests: bool,
    /// The build has the tests of every crate.
    #[arg(long, env = "FULL", action = clap::ArgAction::Set, default_value_t = false)]
    full: bool,
    #[command(flatten)]
    current: Current,
}

/// The run that looks for a build.
#[derive(Args)]
pub(super) struct Current {
    #[arg(long, env = "GITHUB_RUN_ID")]
    pub(super) run: u64,
    #[arg(long, env = "GITHUB_EVENT_NAME")]
    pub(super) event: String,
    #[arg(long, env = "GITHUB_REF")]
    pub(super) reference: String,
    /// The commit the run is about: the head of a pull request, not its merge.
    #[arg(long, env = "HEAD_SHA")]
    pub(super) commit: String,
    #[arg(long, env = "HEAD_BRANCH")]
    pub(super) branch: String,
    /// The id of the repository that has the branch.
    #[arg(long, env = "HEAD_REPO")]
    pub(super) repository: u64,
}

#[derive(Args)]
struct RestoreArgs {
    /// The name that `find` gave.
    #[arg(long, env = "BUILD_NAME")]
    name: String,
    /// The folder with the downloaded build.
    #[arg(long)]
    directory: PathBuf,
}

#[derive(Args)]
struct MakeArgs {
    #[arg(long, env = "BUILD_NAME")]
    name: String,
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
    #[arg(long, env = "TESTS", action = clap::ArgAction::Set, default_value_t = false)]
    tests: bool,
    #[arg(long, env = "FULL", action = clap::ArgAction::Set, default_value_t = false)]
    full: bool,
    /// The commit that a change is compared with, unless the build is full.
    #[arg(long, env = "BASE", default_value = "origin/main")]
    base: String,
    /// The folder for the programs and the test jobs.
    #[arg(long)]
    directory: PathBuf,
    /// The folder for the test archives.
    #[arg(long)]
    archives: PathBuf,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Manifest {
    name: String,
    /// The run that has the test archives.
    run: u64,
    /// The files of the build, from its folder.
    files: Vec<String>,
}

pub(crate) fn run(args: &ExactBuildArgs) -> Result<()> {
    match &args.command {
        ExactBuildCommand::Find(args) => find(args),
        ExactBuildCommand::Restore(args) => {
            let run = restore(&args.directory, &args.name);
            if let Err(error) = &run {
                println!("no exact build: {error:#}");
            }
            let hits = u8::from(run.is_ok());
            actions::summary(&format!("Exact build hits: {hits}; misses: {}", 1 - hits))?;
            actions::output("hit", &run.is_ok().to_string())
        }
        ExactBuildCommand::Make(args) => make(args),
    }
}

/// Hashes the commit with what the build takes from the machine: the tests hold
/// the path of the checkout, and the libraries of the image.
fn build_name(commit: &str, tests: bool, full: bool, variable: impl Fn(&str) -> String) -> String {
    let mut hash = Sha256::new();
    hash.update(format!("{commit}\n{tests}\n{full}\n"));
    for name in [
        "ImageOS",
        "ImageVersion",
        "RUNNER_ARCH",
        "GITHUB_WORKSPACE",
        "RUSTFLAGS",
        "CARGO_INCREMENTAL",
    ] {
        hash.update(format!("{name}={}\n", variable(name)));
    }
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    format!("{PREFIX}{digest}")
}

fn find(args: &FindArgs) -> Result<()> {
    let root = workspace_root()?;
    let output = Command::new("git")
        .args(["rev-parse", "HEAD", "HEAD^{tree}"])
        .current_dir(&root)
        .output()
        .context("running git")?;
    ensure!(output.status.success(), "git can't name the commit");
    let commit = String::from_utf8(output.stdout)?;
    let name = build_name(&commit, args.tests, args.full, |name| {
        std::env::var(name).unwrap_or_default()
    });
    actions::output("name", &name)?;
    let github = GitHub::from_env()?;
    match newest(&github, &name, &args.current, Timestamp::now()) {
        Ok(Some(run)) => actions::output("run", &run.to_string())?,
        Ok(None) => println!("no run has built this commit"),
        // The build then runs here, which is slower and no less right.
        Err(error) => println!("::warning::earlier builds are unknown: {error:#}"),
    }
    Ok(())
}

/// The run with the newest build `name` that `current` may take.
fn newest(github: &GitHub, name: &str, current: &Current, time: Timestamp) -> Result<Option<u64>> {
    let endpoint = format!("actions/artifacts?name={name}&per_page=100");
    let artifacts = github.list(&endpoint, Some("artifacts"))?;
    newest_of(artifacts, name, time, OLDEST, |id| {
        current.accepts(id, || github.get(&format!("actions/runs/{id}")))
    })
}

/// The run of the newest of `artifacts` that is named `name`, younger than
/// `oldest`, and whose run `accepts` takes.
pub(super) fn newest_of(
    mut artifacts: Vec<Value>,
    name: &str,
    time: Timestamp,
    oldest: SignedDuration,
    mut accepts: impl FnMut(u64) -> Result<bool>,
) -> Result<Option<u64>> {
    artifacts.retain(|artifact| artifact["name"] == name && is_fresh(artifact, time, oldest));
    artifacts.sort_by_key(|artifact| {
        std::cmp::Reverse(artifact["created_at"].as_str().map(str::to_owned))
    });
    for artifact in artifacts {
        let Some(id) = artifact["workflow_run"]["id"].as_u64() else {
            continue;
        };
        if accepts(id)? {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

pub(super) fn is_fresh(artifact: &Value, time: Timestamp, oldest: SignedDuration) -> bool {
    let created = artifact["created_at"]
        .as_str()
        .and_then(|created| created.parse::<Timestamp>().ok());
    artifact["expired"] == false
        && created.is_some_and(|created| time.duration_since(created) < oldest)
}

impl Current {
    /// Whether this run takes what the run `id` made, which `describe` reads.
    pub(super) fn accepts(
        &self,
        id: u64,
        describe: impl FnOnce() -> Result<Value>,
    ) -> Result<bool> {
        Ok(id == self.run || self.trusts(&describe()?))
    }

    /// Whether `run`, as GitHub's API describes it, built the same commit for
    /// an event that this run trusts. A pull request can upload anything under
    /// any name, so only a run of the same request takes its builds.
    fn trusts(&self, run: &Value) -> bool {
        let same_commit = run["head_sha"] == self.commit.as_str()
            && run["head_repository"]["id"].as_u64() == Some(self.repository);
        let same_branch = run["head_branch"] == self.branch.as_str();
        let event = run["event"].as_str().unwrap_or_default();
        let trusted = if self.event == "pull_request" {
            same_branch && event == "pull_request"
        } else if self.reference == "refs/heads/main" {
            // The queue's commit is the one that lands.
            event == "merge_group"
                || (same_branch && matches!(event, "push" | "schedule" | "workflow_dispatch"))
        } else {
            same_branch && event == self.event && event != "pull_request"
        };
        same_commit && trusted
    }
}

/// Checks that the build in `directory` is `name` and complete, and returns the
/// run that has its archives. An artifact drops the file modes.
fn restore(directory: &Path, name: &str) -> Result<u64> {
    let path = directory.join(MANIFEST);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let manifest: Manifest = serde_json::from_str(&text).context("parsing the manifest")?;
    ensure!(manifest.name == name, "the build is {}", manifest.name);
    for file in &manifest.files {
        let path = directory.join(file);
        let size = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
        ensure!(size > 0, "the build has no {file}");
        if !file.contains('/') {
            make_executable(&path)?;
        }
    }
    Ok(manifest.run)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("making {} executable", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<()> {
    Ok(())
}

/// `cargo test` builds test harnesses. Build the ordinary executables that
/// front ends, gold runners, and the separate integration test crates need.
fn program_build_args(root: &Path, tests: bool) -> Result<Vec<String>> {
    let mut packages = BTreeSet::from([
        "vlie".to_owned(),
        "vlied".to_owned(),
        "vlie-xtask".to_owned(),
    ]);
    if tests {
        // The determinism job starts vlie-corpus even without a test archive.
        packages.insert("vlie-source-conformance-corpus".to_owned());
        let graph = WorkspaceGraph::load(root)?;
        for krate in &graph.all_packages {
            packages.extend(graph.test_programs(krate)?.into_values().map(str::to_owned));
        }
    }
    let mut args = vec![
        "build".to_owned(),
        "--locked".to_owned(),
        "--bins".to_owned(),
    ];
    for package in packages {
        args.extend(["-p".to_owned(), package]);
    }
    Ok(args)
}

/// Builds the external executables needed by a separately instrumented test
/// crate, leaving the measured crate's instrumentation to cargo llvm-cov.
pub(in crate::ci) fn build_test_programs(
    root: &Path,
    programs: &BTreeMap<&str, &str>,
) -> Result<BTreeMap<String, PathBuf>> {
    let mut paths = BTreeMap::new();
    for (&name, &package) in programs {
        let mut cargo = Command::new("cargo");
        cargo.args([
            "build",
            "--locked",
            "-p",
            package,
            "--bin",
            name,
            "--message-format=json-render-diagnostics",
        ]);
        let built = Built::parse(&captured(cargo, root, "cargo build")?)?;
        let path = built
            .programs
            .get(name)
            .with_context(|| format!("the build made no {name}"))?;
        paths.insert(name.to_owned(), path.clone());
    }
    Ok(paths)
}

fn make(args: &MakeArgs) -> Result<()> {
    let root = workspace_root()?;
    std::fs::create_dir_all(&args.directory)
        .with_context(|| format!("creating {}", args.directory.display()))?;
    let mut cargo = Command::new("cargo");
    cargo.args(program_build_args(&root, args.tests)?);
    cargo.arg("--message-format=json-render-diagnostics");
    let mut built = Built::parse(&captured(cargo, &root, "cargo build")?)?;
    if args.tests {
        let mut cargo = Command::new("cargo");
        cargo.args([
            "test",
            "--locked",
            "--workspace",
            "--no-run",
            "--message-format=json-render-diagnostics",
        ]);
        built.extend(Built::parse(&captured(cargo, &root, "cargo test")?)?);
    }
    let mut files = Vec::new();
    let mut copy = |name: &str, paths: &BTreeMap<String, PathBuf>| -> Result<()> {
        let program = paths
            .get(name)
            .with_context(|| format!("the build made no {name}"))?;
        std::fs::copy(program, args.directory.join(name))
            .with_context(|| format!("copying {}", program.display()))?;
        files.push(name.to_owned());
        Ok(())
    };
    for name in PROGRAMS {
        copy(name, &built.programs)?;
    }
    if args.tests {
        for name in TEST_PROGRAMS {
            copy(name, &built.programs)?;
        }
        for name in GOLD_RUNNERS {
            copy(name, &built.runners)?;
        }
    }
    actions::summary(&format!(
        "Workspace targets built, including compiler cache hits: {}; up to date: {}.",
        built.compiled, built.fresh
    ))?;

    if args.tests {
        let mut nextest = Command::new("cargo");
        nextest.args(["nextest", "list", "--locked", "--workspace"]);
        nextest.args(["--message-format", "json"]);
        let list = tempfile::NamedTempFile::new().context("creating the test list")?;
        std::fs::write(list.path(), captured(nextest, &root, "cargo nextest")?)
            .context("writing the test list")?;
        let jobs = args.directory.join("test-jobs");
        let outputs = plan_with_programs(
            &TestJobsArgs {
                tests: list.path().to_owned(),
                base: (!args.full).then(|| args.base.clone()),
                gold: jobs.join("gold"),
                archives: Some(args.archives.clone()),
            },
            &built.programs,
        )?;
        print!("{outputs}");
        std::fs::write(jobs.join("outputs"), outputs).context("writing the test jobs")?;
        files.push("test-jobs/outputs".to_owned());
    }
    let manifest = Manifest {
        name: args.name.clone(),
        run: args.run,
        files,
    };
    std::fs::write(
        args.directory.join(MANIFEST),
        serde_json::to_string_pretty(&manifest)?,
    )
    .context("writing the manifest")
}

/// The standard output of a command that succeeds. Its errors are shown.
fn captured(mut command: Command, root: &Path, name: &str) -> Result<Vec<u8>> {
    let output = command
        .current_dir(root)
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("running {name}"))?;
    ensure!(output.status.success(), "{name} failed");
    Ok(output.stdout)
}

/// What Cargo says it built.
#[derive(Debug, Default, PartialEq, Eq)]
struct Built {
    /// Normal binaries, distinct from their test harnesses.
    programs: BTreeMap<String, PathBuf>,
    /// Integration-test binaries, including the gold runners.
    runners: BTreeMap<String, PathBuf>,
    compiled: usize,
    fresh: usize,
}

#[derive(Deserialize)]
struct Message {
    reason: String,
    #[serde(default)]
    fresh: bool,
    executable: Option<PathBuf>,
    target: Option<Target>,
    profile: Option<Profile>,
    #[serde(default)]
    package_id: String,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

#[derive(Deserialize)]
struct Profile {
    test: bool,
}

impl Built {
    fn parse(messages: &[u8]) -> Result<Self> {
        let mut built = Self::default();
        for message in serde_json::Deserializer::from_slice(messages).into_iter() {
            let message: Message = message.context("reading Cargo's messages")?;
            let (Some(target), Some(profile)) = (message.target, message.profile) else {
                continue;
            };
            // The packages of the workspace are the ones in folders.
            if message.reason != "compiler-artifact" || !message.package_id.starts_with("path+") {
                continue;
            }
            if message.fresh {
                built.fresh += 1;
            } else {
                built.compiled += 1;
            }
            let kind = |kind: &str| target.kind.iter().any(|k| k == kind);
            // A program is also built as the harness of its unit tests.
            if let Some(executable) = message.executable {
                if kind("test") {
                    built.runners.insert(target.name, executable);
                } else if kind("bin") && !profile.test {
                    built.programs.insert(target.name, executable);
                }
            }
        }
        Ok(built)
    }

    fn extend(&mut self, other: Self) {
        self.programs.extend(other.programs);
        self.runners.extend(other.runners);
        self.compiled += other.compiled;
        self.fresh += other.fresh;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn current(event: &str, reference: &str, branch: &str) -> Current {
        Current {
            run: 99,
            event: event.to_owned(),
            reference: reference.to_owned(),
            commit: "sha".to_owned(),
            branch: branch.to_owned(),
            repository: 42,
        }
    }

    fn earlier(event: &str, branch: &str) -> Value {
        json!({
            "event": event, "head_branch": branch, "head_sha": "sha",
            "head_repository": {"id": 42},
        })
    }

    #[test]
    fn main_takes_the_build_of_the_queue_and_never_one_of_a_pull_request() {
        let main = current("push", "refs/heads/main", "main");
        assert!(main.trusts(&earlier("merge_group", "gh-readonly-queue/main/pr-1")));
        for event in ["push", "schedule", "workflow_dispatch"] {
            assert!(main.trusts(&earlier(event, "main")), "{event}");
            assert!(!main.trusts(&earlier(event, "topic")), "{event}");
        }
        // A fork can name its branch `main`.
        assert!(!main.trusts(&earlier("pull_request", "main")));
    }

    #[test]
    fn a_pull_request_takes_only_its_own_builds() {
        let request = current("pull_request", "refs/pull/1/merge", "topic");
        assert!(request.trusts(&earlier("pull_request", "topic")));
        assert!(!request.trusts(&earlier("pull_request", "other")));
        assert!(!request.trusts(&earlier("push", "topic")));
        let mut fork = earlier("pull_request", "topic");
        fork["head_repository"]["id"] = json!(7);
        assert!(!request.trusts(&fork));
        let mut older = earlier("pull_request", "topic");
        older["head_sha"] = json!("old");
        assert!(!request.trusts(&older));
    }

    #[test]
    fn the_queue_and_a_branch_take_builds_of_their_own_event() {
        let branch = "gh-readonly-queue/main/pr-1";
        let queue = current("merge_group", &format!("refs/heads/{branch}"), branch);
        assert!(queue.trusts(&earlier("merge_group", branch)));
        assert!(!queue.trusts(&earlier("pull_request", branch)));
        let manual = current("workflow_dispatch", "refs/heads/topic", "topic");
        assert!(manual.trusts(&earlier("workflow_dispatch", "topic")));
        assert!(!manual.trusts(&earlier("pull_request", "topic")));
        assert!(!manual.trusts(&json!({})));
    }

    #[test]
    fn a_build_near_its_expiry_is_not_taken() {
        let time: Timestamp = "2026-12-30T20:00:00Z".parse().expect("a time");
        let artifact =
            |created: &str, expired: bool| json!({"created_at": created, "expired": expired});
        assert!(is_fresh(
            &artifact("2026-12-30T03:00:00Z", false),
            time,
            OLDEST
        ));
        assert!(!is_fresh(
            &artifact("2026-12-30T01:00:00Z", false),
            time,
            OLDEST
        ));
        assert!(!is_fresh(
            &artifact("2026-12-30T19:00:00Z", true),
            time,
            OLDEST
        ));
        assert!(!is_fresh(&json!({"expired": false}), time, OLDEST));
    }

    /// The queue and `main` agree on the name, so it can't hold the reference.
    #[test]
    fn the_name_holds_everything_but_the_reference() {
        let name = |commit: &str, tests, full, flags: &str| {
            build_name(commit, tests, full, |variable| match variable {
                "RUSTFLAGS" => flags.to_owned(),
                "GITHUB_REF" => panic!("the reference is in the name"),
                _ => String::new(),
            })
        };
        let build = name("a", true, true, "-D warnings");
        assert!(build.starts_with(PREFIX));
        assert_eq!(build, name("a", true, true, "-D warnings"));
        for other in [
            name("b", true, true, "-D warnings"),
            name("a", false, true, "-D warnings"),
            name("a", true, false, "-D warnings"),
            name("a", true, true, ""),
        ] {
            assert_ne!(build, other);
        }
    }

    #[test]
    fn a_build_that_is_incomplete_or_another_one_is_not_restored() {
        let directory = tempfile::tempdir().expect("a folder");
        let root = directory.path();
        let manifest = |files: &[&str]| {
            let manifest = Manifest {
                name: "name".to_owned(),
                run: 7,
                files: files.iter().map(|file| (*file).to_owned()).collect(),
            };
            let text = serde_json::to_string(&manifest).expect("JSON");
            std::fs::write(root.join(MANIFEST), text).expect("a manifest");
        };
        assert!(restore(root, "name").is_err(), "without a manifest");
        manifest(&["vlie", "test-jobs/outputs"]);
        std::fs::write(root.join("vlie"), "binary").expect("a program");
        assert!(restore(root, "name").is_err(), "without the jobs");
        std::fs::create_dir(root.join("test-jobs")).expect("a folder");
        std::fs::write(root.join("test-jobs/outputs"), "crates=[]").expect("the jobs");
        assert!(restore(root, "other").is_err(), "another build");
        assert_eq!(restore(root, "name").expect("a build"), 7);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(root.join("vlie")).expect("a file");
            assert_ne!(mode.permissions().mode() & 0o111, 0);
        }
        std::fs::write(root.join("vlie"), "").expect("an empty program");
        assert!(restore(root, "name").is_err(), "an empty program");
    }

    #[test]
    fn the_programs_are_the_binaries_and_the_named_tests() {
        let message = |name: &str, kind: &str, test: bool, fresh: bool| {
            json!({
                "reason": "compiler-artifact", "package_id": "path+file:///repo#1",
                "target": {"name": name, "kind": [kind]}, "profile": {"test": test},
                "fresh": fresh, "executable": format!("/target/{name}-{kind}-{test}"),
            })
        };
        let messages = [
            message("vlie", "bin", false, false),
            message("vlie", "bin", true, false),
            message("layers", "test", true, true),
            message("vlie", "test", true, false),
            message("xtask-test-stub", "bin", false, false),
            message("tool", "example", false, false),
            json!({"reason": "build-script-executed", "package_id": "registry+x#1"}),
            json!({
                "reason": "compiler-artifact", "package_id": "registry+x#1", "fresh": false,
                "target": {"name": "serde", "kind": ["lib"]}, "profile": {"test": false},
                "executable": null,
            }),
            json!({"reason": "build-finished", "success": true}),
        ];
        let text: String = messages.iter().map(|m| format!("{m}\n")).collect();
        let built = Built::parse(text.as_bytes()).expect("Cargo's messages");
        assert_eq!((built.compiled, built.fresh), (5, 1));
        assert_eq!(
            built.programs,
            BTreeMap::from([
                ("vlie".to_owned(), PathBuf::from("/target/vlie-bin-false")),
                (
                    "xtask-test-stub".to_owned(),
                    PathBuf::from("/target/xtask-test-stub-bin-false")
                ),
            ])
        );
        assert_eq!(
            built.runners["layers"],
            PathBuf::from("/target/layers-test-true")
        );
        assert_eq!(
            built.runners["vlie"],
            PathBuf::from("/target/vlie-test-true")
        );
        let root = workspace_root().expect("the workspace");
        assert_eq!(
            program_build_args(&root, false).expect("ordinary build"),
            [
                "build",
                "--locked",
                "--bins",
                "-p",
                "vlie",
                "-p",
                "vlie-xtask",
                "-p",
                "vlied"
            ]
        );
        assert_eq!(
            program_build_args(&root, true).expect("test build"),
            [
                "build",
                "--locked",
                "--bins",
                "-p",
                "vlie",
                "-p",
                "vlie-oracle",
                "-p",
                "vlie-source-conformance-corpus",
                "-p",
                "vlie-xtask",
                "-p",
                "vlie-xtask-tests",
                "-p",
                "vlied"
            ]
        );
    }
}
