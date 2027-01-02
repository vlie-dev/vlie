// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release publish-npm`: the `coc-vlie` package.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;

use super::commands::{Commands, SystemCommands, capture, run as run_command};
use super::{canonical_path, is_root_name, version};

const PACKAGE: &str = "coc-vlie";
const ATTEMPTS: u32 = 10;

#[derive(Args)]
pub(crate) struct PublishNpmArgs {
    version: String,
    /// The tested package.
    tarball: PathBuf,
    /// The seconds between two checks of the registry.
    #[arg(long, env = "PUBLISH_RETRY_SECONDS", default_value_t = 15)]
    retry_seconds: u64,
}

/// Publishes the package, and checks that the registry serves the same file.
/// npm knows the workflow by its OIDC identity, so no token is read
/// (REQ-0956).
pub(super) fn run(args: &PublishNpmArgs) -> Result<()> {
    publish_with(
        &mut SystemRegistry,
        &canonical_path(&args.tarball)?,
        &args.version,
        Duration::from_secs(args.retry_seconds),
    )
}

/// Registry effects. Each temporary directory is owned by a single attempt.
pub trait RegistryIo: Commands {
    /// The owner of a temporary directory.
    type Directory: AsRef<Path>;

    /// Allocates a fresh directory, removed when its owner is dropped.
    fn temporary(&mut self) -> Result<Self::Directory>;
    /// Reads the tested or downloaded tarball.
    fn read(&mut self, path: &Path) -> Result<Vec<u8>>;
    /// Waits before the next attempt.
    fn wait(&mut self, duration: Duration);
}

struct SystemRegistry;

impl Commands for SystemRegistry {
    fn status(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<ExitStatus> {
        SystemCommands.status(command, timeout)
    }

    fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output> {
        SystemCommands.output(command, timeout)
    }
}

impl RegistryIo for SystemRegistry {
    type Directory = tempfile::TempDir;

    fn temporary(&mut self) -> Result<Self::Directory> {
        Ok(tempfile::tempdir()?)
    }

    fn read(&mut self, path: &Path) -> Result<Vec<u8>> {
        Ok(fs::read(path)?)
    }

    fn wait(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Publishes a missing version and verifies that the installed package and the
/// registry's tarball match the tested artifact.
///
/// # Errors
///
/// The publication, registry checks, or file operations fail.
pub fn publish_with(
    io: &mut impl RegistryIo,
    tarball: &Path,
    release: &str,
    wait: Duration,
) -> Result<()> {
    let tag = dist_tag(release)?;
    let package = format!("{PACKAGE}@{release}");
    let published = is_published(io, &package, release)?;
    if published {
        let _ = writeln!(std::io::stdout(), "{package} is already published.");
    } else {
        let mut publish = Command::new("npm");
        publish.arg("publish").arg(tarball);
        publish.args(["--tag", tag, "--access", "public", "--provenance"]);
        run_command(io, "npm publish", &mut publish)?;
    }

    // A new version takes a moment to appear.
    retry_on(io, wait, |io| {
        // What a failed attempt left must not decide the next one.
        let prefix = io.temporary()?;
        let mut install = Command::new("npm");
        install.args(["install", "--prefix"]).arg(prefix.as_ref());
        install.args(["--omit=dev", "--no-audit", "--no-fund", "--ignore-scripts"]);
        install.args(["--legacy-peer-deps", &package]);
        run_command(io, "npm install", &mut install)
    })
    .with_context(|| format!("{package} doesn't install from the registry"))?;
    let served = retry_on(io, wait, |io| served(io, &package))
        .with_context(|| format!("the registry doesn't serve {package}"))?;
    ensure!(
        served == io.read(tarball)?,
        "the registry's {package} differs from the tested tarball"
    );
    // A rerun may follow a newer release, which then holds the dist-tag.
    if !published {
        retry_on(io, wait, |io| {
            let field = format!("dist-tags.{tag}");
            let named = capture(io, Command::new("npm").args(["view", PACKAGE, &field]))?;
            ensure!(named == release, "{tag} names {named}");
            Ok(())
        })
        .with_context(|| format!("the {tag} dist-tag doesn't name {release}"))?;
    }
    let _ = writeln!(std::io::stdout(), "{package} installs from the registry.");
    Ok(())
}

/// A stable release is `latest`, and any other `next` (REQ-6064, REQ-0957).
pub fn dist_tag(release: &str) -> Result<&'static str> {
    Ok(if version::parse(release)?.pre.is_empty() {
        "latest"
    } else {
        "next"
    })
}

/// Whether the registry has the version. Only "not found" means that it
/// hasn't, and any other failure is an error.
fn is_published(io: &mut impl Commands, package: &str, version: &str) -> Result<bool> {
    let output = io
        .output(Command::new("npm").args(["view", package, "version"]), None)
        .context("running npm")?;
    if output.status.success() {
        let actual = String::from_utf8(output.stdout).context("npm view returned invalid UTF-8")?;
        ensure!(
            actual.trim() == version,
            "npm view returned {:?}, expected {version}",
            actual.trim()
        );
        return Ok(true);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    if error.contains("E404") {
        return Ok(false);
    }
    bail!("npm view failed: {error}")
}

/// The file that the registry serves.
fn served(io: &mut impl RegistryIo, package: &str) -> Result<Vec<u8>> {
    let directory = io.temporary()?;
    let mut pack = Command::new("npm");
    pack.args(["pack", package, "--silent", "--pack-destination"]);
    let printed = capture(io, pack.arg(directory.as_ref()))?;
    let name = printed.lines().last().context("npm pack named no file")?;
    ensure!(is_root_name(name), "npm pack named a non-root file: {name}");
    io.read(&directory.as_ref().join(name))
        .with_context(|| format!("reading {name}"))
}

fn retry_on<T, I: RegistryIo>(
    io: &mut I,
    wait: Duration,
    check: impl FnMut(&mut I) -> Result<T>,
) -> Result<T> {
    retry_with(io, wait, check, |io, duration| io.wait(duration))
}

pub fn retry<T>(wait: Duration, mut check: impl FnMut() -> Result<T>) -> Result<T> {
    retry_with(
        &mut (),
        wait,
        |_| check(),
        |_, duration| std::thread::sleep(duration),
    )
}

fn retry_with<T, I>(
    state: &mut I,
    wait: Duration,
    mut check: impl FnMut(&mut I) -> Result<T>,
    mut pause: impl FnMut(&mut I, Duration),
) -> Result<T> {
    let mut result = check(state);
    for attempt in 1..ATTEMPTS {
        let error = match result {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        let _ = writeln!(
            std::io::stderr(),
            "The registry isn't ready (attempt {attempt}): {error:#}"
        );
        pause(state, wait);
        result = check(state);
    }
    result
}
