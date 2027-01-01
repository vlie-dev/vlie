// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release package-linux` and `verify-linux-packages`: the `.deb`
//! and `.rpm` packages of a release.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::io::Write as _;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use flate2::read::GzDecoder;

use super::platforms::{LINUX_PACKAGE_ARCHITECTURES, Platform, linux_package};
use super::{canonical_path, capture, checksums, run_command, version};
use vlie_xtask_core::workspace::workspace_root;

/// The oldest glibc the packages install on: the one of the `ubuntu-22.04`
/// runners that build the glibc archives. Packaging declares it, and the
/// container check requires the refusal of an older system to name it.
const GLIBC: &str = "2.35";

/// What the packages depend on, so what a binary may need.
const LIBRARIES: [&str; 6] = [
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
const CURRENT: [&str; 3] = [
    "debian:stable@sha256:ff3b1776d1a6a29b419a61ce259cbdfbaf39bf72f4341127efe214cf96d16dbf",
    "ubuntu:latest@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd",
    "fedora:latest@sha256:a7d72ba2745b100a3351087472e5ee7b2450af7cf331e7673007e3817612839c",
];
/// The newest releases with a glibc older than [`GLIBC`], which must refuse
/// the packages.
const OLDER: [&str; 2] = [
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
    let platform = Platform::find(&format!("linux-{arch}-glibc"))?;
    let archive = platform.archive(version);
    ensure!(
        archives.join(&archive).is_file(),
        "{} is missing",
        archives.join(&archive).display()
    );
    checksums::check_file(archives, &archive)?;
    let work = tempfile::tempdir()?;
    let stage = canonical_path(work.path())?;
    let file = File::open(archives.join(&archive))?;
    tar::Archive::new(GzDecoder::new(file))
        .unpack(&stage)
        .with_context(|| format!("unpacking {archive}"))?;
    for binary in platform.binaries() {
        let path = stage.join(binary);
        let dynamic = capture(Command::new("readelf").arg("-dW").arg(&path))?;
        let symbols = capture(Command::new("readelf").arg("-VW").arg(&path))?;
        check_dependencies(&dynamic, &symbols).with_context(|| format!("{archive}: {binary}"))?;
    }
    let config = stage.join("nfpm.yaml");
    fs::write(&config, nfpm_config(arch, recorded, &stage)?)?;
    fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    for format in ["deb", "rpm"] {
        let mut nfpm = Command::new("nfpm");
        nfpm.args(["package", "--packager", format, "--config"]);
        nfpm.arg(&config).arg("--target");
        nfpm.arg(out.join(linux_package(recorded, arch, format)));
        run_command("nfpm", &mut nfpm)?;
    }
    Ok(())
}

/// Fails for an executable that needs more than the packages declare, which
/// would install and then not start.
fn check_dependencies(dynamic: &str, symbols: &str) -> Result<()> {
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
fn nfpm_config(arch: &str, release: &str, stage: &Path) -> Result<String> {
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
    package_as(&args.version, &args.arch, PREVIOUS, &packages, &previous)?;
    let recorded = version::package(&version::parse(&args.version)?);
    let all = (CURRENT.map(|image| (image, "lifecycle")).into_iter())
        .chain(OLDER.map(|image| (image, "refused")));
    for (image, mode) in all {
        let format = format_of(image);
        let name = linux_package(&args.version, &args.arch, format);
        checksums::check_file(&packages, &name)?;
        let _ = writeln!(std::io::stdout(), "::group::{mode} {format} on {image}");
        let mut pull = Command::new(root.join("tools/attempt.sh"));
        run_command("docker pull", pull.args([image, "docker", "pull", image]))?;
        let mut docker = Command::new("docker");
        docker.args(["run", "--rm"]);
        for (source, target) in [
            (packages.join(name), format!("/packages/vlie.{format}")),
            (
                previous.join(linux_package(PREVIOUS, &args.arch, format)),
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
        docker.args([args.version.as_str(), &recorded, GLIBC]);
        let checked = run_command(image, &mut docker);
        let _ = writeln!(std::io::stdout(), "::endgroup::");
        checked.with_context(|| format!("{mode} {format}"))?;
    }
    Ok(())
}

fn format_of(image: &str) -> &'static str {
    if image.starts_with("fedora:") || image.starts_with("almalinux:") {
        "rpm"
    } else {
        "deb"
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn needed(library: &str) -> String {
        format!(" 0x0000000000000001 (NEEDED)             Shared library: [{library}]\n")
    }

    #[test]
    fn a_binary_needs_only_what_the_packages_declare() {
        let known: String = LIBRARIES.iter().map(|name| needed(name)).collect();
        let dynamic = known + &needed("ld-linux-x86-64.so.2");
        let symbols =
            "  0x0010:   Name: GLIBC_2.35  Flags: none\n  Name: GLIBC_2.4  Name: GLIBC_2.2.5";
        check_dependencies(&dynamic, symbols).unwrap();
        check_dependencies("", "").unwrap();
        assert!(check_dependencies(&needed("libssl.so.3"), "").is_err());
        for newer in ["GLIBC_2.36", "GLIBC_2.35.1", "GLIBC_3.0", "GLIBC_2.100"] {
            assert!(check_dependencies("", newer).is_err(), "{newer}");
        }
    }

    #[test]
    fn the_configuration_declares_the_dependencies_and_the_files() {
        let text = nfpm_config("x64", "0.1.0-pre-alpha", Path::new("/stage")).unwrap();
        let config: Value = oneyaml::from_str(&text).unwrap();
        assert_eq!(config["arch"], "amd64");
        assert_eq!(config["version"], "0.1.0~pre.alpha");
        assert_eq!(
            config["overrides"]["deb"]["depends"][0],
            format!("libc6 (>= {GLIBC})")
        );
        assert_eq!(
            config["overrides"]["rpm"]["depends"][0],
            format!("glibc >= {GLIBC}")
        );
        let contents = config["contents"].as_array().unwrap();
        let targets = |packager: &str| {
            contents
                .iter()
                .filter(|entry| {
                    entry["packager"]
                        .as_str()
                        .is_none_or(|name| name == packager)
                })
                .map(|entry| entry["dst"].as_str().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            targets("deb"),
            [
                "/usr/bin/vlie",
                "/usr/bin/vlied",
                "/usr/share/doc/vlie/copyright",
                "/usr/share/doc/vlie/THIRD-PARTY-NOTICES.txt",
            ]
        );
        assert_eq!(
            targets("rpm"),
            [
                "/usr/bin/vlie",
                "/usr/bin/vlied",
                "/usr/share/licenses/vlie",
                "/usr/share/licenses/vlie/LICENSE",
                "/usr/share/licenses/vlie/THIRD-PARTY-NOTICES.txt",
            ]
        );
        assert!(nfpm_config("x86", "0.1.0", Path::new("/stage")).is_err());
    }

    #[test]
    fn each_image_is_pinned_by_its_digest() {
        for image in CURRENT.iter().chain(&OLDER) {
            let (name, digest) = image.split_once("@sha256:").unwrap();
            assert!(name.contains(':') && digest.len() == 64, "{image}");
        }
        assert_eq!(CURRENT.map(format_of), ["deb", "deb", "rpm"]);
        assert_eq!(OLDER.map(format_of), ["deb", "rpm"]);
    }
}
