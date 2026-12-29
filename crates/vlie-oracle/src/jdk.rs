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

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The pin file, as `cargo xtask verdict` reads it too.
#[derive(Deserialize)]
struct Reference {
    javac: Pin,
    #[serde(default)]
    processors: Processors,
}

/// Each bundled processor plugin's processor, by extension id, as the Maven
/// coordinate `group:artifact:version` of the archive a fixture's
/// `processors:` puts on the verdict's processor path (ADR-0686).
#[derive(Default, Deserialize)]
pub(crate) struct Processors {
    #[serde(flatten)]
    default: std::collections::BTreeMap<String, String>,
    /// The processors an explicit target release replaces, as an older
    /// javac runs the processor its verdicts were recorded with.
    #[serde(default)]
    releases: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

impl Processors {
    /// The coordinate that extension `id` pins for a fixture at the explicit
    /// target `release`, if the fixture states one.
    pub(crate) fn coordinate(&self, id: &str, release: Option<u8>) -> Option<&str> {
        release
            .and_then(|level| self.releases.get(&level.to_string())?.get(id))
            .or_else(|| self.default.get(id))
            .map(String::as_str)
    }
}

/// The processors `tests/oracle/reference.toml` under `root` pins.
pub(crate) fn pinned_processors(root: &Path) -> Result<Processors> {
    let path = root.join("tests/oracle/reference.toml");
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let reference: Reference =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(reference.processors)
}

/// The archive of the Maven coordinate `group:artifact:version` in the local
/// Maven repository or Gradle's module cache, whichever holds it.
pub(crate) fn local_archive(coordinate: &str) -> Result<PathBuf> {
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

/// Default reference javac and overrides keyed by explicit target release.
#[derive(Deserialize)]
pub(crate) struct Pin {
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) releases: std::collections::BTreeMap<String, String>,
}

/// The javac version `tests/oracle/reference.toml` under `root` pins, such
/// as `25.0.5`.
pub(crate) fn pinned_version(root: &Path) -> Result<String> {
    Ok(javac_pins(root)?.version)
}

/// Reads the default reference and per-release verdict pins.
pub(crate) fn javac_pins(root: &Path) -> Result<Pin> {
    let path = root.join("tests/oracle/reference.toml");
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let reference: Reference =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(reference.javac)
}

/// The home of a JDK whose javac is `version`: `given`, `JAVA_HOME`, the JDK
/// on `PATH`, or the cached download, whichever is first to match, and a
/// fresh download into the cache when none does.
pub(crate) fn reference_jdk(given: Option<&Path>, version: &str) -> Result<PathBuf> {
    let candidates = [
        given.map(Path::to_path_buf),
        env::var_os("JAVA_HOME").map(PathBuf::from),
        home_on_path(),
        Some(cached_home(version)),
    ];
    for home in candidates.into_iter().flatten() {
        if javac_version(&home).as_deref() == Some(version) {
            return Ok(home);
        }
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
pub(crate) fn javac(home: &Path) -> PathBuf {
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
fn parse_javac_version(text: &str) -> Option<String> {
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
    vlie_common::user_cache_dir().join("jdk").join(version)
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
struct Package {
    name: String,
    link: String,
    checksum: String,
}

/// The Adoptium API query for the Temurin JDK of `version` on this machine:
/// a range holding that version alone, since the API names a release by its
/// full version, build number included.
fn release_query(version: &str, os: &str, arch: &str) -> Result<String> {
    let next = next_patch(version)?;
    Ok(format!(
        "https://api.adoptium.net/v3/assets/version/%5B{version}%2C{next}%29\
         ?architecture={arch}&image_type=jdk&jvm_impl=hotspot&os={os}\
         &project=jdk&release_type=ga&vendor=eclipse"
    ))
}

/// `version` with its last number one higher, the open end of its range.
fn next_patch(version: &str) -> Result<String> {
    let (head, last) = version
        .rsplit_once('.')
        .with_context(|| format!("version {version} has no patch number"))?;
    let last: u32 = last
        .parse()
        .with_context(|| format!("version {version} ends in no number"))?;
    Ok(format!("{head}.{}", last + 1))
}

/// The one package the API's `body` offers for a release named `jdk-<version>+N`.
fn pick_package(body: &str, version: &str) -> Result<Package> {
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

/// Download the Temurin JDK `version` into the cache and return its home.
fn download(version: &str) -> Result<PathBuf> {
    let (os, arch) = platform()?;
    let query = release_query(version, os, arch)?;
    eprintln!("No javac {version} installed; downloading Temurin {version} into the cache");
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
    let staging = target.with_extension("partial");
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
fn unpack(name: &str, bytes: &[u8], staging: &Path) -> Result<()> {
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
fn find_home(root: &Path) -> Option<PathBuf> {
    walkdir::WalkDir::new(root)
        .max_depth(4)
        .into_iter()
        .filter_map(Result::ok)
        .find(|e| e.file_type().is_dir() && javac(e.path()).is_file())
        .map(|e| e.path().to_path_buf())
}

fn fetch(url: &str) -> Result<Vec<u8>> {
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_comes_from_javac_dash_version() {
        assert_eq!(
            parse_javac_version("javac 25.0.5\n").as_deref(),
            Some("25.0.5")
        );
        assert_eq!(
            parse_javac_version("Picked up JAVA_TOOL_OPTIONS: -Xmx1g\njavac 21.0.2\n").as_deref(),
            Some("21.0.2")
        );
        assert_eq!(parse_javac_version("openjdk 25.0.5\n"), None);
    }

    #[test]
    fn the_query_names_a_range_holding_the_pinned_version_alone() {
        let q = release_query("25.0.5", "mac", "aarch64").unwrap();
        assert!(q.contains("/version/%5B25.0.5%2C25.0.6%29?"), "{q}");
        assert!(
            q.contains("os=mac") && q.contains("architecture=aarch64"),
            "{q}"
        );
        assert!(next_patch("25").is_err());
    }

    #[test]
    fn the_package_is_the_pinned_releases_archive() {
        let body = r#"[
          {"release_name": "jdk-25.0.6+3", "binaries": [{"package":
            {"name": "x_25.0.6.tar.gz", "link": "https://a/6", "checksum": "6"}}]},
          {"release_name": "jdk-25.0.5+8", "binaries": [{"package":
            {"name": "OpenJDK25U-jdk_aarch64_mac_hotspot_25.0.5_8.tar.gz",
             "link": "https://a/5", "checksum": "5"}}]}
        ]"#;
        let p = pick_package(body, "25.0.5").unwrap();
        assert_eq!((p.link.as_str(), p.checksum.as_str()), ("https://a/5", "5"));
        assert!(pick_package("[]", "25.0.5").is_err());
    }

    #[test]
    fn the_home_is_where_bin_javac_is() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("jdk-25.0.5+8/Contents/Home");
        fs::create_dir_all(home.join("bin")).unwrap();
        fs::write(javac(&home), "").unwrap();
        assert_eq!(find_home(dir.path()).as_deref(), Some(home.as_path()));
    }

    /// A stored zip holding `jdk-x/bin/javac` and `jdk-x/bin/javac.exe`, each
    /// with the content `javac`.
    const JDK_ZIP: &[u8] = b"\
        PK\x03\x04\x14\x00\x00\x00\x00\x00\x00\x00!\x00qv\x1bn\x05\x00\x00\x00\x05\
        \x00\x00\x00\x0f\x00\x00\x00jdk-x/bin/javacjavacPK\x03\x04\x14\x00\x00\x00\
        \x00\x00\x00\x00!\x00qv\x1bn\x05\x00\x00\x00\x05\x00\x00\x00\x13\x00\x00\
        \x00jdk-x/bin/javac.exejavacPK\x01\x02\x14\x03\x14\x00\x00\x00\x00\x00\x00\
        \x00!\x00qv\x1bn\x05\x00\x00\x00\x05\x00\x00\x00\x0f\x00\x00\x00\x00\x00\
        \x00\x00\x00\x00\x00\x00\x80\x01\x00\x00\x00\x00jdk-x/bin/javacPK\x01\x02\
        \x14\x03\x14\x00\x00\x00\x00\x00\x00\x00!\x00qv\x1bn\x05\x00\x00\x00\x05\
        \x00\x00\x00\x13\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x80\x012\x00\
        \x00\x00jdk-x/bin/javac.exePK\x05\x06\x00\x00\x00\x00\x02\x00\x02\x00~\x00\
        \x00\x00h\x00\x00\x00\x00\x00";

    #[test]
    fn a_zip_archive_unpacks_into_a_jdk_home() {
        let staging = tempfile::tempdir().unwrap();
        unpack("jdk-x.zip", JDK_ZIP, staging.path()).unwrap();

        let home = find_home(staging.path()).unwrap();
        assert_eq!(home, staging.path().join("jdk-x"));
        assert_eq!(fs::read(javac(&home)).unwrap(), b"javac");
    }

    #[test]
    fn a_tar_gz_archive_unpacks_into_a_jdk_home() {
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut builder = tar::Builder::new(gzip);
        let mut header = tar::Header::new_gnu();
        header.set_size(5);
        header.set_mode(0o755);
        let entry = if cfg!(windows) {
            "jdk-x/bin/javac.exe"
        } else {
            "jdk-x/bin/javac"
        };
        builder
            .append_data(&mut header, entry, b"javac".as_slice())
            .unwrap();
        let archive = builder.into_inner().unwrap().finish().unwrap();

        let staging = tempfile::tempdir().unwrap();
        unpack("jdk-x.tar.gz", &archive, staging.path()).unwrap();

        let home = find_home(staging.path()).unwrap();
        assert_eq!(home, staging.path().join("jdk-x"));
        assert_eq!(fs::read(javac(&home)).unwrap(), b"javac");
    }

    #[test]
    fn a_release_replaces_the_processor_it_pins() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("tests/oracle")).unwrap();
        fs::write(
            dir.path().join("tests/oracle/reference.toml"),
            "[javac]\nversion = \"27\"\n[processors]\na = \"g:a:2\"\nb = \"g:b:2\"\n\
             [processors.releases.25]\na = \"g:a:1\"\n",
        )
        .unwrap();
        let processors = pinned_processors(dir.path()).unwrap();
        assert_eq!(processors.coordinate("a", Some(25)), Some("g:a:1"));
        assert_eq!(processors.coordinate("b", Some(25)), Some("g:b:2"));
        assert_eq!(processors.coordinate("a", Some(26)), Some("g:a:2"));
        assert_eq!(processors.coordinate("a", None), Some("g:a:2"));
        assert_eq!(processors.coordinate("c", None), None);
    }

    #[test]
    fn the_pin_is_read_from_reference_toml() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("tests/oracle")).unwrap();
        fs::write(
            dir.path().join("tests/oracle/reference.toml"),
            "[javac]\nversion = \"25.0.5\"\n[javac.releases]\n26 = \"26.0.2.1\"\n",
        )
        .unwrap();
        assert_eq!(pinned_version(dir.path()).unwrap(), "25.0.5");
        let pins = javac_pins(dir.path()).unwrap();
        assert_eq!(pins.releases["26"], "26.0.2.1");
    }
}
