// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci exact-build`: one debug build for each commit.
//!
//! A run that builds a commit leaves an artifact named after everything the
//! build depends on. A later run of the same commit finds it and compiles
//! nothing: a repeated job, and a run on `main` after its own merge queue entry.
//!
//! The name is no proof of the origin, as any run may upload an artifact. So a
//! build is taken only from a run that GitHub reports for the same commit, in
//! this repository, and from an event as trusted as the current one.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
use vlie_xtask_core::github::{GitHub, Transport};
use vlie_xtask_core::workspace::workspace_root;

pub const PREFIX: &str = "debug-build-v3-";
/// What describes a build, in the artifact with its programs and in the one
/// that proves that all of them were uploaded.
pub const MANIFEST: &str = "build.json";
/// The artifacts of a build live for a day. Its test jobs must end before that.
pub const OLDEST: SignedDuration = SignedDuration::from_hours(18);
const PROGRAMS: [&str; 3] = ["vlie", "vlied", "xtask"];
/// What a build with the tests adds: the gold runners, and the program that
/// prepares the project of the determinism check.
const TEST_PROGRAMS: [&str; 1] = ["vlie-corpus"];

#[derive(Args)]
pub struct ExactBuildArgs {
    #[command(subcommand)]
    command: ExactBuildCommand,
}

#[derive(Subcommand)]
enum ExactBuildCommand {
    /// Set the outputs `name`, and `run` when an earlier run has the build.
    Find(FindArgs),
    /// Check a downloaded build, and set the output `hit`.
    Restore(RestoreArgs),
    /// Build the normal programs, including the determinism fixture tool when requested.
    Make(MakeArgs),
}

#[derive(Args)]
struct FindArgs {
    /// The build includes the normal determinism fixture tool.
    #[arg(long, env = "TESTS", action = clap::ArgAction::Set, default_value_t = false)]
    tests: bool,
    /// The associated gate selects the entire workspace.
    #[arg(long, env = "FULL", action = clap::ArgAction::Set, default_value_t = false)]
    full: bool,
    #[command(flatten)]
    current: Current,
}

/// The run that looks for a build.
#[derive(Args)]
pub struct Current {
    #[arg(long, env = "GITHUB_RUN_ID")]
    pub run: u64,
    #[arg(long, env = "GITHUB_EVENT_NAME")]
    pub event: String,
    #[arg(long, env = "GITHUB_REF")]
    pub reference: String,
    /// The commit the run is about: the head of a pull request, not its merge.
    #[arg(long, env = "HEAD_SHA")]
    pub commit: String,
    #[arg(long, env = "HEAD_BRANCH")]
    pub branch: String,
    /// The id of the repository that has the branch.
    #[arg(long, env = "HEAD_REPO")]
    pub repository: u64,
}

#[derive(Args)]
struct RestoreArgs {
    /// The name that `find` gave.
    #[arg(long, env = "BUILD_NAME")]
    name: String,
    /// The folder with the downloaded build.
    #[arg(long)]
    directory: PathBuf,
    /// Whether the build includes the determinism fixture tool.
    #[arg(long, env = "TESTS", action = clap::ArgAction::Set, default_value_t = false)]
    tests: bool,
}

#[derive(Args)]
struct MakeArgs {
    #[arg(long, env = "BUILD_NAME")]
    name: String,
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
    #[arg(long, env = "TESTS", action = clap::ArgAction::Set, default_value_t = false)]
    tests: bool,
    /// The folder for the programs and the test jobs.
    #[arg(long)]
    directory: PathBuf,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Manifest {
    pub name: String,
    /// The run that has the built binaries.
    pub run: u64,
    /// The files of the build, from its folder.
    pub files: Vec<String>,
}

pub fn run(args: &ExactBuildArgs) -> Result<()> {
    match &args.command {
        ExactBuildCommand::Find(args) => find(args),
        ExactBuildCommand::Restore(args) => {
            let run = restore(&args.directory, &args.name, args.tests);
            if let Err(error) = &run {
                writeln!(std::io::stdout(), "no exact build: {error:#}")
                    .expect("writing task output");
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
pub fn build_name(
    commit: &str,
    tests: bool,
    full: bool,
    variable: impl Fn(&str) -> String,
) -> String {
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
        Ok(None) => writeln!(std::io::stdout(), "no run has built this commit")
            .expect("writing task output"),
        // The build then runs here, which is slower and no less right.
        Err(error) => writeln!(
            std::io::stdout(),
            "::warning::earlier builds are unknown: {error:#}"
        )
        .expect("writing task output"),
    }
    Ok(())
}

/// The run with the newest build `name` that `current` may take.
/// Finds the newest matching artifact from a run the current build may trust.
///
/// # Errors
///
/// Listing artifacts or describing a candidate run fails.
pub fn newest(
    github: &GitHub<impl Transport>,
    name: &str,
    current: &Current,
    time: Timestamp,
) -> Result<Option<u64>> {
    let endpoint = format!("actions/artifacts?name={name}&per_page=100");
    let artifacts = github.list(&endpoint, Some("artifacts"))?;
    newest_of(artifacts, name, time, OLDEST, |id| {
        current.accepts(id, || github.get(&format!("actions/runs/{id}")))
    })
}

/// The run of the newest of `artifacts` that is named `name`, younger than
/// `oldest`, and whose run `accepts` takes.
pub fn newest_of(
    artifacts: Vec<Value>,
    name: &str,
    time: Timestamp,
    oldest: SignedDuration,
    mut accepts: impl FnMut(u64) -> Result<bool>,
) -> Result<Option<u64>> {
    let mut candidates: Vec<_> = artifacts
        .into_iter()
        .filter_map(|artifact| {
            if artifact["name"] != name {
                return None;
            }
            let created = fresh_created(&artifact, time, oldest)?;
            let id = artifact["workflow_run"]["id"].as_u64()?;
            Some((created, id))
        })
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    for (_, id) in candidates {
        if accepts(id)? {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

fn fresh_created(artifact: &Value, time: Timestamp, oldest: SignedDuration) -> Option<Timestamp> {
    let created: Timestamp = artifact["created_at"].as_str()?.parse().ok()?;
    (artifact["expired"] == false && created <= time && time.duration_since(created) < oldest)
        .then_some(created)
}

pub fn is_fresh(artifact: &Value, time: Timestamp, oldest: SignedDuration) -> bool {
    fresh_created(artifact, time, oldest).is_some()
}

impl Current {
    fn is_main_push(&self) -> bool {
        self.event == "push" && self.reference == "refs/heads/main"
    }

    /// Whether this run takes what the run `id` made, which `describe` reads.
    pub fn accepts(&self, id: u64, describe: impl FnOnce() -> Result<Value>) -> Result<bool> {
        if id == self.run {
            return Ok(!self.is_main_push());
        }
        Ok(self.trusts(&describe()?))
    }

    /// Whether `run`, as GitHub's API describes it, built the same commit for
    /// an event that this run trusts. A pull request can upload anything under
    /// any name, so only a run of the same request takes its builds.
    pub fn trusts(&self, run: &Value) -> bool {
        let same_commit = run["head_sha"] == self.commit.as_str()
            && run["head_repository"]["id"].as_u64() == Some(self.repository);
        let same_branch = run["head_branch"] == self.branch.as_str();
        let event = run["event"].as_str().unwrap_or_default();
        let trusted = if self.event == "pull_request" {
            same_branch && event == "pull_request"
        } else if self.is_main_push() {
            // A push adopts the exact queue entry that passed its gate.
            event == "merge_group"
        } else if self.reference == "refs/heads/main" {
            event == "merge_group"
                || (same_branch && matches!(event, "push" | "schedule" | "workflow_dispatch"))
        } else {
            same_branch && event == self.event && event != "pull_request"
        };
        same_commit && trusted
    }
}

/// Files and permissions of a downloaded exact build. Sizes identify
/// regular files below the build directory, excluding symbolic links.
pub trait BuildFiles {
    /// Returns the size of a regular file, or None for a missing or invalid file.
    ///
    /// # Errors
    ///
    /// The file metadata cannot be read.
    fn size(&self, path: &Path) -> Result<Option<u64>>;

    /// Restores the executable mode of a program.
    ///
    /// # Errors
    ///
    /// The file permissions cannot be changed.
    fn executable(&mut self, path: &Path) -> Result<()>;
}

struct DownloadedBuild<'a> {
    directory: &'a Path,
}

impl BuildFiles for DownloadedBuild<'_> {
    fn size(&self, path: &Path) -> Result<Option<u64>> {
        let directory = std::fs::symlink_metadata(self.directory)?;
        if !directory.is_dir() {
            return Ok(None);
        }
        let mut current = self.directory.to_owned();
        let mut parts = path.components().peekable();
        while let Some(part) = parts.next() {
            current.push(part.as_os_str());
            let metadata = match std::fs::symlink_metadata(&current) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            if parts.peek().is_none() {
                return Ok(metadata.is_file().then_some(metadata.len()));
            }
            if !metadata.is_dir() {
                return Ok(None);
            }
        }
        Ok(None)
    }

    fn executable(&mut self, path: &Path) -> Result<()> {
        make_executable(&self.directory.join(path))
    }
}

/// Checks the downloaded manifest before changing any program mode.
///
/// # Errors
///
/// A manifest is malformed, refers to another build, omits a required
/// program, or names an invalid, missing, or empty file.
pub fn restore_manifest(
    text: &str,
    name: &str,
    tests: bool,
    files: &mut impl BuildFiles,
) -> Result<u64> {
    let manifest: Manifest = serde_json::from_str(text).context("parsing the manifest")?;
    ensure!(manifest.name == name, "the build is {}", manifest.name);
    let mut seen = BTreeSet::new();
    for file in &manifest.files {
        ensure!(
            !file.contains(['\\', ':'])
                && file.split('/').all(|part| !matches!(part, "" | "." | "..")),
            "invalid build file {file}"
        );
        ensure!(seen.insert(file.as_str()), "duplicate build file {file}");
    }
    let additional = if tests { &TEST_PROGRAMS[..] } else { &[] };
    for required in PROGRAMS.into_iter().chain(additional.iter().copied()) {
        ensure!(seen.contains(required), "the build has no {required}");
    }
    for file in &manifest.files {
        ensure!(
            files.size(Path::new(file))?.is_some_and(|size| size > 0),
            "the build has no {file}"
        );
    }
    for file in &manifest.files {
        if !file.contains('/') {
            files.executable(Path::new(file))?;
        }
    }
    Ok(manifest.run)
}

/// Checks that the build in the directory is the expected complete build,
/// restores its program modes and returns its source run.
///
/// # Errors
///
/// Reading or validating the manifest or applying the file modes fails.
pub fn restore(directory: &Path, name: &str, tests: bool) -> Result<u64> {
    let path = directory.join(MANIFEST);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    restore_manifest(&text, name, tests, &mut DownloadedBuild { directory })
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
pub fn program_build_args(tests: bool) -> Vec<String> {
    let mut packages = BTreeSet::from([
        "vlie".to_owned(),
        "vlied".to_owned(),
        "vlie-xtask".to_owned(),
    ]);
    if tests {
        // The determinism job starts vlie-corpus even without a test archive.
        packages.insert("vlie-source-conformance-corpus".to_owned());
    }
    let mut args = vec![
        "build".to_owned(),
        "--locked".to_owned(),
        "--bins".to_owned(),
    ];
    for package in packages {
        args.extend(["-p".to_owned(), package]);
    }
    args
}

fn make(args: &MakeArgs) -> Result<()> {
    let root = workspace_root()?;
    std::fs::create_dir_all(&args.directory)
        .with_context(|| format!("creating {}", args.directory.display()))?;
    let mut cargo = Command::new("cargo");
    cargo.args(program_build_args(args.tests));
    cargo.arg("--message-format=json-render-diagnostics");
    let built = Built::parse(&captured(cargo, &root, "cargo build")?)?;
    publish_build(
        &mut OsFiles,
        &args.directory,
        &args.name,
        args.run,
        args.tests,
        &built,
    )?;
    actions::summary(&format!(
        "Workspace targets built, including compiler cache hits: {}; up to date: {}.",
        built.compiled, built.fresh
    ))?;

    Ok(())
}

/// Copies a complete set of ordinary programs, publishing the manifest last.
/// A failed copy cannot leave a manifest certifying a partially replaced build.
pub fn publish_build(
    files: &mut impl FileSystem,
    directory: &Path,
    name: &str,
    run: u64,
    tests: bool,
    built: &Built,
) -> Result<()> {
    ensure!(
        files.entry_kind(directory)? == EntryKind::Directory,
        "the build output is not a directory"
    );
    let additional = if tests { &TEST_PROGRAMS[..] } else { &[] };
    let names = PROGRAMS
        .into_iter()
        .chain(additional.iter().copied())
        .collect::<Vec<_>>();
    for &name in &names {
        let source = built
            .programs
            .get(name)
            .with_context(|| format!("the build made no {name}"))?;
        ensure!(
            files.entry_kind(source)? == EntryKind::File
                && files.file_len(source).is_some_and(|size| size > 0),
            "invalid built program {}",
            source.display()
        );
        let target = directory.join(name);
        if files
            .entry_kind(&target)
            .is_ok_and(|kind| kind == EntryKind::File)
        {
            ensure!(
                files.canonicalize(source)? != files.canonicalize(&target)?,
                "build source is already the output {}",
                target.display()
            );
        }
    }
    let manifest_path = directory.join(MANIFEST);
    remove_old_file(files, &manifest_path)?;
    for &name in &names {
        let program = &built.programs[name];
        let destination = directory.join(name);
        remove_old_file(files, &destination)?;
        files
            .copy_file(program, &destination)
            .with_context(|| format!("copying {}", program.display()))?;
    }
    let manifest = Manifest {
        name: name.to_owned(),
        run,
        files: names.into_iter().map(str::to_owned).collect(),
    };
    if let Err(error) = files.write(&manifest_path, &serde_json::to_vec_pretty(&manifest)?) {
        let _ = remove_old_file(files, &manifest_path);
        return Err(error).context("writing the manifest");
    }
    Ok(())
}

fn remove_old_file(files: &mut impl FileSystem, path: &Path) -> Result<()> {
    match files.entry_kind(path) {
        Ok(EntryKind::File | EntryKind::Symlink) => files.remove_file(path)?,
        Ok(_) => anyhow::bail!("{} is not a regular build file", path.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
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
pub struct Built {
    /// Normal binaries, distinct from their test harnesses.
    pub programs: BTreeMap<String, PathBuf>,
    /// Integration-test binaries, including the gold runners.
    pub runners: BTreeMap<String, PathBuf>,
    pub compiled: usize,
    pub fresh: usize,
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
    pub fn parse(messages: &[u8]) -> Result<Self> {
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
}
