// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for the Linux package scripts.

// The scripts need GNU `sort -V` and `sha256sum`.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Result, ensure};

use crate::executable::write_executable;
use crate::support::{prepend_path, repo_root, sha256_hex, write_tar_gz};

const ARCHIVE: &str = "vlie-0.0.2-pre-alpha-linux-arm64-glibc.tar.gz";

/// Runs `tools/package-linux.sh` on a fixture archive, with `readelf` reporting
/// the given libraries and glibc symbol version, and `nfpm` recording what it
/// was given.
fn package(root: &Path, needed: &str, glibc: &str, corrupt: bool) -> Result<Output> {
    let archives = root.join("archives");
    let bin = root.join("bin");
    fs::create_dir_all(&archives)?;
    fs::create_dir_all(&bin)?;
    write_tar_gz(
        &archives.join(ARCHIVE),
        &[
            ("vlie", b"client", 0o755),
            ("vlied", b"engine", 0o755),
            ("LICENSE", b"license", 0o644),
            ("THIRD-PARTY-NOTICES.txt", b"notices", 0o644),
        ],
    )?;
    let digest = sha256_hex(&archives.join(ARCHIVE))?;
    fs::write(
        archives.join(format!("{ARCHIVE}.sha256")),
        format!("{digest}  {ARCHIVE}\n"),
    )?;
    if corrupt {
        fs::write(archives.join(ARCHIVE), "tampered")?;
    }
    write_executable(
        &bin.join("readelf"),
        r#"#!/bin/sh
case "$1" in
  -dW) for library in $NEEDED; do
         echo " 0x0000000000000001 (NEEDED)   Shared library: [$library]"
       done ;;
  -VW) echo "  Name: GLIBC_2.17  Flags: none"; echo "  Name: GLIBC_$NEWEST  Flags: none" ;;
esac
"#,
    )?;
    write_executable(
        &bin.join("nfpm"),
        r#"#!/bin/sh
cp "$3" "$NFPM_LOG.yaml"
echo "$5 $7" >> "$NFPM_LOG"
touch "$7"
"#,
    )?;
    write_executable(
        &bin.join("cargo"),
        r#"#!/bin/sh
test "$1 $2" = "--locked xtask" && shift 2 && exec "$XTASK_BINARY" "$@"
"#,
    )?;
    Ok(Command::new(repo_root()?.join("tools/package-linux.sh"))
        .args(["arm64", "0.0.2-pre-alpha"])
        .arg(&archives)
        .arg(root.join("out"))
        .env("PATH", prepend_path(&bin)?)
        .env("XTASK_BINARY", crate::xtask())
        .env("NEEDED", needed)
        .env("NEWEST", glibc)
        .env("NFPM_LOG", root.join("nfpm.log"))
        .output()?)
}

#[test]
fn linux_packages_declare_glibc_and_install_the_pair_with_the_license() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let res = package(
        dir.path(),
        "libc.so.6 libgcc_s.so.1 ld-linux-aarch64.so.1",
        "2.35",
        false,
    )?;
    ensure!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let log = fs::read_to_string(dir.path().join("nfpm.log"))?;
    for format in ["deb", "rpm"] {
        assert!(log.contains(&format!(
            "{format} {}/out/vlie-0.0.2-pre-alpha-linux-arm64.{format}\n",
            dir.path().display()
        )));
    }
    let config = fs::read_to_string(dir.path().join("nfpm.log.yaml"))?;
    for line in [
        "arch: arm64\n",
        "version: \"0.0.2~pre.alpha\"\n",
        "- libc6 (>= 2.35)\n",
        "- glibc >= 2.35\n",
        "dst: /usr/bin/vlie\n",
        "dst: /usr/bin/vlied\n",
        "dst: /usr/share/doc/vlie/copyright\n",
        "dst: /usr/share/licenses/vlie/LICENSE\n",
    ] {
        assert!(config.contains(line), "missing {line:?} in {config}");
    }
    Ok(())
}

#[test]
fn linux_packaging_refuses_what_the_dependencies_do_not_cover() -> Result<()> {
    for (needed, glibc, corrupt, message) in [
        ("libc.so.6", "2.36", false, "needs glibc 2.36"),
        ("libssl.so.3", "2.35", false, "needs libssl.so.3"),
        ("libc.so.6", "2.35", true, "does not match its checksum"),
    ] {
        let dir = tempfile::tempdir()?;
        let res = package(dir.path(), needed, glibc, corrupt)?;
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(!res.status.success(), "{needed} {glibc}");
        assert!(stderr.contains(message), "{stderr}");
        assert!(!dir.path().join("nfpm.log").exists());
    }
    Ok(())
}

#[test]
fn linux_package_verification_covers_current_and_older_distributions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let log = root.join("docker.log");
    write_executable(
        &root.join("docker"),
        r#"#!/bin/sh
echo "$*" >> "$DOCKER_LOG"
"#,
    )?;
    let res = Command::new(repo_root()?.join("tools/verify-linux-packages.sh"))
        .args(["x64", "0.0.2"])
        .arg(root)
        .arg(root)
        .env("PATH", prepend_path(root)?)
        .env("DOCKER_LOG", &log)
        .output()?;
    assert!(res.status.success());
    let log = fs::read_to_string(log)?;
    let runs: Vec<&str> = log.lines().collect();
    let expected = [
        "debian:stable sh /check-linux-package.sh lifecycle deb 0.0.2",
        "ubuntu:latest sh /check-linux-package.sh lifecycle deb 0.0.2",
        "fedora:latest sh /check-linux-package.sh lifecycle rpm 0.0.2",
        "debian:11 sh /check-linux-package.sh refused deb 0.0.2",
        "almalinux:9 sh /check-linux-package.sh refused rpm 0.0.2",
    ];
    assert_eq!(runs.len(), expected.len());
    for (run, end) in runs.iter().zip(expected) {
        assert!(run.ends_with(end), "{run}");
    }
    assert!(runs[2].contains("/vlie-0.0.0-linux-x64.rpm:/packages/previous.rpm:ro"));
    Ok(())
}
