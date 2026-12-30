// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercise the release installers against local candidate assets or a draft release.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, ensure};
use clap::Args;

use super::canonical_path;

#[derive(Args)]
pub(crate) struct InstallerSmokeArgs {
    /// Release version without leading `v`, e.g. `0.0.4-pre-alpha`.
    version: String,
    /// Local distribution directory for offline preparation checks.
    #[arg(long)]
    assets: Option<PathBuf>,
}

pub(crate) fn run(args: InstallerSmokeArgs) -> Result<ExitCode> {
    if let Some(assets) = args.assets {
        let assets = canonical_path(&assets)?;
        run_local_smoke(&args.version, &assets)?;
    } else {
        run_draft_smoke(&args.version)?;
    }
    Ok(ExitCode::SUCCESS)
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

fn verify_installed_pair(destination: &Path, version: &str) -> Result<(PathBuf, PathBuf)> {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let client = destination.join(format!("vlie{suffix}"));
    let engine = destination.join(format!("vlied{suffix}"));

    let version_output = Command::new(&client)
        .arg("version")
        .output()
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
    ensure!(
        engine.is_file(),
        "installed engine missing at {}",
        engine.display()
    );
    let engine_output = Command::new(&engine)
        .arg("--build-id")
        .output()
        .context("running installed vlied --build-id")?;
    ensure!(
        engine_output.status.success() && !String::from_utf8(engine_output.stdout)?.trim().is_empty(),
        "installed vlied --build-id failed"
    );
    Ok((client, engine))
}

fn run_local_smoke(version: &str, assets: &Path) -> Result<()> {
    let script = if cfg!(windows) {
        "install.ps1"
    } else {
        "install.sh"
    };
    let temp = tempfile::tempdir().context("creating temporary directory")?;
    let root = temp.path();
    let local_assets = root.join("assets");
    fs::create_dir(&local_assets)?;

    for entry in fs::read_dir(assets)
        .with_context(|| format!("reading local assets in {}", assets.display()))?
    {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            fs::copy(entry.path(), local_assets.join(entry.file_name()))?;
        }
    }

    let script_path = local_assets.join(script);
    ensure!(
        script_path.is_file(),
        "missing installer script at {}",
        script_path.display()
    );
    let destination = root.join("installed pair");

    let run_local = || {
        let mut cmd = installer_command(&script_path, version, &destination);
        cmd.arg("--assets").arg(&local_assets);
        cmd
    };

    ensure!(run_local().status()?.success(), "initial install failed");
    let (client, engine) = verify_installed_pair(&destination, version)?;
    let before = (fs::read(&client)?, fs::read(&engine)?);

    ensure!(run_local().status()?.success(), "reinstall failed");

    let mut corrupted = 0usize;
    for entry in fs::read_dir(&local_assets)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".tar.gz") || name.ends_with(".zip") {
            let mut archive = OpenOptions::new().append(true).open(&path)?;
            archive.write_all(b"corrupted")?;
            corrupted += 1;
        }
    }
    ensure!(corrupted > 0, "no release archive found to corrupt");

    let result = run_local()
        .output()
        .context("running installer with corrupted local archive")?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    ensure!(!result.status.success(), "Corrupted archive was accepted");
    ensure!(
        stderr.contains("does not match SHA256SUMS"),
        "expected SHA256SUMS mismatch in stderr:\n{stderr}"
    );
    let after = (fs::read(&client)?, fs::read(&engine)?);
    ensure!(after == before, "Failed install changed the pair");
    Ok(())
}

fn run_draft_smoke(version: &str) -> Result<()> {
    let script = if cfg!(windows) {
        "install.ps1"
    } else {
        "install.sh"
    };
    let github = which::which("gh").context("locating `gh` on PATH")?;
    let temp = tempfile::tempdir().context("creating temporary directory")?;
    let root = temp.path();

    let download = Command::new(&github)
        .args([
            "release",
            "download",
            &format!("v{version}"),
            "--repo",
            "vlie-dev/vlie",
            "--pattern",
            script,
            "--dir",
        ])
        .arg(root)
        .status()
        .context("downloading installer from draft release")?;
    ensure!(download.success(), "gh release download failed");

    let destination = root.join("installed pair");
    let script_path = root.join(script);
    ensure!(
        installer_command(&script_path, version, &destination)
            .status()?
            .success(),
        "draft release install failed"
    );
    let _ = verify_installed_pair(&destination, version)?;
    Ok(())
}
