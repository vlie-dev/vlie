// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercise the release installers against local candidate assets or a draft release.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::Value;
use vlie_xtask_core::filesystem::effects::{EntryKind, FileSystem};
use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};

use super::canonical_path;
use super::commands::{Commands, SystemCommands};

/// Arguments for `cargo xtask installer-smoke`.
#[derive(Args)]
pub struct InstallerSmokeArgs {
    /// Release version without leading `v`, e.g. `0.0.4-pre-alpha`.
    version: String,
    /// Local distribution directory for offline preparation checks.
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Repository of the draft release, as `owner/name`. By default the one in
    /// `$GITHUB_REPOSITORY`, or else the project's own.
    #[arg(long, conflicts_with = "assets")]
    repo: Option<String>,
    /// Alpine image to try the musl installer in. The draft's assets are
    /// downloaded and their attestation verified here, then mounted into a
    /// container that has neither network access nor a token.
    #[arg(long, requires = "container_xtask", conflicts_with = "assets")]
    container: Option<String>,
    /// Static musl `xtask` binary to run in the container.
    #[arg(long, requires = "container")]
    container_xtask: Option<PathBuf>,
}

/// Exercises the release installers against local assets or a draft release.
pub fn run(args: InstallerSmokeArgs) -> Result<ExitCode> {
    if let Some(assets) = args.assets {
        let assets = canonical_path(&assets)?;
        run_local_smoke(&args.version, &assets)?;
        return Ok(ExitCode::SUCCESS);
    }
    let draft = Draft {
        github: which::which("gh").context("locating `gh` on PATH")?,
        repository: repository(args.repo, env::var("GITHUB_REPOSITORY").ok())?,
        version: args.version,
    };
    if let (Some(image), Some(xtask)) = (args.container, args.container_xtask) {
        run_container_smoke(&draft, &image, &canonical_path(&xtask)?)?;
    } else {
        run_draft_smoke(&draft)?;
    }
    Ok(ExitCode::SUCCESS)
}

/// The repository named on the command line, else by the workflow, else the
/// one the workspace manifest declares.
pub fn repository(argument: Option<String>, workflow: Option<String>) -> Result<String> {
    if let Some(named) = argument.or(workflow.filter(|name| !name.is_empty())) {
        return Ok(named);
    }
    let canonical = env!("CARGO_PKG_REPOSITORY")
        .strip_prefix("https://github.com/")
        .context("the workspace manifest names no GitHub repository")?;
    Ok(canonical.to_owned())
}

/// A release that is not public yet, which only an authenticated `gh` can read.
pub struct Draft {
    /// Authenticated GitHub CLI executable.
    pub github: PathBuf,
    /// Repository slug of the draft release.
    pub repository: String,
    /// Release version without the leading v.
    pub version: String,
}

/// File operations required by a local installation. Command execution uses
/// the same port as the draft and container checks.
pub trait InstallerIo: Commands {
    /// File operations for the isolated installer workspace.
    fn files(&mut self) -> &mut impl FileSystem;
}

struct SystemInstaller(OsFiles);

impl Commands for SystemInstaller {
    fn status(
        &mut self,
        command: &mut Command,
        timeout: Option<std::time::Duration>,
    ) -> Result<std::process::ExitStatus> {
        SystemCommands.status(command, timeout)
    }

    fn output(
        &mut self,
        command: &mut Command,
        timeout: Option<std::time::Duration>,
    ) -> Result<std::process::Output> {
        SystemCommands.output(command, timeout)
    }
}

impl InstallerIo for SystemInstaller {
    fn files(&mut self) -> &mut impl FileSystem {
        &mut self.0
    }
}

fn regular_files(files: &impl FileSystem, directory: &Path) -> Result<Vec<PathBuf>> {
    let mut regular = Vec::new();
    for path in files.children(directory)? {
        if files.entry_kind(&path)? == EntryKind::File {
            regular.push(path);
        }
    }
    regular.sort();
    Ok(regular)
}

impl Draft {
    fn tag(&self) -> String {
        format!("v{}", self.version)
    }

    fn download(&self, io: &mut impl Commands, assets: &[&str], directory: &Path) -> Result<()> {
        let mut command = Command::new(&self.github);
        command
            .args(["release", "download", &self.tag()])
            .args(["--repo", &self.repository]);
        for asset in assets {
            command.args(["--pattern", asset]);
        }
        let status = io
            .status(command.arg("--dir").arg(directory), None)
            .with_context(|| format!("downloading {assets:?} from the draft release"))?;
        ensure!(status.success(), "gh release download failed");
        Ok(())
    }

    fn verify_attestation(&self, io: &mut impl Commands, asset: &Path) -> Result<()> {
        let workflow = format!("{}/.github/workflows/release.yml", self.repository);
        let status = io
            .status(
                Command::new(&self.github)
                    .args(["attestation", "verify"])
                    .arg(asset)
                    .args(["--repo", &self.repository])
                    .args(["--signer-workflow", &workflow])
                    .args(["--source-ref", &format!("refs/tags/{}", self.tag())]),
                None,
            )
            .context("running gh attestation verify")?;
        ensure!(
            status.success(),
            "attestation verification failed for {}",
            asset.display()
        );
        Ok(())
    }
}

fn installer_command(script_path: &Path, version: &str, destination: &Path) -> Command {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("pwsh");
        c.args(["-NoProfile", "-File"]);
        c
    } else {
        Command::new("sh")
    };
    cmd.arg(script_path)
        .args(["--version", version, "--dir"])
        .arg(destination);
    cmd
}

fn verify_installed_pair(
    io: &mut impl InstallerIo,
    destination: &Path,
    version: &str,
) -> Result<(PathBuf, PathBuf)> {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let client = destination.join(format!("vlie{suffix}"));
    let engine = destination.join(format!("vlied{suffix}"));

    let version_output = io
        .output(Command::new(&client).arg("version"), None)
        .context("running installed vlie version")?;
    ensure!(
        version_output.status.success(),
        "installed vlie version failed"
    );
    let actual_version = String::from_utf8(version_output.stdout)?;
    ensure!(
        actual_version.trim() == format!("vlie {version}"),
        "expected `vlie {version}`, got `{}`",
        actual_version.trim()
    );
    let json_output = io
        .output(Command::new(&client).args(["version", "--json"]), None)
        .context("running installed vlie version --json")?;
    ensure!(
        json_output.status.success(),
        "installed vlie version --json failed"
    );
    let json_text = String::from_utf8(json_output.stdout)?;
    let payload: Value =
        serde_json::from_str(json_text.trim()).context("parsing vlie version --json output")?;
    let client_id = payload
        .get("build_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .context("vlie version --json reported no build_id")?;

    ensure!(
        io.files().file_len(&engine).is_some(),
        "installed engine missing at {}",
        engine.display()
    );
    let engine_output = io
        .output(Command::new(&engine).arg("--build-id"), None)
        .context("running installed vlied --build-id")?;
    ensure!(
        engine_output.status.success(),
        "installed vlied --build-id failed"
    );
    let engine_id = String::from_utf8(engine_output.stdout)?;
    let engine_id = engine_id.trim();
    ensure!(
        engine_id == client_id,
        "installed build IDs differ: vlie reported `{client_id}`, vlied reported `{engine_id}`"
    );
    Ok((client, engine))
}

fn run_local_smoke(version: &str, assets: &Path) -> Result<()> {
    let temp = tempfile::tempdir().context("creating temporary directory")?;
    local_smoke_with(&mut SystemInstaller(OsFiles), version, assets, temp.path())
}

/// Tests initial installation, replacement, then rejection of corrupted archives
/// without altering the installed pair. The root is a private scratch directory.
///
/// # Errors
///
/// Asset staging, installation, or rejection of corruption fails.
pub fn local_smoke_with(
    io: &mut impl InstallerIo,
    version: &str,
    assets: &Path,
    root: &Path,
) -> Result<()> {
    let script = if cfg!(windows) {
        "install.ps1"
    } else {
        "install.sh"
    };
    let local_assets = root.join("assets");
    io.files().create_dir(&local_assets)?;
    for path in regular_files(io.files(), assets)
        .with_context(|| format!("reading local assets in {}", assets.display()))?
    {
        let name = path.file_name().context("asset has no file name")?;
        io.files().copy_file(&path, &local_assets.join(name))?;
    }

    let script_path = local_assets.join(script);
    ensure!(
        io.files().file_len(&script_path).is_some(),
        "missing installer script at {}",
        script_path.display()
    );
    let destination = root.join("installed pair");

    let run_local = || {
        let mut cmd = installer_command(&script_path, version, &destination);
        cmd.arg("--assets").arg(&local_assets);
        cmd
    };

    ensure!(
        io.status(&mut run_local(), None)?.success(),
        "initial install failed"
    );
    let (client, engine) = verify_installed_pair(io, &destination, version)?;
    let before = (
        io.files().read_bytes(&client)?,
        io.files().read_bytes(&engine)?,
    );

    ensure!(
        io.status(&mut run_local(), None)?.success(),
        "reinstall failed"
    );

    let mut corrupted = 0usize;
    for path in regular_files(io.files(), &local_assets)? {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".tar.gz") || name.ends_with(".zip") {
            io.files().append(&path, b"corrupted")?;
            corrupted += 1;
        }
    }
    ensure!(corrupted > 0, "no release archive found to corrupt");

    let result = io
        .output(&mut run_local(), None)
        .context("running installer with corrupted local archive")?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    ensure!(!result.status.success(), "Corrupted archive was accepted");
    ensure!(
        stderr.contains("does not match SHA256SUMS"),
        "expected SHA256SUMS mismatch in stderr:\n{stderr}"
    );
    let after = (
        io.files().read_bytes(&client)?,
        io.files().read_bytes(&engine)?,
    );
    ensure!(after == before, "Failed install changed the pair");
    Ok(())
}

fn run_draft_smoke(draft: &Draft) -> Result<()> {
    let temp = tempfile::tempdir().context("creating temporary directory")?;
    draft_smoke_with(&mut SystemInstaller(OsFiles), draft, temp.path())
}

/// Downloads the appropriate installer and checks the pair it installs.
///
/// # Errors
///
/// The download, installer, or installed pair's verification fails.
pub fn draft_smoke_with(io: &mut impl InstallerIo, draft: &Draft, root: &Path) -> Result<()> {
    let script = if cfg!(windows) {
        "install.ps1"
    } else {
        "install.sh"
    };
    draft.download(io, &[script], root)?;

    let destination = root.join("installed pair");
    ensure!(
        io.status(
            &mut installer_command(&root.join(script), &draft.version, &destination),
            None
        )?
        .success(),
        "draft release install failed"
    );
    let _ = verify_installed_pair(io, &destination, &draft.version)?;
    Ok(())
}

/// Try the draft's musl archive in an Alpine container of this architecture.
fn run_container_smoke(draft: &Draft, image: &str, xtask: &Path) -> Result<()> {
    let docker = which::which("docker").context("locating `docker` on PATH")?;
    let temp = tempfile::tempdir().context("creating temporary directory")?;
    container_smoke_with(
        &mut SystemCommands,
        draft,
        image,
        xtask,
        &docker,
        temp.path(),
        env::consts::ARCH,
    )
}

/// Verifies the downloaded musl archive before allowing a network-isolated
/// container to exercise the local installer.
///
/// # Errors
///
/// Architecture, download, attestation, or container execution fails.
pub fn container_smoke_with(
    io: &mut impl Commands,
    draft: &Draft,
    image: &str,
    xtask: &Path,
    docker: &Path,
    assets: &Path,
    architecture: &str,
) -> Result<()> {
    let architecture = match architecture {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => bail!("no musl archive is released for {other}"),
    };
    let archive = format!("vlie-{}-linux-{architecture}-musl.tar.gz", draft.version);
    draft.download(io, &["install.sh", "SHA256SUMS", &archive], assets)?;
    draft.verify_attestation(io, &assets.join(&archive))?;

    let status = io
        .status(
            Command::new(docker)
                .env_remove("GH_TOKEN")
                .env_remove("GITHUB_TOKEN")
                .args(["run", "--rm", "--network", "none"])
                .arg("--volume")
                .arg(format!("{}:/dist:ro", assets.display()))
                .arg("--volume")
                .arg(format!("{}:/usr/local/bin/xtask:ro", xtask.display()))
                .arg(image)
                .args(["xtask", "installer-smoke", "--assets", "/dist"])
                .arg(&draft.version),
            None,
        )
        .context("running the installer in the container")?;
    ensure!(status.success(), "the installer failed in {image}");
    Ok(())
}
