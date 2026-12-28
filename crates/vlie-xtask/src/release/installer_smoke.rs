// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercise the published installer in a temporary directory against a draft.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, ensure};
use clap::Args;

#[derive(Args)]
pub(crate) struct InstallerSmokeArgs {
    /// Release version without leading `v`, e.g. `0.0.4-pre-alpha`.
    version: Option<String>,
    /// Internal proxy mode: wrap the real `gh` binary and corrupt downloaded archives.
    #[arg(long, hide = true)]
    corrupt_gh: Option<PathBuf>,
    /// Arguments forwarded to `gh` in `--corrupt-gh` mode.
    #[arg(last = true, hide = true)]
    gh_args: Vec<String>,
}

pub(crate) fn run(args: InstallerSmokeArgs) -> Result<ExitCode> {
    if let Some(real_gh) = args.corrupt_gh {
        return run_corrupt_gh(&real_gh, &args.gh_args);
    }
    let version = args
        .version
        .context("missing required <VERSION> argument")?;
    run_smoke(&version)?;
    Ok(ExitCode::SUCCESS)
}

fn run_corrupt_gh(real_gh: &Path, args: &[String]) -> Result<ExitCode> {
    let status = Command::new(real_gh)
        .args(args)
        .status()
        .with_context(|| format!("running {}", real_gh.display()))?;
    if status.success()
        && args.first().map(String::as_str) == Some("release")
        && args.get(1).map(String::as_str) == Some("download")
        && let Some(asset) = flag_value(args, "--pattern")
        && (asset.ends_with(".zip") || asset.ends_with(".tar.gz"))
        && let Some(dir) = flag_value(args, "--dir")
    {
        let mut archive = OpenOptions::new()
            .append(true)
            .open(Path::new(dir).join(asset))?;
        archive.write_all(b"corrupted")?;
    }
    Ok(match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::FAILURE,
    })
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let index = args.iter().position(|arg| arg == flag)?;
    args.get(index + 1).map(String::as_str)
}

fn run_smoke(version: &str) -> Result<()> {
    let windows = cfg!(windows);
    let script = if windows { "install.ps1" } else { "install.sh" };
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
    let run_installer = |path_env: Option<&std::ffi::OsStr>| -> Command {
        let mut cmd = if windows {
            let mut c = Command::new("pwsh");
            c.args(["-NoProfile", "-File"]);
            c
        } else {
            Command::new("sh")
        };
        cmd.arg(&script_path)
            .args(["--version", version, "--dir"])
            .arg(&destination);
        if let Some(path) = path_env {
            cmd.env("PATH", path);
        }
        cmd
    };

    ensure!(
        run_installer(None).status()?.success(),
        "initial install failed"
    );

    let suffix = if windows { ".exe" } else { "" };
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

    let before = (fs::read(&client)?, fs::read(&engine)?);
    ensure!(run_installer(None).status()?.success(), "reinstall failed");

    // Interpose only the download utility; corrupt the real downloaded archive.
    let proxy = root.join("proxy");
    fs::create_dir(&proxy)?;
    write_gh_proxy(&proxy, &github)?;

    let mut path_entries = vec![proxy];
    if let Some(existing) = env::var_os("PATH") {
        path_entries.extend(env::split_paths(&existing));
    }
    let joined_path = env::join_paths(path_entries)?;

    let result = run_installer(Some(&joined_path))
        .output()
        .context("running installer with corrupted archive proxy")?;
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

#[cfg(windows)]
fn write_gh_proxy(proxy_dir: &Path, real_gh: &Path) -> Result<()> {
    let self_exe = env::current_exe().context("locating current xtask executable")?;
    let shim = proxy_dir.join("gh.cmd");
    fs::write(
        &shim,
        format!(
            "@\"{}\" installer-smoke --corrupt-gh \"{}\" -- %*\r\n",
            self_exe.display(),
            real_gh.display()
        ),
    )?;
    Ok(())
}

#[cfg(not(windows))]
fn write_gh_proxy(proxy_dir: &Path, real_gh: &Path) -> Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    let self_exe = env::current_exe().context("locating current xtask executable")?;
    let shim = proxy_dir.join("gh");
    fs::write(
        &shim,
        format!(
            "#!/bin/sh\nexec '{}' installer-smoke --corrupt-gh '{}' -- \"$@\"\n",
            shell_escape(&self_exe),
            shell_escape(real_gh)
        ),
    )?;
    #[cfg(unix)]
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(not(windows))]
fn shell_escape(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "'\\''")
}
