// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release package-linux` and `verify-linux-packages`: the `.deb`
//! and `.rpm` packages of a release.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;

use super::commands::{Commands, SystemCommands, capture, run as run_command};
use super::platforms::{LINUX_PACKAGE_ARCHITECTURES, Platform, linux_package};
use super::{archive, canonical_path, checksums, version};
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};
use vlie_xtask_core::workspace::workspace_root;

/// The oldest glibc the packages install on: the one of the `ubuntu-22.04`
/// runners that build the glibc archives. Packaging declares it, and the
/// container check requires the refusal of an older system to name it.
pub const GLIBC: &str = "2.35";

/// What the packages depend on, so what a binary may need.
pub const LIBRARIES: [&str; 6] = [
    "libc.so.6",
    "libm.so.6",
    "libdl.so.2",
    "libpthread.so.0",
    "librt.so.1",
    "libgcc_s.so.1",
];

/// The release that an upgrade starts from in the containers.
const PREVIOUS: &str = "0.0.0";

/// The current releases of the distributions, whose packages must work. To
/// move to a newer image, take its digest from
/// `docker buildx imagetools inspect <image>`.
pub const CURRENT: [&str; 3] = [
    "debian:stable@sha256:ff3b1776d1a6a29b419a61ce259cbdfbaf39bf72f4341127efe214cf96d16dbf",
    "ubuntu:latest@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd",
    "fedora:latest@sha256:a7d72ba2745b100a3351087472e5ee7b2450af7cf331e7673007e3817612839c",
];
/// The newest releases with a glibc older than [`GLIBC`], which must refuse
/// the packages.
pub const OLDER: [&str; 2] = [
    "debian:11@sha256:6f519a81440354a85eb592c5f32109ab80605f6b892455983a6f618bf87fabe9",
    "almalinux:9@sha256:02df05719ef287ebd0df0a1eedb9172a00bd70703aed7b25660e426b8e0d6047",
];

#[derive(Args)]
pub(crate) struct PackageLinuxArgs {
    version: String,
    /// The folder with the glibc archives and `SHA256SUMS`.
    archives: PathBuf,
    /// The folder for the packages.
    out: PathBuf,
}

#[derive(Args)]
pub(crate) struct VerifyLinuxPackagesArgs {
    /// The architecture of this machine, `x64` or `arm64`.
    arch: String,
    version: String,
    /// The folder with the packages, the glibc archives, and `SHA256SUMS`.
    directory: PathBuf,
}

/// Packages both architectures. The packages hold the executables of the
/// published glibc archives, so nothing is compiled.
pub(super) fn package(args: &PackageLinuxArgs) -> Result<()> {
    for arch in LINUX_PACKAGE_ARCHITECTURES {
        package_as(
            &args.version,
            arch,
            &args.version,
            &args.archives,
            &args.out,
        )?;
    }
    Ok(())
}

/// Packages the archive of `version` as the release `recorded`.
fn package_as(
    version: &str,
    arch: &str,
    recorded: &str,
    archives: &Path,
    out: &Path,
) -> Result<()> {
    let work = tempfile::tempdir()?;
    package_as_with(
        &mut SystemLinux(OsFiles),
        &PackageInput {
            version,
            arch,
            recorded,
            archives,
            out,
            stage: &canonical_path(work.path())?,
        },
    )
}

/// The Linux archive supplying executable bytes and the version to record in
/// the packages. Previous-version fixtures use the same archive with a
/// different recorded version.
pub struct PackageInput<'a> {
    /// Version of the source archive.
    pub version: &'a str,
    /// Native package architecture.
    pub arch: &'a str,
    /// Version recorded in the package.
    pub recorded: &'a str,
    /// Directory containing archives and checksums.
    pub archives: &'a Path,
    /// Package destination.
    pub out: &'a Path,
    /// Private extraction and build directory.
    pub stage: &'a Path,
}

/// Effects of Linux package generation and container verification.
pub trait LinuxIo: Commands {
    /// File operations used by packaging.
    fn files(&mut self) -> &mut impl FileSystem;
    /// Checks the selected asset against its manifest.
    ///
    /// # Errors
    ///
    /// The checksum or asset is missing or differs.
    fn checksum(&mut self, directory: &Path, name: &str) -> Result<()>;
    /// Extracts the source archive.
    ///
    /// # Errors
    ///
    /// The contents are invalid or extraction fails.
    fn extract(&mut self, archive: &Path, stage: &Path, platform: &Platform) -> Result<()>;
}

struct SystemLinux(OsFiles);

impl Commands for SystemLinux {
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

impl LinuxIo for SystemLinux {
    fn files(&mut self) -> &mut impl FileSystem {
        &mut self.0
    }
    fn checksum(&mut self, directory: &Path, name: &str) -> Result<()> {
        checksums::check_file(directory, name)
    }
    fn extract(&mut self, archive: &Path, stage: &Path, platform: &Platform) -> Result<()> {
        archive::extract(archive, stage, platform)
    }
}

/// Validates the glibc archive, both executables' dependencies, and builds the
/// Debian and RPM packages using the same staged files.
///
/// # Errors
///
/// A source archive, dependency, package version, or packaging command fails.
pub fn package_as_with(io: &mut impl LinuxIo, input: &PackageInput<'_>) -> Result<()> {
    let PackageInput {
        version,
        arch,
        recorded,
        archives,
        out,
        stage,
    } = *input;
    let platform = Platform::find(&format!("linux-{arch}-glibc"))?;
    let archive = platform.archive(version);
    ensure!(
        io.files().file_len(&archives.join(&archive)).is_some(),
        "{} is missing",
        archives.join(&archive).display()
    );
    io.checksum(archives, &archive)?;
    io.extract(&archives.join(&archive), stage, platform)
        .with_context(|| format!("unpacking {archive}"))?;
    for binary in platform.binaries() {
        let path = stage.join(binary);
        let dynamic = capture(io, Command::new("readelf").arg("-dW").arg(&path))?;
        let symbols = capture(io, Command::new("readelf").arg("-VW").arg(&path))?;
        check_dependencies(&dynamic, &symbols).with_context(|| format!("{archive}: {binary}"))?;
    }
    let config = stage.join("nfpm.yaml");
    io.files()
        .write(&config, nfpm_config(arch, recorded, stage)?.as_bytes())?;
    io.files()
        .create_dir_all(out)
        .with_context(|| format!("creating {}", out.display()))?;
    for format in ["deb", "rpm"] {
        let mut nfpm = Command::new("nfpm");
        nfpm.args(["package", "--packager", format, "--config"]);
        nfpm.arg(&config).arg("--target");
        nfpm.arg(out.join(linux_package(recorded, arch, format)));
        run_command(io, "nfpm", &mut nfpm)?;
    }
    Ok(())
}

/// Fails for an executable that needs more than the packages declare, which
/// would install and then not start.
pub fn check_dependencies(dynamic: &str, symbols: &str) -> Result<()> {
    for line in dynamic.lines().filter(|line| line.contains("(NEEDED)")) {
        let library = line
            .split_once('[')
            .and_then(|(_, rest)| rest.split_once(']'))
            .map(|(library, _)| library)
            .with_context(|| format!("can't read a needed library: {line}"))?;
        ensure!(
            LIBRARIES.contains(&library) || library.starts_with("ld-linux-"),
            "it needs {library}, which the packages do not depend on"
        );
    }
    let newest = symbols
        .split("GLIBC_")
        .skip(1)
        .filter_map(|rest| {
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.');
            glibc(&rest[..end.unwrap_or(rest.len())])
        })
        .max();
    if let Some(newest) = newest
        && Some(&newest) > glibc(GLIBC).as_ref()
    {
        let text: Vec<_> = newest.iter().map(u32::to_string).collect();
        bail!(
            "it needs glibc {}, newer than the {GLIBC} the packages declare",
            text.join(".")
        );
    }
    Ok(())
}

fn glibc(text: &str) -> Option<Vec<u32>> {
    text.trim_end_matches('.')
        .split('.')
        .map(|part| part.parse().ok())
        .collect()
}

/// The configuration of `nfpm`. Its text is YAML, and JSON is YAML too, so each
/// value is written as JSON.
pub fn nfpm_config(arch: &str, release: &str, stage: &Path) -> Result<String> {
    let package_arch = match arch {
        "x64" => "amd64",
        "arm64" => "arm64",
        _ => bail!("unsupported package architecture: {arch}"),
    };
    let recorded = version::package(&version::parse(release)?);
    let file = |source: &str, target: &str, mode: &str, extra: &str| {
        let source = serde_json::to_string(&stage.join(source))?;
        anyhow::Ok(format!(
            "  - src: {source}\n    dst: {target}\n    file_info: {{ mode: {mode} }}\n{extra}"
        ))
    };
    let mut text = format!(
        "name: vlie
arch: {package_arch}
platform: linux
version: \"{recorded}\"
version_schema: none
section: devel
maintainer: Vlie Development Team
vendor: Vlie Development Team
homepage: https://vlie.dev
license: Apache-2.0
description: Java and Kotlin language server and command-line checker
overrides:
  deb:
    depends:
      - libc6 (>= {GLIBC})
      - libgcc-s1
  rpm:
    depends:
      - glibc >= {GLIBC}
      - libgcc
contents:
"
    );
    for binary in ["vlie", "vlied"] {
        text.push_str(&file(binary, &format!("/usr/bin/{binary}"), "0755", "")?);
    }
    // Debian keeps a package's license in its `copyright` file.
    for (source, target) in [
        ("LICENSE", "copyright"),
        ("THIRD-PARTY-NOTICES.txt", "THIRD-PARTY-NOTICES.txt"),
    ] {
        let target = format!("/usr/share/doc/vlie/{target}");
        text.push_str(&file(source, &target, "0644", "    packager: deb\n")?);
    }
    let directory = "/usr/share/licenses/vlie";
    let _ = writeln!(
        text,
        "  - dst: {directory}\n    type: dir\n    packager: rpm"
    );
    for name in ["LICENSE", "THIRD-PARTY-NOTICES.txt"] {
        text.push_str(&file(
            name,
            &format!("{directory}/{name}"),
            "0644",
            "    type: license\n    packager: rpm\n",
        )?);
    }
    Ok(text)
}

/// Installs, upgrades, and removes the packages in containers, and checks that
/// a system with an older glibc refuses them (REQ-0967). The upgrade starts
/// from the same executables, packaged as [`PREVIOUS`].
pub(super) fn verify(args: &VerifyLinuxPackagesArgs) -> Result<()> {
    let root = workspace_root()?;
    let packages = canonical_path(&args.directory)?;
    let work = tempfile::tempdir()?;
    let previous = canonical_path(work.path())?;
    let stage = tempfile::tempdir()?;
    verify_with(
        &mut SystemLinux(OsFiles),
        &VerifyInput {
            arch: &args.arch,
            version: &args.version,
            root: &root,
            packages: &packages,
            previous: &previous,
            stage: &canonical_path(stage.path())?,
        },
    )
}

/// The release and isolated scratch paths for its container checks.
pub struct VerifyInput<'a> {
    /// Native package architecture.
    pub arch: &'a str,
    /// Release version.
    pub version: &'a str,
    /// Workspace containing the verification scripts.
    pub root: &'a Path,
    /// Directory containing published release assets.
    pub packages: &'a Path,
    /// Destination for the previous-version packages.
    pub previous: &'a Path,
    /// Private extraction directory.
    pub stage: &'a Path,
}

/// Packages the previous version, then checks the exact published packages
/// in current and older distributions.
///
/// # Errors
///
/// Previous-version packaging, checksum, image pull, or lifecycle checks fail.
pub fn verify_with(io: &mut impl LinuxIo, input: &VerifyInput<'_>) -> Result<()> {
    let VerifyInput {
        arch,
        version,
        root,
        packages,
        previous,
        stage,
    } = *input;
    let recorded = version::package(&version::parse(version)?);
    package_as_with(
        io,
        &PackageInput {
            version,
            arch,
            recorded: PREVIOUS,
            archives: packages,
            out: previous,
            stage,
        },
    )?;
    let all = CURRENT
        .map(|image| (image, "lifecycle"))
        .into_iter()
        .chain(OLDER.map(|image| (image, "refused")));
    for (image, mode) in all {
        let format = format_of(image);
        let name = linux_package(version, arch, format);
        io.checksum(packages, &name)?;
        let _ = writeln!(std::io::stdout(), "::group::{mode} {format} on {image}");
        let mut pull = Command::new(root.join("tools/attempt.sh"));
        run_command(
            io,
            "docker pull",
            pull.args([image, "docker", "pull", image]),
        )?;
        let mut docker = Command::new("docker");
        docker.args(["run", "--rm"]);
        for (source, target) in [
            (packages.join(name), format!("/packages/vlie.{format}")),
            (
                previous.join(linux_package(PREVIOUS, arch, format)),
                format!("/packages/previous.{format}"),
            ),
            (
                root.join("tools/check-linux-package.sh"),
                "/check-linux-package.sh".to_owned(),
            ),
        ] {
            docker.arg("--volume");
            docker.arg(format!("{}:{target}:ro", source.display()));
        }
        docker.args([image, "sh", "/check-linux-package.sh", mode, format]);
        docker.args([version, &recorded, GLIBC]);
        let checked = run_command(io, image, &mut docker);
        let _ = writeln!(std::io::stdout(), "::endgroup::");
        checked.with_context(|| format!("{mode} {format}"))?;
    }
    Ok(())
}

pub fn format_of(image: &str) -> &'static str {
    if image.starts_with("fedora:") || image.starts_with("almalinux:") {
        "rpm"
    } else {
        "deb"
    }
}
