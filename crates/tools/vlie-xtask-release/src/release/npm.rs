// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release publish-npm`: the `coc-vlie` package.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;

use super::{canonical_path, capture, run_command, version};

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
    let tarball = canonical_path(&args.tarball)?;
    let tag = dist_tag(&args.version)?;
    let package = format!("{PACKAGE}@{}", args.version);
    let published = is_published(&package, &args.version)?;
    if published {
        let _ = writeln!(std::io::stdout(), "{package} is already published.");
    } else {
        let mut publish = Command::new("npm");
        publish.arg("publish").arg(&tarball);
        publish.args(["--tag", tag, "--access", "public", "--provenance"]);
        run_command("npm publish", &mut publish)?;
    }

    // A new version takes a moment to appear.
    let wait = Duration::from_secs(args.retry_seconds);
    retry(wait, || {
        // What a failed attempt left must not decide the next one.
        let prefix = tempfile::tempdir()?;
        let mut install = Command::new("npm");
        install.args(["install", "--prefix"]).arg(prefix.path());
        install.args(["--omit=dev", "--no-audit", "--no-fund", "--ignore-scripts"]);
        install.args(["--legacy-peer-deps", &package]);
        run_command("npm install", &mut install)
    })
    .with_context(|| format!("{package} doesn't install from the registry"))?;
    let served = retry(wait, || served(&package))
        .with_context(|| format!("the registry doesn't serve {package}"))?;
    ensure!(
        served == fs::read(&tarball)?,
        "the registry's {package} differs from the tested tarball"
    );
    // A rerun may follow a newer release, which then holds the dist-tag.
    if !published {
        retry(wait, || {
            let field = format!("dist-tags.{tag}");
            let named = capture(Command::new("npm").args(["view", PACKAGE, &field]))?;
            ensure!(named == args.version, "{tag} names {named}");
            Ok(())
        })
        .with_context(|| format!("the {tag} dist-tag doesn't name {}", args.version))?;
    }
    let _ = writeln!(std::io::stdout(), "{package} installs from the registry.");
    Ok(())
}

/// A stable release is `latest`, and any other `next` (REQ-6064, REQ-0957).
fn dist_tag(release: &str) -> Result<&'static str> {
    Ok(if version::parse(release)?.pre.is_empty() {
        "latest"
    } else {
        "next"
    })
}

/// Whether the registry has the version. Only "not found" means that it
/// hasn't, and any other failure is an error.
fn is_published(package: &str, version: &str) -> Result<bool> {
    let output = Command::new("npm")
        .args(["view", package, "version"])
        .output()
        .context("running npm")?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim() == version);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    if error.contains("E404") {
        return Ok(false);
    }
    bail!("npm view failed: {error}")
}

/// The file that the registry serves.
fn served(package: &str) -> Result<Vec<u8>> {
    let directory = tempfile::tempdir()?;
    let mut pack = Command::new("npm");
    pack.args(["pack", package, "--silent", "--pack-destination"]);
    let printed = capture(pack.arg(directory.path()))?;
    let name = printed.lines().last().context("npm pack named no file")?;
    fs::read(directory.path().join(name)).with_context(|| format!("reading {name}"))
}

fn retry<T>(wait: Duration, mut check: impl FnMut() -> Result<T>) -> Result<T> {
    for attempt in 1.. {
        let error = match check() {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        if attempt == ATTEMPTS {
            return Err(error);
        }
        let _ = writeln!(
            std::io::stderr(),
            "The registry isn't ready (attempt {attempt}): {error:#}"
        );
        std::thread::sleep(wait);
    }
    unreachable!("the last attempt returns")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_stable_release_is_the_latest() {
        assert_eq!(dist_tag("1.0.0").unwrap(), "latest");
        assert_eq!(dist_tag("0.0.5-pre-alpha").unwrap(), "next");
        assert!(dist_tag("1.0").is_err());
    }

    #[test]
    fn a_check_is_repeated_ten_times() {
        let mut calls = 0;
        let value = retry(Duration::ZERO, || {
            calls += 1;
            ensure!(calls == 3, "not yet");
            Ok("served")
        });
        assert_eq!(value.unwrap(), "served");
        assert_eq!(calls, 3);
        let mut calls = 0;
        let result: Result<()> = retry(Duration::ZERO, || {
            calls += 1;
            bail!("never")
        });
        assert!(result.is_err());
        assert_eq!(calls, 10);
    }
}
