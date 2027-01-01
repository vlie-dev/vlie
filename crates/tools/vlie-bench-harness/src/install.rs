// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Installing the compared servers and the shared JDK under
//! `~/.cache/vlie/bench/install/` (ADR-0486, SPC-0831).
//!
//! A server or JDK whose pinned version is missing is downloaded with
//! `curl`, checked against its SHA-256 and refused on a mismatch, unpacked
//! with the system `tar` or `unzip`, built where its description says so,
//! and marked installed only once all of that succeeded (REQ-3971,
//! REQ-3972). Every JVM-hosted server runs on the one Temurin JDK that
//! `servers/jdk.toml` pins, never on `JAVA_HOME` or `PATH` (REQ-3974).
//! Installing never runs inside a clock; the caller installs before it
//! starts one (REQ-3973). Progress goes to stderr.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::servers::{Description, Download, Source, validate_download};

/// The shared JDK's pin, compiled in so every run reads the same one.
const JDK_PIN: &str = include_str!("../servers/jdk.toml");

/// The directory the JDK installs under, beside the servers' identifiers.
const JDK_DIR: &str = "jdk";

/// The file whose presence, holding the install's fingerprint, marks an
/// installation complete.
const MARKER: &str = ".vlie-bench-installed";

/// The install cache size above which a run prints a notice.
const NOTICE_BYTES: u64 = 10 * 1024 * 1024 * 1024;

/// The pinned JDK, as `servers/jdk.toml` holds it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JdkPin {
    /// The vendor and build, such as `Eclipse Temurin`.
    vendor: String,
    /// The release name, such as `jdk-25.0.5.1+2`.
    release: String,
    /// Where the pins were read from.
    #[expect(
        dead_code,
        reason = "`deny_unknown_fields` needs the key declared; it records provenance for the reader of jdk.toml, and no code reads it"
    )]
    source: String,
    /// The download for each `<os>-<arch>`.
    platforms: BTreeMap<String, JdkPlatform>,
}

/// One platform's JDK download.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JdkPlatform {
    url: String,
    sha256: Option<String>,
    #[serde(default)]
    strip: u32,
    /// The JDK home inside the unpacked archive: `Contents/Home` on macOS.
    #[serde(default)]
    home: String,
}

impl JdkPlatform {
    fn download(&self) -> Download {
        Download {
            url: self.url.clone(),
            sha256: self.sha256.clone(),
            strip: self.strip,
        }
    }
}

/// `~/.cache/vlie/bench/install`, where every installation lives.
pub fn root() -> PathBuf {
    vlie_core::user_cache_dir().join("bench").join("install")
}

/// The installation of `desc`, installing it first when it is missing or
/// incomplete. A server built from the checkout is built in `repo_root`,
/// and that is its installation. `jdk` is the JDK a build runs with.
pub fn ensure(desc: &Description, repo_root: &Path, jdk: Option<&Path>) -> Result<PathBuf> {
    ensure_in(&root(), desc, repo_root, jdk)
}

fn ensure_in(
    root: &Path,
    desc: &Description,
    repo_root: &Path,
    jdk: Option<&Path>,
) -> Result<PathBuf> {
    let Some(download) = desc.install.source.download() else {
        let _ = writeln!(
            std::io::stderr(),
            "Building {} {} in {}",
            desc.name,
            desc.version,
            repo_root.display()
        );
        build(&desc.install.build, repo_root, jdk)
            .with_context(|| format!("building {}", desc.name))?;
        desc.entry(repo_root)?;
        return Ok(repo_root.to_path_buf());
    };
    validate_download(&desc.id, download)?;
    let dir = root.join(&desc.id).join(dir_name(&desc.version));
    let fingerprint = fingerprint(download, &desc.install.build, &desc.install.entry);
    if is_installed(&dir, &fingerprint) && desc.entry(&dir).is_ok() {
        return Ok(dir);
    }
    let _ = writeln!(
        std::io::stderr(),
        "Installing {} {} into {}",
        desc.name,
        desc.version,
        dir.display()
    );
    let unzip = matches!(desc.install.source, Source::Vsix(_));
    fetch_and_unpack(download, &dir, unzip)?;
    let built = build(&desc.install.build, &dir, jdk)
        .with_context(|| format!("building {}", desc.name))
        .and_then(|()| desc.entry(&dir));
    if let Err(error) = built {
        let _ = fs::remove_dir_all(&dir);
        return Err(error);
    }
    mark(&dir, &fingerprint)?;
    Ok(dir)
}

/// The home of the pinned Temurin JDK for this machine, installing it first
/// when it is missing. On macOS the home is the archive's `Contents/Home`.
pub fn ensure_jdk() -> Result<PathBuf> {
    ensure_jdk_in(&root(), &jdk_pin()?)
}

fn ensure_jdk_in(root: &Path, pin: &JdkPin) -> Result<PathBuf> {
    let key = platform_key();
    let platform = pin.platforms.get(&key).with_context(|| {
        format!(
            "servers/{} pins no JDK for {key}; it pins {}",
            crate::servers::JDK_FILE,
            pin.platforms.keys().cloned().collect::<Vec<_>>().join(", ")
        )
    })?;
    let download = platform.download();
    validate_download(JDK_DIR, &download)?;
    let dir = root.join(JDK_DIR).join(dir_name(&pin.release));
    let home = dir.join(&platform.home);
    let java = home.join("bin").join("java");
    let fingerprint = fingerprint(&download, &[], &platform.home);
    if is_installed(&dir, &fingerprint) && java.is_file() {
        return Ok(home);
    }
    let _ = writeln!(
        std::io::stderr(),
        "Installing {} {} into {}",
        pin.vendor,
        pin.release,
        dir.display()
    );
    fetch_and_unpack(&download, &dir, false)?;
    if !java.is_file() {
        let _ = fs::remove_dir_all(&dir);
        bail!("{} has no bin/java after unpacking", home.display());
    }
    mark(&dir, &fingerprint)?;
    Ok(home)
}

/// The pinned JDK's release name, such as `jdk-25.0.5.1+2`, for the record.
pub fn jdk_release() -> Result<String> {
    Ok(jdk_pin()?.release)
}

fn jdk_pin() -> Result<JdkPin> {
    toml::from_str(JDK_PIN).context("parsing servers/jdk.toml")
}

/// This machine as `servers/jdk.toml` keys its platforms, such as
/// `macos-aarch64` or `linux-x64`.
fn platform_key() -> String {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        other => other,
    };
    format!("{}-{arch}", std::env::consts::OS)
}

/// Remove every installation no description in `descs` pins and every
/// JDK but the pinned one, and return the bytes removed.
pub fn prune(descs: &[Description]) -> Result<u64> {
    let release = jdk_release()?;
    prune_in(&root(), descs, &release)
}

fn prune_in(root: &Path, descs: &[Description], jdk_release: &str) -> Result<u64> {
    let mut pinned: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for desc in descs {
        if desc.install.source.download().is_some() {
            pinned
                .entry(desc.id.clone())
                .or_default()
                .push(dir_name(&desc.version));
        }
    }
    pinned.insert(JDK_DIR.to_string(), vec![dir_name(jdk_release)]);
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e).with_context(|| format!("reading {}", root.display())),
    };
    let mut removed = 0;
    for entry in entries {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(versions) = pinned.get(&name).filter(|_| path.is_dir()) else {
            removed += remove(&path)?;
            continue;
        };
        for version in fs::read_dir(&path)? {
            let version = version?.path();
            let keep = version
                .file_name()
                .is_some_and(|n| versions.iter().any(|v| n == v.as_str()));
            if !keep {
                removed += remove(&version)?;
            }
        }
    }
    Ok(removed)
}

/// The install cache's size on disk, in bytes.
pub fn cache_size() -> u64 {
    size(&root())
}

/// The notice a run prints once when the install cache exceeds 10 GB.
pub fn size_notice() -> Option<String> {
    let bytes = cache_size();
    (bytes > NOTICE_BYTES).then(|| {
        format!(
            "The server install cache {} holds {:.1} GB; `bench servers --prune` removes \
             versions no description pins",
            root().display(),
            bytes as f64 / 1e9
        )
    })
}

/// Download `download` and unpack it into `dir`, replacing whatever is
/// there. A download whose SHA-256 differs from the pin is deleted and
/// refused (REQ-3972).
fn fetch_and_unpack(download: &Download, dir: &Path, force_unzip: bool) -> Result<()> {
    let parent = dir.parent().context("an install directory has a parent")?;
    fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let archive = parent.join(format!("{name}.download"));
    let staging = parent.join(format!("{name}.partial"));
    for stale in [dir, staging.as_path()] {
        if stale.exists() {
            fs::remove_dir_all(stale).with_context(|| format!("removing {}", stale.display()))?;
        }
    }
    fetch(&download.url, &archive)?;
    let expected = download.sha256.as_deref().unwrap_or_default();
    let actual = sha256_file(&archive)?;
    if actual != expected {
        let _ = fs::remove_file(&archive);
        bail!(
            "{} has SHA-256 {actual}, and its description pins {expected}; \
             the download was deleted",
            download.url
        );
    }
    let unpacked = unpack(
        &archive,
        &staging,
        &download.url,
        force_unzip,
        download.strip,
    );
    let _ = fs::remove_file(&archive);
    let top = match unpacked {
        Ok(top) => top,
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    fs::rename(&top, dir)
        .with_context(|| format!("moving {} to {}", top.display(), dir.display()))?;
    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

/// Download `url` to `to` with `curl`, showing its progress on stderr. A
/// content encoding is decoded, because a description pins the digest of the
/// file, and the Visual Studio Marketplace sends a package gzip-encoded. A
/// host that doesn't answer, or sends nothing for [`STALL_SECONDS`], fails
/// the download; a slow one may take as long as it needs.
fn fetch(url: &str, to: &Path) -> Result<()> {
    fetch_within(url, to, STALL_SECONDS)
}

/// How long a download may stand still.
const STALL_SECONDS: u32 = 60;

fn fetch_within(url: &str, to: &Path, stall: u32) -> Result<()> {
    let _ = writeln!(std::io::stderr(), "Downloading {url}");
    let stall = stall.to_string();
    let status = Command::new("curl")
        .args(["-fL", "--compressed", "--retry", "2", "--progress-bar"])
        .args(["--connect-timeout", &stall])
        .args(["--speed-limit", "1", "--speed-time", &stall])
        .arg("-o")
        .arg(to)
        .arg(url)
        .stdout(Stdio::null())
        .status()
        .context("running curl")?;
    if !status.success() {
        let _ = fs::remove_file(to);
        bail!("curl couldn't download {url} ({status})");
    }
    Ok(())
}

/// The lowercase hex SHA-256 of the file at `path`.
fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Unpack `archive` into `staging` with the system `tar` or `unzip`, and
/// return the directory `strip` single top-level directories down.
fn unpack(
    archive: &Path,
    staging: &Path,
    url: &str,
    force_unzip: bool,
    strip: u32,
) -> Result<PathBuf> {
    fs::create_dir_all(staging).with_context(|| format!("creating {}", staging.display()))?;
    let lower = url.to_ascii_lowercase();
    let mut command = if force_unzip || lower.ends_with(".zip") || lower.ends_with(".vsix") {
        let mut command = Command::new("unzip");
        command.arg("-q").arg(archive).arg("-d").arg(staging);
        command
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        let mut command = Command::new("tar");
        command.arg("-xzf").arg(archive).arg("-C").arg(staging);
        command
    } else {
        bail!("{url} is neither a .tar.gz nor a .zip archive");
    };
    let status = command
        .stdout(Stdio::null())
        .status()
        .with_context(|| format!("unpacking {}", archive.display()))?;
    if !status.success() {
        bail!("unpacking {} failed ({status})", archive.display());
    }
    let mut top = staging.to_path_buf();
    for _ in 0..strip {
        let entries: Vec<PathBuf> = fs::read_dir(&top)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .collect();
        match entries.as_slice() {
            [only] if only.is_dir() => top = only.clone(),
            _ => bail!(
                "{} holds {} entries where one directory was expected to strip",
                top.display(),
                entries.len()
            ),
        }
    }
    Ok(top)
}

/// Run each build command in `dir`, with `jdk` as `JAVA_HOME` and first on
/// `PATH`, its output on stderr.
fn build(commands: &[Vec<String>], dir: &Path, jdk: Option<&Path>) -> Result<()> {
    for args in commands {
        let args: Vec<String> = args.iter().map(|arg| expand(arg, dir, jdk)).collect();
        let Some((program, rest)) = args.split_first() else {
            continue;
        };
        let _ = writeln!(
            std::io::stderr(),
            "Running {} in {}",
            args.join(" "),
            dir.display()
        );
        let mut command = Command::new(program);
        command
            .args(rest)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(std::io::stderr());
        if let Some(jdk) = jdk {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let paths = std::iter::once(jdk.join("bin")).chain(std::env::split_paths(&path));
            command
                .env("JAVA_HOME", jdk)
                .env("PATH", std::env::join_paths(paths)?);
        }
        let status = command
            .status()
            .with_context(|| format!("running {program}"))?;
        if !status.success() {
            bail!("`{}` failed ({status})", args.join(" "));
        }
    }
    Ok(())
}

/// `arg` with `{install}`, `{jdk}` and `{home}` replaced.
fn expand(arg: &str, install: &Path, jdk: Option<&Path>) -> String {
    let mut out = arg.replace("{install}", &install.to_string_lossy());
    if let Some(jdk) = jdk {
        out = out.replace("{jdk}", &jdk.to_string_lossy());
    }
    if let Some(home) = std::env::var_os("HOME") {
        out = out.replace("{home}", &home.to_string_lossy());
    }
    out
}

/// What an installation was made from: a changed checksum, build or entry
/// installs it again.
fn fingerprint(download: &Download, build: &[Vec<String>], entry: &str) -> String {
    format!(
        "sha256 {}\nstrip {}\nbuild {build:?}\nentry {entry}\n",
        download.sha256.as_deref().unwrap_or_default(),
        download.strip
    )
}

fn is_installed(dir: &Path, fingerprint: &str) -> bool {
    fs::read_to_string(dir.join(MARKER)).is_ok_and(|marker| marker == fingerprint)
}

fn mark(dir: &Path, fingerprint: &str) -> Result<()> {
    fs::write(dir.join(MARKER), fingerprint)
        .with_context(|| format!("marking {} installed", dir.display()))
}

/// `version` as a directory name.
fn dir_name(version: &str) -> String {
    version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Remove `path`, a file or a directory, and return the bytes it held.
fn remove(path: &Path) -> Result<u64> {
    let bytes = size(path);
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
    .with_context(|| format!("removing {}", path.display()))?;
    let _ = writeln!(
        std::io::stderr(),
        "Removed {} ({bytes} bytes)",
        path.display()
    );
    Ok(bytes)
}

/// The bytes the files under `path` hold.
fn size(path: &Path) -> u64 {
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| entry.metadata().ok())
        .map(|meta| meta.len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A description of a server shipped as the archive at `archive`, a
    /// `file://` URL, pinned to `sha256`.
    fn description(archive: &Path, sha256: &str) -> Description {
        let text = format!(
            r#"
            name = "Fake"
            version = "1.0.0"
            license = "MIT"
            jvm = false
            diagnostics_delay = "none"
            [install]
            kind = "archive"
            url = "file://{}"
            sha256 = "{sha256}"
            strip = 1
            entry = "bin/fake-*"
            [launch]
            args = ["{{install}}/bin/fake"]
            [transport]
            kind = "stdio"
            [settings]
            [state]
            persists = false
            [import]
            kind = "self"
            "#,
            archive.display()
        );
        Description::parse("fake", &text).unwrap()
    }

    /// A `.tar.gz` holding `fake/bin/fake-1`, built in `dir`.
    fn archive(dir: &Path) -> PathBuf {
        let source = dir.join("source");
        fs::create_dir_all(source.join("fake/bin")).unwrap();
        fs::write(source.join("fake/bin/fake-1"), "#!/bin/sh\n").unwrap();
        let archive = dir.join("fake.tar.gz");
        let status = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&source)
            .arg("fake")
            .status()
            .unwrap();
        assert!(status.success());
        archive
    }

    /// A host that takes the connection and says nothing would hold the run
    /// up for ever.
    #[test]
    fn a_download_that_stands_still_fails() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/server.tar.gz", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("server.tar.gz");
        assert!(fetch_within(&url, &to, 1).is_err());
        assert!(!to.exists());
    }

    /// BUG-0960: a body the server sends gzip-encoded, as the Visual Studio
    /// Marketplace sends a package, is saved decoded.
    #[test]
    fn a_gzip_encoded_download_is_saved_decoded() {
        use std::io::{BufRead, BufReader, Write};
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("package");
        fs::write(&plain, "the package").unwrap();
        let encoded = Command::new("gzip").arg("-c").arg(&plain).output().unwrap();
        assert!(encoded.status.success());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while request.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                encoded.stdout.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&encoded.stdout).unwrap();
        });
        let saved = dir.path().join("saved");
        fetch(&format!("http://{address}/vspackage"), &saved).unwrap();
        server.join().unwrap();
        assert_eq!(fs::read(&saved).unwrap(), b"the package");
    }

    #[test]
    fn a_checksum_mismatch_is_refused_and_the_download_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive(dir.path());
        let wrong = "1".repeat(64);
        let root = dir.path().join("install");
        let error = ensure_in(&root, &description(&archive, &wrong), dir.path(), None)
            .unwrap_err()
            .to_string();
        let actual = sha256_file(&archive).unwrap();
        assert!(error.contains(&wrong) && error.contains(&actual), "{error}");
        assert!(!root.join("fake/1.0.0.download").exists());
        assert!(!root.join("fake/1.0.0").exists());
    }

    #[test]
    fn an_installed_version_is_not_downloaded_again() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive(dir.path());
        let sha = sha256_file(&archive).unwrap();
        let root = dir.path().join("install");
        let desc = description(&archive, &sha);
        let installed = ensure_in(&root, &desc, dir.path(), None).unwrap();
        assert_eq!(installed, root.join("fake/1.0.0"));
        assert!(installed.join("bin/fake-1").is_file());
        assert_eq!(
            desc.entry(&installed).unwrap(),
            installed.join("bin/fake-1")
        );
        // With the archive gone, only the marker can make this succeed.
        fs::remove_file(&archive).unwrap();
        assert_eq!(
            ensure_in(&root, &desc, dir.path(), None).unwrap(),
            installed
        );
    }

    #[test]
    fn a_failed_build_leaves_no_installation() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive(dir.path());
        let sha = sha256_file(&archive).unwrap();
        let root = dir.path().join("install");
        let mut desc = description(&archive, &sha);
        desc.install.build = vec![vec!["false".to_string()]];
        assert!(ensure_in(&root, &desc, dir.path(), None).is_err());
        assert!(!root.join("fake/1.0.0").exists());
    }

    #[test]
    fn prune_removes_versions_no_description_pins() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for path in [
            "fake/1.0.0",
            "fake/0.9.0",
            "gone/2.0.0",
            "jdk/jdk-25+1",
            "jdk/jdk-24+1",
        ] {
            fs::create_dir_all(root.join(path)).unwrap();
            fs::write(root.join(path).join("file"), "12345").unwrap();
        }
        let desc = description(Path::new("/nowhere.tar.gz"), &"0".repeat(64));
        let removed = prune_in(root, &[desc], "jdk-25+1").unwrap();
        assert_eq!(removed, 15);
        assert!(root.join("fake/1.0.0").exists());
        assert!(!root.join("fake/0.9.0").exists());
        assert!(!root.join("gone").exists());
        assert!(root.join("jdk/jdk-25+1").exists());
        assert!(!root.join("jdk/jdk-24+1").exists());
        assert_eq!(size(root), 10);
    }

    #[test]
    fn the_jdk_pin_covers_every_platform_with_a_checksum() {
        let pin = jdk_pin().unwrap();
        for key in ["macos-aarch64", "macos-x64", "linux-x64", "linux-aarch64"] {
            let platform = &pin.platforms[key];
            validate_download(key, &platform.download()).unwrap();
        }
        assert_eq!(pin.platforms["macos-aarch64"].home, "Contents/Home");
        assert!(platform_key().contains('-'));
        assert!(jdk_release().unwrap().starts_with("jdk-25"));
    }

    #[test]
    fn a_pinned_jdk_installs_from_its_archive() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir_all(source.join("jdk-25/bin")).unwrap();
        fs::write(source.join("jdk-25/bin/java"), "").unwrap();
        let archive = dir.path().join("jdk.tar.gz");
        assert!(
            Command::new("tar")
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(&source)
                .arg("jdk-25")
                .status()
                .unwrap()
                .success()
        );
        let pin = JdkPin {
            vendor: "Test".to_string(),
            release: "jdk-25+0".to_string(),
            source: String::new(),
            platforms: BTreeMap::from([(
                platform_key(),
                JdkPlatform {
                    url: format!("file://{}", archive.display()),
                    sha256: Some(sha256_file(&archive).unwrap()),
                    strip: 1,
                    home: String::new(),
                },
            )]),
        };
        let root = dir.path().join("install");
        let home = ensure_jdk_in(&root, &pin).unwrap();
        assert!(home.join("bin/java").is_file());
        assert_eq!(ensure_jdk_in(&root, &pin).unwrap(), home);
        // A JDK whose files were removed is installed again, not returned.
        fs::remove_file(home.join("bin/java")).unwrap();
        assert_eq!(ensure_jdk_in(&root, &pin).unwrap(), home);
        assert!(home.join("bin/java").is_file());
    }

    #[test]
    fn an_unknown_key_of_a_jdk_platform_is_refused() {
        let pin = JDK_PIN.replacen("sha256 =", "sha265 = \"\"\nsha256 =", 1);
        assert_ne!(pin, JDK_PIN);
        let error = toml::from_str::<JdkPin>(&pin).err().unwrap().to_string();
        assert!(error.contains("sha265"), "{error}");
    }

    /// A cache that can't be read isn't one with nothing to remove.
    #[test]
    fn pruning_a_cache_that_cannot_be_read_fails() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("install");
        assert_eq!(prune_in(&file, &[], "jdk-25+1").unwrap(), 0);
        fs::write(&file, "").unwrap();
        assert!(prune_in(&file, &[], "jdk-25+1").is_err());
    }

    #[test]
    fn the_install_root_is_under_the_user_cache() {
        assert!(root().ends_with("vlie/bench/install"));
        // Only a cache above 10 GB gets a notice, and reading its size
        // changes nothing.
        let notice = size_notice();
        assert_eq!(notice.is_some(), cache_size() > NOTICE_BYTES);
    }
}
