// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercise the release installers against local candidate assets or a draft release.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::Value;

use super::canonical_path;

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
fn repository(argument: Option<String>, workflow: Option<String>) -> Result<String> {
    if let Some(named) = argument.or(workflow.filter(|name| !name.is_empty())) {
        return Ok(named);
    }
    let canonical = env!("CARGO_PKG_REPOSITORY")
        .strip_prefix("https://github.com/")
        .context("the workspace manifest names no GitHub repository")?;
    Ok(canonical.to_owned())
}

/// A release that is not public yet, which only an authenticated `gh` can read.
struct Draft {
    github: PathBuf,
    repository: String,
    version: String,
}

impl Draft {
    fn tag(&self) -> String {
        format!("v{}", self.version)
    }

    fn download(&self, assets: &[&str], directory: &Path) -> Result<()> {
        let mut command = Command::new(&self.github);
        command
            .args(["release", "download", &self.tag()])
            .args(["--repo", &self.repository]);
        for asset in assets {
            command.args(["--pattern", asset]);
        }
        let status = command
            .arg("--dir")
            .arg(directory)
            .status()
            .with_context(|| format!("downloading {assets:?} from the draft release"))?;
        ensure!(status.success(), "gh release download failed");
        Ok(())
    }

    fn verify_attestation(&self, asset: &Path) -> Result<()> {
        let workflow = format!("{}/.github/workflows/release.yml", self.repository);
        let status = Command::new(&self.github)
            .args(["attestation", "verify"])
            .arg(asset)
            .args(["--repo", &self.repository])
            .args(["--signer-workflow", &workflow])
            .args(["--source-ref", &format!("refs/tags/{}", self.tag())])
            .status()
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
    let json_output = Command::new(&client)
        .args(["version", "--json"])
        .output()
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
        engine.is_file(),
        "installed engine missing at {}",
        engine.display()
    );
    let engine_output = Command::new(&engine)
        .arg("--build-id")
        .output()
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

fn run_draft_smoke(draft: &Draft) -> Result<()> {
    let script = if cfg!(windows) {
        "install.ps1"
    } else {
        "install.sh"
    };
    let temp = tempfile::tempdir().context("creating temporary directory")?;
    let root = temp.path();
    draft.download(&[script], root)?;

    let destination = root.join("installed pair");
    ensure!(
        installer_command(&root.join(script), &draft.version, &destination)
            .status()?
            .success(),
        "draft release install failed"
    );
    let _ = verify_installed_pair(&destination, &draft.version)?;
    Ok(())
}

/// Try the draft's musl archive in an Alpine container of this architecture.
fn run_container_smoke(draft: &Draft, image: &str, xtask: &Path) -> Result<()> {
    let architecture = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => bail!("no musl archive is released for {other}"),
    };
    let archive = format!("vlie-{}-linux-{architecture}-musl.tar.gz", draft.version);
    let docker = which::which("docker").context("locating `docker` on PATH")?;
    let temp = tempfile::tempdir().context("creating temporary directory")?;
    let assets = temp.path();
    draft.download(&["install.sh", "SHA256SUMS", &archive], assets)?;
    draft.verify_attestation(&assets.join(&archive))?;

    let status = Command::new(docker)
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .args(["run", "--rm", "--network", "none"])
        .arg("--volume")
        .arg(format!("{}:/dist:ro", assets.display()))
        .arg("--volume")
        .arg(format!("{}:/usr/local/bin/xtask:ro", xtask.display()))
        .arg(image)
        .args(["xtask", "installer-smoke", "--assets", "/dist"])
        .arg(&draft.version)
        .status()
        .context("running the installer in the container")?;
    ensure!(status.success(), "the installer failed in {image}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installers_smoke_repository_prefers_the_argument_then_the_workflow() {
        let some = |name: &str| Some(name.to_owned());
        for (argument, workflow, expected) in [
            (some("me/fork"), some("other/vlie"), "me/fork"),
            (None, some("other/vlie"), "other/vlie"),
            (None, some(""), "vlie-dev/vlie"),
            (None, None, "vlie-dev/vlie"),
        ] {
            assert_eq!(repository(argument, workflow).unwrap(), expected);
        }
    }
}
