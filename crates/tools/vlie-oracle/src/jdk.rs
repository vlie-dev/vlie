// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reference JDK: the javac version `tests/oracle/reference.toml` pins,
//! found installed or downloaded into the user's cache (ADR-0416).
//!
//! An installed JDK is used only when its `javac -version` names the pinned
//! version, because a comparison run with another javac measures that javac
//! (REQ-9794). Otherwise the Temurin release of that version is fetched from
//! the Adoptium API into `~/.cache/vlie/jdk/<version>`, checked against the
//! SHA-256 the API publishes, and reused from there (REQ-9795), so the
//! repository holds no JDK (REQ-9793).

use std::io::Write as _;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use vlie_fixtures::ReferencePins;

/// The archive of the Maven coordinate `group:artifact:version` in the local
/// Maven repository or Gradle's module cache, whichever holds it.
pub fn local_archive(coordinate: &str) -> Result<PathBuf> {
    let mut parts = coordinate.split(':');
    let (Some(group), Some(artifact), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        bail!("{coordinate:?} isn't a `group:artifact:version` coordinate");
    };
    let file = format!("{artifact}-{version}.jar");
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME isn't set")?;
    let maven = home
        .join(".m2/repository")
        .join(group.replace('.', "/"))
        .join(artifact)
        .join(version)
        .join(&file);
    if maven.is_file() {
        return Ok(maven);
    }
    let gradle = home
        .join(".gradle/caches/modules-2/files-2.1")
        .join(group)
        .join(artifact)
        .join(version);
    if let Ok(entries) = fs::read_dir(&gradle) {
        let mut found: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path().join(&file))
            .filter(|p| p.is_file())
            .collect();
        found.sort();
        if let Some(path) = found.into_iter().next() {
            return Ok(path);
        }
    }
    bail!(
        "{file} is in neither {} nor {}; fetch {coordinate} with Maven or Gradle first",
        maven.display(),
        gradle.display()
    )
}

/// The reference compiler pins of the workspace at `root`.
pub fn pins(root: &Path) -> Result<ReferencePins> {
    Ok(ReferencePins::load(root)?)
}

/// The default javac version `tests/oracle/reference.toml` under `root`
/// pins, such as `25.0.5`.
pub fn pinned_version(root: &Path) -> Result<String> {
    Ok(pins(root)?.javac.version)
}

/// The home of a JDK whose javac is `version` and which the machine has:
/// `given`, `JAVA_HOME`, the JDK on `PATH`, or the cached download, whichever
/// is first to match.
pub fn installed_jdk(given: Option<&Path>, version: &str) -> Option<PathBuf> {
    let candidates = [
        given.map(Path::to_path_buf),
        env::var_os("JAVA_HOME").map(PathBuf::from),
        home_on_path(),
        Some(cached_home(version)),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|home| javac_version(home).as_deref() == Some(version))
}

/// The home of a JDK whose javac is `version`: the [`installed_jdk`], or a
/// fresh download into the cache when there is none.
pub fn reference_jdk(given: Option<&Path>, version: &str) -> Result<PathBuf> {
    if let Some(home) = installed_jdk(given, version) {
        return Ok(home);
    }
    if let Some(home) = given {
        bail!(
            "{} has no javac {version}, the version tests/oracle/reference.toml pins",
            home.display()
        );
    }
    download(version)
}

/// `home`'s javac, `home/bin/javac`.
pub fn javac(home: &Path) -> PathBuf {
    home.join("bin")
        .join(if cfg!(windows) { "javac.exe" } else { "javac" })
}

/// The version `home`'s `javac -version` prints, or `None` when `home` has
/// no javac that runs.
fn javac_version(home: &Path) -> Option<String> {
    let output = Command::new(javac(home)).arg("-version").output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    parse_javac_version(&text)
}

/// The version in `javac -version` output, `javac 25.0.5`.
pub fn parse_javac_version(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix("javac "))
        .map(|v| v.trim().to_string())
}

/// The JDK home of the `javac` on `PATH`, following links out of a version
/// manager's shim directory.
fn home_on_path() -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path).find_map(|dir| {
        let javac = dir.join(if cfg!(windows) { "javac.exe" } else { "javac" });
        let real = fs::canonicalize(javac).ok()?;
        Some(real.parent()?.parent()?.to_path_buf())
    })
}

/// Where the download of `version` lives.
fn cached_home(version: &str) -> PathBuf {
    vlie_core::user_cache_dir().join("jdk").join(version)
}

/// One release of the Adoptium API's answer.
#[derive(Deserialize)]
struct Release {
    release_name: String,
    binaries: Vec<Binary>,
}

#[derive(Deserialize)]
struct Binary {
    package: Package,
}

#[derive(Deserialize)]
pub struct Package {
    pub name: String,
    pub link: String,
    pub checksum: String,
}

/// The Adoptium API query for the Temurin JDK of `version` on this machine:
/// a range holding that version alone, since the API names a release by its
/// full version, build number included.
pub fn release_query(version: &str, os: &str, arch: &str) -> Result<String> {
    let next = next_patch(version)?;
    Ok(format!(
        "https://api.adoptium.net/v3/assets/version/%5B{version}%2C{next}%29\
         ?architecture={arch}&image_type=jdk&jvm_impl=hotspot&os={os}\
         &project=jdk&release_type=ga&vendor=eclipse"
    ))
}

/// `version` with its last number one higher, the open end of its range.
pub fn next_patch(version: &str) -> Result<String> {
    let (head, last) = version
        .rsplit_once('.')
        .with_context(|| format!("version {version} has no patch number"))?;
    let last: u32 = last
        .parse()
        .with_context(|| format!("version {version} ends in no number"))?;
    Ok(format!("{head}.{}", last + 1))
}

/// The one package the API's `body` offers for a release named `jdk-<version>+N`.
pub fn pick_package(body: &str, version: &str) -> Result<Package> {
    let releases: Vec<Release> =
        serde_json::from_str(body).context("reading the Adoptium API's answer")?;
    let prefix = format!("jdk-{version}+");
    releases
        .into_iter()
        .filter(|r| r.release_name.starts_with(&prefix))
        .flat_map(|r| r.binaries)
        .map(|b| b.package)
        .find(|p| p.name.ends_with(".tar.gz") || p.name.ends_with(".zip"))
        .with_context(|| {
            format!("the Adoptium API lists no Temurin JDK {version} for this machine")
        })
}

/// The Adoptium names of this machine's operating system and architecture.
fn platform() -> Result<(&'static str, &'static str)> {
    let os = match env::consts::OS {
        "macos" => "mac",
        "linux" => "linux",
        "windows" => "windows",
        other => bail!("no Temurin JDK is published for the operating system {other}"),
    };
    let arch = match env::consts::ARCH {
        "aarch64" => "aarch64",
        "x86_64" => "x64",
        other => bail!("no Temurin JDK is published for the architecture {other}"),
    };
    Ok((os, arch))
}

/// The directory beside `target` that a download of `version` unpacks into,
/// one per release: `with_extension` would drop the last number.
pub fn staging_of(target: &Path, version: &str) -> PathBuf {
    target.with_file_name(format!("{version}.partial"))
}

/// Download the Temurin JDK `version` into the cache and return its home.
fn download(version: &str) -> Result<PathBuf> {
    let (os, arch) = platform()?;
    let query = release_query(version, os, arch)?;
    writeln!(
        std::io::stderr(),
        "No javac {version} installed; downloading Temurin {version} into the cache"
    )
    .expect("writing oracle output");
    let body = fetch(&query)?;
    let package = pick_package(&String::from_utf8_lossy(&body), version)?;
    let archive = fetch(&package.link)?;
    let digest = hex(&Sha256::digest(&archive));
    if digest != package.checksum {
        bail!(
            "{} has SHA-256 {digest}, and the Adoptium API publishes {}",
            package.name,
            package.checksum
        );
    }
    let target = cached_home(version);
    // Unpack beside the target and move it into place whole, so a run
    // stopped part-way never leaves a JDK the version check would accept.
    let staging = staging_of(&target, version);
    if staging.exists() {
        fs::remove_dir_all(&staging).with_context(|| format!("removing {}", staging.display()))?;
    }
    fs::create_dir_all(&staging).with_context(|| format!("creating {}", staging.display()))?;
    unpack(&package.name, &archive, &staging)?;
    let home =
        find_home(&staging).with_context(|| format!("{} holds no bin/javac", package.name))?;
    let relative = home
        .strip_prefix(&staging)
        .unwrap_or(Path::new(""))
        .to_path_buf();
    if target.exists() {
        fs::remove_dir_all(&target).with_context(|| format!("removing {}", target.display()))?;
    }
    // The cache holds the JDK home itself, so `cached_home` finds `bin/javac`
    // directly whatever directory layout the archive used.
    fs::rename(&home, &target)
        .with_context(|| format!("moving {} into {}", relative.display(), target.display()))?;
    fs::remove_dir_all(&staging).ok();
    match javac_version(&target) {
        Some(found) if found == version => Ok(target),
        found => bail!(
            "the downloaded JDK in {} reports javac {}, not {version}",
            target.display(),
            found.unwrap_or_else(|| "nothing".into())
        ),
    }
}

/// Unpack the archive called `name`, whose content is `bytes`, into
/// `staging`. Adoptium publishes a `.zip` for Windows and a `.tar.gz` for
/// the other systems.
pub fn unpack(name: &str, bytes: &[u8], staging: &Path) -> Result<()> {
    let context = || format!("unpacking {name}");
    if name.ends_with(".tar.gz") {
        tar::Archive::new(flate2::read::GzDecoder::new(bytes))
            .unpack(staging)
            .with_context(context)
    } else if name.ends_with(".zip") {
        zip::ZipArchive::new(Cursor::new(bytes))
            .and_then(|mut archive| archive.extract(staging))
            .with_context(context)
    } else {
        bail!("{name} is neither a .tar.gz nor a .zip archive")
    }
}

/// The directory under `root` holding `bin/javac`: the archive's top
/// directory on Linux, its `Contents/Home` on macOS.
pub fn find_home(root: &Path) -> Option<PathBuf> {
    walkdir::WalkDir::new(root)
        .max_depth(4)
        .into_iter()
        .filter_map(Result::ok)
        .find(|e| e.file_type().is_dir() && javac(e.path()).is_file())
        .map(|e| e.path().to_path_buf())
}

pub fn fetch(url: &str) -> Result<Vec<u8>> {
    let response = ureq::get(url)
        .call()
        .with_context(|| format!("downloading {url}"))?;
    let mut body = Vec::new();
    response
        .into_body()
        .as_reader()
        .read_to_end(&mut body)
        .with_context(|| format!("reading {url}"))?;
    Ok(body)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
