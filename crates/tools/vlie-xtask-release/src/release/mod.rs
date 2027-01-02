// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release preparation, artifact inventory, and verification commands.

pub mod acceptance;
pub mod archive;
pub mod bundle;
pub mod checksums;
pub mod commands;
#[cfg(target_os = "linux")]
pub mod first_use;
pub mod installer_smoke;
pub mod linux;
pub mod macos;
pub mod notes;
pub mod npm;
pub mod pair;
pub mod passes;
pub mod pgo_train;
pub mod platforms;
pub mod publish;
pub mod readiness;
pub mod sbom;
pub mod server;
pub mod smoke;
pub mod tools;
pub mod version;
mod vsix;
pub mod zip_archive;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};

use anyhow::{Context, Result, anyhow, ensure};
use clap::{Args, Subcommand};
use url::Url;

use vlie_xtask_core::report;

/// Arguments for `cargo xtask release`.
#[derive(Args)]
pub struct ReleaseArgs {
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

/// Runs a release workflow step and returns its exit code.
pub fn run(args: ReleaseArgs) -> ExitCode {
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
        let _ = writeln!(std::io::stderr(), "::error::{line}");
    }
    ExitCode::FAILURE
}

/// Runs a command whose output goes to the log. `name` stands for it in an
/// error, because its arguments can hold a password.
pub(crate) fn run_command(name: &str, command: &mut Command) -> Result<()> {
    commands::run(&mut commands::SystemCommands, name, command)
}

/// The standard output of a command, without the line end.
pub(crate) fn capture(command: &mut Command) -> Result<String> {
    commands::capture(&mut commands::SystemCommands, command)
}

/// Captures a command's stdout without discarding line endings.
///
/// # Errors
///
/// The program cannot run, fails, or produces invalid UTF-8 output.
pub fn output(root: &Path, program: &str, args: &[&str]) -> Result<String> {
    output_with(&mut commands::SystemCommands, root, program, args)
}

/// The same untrimmed UTF-8 stdout capture through the command port.
///
/// # Errors
///
/// The program cannot run, fails, or produces invalid UTF-8 output.
pub fn output_with(
    io: &mut impl commands::Commands,
    root: &Path,
    program: &str,
    args: &[&str],
) -> Result<String> {
    let output = io
        .output(Command::new(program).args(args).current_dir(root), None)
        .with_context(|| format!("starting {program}"))?;
    ensure!(
        output.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?)
}

/// Resolve `path` to an absolute canonical path without Windows `\\?\` prefix.
pub fn canonical_path(path: &Path) -> Result<PathBuf> {
    canonical_path_with(&vlie_xtask_core::filesystem::OsFiles, path)
}

/// Canonicalizes a path through the supplied filesystem, preserving paths suitable for external tools.
pub(crate) fn canonical_path_with(
    files: &dyn vlie_xtask_core::filesystem::effects::FileSystem,
    path: &Path,
) -> Result<PathBuf> {
    let canonical = files
        .canonicalize(path)
        .with_context(|| format!("resolving {}", path.display()))?;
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
pub(crate) use vlie_xtask_core::process::wait_until;

pub(crate) use vlie_xtask_core::universal_newlines;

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

/// Whether `name` identifies one file directly under an asset directory.
fn is_root_name(name: &str) -> bool {
    !name.is_empty()
        && !matches!(name, "." | "..")
        && !name.contains(['/', '\\', ':', '\0', '\r', '\n'])
}

/// The `file:` URI of an absolute path.
pub fn file_uri(path: &Path) -> Result<String> {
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
