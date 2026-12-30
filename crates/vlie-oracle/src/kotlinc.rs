// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reference kotlinc: a release `tests/oracle/reference.toml` pins, found
//! installed or downloaded into the user's cache.
//!
//! An installed compiler is used only when its `build.txt` names the pinned
//! version. Otherwise the release archive is fetched into
//! `~/.cache/vlie/kotlinc/<version>`, checked against the SHA-256 published
//! beside it, and reused from there.

use std::path::{Path, PathBuf};
use std::{env, fs};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::jdk::{fetch, hex, unpack};

/// The home of a kotlinc whose version is `version`: `KOTLIN_HOME`, the
/// compiler on `PATH`, or the cached download, whichever is first to match,
/// and a fresh download into the cache when none does.
pub(crate) fn reference_kotlinc(version: &str) -> Result<PathBuf> {
    let candidates = [
        env::var_os("KOTLIN_HOME").map(PathBuf::from),
        home_on_path(),
        Some(cached_home(version)),
    ];
    for home in candidates.into_iter().flatten() {
        if installed_version(&home).as_deref() == Some(version) {
            return Ok(home);
        }
    }
    download(version)
}

/// `home`'s compiler launcher, `home/bin/kotlinc`.
pub(crate) fn launcher(home: &Path) -> PathBuf {
    home.join("bin").join(if cfg!(windows) {
        "kotlinc.bat"
    } else {
        "kotlinc"
    })
}

/// The version of the installation at `home`, from its `build.txt`, such as
/// `2.4.21`.
pub(crate) fn installed_version(home: &Path) -> Option<String> {
    let text = fs::read_to_string(home.join("build.txt")).ok()?;
    Some(parse_build(&text).to_string())
}

/// The version in a `build.txt`, which may carry a build number, as
/// `2.4.21-release-301`.
fn parse_build(text: &str) -> &str {
    let text = text.trim();
    text.split_once("-release")
        .map_or(text, |(version, _)| version)
}

/// The home of the `kotlinc` on `PATH`, following symbolic links to the
/// install.
fn home_on_path() -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    let launcher = launcher(Path::new(""));
    let name = launcher.file_name()?;
    env::split_paths(&path).find_map(|dir| {
        let real = fs::canonicalize(dir.join(name)).ok()?;
        Some(real.parent()?.parent()?.to_path_buf())
    })
}

/// Where the download of `version` lives.
fn cached_home(version: &str) -> PathBuf {
    vlie_common::user_cache_dir().join("kotlinc").join(version)
}

/// The directory beside `target` that a download of `version` unpacks into,
/// one per release: `with_extension` would drop the patch number.
fn staging_of(target: &Path, version: &str) -> PathBuf {
    target.with_file_name(format!("{version}.partial"))
}

/// Download the Kotlin compiler `version` into the cache and return its home.
fn download(version: &str) -> Result<PathBuf> {
    let name = format!("kotlin-compiler-{version}.zip");
    let url = format!("https://github.com/JetBrains/kotlin/releases/download/v{version}/{name}");
    eprintln!("No kotlinc {version} installed; downloading it into the cache");
    let published = fetch(&format!("{url}.sha256"))?;
    let published = String::from_utf8_lossy(&published);
    let published = published.split_whitespace().next().unwrap_or_default();
    let archive = fetch(&url)?;
    let digest = hex(&Sha256::digest(&archive));
    if digest != published {
        bail!("{name} has SHA-256 {digest}, and the release publishes {published}");
    }
    let target = cached_home(version);
    // Unpack beside the target and move it into place whole, so a run
    // stopped part-way never leaves a compiler the version check would accept.
    let staging = staging_of(&target, version);
    if staging.exists() {
        fs::remove_dir_all(&staging).with_context(|| format!("removing {}", staging.display()))?;
    }
    fs::create_dir_all(&staging).with_context(|| format!("creating {}", staging.display()))?;
    unpack(&name, &archive, &staging)?;
    if target.exists() {
        fs::remove_dir_all(&target).with_context(|| format!("removing {}", target.display()))?;
    }
    fs::rename(staging.join("kotlinc"), &target)
        .with_context(|| format!("moving {name} into {}", target.display()))?;
    fs::remove_dir_all(&staging).ok();
    match installed_version(&target) {
        Some(found) if found == version => Ok(target),
        found => bail!(
            "the downloaded compiler in {} reports version {}, not {version}",
            target.display(),
            found.unwrap_or_else(|| "nothing".into())
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_patch_release_stages_beside_its_own_home() {
        let staging = |version| staging_of(&cached_home(version), version);
        assert_eq!(
            staging("2.4.21"),
            cached_home("2.4.21").with_file_name("2.4.21.partial")
        );
        assert_ne!(staging("2.4.21"), staging("2.4.20"));
    }

    #[test]
    fn the_version_comes_from_build_txt() {
        assert_eq!(parse_build("2.4.21\n"), "2.4.21");
        assert_eq!(parse_build("2.5.0-release-301\n"), "2.5.0");
        assert_eq!(parse_build("2.5.0-RC2\n"), "2.5.0-RC2");
    }
}
