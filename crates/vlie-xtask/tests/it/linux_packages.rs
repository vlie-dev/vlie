// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for the Linux package scripts.

// The scripts need GNU `sort -V` and `sha256sum`.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Result, ensure};

use crate::executable::write_executable;
use crate::support::{prepend_path, repo_root, sha256_hex, write_tar_gz};

/// Runs `tools/package-linux.sh` on a fixture archive, with `readelf` reporting
/// the given libraries and glibc symbol version, and `nfpm` recording what it
/// was given.
fn package(root: &Path, arch: &str, needed: &str, glibc: &str, corrupt: bool) -> Result<Output> {
    let archive = format!("vlie-0.0.2-pre-alpha-linux-{arch}-glibc.tar.gz");
    let archives = root.join("archives");
    let bin = root.join("bin");
    fs::create_dir_all(&archives)?;
    fs::create_dir_all(&bin)?;
    write_tar_gz(
        &archives.join(&archive),
        &[
            ("vlie", b"client", 0o755),
            ("vlied", b"engine", 0o755),
            ("LICENSE", b"license", 0o644),
            ("THIRD-PARTY-NOTICES.txt", b"notices", 0o644),
        ],
    )?;
    let digest = sha256_hex(&archives.join(&archive))?;
    fs::write(
        archives.join(format!("{archive}.sha256")),
        format!("{digest}  {archive}\n"),
    )?;
    if corrupt {
        fs::write(archives.join(&archive), "tampered")?;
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
        .args([arch, "0.0.2-pre-alpha"])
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
    for (arch, package_arch) in [("x64", "amd64"), ("arm64", "arm64")] {
        let dir = tempfile::tempdir()?;
        let res = package(
            dir.path(),
            arch,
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
                "{format} {}/out/vlie-0.0.2-pre-alpha-linux-{arch}.{format}\n",
                dir.path().display()
            )));
        }
        let config = fs::read_to_string(dir.path().join("nfpm.log.yaml"))?;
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
        let res = package(dir.path(), "arm64", needed, glibc, corrupt)?;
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
        .args(["x64", "0.0.2-pre-alpha"])
        .arg(root)
        .arg(root)
        .env("PATH", prepend_path(root)?)
        .env("DOCKER_LOG", &log)
        .env("VLIE_XTASK", crate::xtask())
        .output()?;
    assert!(res.status.success());
    let log = fs::read_to_string(log)?;
    let runs: Vec<&str> = log.lines().collect();
    let expected = [
        "debian:stable sh /check-linux-package.sh lifecycle deb 0.0.2-pre-alpha 0.0.2~pre.alpha 2.35",
        "ubuntu:latest sh /check-linux-package.sh lifecycle deb 0.0.2-pre-alpha 0.0.2~pre.alpha 2.35",
        "fedora:latest sh /check-linux-package.sh lifecycle rpm 0.0.2-pre-alpha 0.0.2~pre.alpha 2.35",
        "debian:11 sh /check-linux-package.sh refused deb 0.0.2-pre-alpha 0.0.2~pre.alpha 2.35",
        "almalinux:9 sh /check-linux-package.sh refused rpm 0.0.2-pre-alpha 0.0.2~pre.alpha 2.35",
    ];
    assert_eq!(runs.len(), expected.len());
    for (run, end) in runs.iter().zip(expected) {
        assert!(run.ends_with(end), "{run}");
    }
    assert!(runs[2].contains("/vlie-0.0.0-linux-x64.rpm:/packages/previous.rpm:ro"));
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
        write_executable(&bin.path().join("vlie"), "#!/bin/sh\necho 'vlie 0.0.2'\n")?;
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
