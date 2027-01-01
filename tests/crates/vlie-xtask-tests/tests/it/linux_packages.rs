// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for the Linux packages.

// Only the container of a Linux runner checks a package.
#![cfg(target_os = "linux")]

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Result, ensure};

use crate::support::{prepend_path, repo_root, sha256_hex, write_tar_gz};
use vlie_test_support::write_executable;

const VERSION: &str = "0.0.2-pre-alpha";

/// Writes the glibc archive of each architecture and their checksums.
fn write_archives(directory: &Path) -> Result<()> {
    fs::create_dir_all(directory)?;
    let mut sums = String::new();
    for arch in ["x64", "arm64"] {
        let archive = format!("vlie-{VERSION}-linux-{arch}-glibc.tar.gz");
        write_tar_gz(
            &directory.join(&archive),
            &[
                ("vlie", b"client", 0o755),
                ("vlied", b"engine", 0o755),
                ("LICENSE", b"license", 0o644),
                ("THIRD-PARTY-NOTICES.txt", b"notices", 0o644),
            ],
        )?;
        let digest = sha256_hex(&directory.join(&archive))?;
        writeln!(sums, "{digest}  {archive}")?;
    }
    fs::write(directory.join("SHA256SUMS"), sums)?;
    Ok(())
}

/// Writes a `readelf` that reports `$NEEDED` and `$NEWEST`, and an `nfpm`
/// that records what it was given.
fn write_packagers(bin: &Path) -> Result<()> {
    fs::create_dir_all(bin)?;
    write_executable(
        bin.join("readelf"),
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
        bin.join("nfpm"),
        r#"#!/bin/sh
cp "$5" "$NFPM_LOG.$(basename "$7").yaml"
echo "$3 $7" >> "$NFPM_LOG"
echo package > "$7"
"#,
    )?;
    Ok(())
}

/// Runs `release package-linux` on fixture archives.
fn package(root: &Path, needed: &str, glibc: &str, corrupt: bool) -> Result<Output> {
    let archives = root.join("archives");
    let bin = root.join("bin");
    write_archives(&archives)?;
    if corrupt {
        let archive = format!("vlie-{VERSION}-linux-x64-glibc.tar.gz");
        fs::write(archives.join(archive), "tampered")?;
    }
    write_packagers(&bin)?;
    Ok(Command::new(crate::xtask())
        .args(["release", "package-linux", VERSION])
        .arg(&archives)
        .arg(root.join("out"))
        .env("PATH", prepend_path(&bin)?)
        .env("NEEDED", needed)
        .env("NEWEST", glibc)
        .env("NFPM_LOG", root.join("nfpm.log"))
        .output()?)
}

#[test]
fn linux_packages_declare_glibc_and_install_the_pair_with_the_license() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let needed = "libc.so.6 libgcc_s.so.1 ld-linux-aarch64.so.1";
    let res = package(root, needed, "2.35", false)?;
    ensure!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let log = fs::read_to_string(root.join("nfpm.log"))?;
    for (arch, package_arch) in [("x64", "amd64"), ("arm64", "arm64")] {
        for format in ["deb", "rpm"] {
            let name = format!("vlie-{VERSION}-linux-{arch}.{format}");
            assert!(log.contains(&format!("{format} {}/out/{name}\n", root.display())));
            let config = fs::read_to_string(root.join(format!("nfpm.log.{name}.yaml")))?;
            for line in [
                &format!("arch: {package_arch}\n"),
                "version: \"0.0.2~pre.alpha\"\n",
                "- libc6 (>= 2.35)\n",
                "- libgcc-s1\n",
                "- glibc >= 2.35\n",
                "- libgcc\n",
                "dst: /usr/bin/vlie\n",
                "dst: /usr/bin/vlied\n",
                "dst: /usr/share/doc/vlie/copyright\n",
                "dst: /usr/share/doc/vlie/THIRD-PARTY-NOTICES.txt\n",
                "dst: /usr/share/licenses/vlie/LICENSE\n",
                "dst: /usr/share/licenses/vlie/THIRD-PARTY-NOTICES.txt\n",
            ] {
                assert!(config.contains(line), "missing {line:?} in {config}");
            }
        }
    }
    Ok(())
}

#[test]
fn linux_packaging_refuses_what_the_dependencies_do_not_cover() -> Result<()> {
    for (needed, glibc, corrupt, message) in [
        ("libc.so.6", "2.36", false, "needs glibc 2.36"),
        ("libssl.so.3", "2.35", false, "needs libssl.so.3"),
        ("libc.so.6", "2.35", true, "does not match SHA256SUMS"),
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
    let (bin, dist) = (root.join("bin"), root.join("dist"));
    let log = root.join("docker.log");
    write_archives(&dist)?;
    write_packagers(&bin)?;
    let mut sums = fs::read_to_string(dist.join("SHA256SUMS"))?;
    for format in ["deb", "rpm"] {
        let name = format!("vlie-{VERSION}-linux-x64.{format}");
        fs::write(dist.join(&name), format)?;
        writeln!(sums, "{}  {name}", sha256_hex(&dist.join(&name))?)?;
    }
    fs::write(dist.join("SHA256SUMS"), &sums)?;
    write_executable(
        bin.join("docker"),
        r#"#!/bin/sh
echo "$*" >> "$DOCKER_LOG"
case "$*" in *"$DOCKER_FAILS"*) exit 1 ;; esac
"#,
    )?;
    let verify = |fails: &str| -> Result<Output> {
        Ok(Command::new(crate::xtask())
            .args(["release", "verify-linux-packages", "x64", VERSION])
            .arg(&dist)
            .env("PATH", prepend_path(&bin)?)
            .env("NEEDED", "libc.so.6")
            .env("NEWEST", "2.35")
            .env("NFPM_LOG", root.join("nfpm.log"))
            .env("DOCKER_LOG", &log)
            .env("DOCKER_FAILS", fails)
            .env("ATTEMPTS", "1")
            .output()?)
    };
    let res = verify("nothing")?;
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let text = fs::read_to_string(&log)?;
    let runs: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("run "))
        .collect();
    let pulls = text
        .lines()
        .filter(|line| line.starts_with("pull "))
        .count();
    let expected = [
        ("debian:stable@sha256:", "lifecycle deb"),
        ("ubuntu:latest@sha256:", "lifecycle deb"),
        ("fedora:latest@sha256:", "lifecycle rpm"),
        ("debian:11@sha256:", "refused deb"),
        ("almalinux:9@sha256:", "refused rpm"),
    ];
    assert_eq!((runs.len(), pulls), (expected.len(), expected.len()));
    for (run, (image, check)) in runs.iter().zip(expected) {
        assert!(run.contains(&format!(" {image}")), "{run}");
        let end = format!(" sh /check-linux-package.sh {check} {VERSION} 0.0.2~pre.alpha 2.35");
        assert!(run.ends_with(&end), "{run}");
    }
    assert!(runs[2].contains("/vlie-0.0.0-linux-x64.rpm:/packages/previous.rpm:ro"));

    // A container that fails, and a package that isn't the recorded one.
    assert!(!verify("lifecycle rpm")?.status.success());
    fs::write(
        dist.join(format!("vlie-{VERSION}-linux-x64.rpm")),
        "tampered",
    )?;
    let res = verify("nothing")?;
    assert!(!res.status.success());
    assert!(String::from_utf8_lossy(&res.stderr).contains("does not match SHA256SUMS"));
    Ok(())
}

/// A package manager, package database, and glibc that `check-linux-package.sh`
/// meets in place of a container's. The environment selects how they misbehave.
const PACKAGE_MANAGER: &str = r#"#!/bin/sh
root=${PACKAGE_ROOT:?}
state=$root/state
# A dangling link at `$LEFTOVER`, which a check for the file behind it misses.
leave_over() {
  if [ -n "${LEFTOVER:-}" ]; then
    mkdir -p "$(dirname "$root/$LEFTOVER")"
    ln -s /nonexistent "$root/$LEFTOVER"
  fi
}
case "${0##*/}" in
  apt-get | dnf)
    if [ "$1" = install ]; then
      if [ -n "${REFUSAL:-}" ]; then
        if [ -n "${PARTIAL:-}" ]; then echo 0 > "$state"; fi
        leave_over
        echo "$REFUSAL"; exit 100
      fi
      case "$3" in
        */previous.*) echo 0.0.0 > "$state" ;;
        *) if [ -z "${NO_UPGRADE:-}" ]; then echo "$NEW_VERSION" > "$state"; fi ;;
      esac
      mkdir -p "$root/usr/bin" "$root/usr/share/doc/vlie" "$root/usr/share/licenses/vlie"
      cp "${0%/*}/vlie" "$root/usr/bin/vlie"
      cp "${0%/*}/vlie" "$root/usr/bin/vlied"
      touch "$root/usr/share/doc/vlie/copyright" "$root/usr/share/licenses/vlie/LICENSE"
    else
      if [ -z "${KEEP_FILES:-}" ]; then
        rm -f "$root/usr/bin/vlie" "$root/usr/bin/vlied" \
          "$root/usr/share/doc/vlie/copyright" "$root/usr/share/licenses/vlie/LICENSE"
        rmdir "$root/usr/share/doc/vlie" "$root/usr/share/licenses/vlie"
      fi
      if [ -z "${KEEP_RECORD:-}" ]; then rm -f "$state"; fi
      leave_over
    fi ;;
  dpkg-query | rpm)
    case "$*" in
      *--search* | *--file*)
        if [ "${0##*/}" = rpm ]; then printf vlie; else echo "vlie: $3"; fi ;;
      *Status-Status*)
        if [ -n "${DATABASE_ERROR:-}" ]; then echo "$DATABASE_ERROR" >&2; exit 2; fi
        [ -f "$state" ] || exit 1
        printf %s "${STATUS:-installed}" ;;
      *Version* | *VERSION*)
        if [ -n "${QUERY_FAILS:-}" ] && ! grep -qx 0.0.0 "$state"; then exit 1; fi
        printf %s "$(cat "$state")" ;;
      *)
        if [ -n "${DATABASE_ERROR:-}" ]; then echo "$DATABASE_ERROR"; exit 1; fi
        if [ -f "$state" ]; then echo vlie; else echo "package vlie is not installed"; exit 1; fi ;;
    esac ;;
  getconf) echo "glibc ${GLIBC:-2.31}" ;;
esac
"#;

/// The stubs, written once for a test's cases: each program is a process of its
/// own to write, which adds up on a loaded machine.
struct Container(tempfile::TempDir);

impl Container {
    fn new() -> Result<Self> {
        let bin = tempfile::tempdir()?;
        let manager = bin.path().join("apt-get");
        write_executable(&manager, PACKAGE_MANAGER)?;
        for name in ["dnf", "dpkg-query", "rpm", "getconf"] {
            symlink(&manager, bin.path().join(name))?;
        }
        write_executable(bin.path().join("vlie"), "#!/bin/sh\necho 'vlie 0.0.2'\n")?;
        Ok(Self(bin))
    }

    /// Runs the container check against a fresh file system.
    fn check(&self, mode: &str, format: &str, env: &[(&str, &str)]) -> Result<Output> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        // Fedora's layout: `sbin` links to `bin` and comes first on PATH.
        fs::create_dir_all(root.join("usr/bin"))?;
        symlink("bin", root.join("usr/sbin"))?;
        let mut path = root.join("usr/sbin").into_os_string();
        path.push(":");
        path.push(root.join("usr/bin"));
        path.push(":");
        path.push(prepend_path(self.0.path())?);
        Ok(Command::new("sh")
            .arg(repo_root()?.join("tools/check-linux-package.sh"))
            .args([mode, format, "0.0.2", "0.0.2", "2.35"])
            .env("PATH", path)
            .env("PACKAGE_ROOT", root)
            .env("NEW_VERSION", "0.0.2")
            .envs(env.iter().copied())
            .output()?)
    }

    /// Checks that each case passes, or fails with the given message.
    fn expect(&self, mode: &str, format: &str, cases: &[Case<'_>]) -> Result<()> {
        for &(env, message) in cases {
            let res = self.check(mode, format, env)?;
            let stderr = String::from_utf8_lossy(&res.stderr);
            assert_eq!(
                res.status.success(),
                message.is_none(),
                "{format} {env:?}: {stderr}"
            );
            if let Some(message) = message {
                assert!(stderr.contains(message), "{format} {env:?}: {stderr}");
            }
        }
        Ok(())
    }
}

/// One run of the container check: the environment, and the message it fails
/// with, if it does.
type Case<'a> = (&'a [(&'a str, &'a str)], Option<&'a str>);

/// A file of each part of the package's payload, as `LEFTOVER` paths.
fn leftovers(format: &str) -> [&'static str; 3] {
    let notices = if format == "deb" {
        "usr/share/doc/vlie/THIRD-PARTY-NOTICES.txt"
    } else {
        "usr/share/licenses/vlie/THIRD-PARTY-NOTICES.txt"
    };
    ["usr/bin/vlie", "usr/bin/vlied", notices]
}

#[test]
fn a_package_record_in_any_state_is_not_absence() -> Result<()> {
    let container = Container::new()?;
    let refusal = "vlie : Depends: libc6 (>= 2.35) but 2.31 is to be installed";
    for status in [
        "unpacked",
        "half-configured",
        "half-installed",
        "config-files",
    ] {
        let residual = [("REFUSAL", refusal), ("PARTIAL", "1"), ("STATUS", status)];
        container.expect(
            "refused",
            "deb",
            &[(&residual, Some("left a package record"))],
        )?;
        let removal = [("KEEP_RECORD", "1"), ("STATUS", status)];
        container.expect(
            "lifecycle",
            "deb",
            &[(&removal, Some("left a package record"))],
        )?;
    }
    let forgotten = [
        ("REFUSAL", refusal),
        ("PARTIAL", "1"),
        ("STATUS", "not-installed"),
    ];
    container.expect("refused", "deb", &[(&forgotten, None)])?;
    // A database that cannot be read shows nothing about the package.
    for (format, refusal) in [
        ("deb", refusal),
        ("rpm", "nothing provides glibc >= 2.35 needed by vlie"),
    ] {
        let unreadable = [
            ("REFUSAL", refusal),
            ("DATABASE_ERROR", "error: cannot open database"),
        ];
        container.expect("refused", format, &[(&unreadable, Some("cannot be read"))])?;
    }
    Ok(())
}

fn expect_lifecycle(format: &str) -> Result<()> {
    let container = Container::new()?;
    container.expect(
        "lifecycle",
        format,
        &[
            (&[], None),
            (&[("NO_UPGRADE", "1")], Some("is '0.0.0', expected '0.0.2'")),
            (&[("NEW_VERSION", "0.0.3")], Some("is '0.0.3'")),
            (&[("QUERY_FAILS", "1")], Some("cannot query")),
            (&[("KEEP_FILES", "1")], Some("removing the package left")),
            (&[("KEEP_RECORD", "1")], Some("left a package record")),
        ],
    )?;
    for leftover in leftovers(format) {
        container.expect(
            "lifecycle",
            format,
            &[(&[("LEFTOVER", leftover)], Some("removing the package left"))],
        )?;
    }
    Ok(())
}

#[test]
fn a_deb_upgrades_to_the_exact_version_and_removes_cleanly() -> Result<()> {
    expect_lifecycle("deb")
}

#[test]
fn an_rpm_upgrades_to_the_exact_version_and_removes_cleanly() -> Result<()> {
    expect_lifecycle("rpm")
}

fn expect_refusal(format: &str, refusal: &str) -> Result<()> {
    let container = Container::new()?;
    let other_floor = refusal.replace("2.35", "2.99");
    container.expect(
        "refused",
        format,
        &[
            (&[("REFUSAL", refusal)], None),
            (&[("REFUSAL", &other_floor)], Some("does not name")),
            (
                &[("REFUSAL", "E: Unable to locate package")],
                Some("does not name"),
            ),
            (
                &[("REFUSAL", refusal), ("GLIBC", "2.35")],
                Some("is not older"),
            ),
            (
                &[("REFUSAL", refusal), ("GLIBC", "2.39")],
                Some("is not older"),
            ),
            (
                &[("REFUSAL", refusal), ("PARTIAL", "1")],
                Some("left a package record"),
            ),
            (&[], Some("installed the package")),
        ],
    )?;
    for leftover in leftovers(format) {
        container.expect(
            "refused",
            format,
            &[(
                &[("REFUSAL", refusal), ("LEFTOVER", leftover)],
                Some("the refused package left"),
            )],
        )?;
    }
    Ok(())
}

#[test]
fn an_older_glibc_refuses_a_deb_and_names_the_floor() -> Result<()> {
    expect_refusal(
        "deb",
        "The following packages have unmet dependencies:\n vlie : Depends: libc6 (>= 2.35) but 2.31-13+deb11u11 is to be installed\nE: Unable to correct problems, you have held broken packages.",
    )
}

#[test]
fn an_older_glibc_refuses_an_rpm_and_names_the_floor() -> Result<()> {
    expect_refusal(
        "rpm",
        "Error: \n Problem: conflicting requests\n  - nothing provides glibc >= 2.35 needed by vlie-0.0.2-1.x86_64 from @commandline",
    )
}
