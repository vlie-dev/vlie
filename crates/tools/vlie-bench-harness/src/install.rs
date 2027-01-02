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
use vlie_core::process::{ProcessOutput, ProcessRequest, ProcessRunner};

use crate::filesystem::{Filesystem, OsFilesystem};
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

/// Runs the `curl`, `tar`, `unzip` and build commands of an installation, with
/// no input and their output on stderr, so a person sees the progress and
/// stdout keeps the report.
#[derive(Copy, Clone, Debug, Default)]
pub struct InstallRunner;

impl ProcessRunner for InstallRunner {
    fn output(&self, request: &ProcessRequest) -> std::io::Result<ProcessOutput> {
        let mut command = Command::new(&request.program);
        command
            .args(&request.args)
            .envs(request.envs.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stdout(std::io::stderr());
        if let Some(dir) = &request.current_dir {
            command.current_dir(dir);
        }
        let status = command.status()?;
        Ok(ProcessOutput {
            success: status.success(),
            code: status.code(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    }
}

/// How a failed command ended, for its error message.
fn ended(output: &ProcessOutput) -> String {
    output.code.map_or_else(
        || "terminated by a signal".to_string(),
        |code| format!("exit status: {code}"),
    )
}

/// The pinned JDK, as `servers/jdk.toml` holds it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JdkPin {
    /// The vendor and build, such as `Eclipse Temurin`.
    pub vendor: String,
    /// The release name, such as `jdk-25.0.5.1+2`.
    pub release: String,
    /// Where the pins were read from.
    pub source: String,
    /// The download for each `<os>-<arch>`.
    pub platforms: BTreeMap<String, JdkPlatform>,
}

/// One platform's JDK download.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JdkPlatform {
    /// Archive download URL.
    pub url: String,
    /// Expected SHA-256 checksum.
    pub sha256: Option<String>,
    #[serde(default)]
    /// Leading archive components to discard.
    pub strip: u32,
    /// The JDK home inside the unpacked archive: `Contents/Home` on macOS.
    #[serde(default)]
    pub home: String,
}

impl JdkPlatform {
    /// Converts the platform archive to the common download description.
    pub fn download(&self) -> Download {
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
    ensure_in(&root(), desc, repo_root, jdk, &InstallRunner)
}

/// Installs or reuses a described server under an explicit cache root.
pub fn ensure_in(
    root: &Path,
    desc: &Description,
    repo_root: &Path,
    jdk: Option<&Path>,
    runner: &dyn ProcessRunner,
) -> Result<PathBuf> {
    let Some(download) = desc.install.source.download() else {
        let _ = writeln!(
            std::io::stderr(),
            "Building {} {} in {}",
            desc.name,
            desc.version,
            repo_root.display()
        );
        build(runner, &desc.install.build, repo_root, jdk)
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
    fetch_and_unpack(runner, download, &dir, unzip)?;
    let built = build(runner, &desc.install.build, &dir, jdk)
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
    ensure_jdk_in(&root(), &jdk_pin()?, &InstallRunner)
}

/// Installs or reuses a pinned JDK under an explicit cache root.
pub fn ensure_jdk_in(root: &Path, pin: &JdkPin, runner: &dyn ProcessRunner) -> Result<PathBuf> {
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
    fetch_and_unpack(runner, &download, &dir, false)?;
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

/// Reads the workspace-pinned shared JDK distribution.
pub fn jdk_pin() -> Result<JdkPin> {
    toml::from_str(JDK_PIN).context("parsing servers/jdk.toml")
}

/// This machine as `servers/jdk.toml` keys its platforms, such as
/// `macos-aarch64` or `linux-x64`.
pub fn platform_key() -> String {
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

/// Removes unpinned versions from the selected install cache.
pub fn prune_in(root: &Path, descs: &[Description], jdk_release: &str) -> Result<u64> {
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

/// Measure the installed cache under `path` using the filesystem metadata.
pub fn cache_usage(path: &Path, filesystem: &dyn Filesystem) -> CacheUsage {
    CacheUsage {
        path: path.to_path_buf(),
        bytes: filesystem.file_lengths(path).into_iter().sum(),
    }
}

/// The measured disk usage of an installation cache.
pub struct CacheUsage {
    /// Directory measured.
    pub path: PathBuf,
    /// Sum of the file lengths.
    pub bytes: u64,
}

impl CacheUsage {
    /// A notice when the cache exceeds the pruning threshold.
    pub fn notice(&self) -> Option<String> {
        (self.bytes > NOTICE_BYTES).then(|| {
            format!(
                "The server install cache {} holds {:.1} GB; `bench servers --prune` removes versions no description pins",
                self.path.display(), self.bytes as f64 / 1e9
            )
        })
    }
}

/// Download `download` and unpack it into `dir`, replacing whatever is
/// there. A download whose SHA-256 differs from the pin is deleted and
/// refused (REQ-3972).
fn fetch_and_unpack(
    runner: &dyn ProcessRunner,
    download: &Download,
    dir: &Path,
    force_unzip: bool,
) -> Result<()> {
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
    fetch_within(&download.url, &archive, STALL_SECONDS, runner)?;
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
        runner,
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

/// How long a download may stand still.
const STALL_SECONDS: u32 = 60;

/// Download `url` to `to` with `curl`, showing its progress on stderr. A
/// content encoding is decoded, because a description pins the digest of the
/// file, and the Visual Studio Marketplace sends a package gzip-encoded. A
/// host that doesn't answer, or sends nothing for `stall` seconds, fails the
/// download; a slow one may take as long as it needs.
pub fn fetch_within(url: &str, to: &Path, stall: u32, runner: &dyn ProcessRunner) -> Result<()> {
    let _ = writeln!(std::io::stderr(), "Downloading {url}");
    let stall = stall.to_string();
    let mut request = ProcessRequest::new("curl")
        .arg("-fL")
        .arg("--compressed")
        .arg("--retry")
        .arg("2")
        .arg("--progress-bar")
        .arg("--connect-timeout")
        .arg(&stall)
        .arg("--speed-limit")
        .arg("1")
        .arg("--speed-time")
        .arg(&stall)
        .arg("-o");
    request = request.arg(to).arg(url);
    let output = runner.output(&request).context("running curl")?;
    if !output.success {
        let _ = fs::remove_file(to);
        bail!("curl couldn't download {url} ({})", ended(&output));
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
    runner: &dyn ProcessRunner,
    archive: &Path,
    staging: &Path,
    url: &str,
    force_unzip: bool,
    strip: u32,
) -> Result<PathBuf> {
    fs::create_dir_all(staging).with_context(|| format!("creating {}", staging.display()))?;
    let lower = url.to_ascii_lowercase();
    let request = if force_unzip || lower.ends_with(".zip") || lower.ends_with(".vsix") {
        ProcessRequest::new("unzip")
            .arg("-q")
            .arg(archive)
            .arg("-d")
            .arg(staging)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        ProcessRequest::new("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(staging)
    } else {
        bail!("{url} is neither a .tar.gz nor a .zip archive");
    };
    let output = runner
        .output(&request)
        .with_context(|| format!("unpacking {}", archive.display()))?;
    if !output.success {
        bail!(
            "unpacking {} failed ({})",
            archive.display(),
            ended(&output)
        );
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
fn build(
    runner: &dyn ProcessRunner,
    commands: &[Vec<String>],
    dir: &Path,
    jdk: Option<&Path>,
) -> Result<()> {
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
        let mut request = ProcessRequest::new(program);
        request.args = rest.iter().map(Into::into).collect();
        request.current_dir = Some(dir.to_path_buf());
        if let Some(jdk) = jdk {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let paths = std::iter::once(jdk.join("bin")).chain(std::env::split_paths(&path));
            request = request
                .env("JAVA_HOME", jdk)
                .env("PATH", std::env::join_paths(paths)?);
        }
        let output = runner
            .output(&request)
            .with_context(|| format!("running {program}"))?;
        if !output.success {
            bail!("`{}` failed ({})", args.join(" "), ended(&output));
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
    cache_usage(path, &OsFilesystem).bytes
}
