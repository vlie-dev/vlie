// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release preparation, artifact inventory, and verification commands.

pub(crate) mod acceptance;
pub(crate) mod archive;
mod bundle;
pub(crate) mod checksums;
#[cfg(target_os = "linux")]
pub(crate) mod first_use;
pub(crate) mod installer_smoke;
mod linux;
mod macos;
pub(crate) mod notes;
mod npm;
mod pair;
pub(crate) mod passes;
pub(crate) mod pgo_train;
pub(crate) mod platforms;
mod publish;
mod readiness;
pub(crate) mod sbom;
mod server;
pub(crate) mod smoke;
pub(crate) mod tools;
pub(crate) mod version;
mod vsix;
mod zip_archive;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use clap::{Args, Subcommand};
use url::Url;

use crate::report;

#[derive(Args)]
pub(crate) struct ReleaseArgs {
    #[command(subcommand)]
    command: ReleaseCommand,
}

#[derive(Subcommand)]
enum ReleaseCommand {
    /// Check that a release can be prepared from this commit.
    CheckPrepare(readiness::CheckPrepareArgs),
    /// Check that the executables of a musl target need no shared library.
    CheckStatic(pair::CheckStaticArgs),
    /// Check a pushed release tag, its signature, and its preparation.
    CheckTag(readiness::CheckTagArgs),
    /// Check that each release job can install its tools on its runner.
    CheckTools(tools::CheckToolsArgs),
    /// Check the packages of the Visual Studio Code extension.
    CheckVsix(vsix::CheckVsixArgs),
    /// Check the version of a client, and that its engine is of the same build.
    VerifyPair(pair::VerifyPairArgs),
    /// Check a server archive on its own platform, as its recipient would.
    VerifyArchive(archive::VerifyArchiveArgs),
    /// Install, upgrade, and remove the Linux packages in containers.
    VerifyLinuxPackages(linux::VerifyLinuxPackagesArgs),
    /// Sign a macOS pair, and have Apple notarize it.
    SignMacos(macos::SignMacosArgs),
    /// Package a client and an engine as a server archive.
    PackageArchive(archive::PackageArchiveArgs),
    /// Package the glibc archives as `.deb` and `.rpm` files.
    PackageLinux(linux::PackageLinuxArgs),
    /// Write or check the checksums of the server archives.
    Checksums(checksums::ChecksumsArgs),
    /// Complete the folder with the assets of a release.
    Bundle(bundle::BundleArgs),
    /// Upload the assets to a draft release, and verify it.
    PublishDraft(publish::PublishDraftArgs),
    /// Compare a draft release with the assets, and publish it.
    PublishFinal(publish::PublishFinalArgs),
    /// Publish the npm package, and check what the registry serves.
    PublishNpm(npm::PublishNpmArgs),
    /// Write the report of a release run.
    Report(report::ReleaseReportArgs),
}

pub(crate) fn run(args: ReleaseArgs) -> ExitCode {
    let result = match args.command {
        ReleaseCommand::CheckPrepare(args) => readiness::prepare(&args),
        ReleaseCommand::CheckStatic(args) => pair::run_static(&args),
        ReleaseCommand::CheckTag(args) => readiness::tag(&args),
        ReleaseCommand::CheckTools(args) => tools::run(&args),
        ReleaseCommand::CheckVsix(args) => vsix::run(&args),
        ReleaseCommand::VerifyPair(args) => pair::run(&args),
        ReleaseCommand::VerifyArchive(args) => archive::verify(&args),
        ReleaseCommand::VerifyLinuxPackages(args) => linux::verify(&args),
        ReleaseCommand::SignMacos(args) => macos::sign(&args),
        ReleaseCommand::PackageArchive(args) => archive::run(&args),
        ReleaseCommand::PackageLinux(args) => linux::package(&args),
        ReleaseCommand::Checksums(args) => checksums::run(&args),
        ReleaseCommand::Bundle(args) => bundle::run(&args),
        ReleaseCommand::PublishDraft(args) => publish::draft(&args),
        ReleaseCommand::PublishFinal(args) => publish::publish(&args),
        ReleaseCommand::PublishNpm(args) => npm::run(&args),
        ReleaseCommand::Report(args) => report::release(&args),
    };
    report_errors(result)
}

/// Prints each line of an error as an annotation of the run.
pub(crate) fn report_errors(result: Result<()>) -> ExitCode {
    let Err(error) = result else {
        return ExitCode::SUCCESS;
    };
    for line in format!("{error:#}").lines().filter(|line| !line.is_empty()) {
        eprintln!("::error::{line}");
    }
    ExitCode::FAILURE
}

/// Runs a command whose output goes to the log. `name` stands for it in an
/// error, because its arguments can hold a password.
pub(crate) fn run_command(name: &str, command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("running {name}"))?;
    ensure!(status.success(), "{name} failed: {status}");
    Ok(())
}

/// The standard output of a command, without the line end.
pub(crate) fn capture(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("running {name}"))?;
    ensure!(output.status.success(), "{name} failed: {}", output.status);
    let text = String::from_utf8(output.stdout)
        .with_context(|| format!("{name} printed no UTF-8 text"))?;
    Ok(text.trim_end().to_owned())
}

fn output(root: &Path, program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .with_context(|| format!("starting {program}"))?;
    ensure!(
        output.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?)
}

/// Resolve `path` to an absolute canonical path without Windows `\\?\` prefix.
pub(crate) fn canonical_path(path: &Path) -> Result<PathBuf> {
    let canonical =
        std::fs::canonicalize(path).with_context(|| format!("resolving {}", path.display()))?;
    #[cfg(windows)]
    {
        if let Some(text) = canonical.to_str()
            && let Some(stripped) = text.strip_prefix(r"\\?\")
        {
            return Ok(PathBuf::from(stripped));
        }
    }
    Ok(canonical)
}

/// Wait for `child` until `deadline`, killing it if the deadline expires.
pub(crate) fn wait_until(child: &mut Child, deadline: Instant) -> Result<ExitStatus> {
    let mut delay = Duration::from_millis(1);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("timed out waiting for child process");
        };
        std::thread::sleep(remaining.min(delay));
        delay = (delay * 2).min(Duration::from_millis(20));
    }
}

/// `text` with each line ended by a single `\n`, as every host reads it.
pub(crate) fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// A builder of temporary directories that only the user can open. The daemon
/// refuses its directory below one that others can change, and `tempfile`
/// leaves the mode to the umask.
fn private_directory(prefix: &str) -> tempfile::Builder<'_, 'static> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder
}

/// The `file:` URI of an absolute path.
fn file_uri(path: &Path) -> Result<String> {
    Url::from_file_path(path)
        .map(String::from)
        .map_err(|()| anyhow!("cannot turn {} into a file URI", path.display()))
}

/// Signal an isolated Linux process group before reaping its leader.
#[cfg(target_os = "linux")]
pub(crate) fn signal_group(child: &Child, signal: rustix::process::Signal) {
    use rustix::process::{Pid, kill_process_group};
    if let Some(pid) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        let _ = kill_process_group(pid, signal);
    }
}
