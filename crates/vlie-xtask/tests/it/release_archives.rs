// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for `tools/package-server-archive.sh`.

#![cfg(unix)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use anyhow::{Context, Result};
use flate2::read::GzDecoder;
use regex::Regex;
use serde_json::{Value, json};
use tar::Archive;
use zip::ZipArchive;

use crate::support::{prepend_path, repo_root};

struct PackagedArchive {
    files: Vec<String>,
    record: String,
    entries: BTreeMap<String, Vec<u8>>,
    modes: BTreeMap<String, (u32, u64, u64)>,
}

fn package_archive(
    platform: &str,
    about_output: &str,
) -> Result<std::result::Result<PackagedArchive, String>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let binaries = root.join("downloaded");
    fs::create_dir(&binaries)?;
    let suffix = if platform.starts_with("win32-") {
        ".exe"
    } else {
        ""
    };
    for name in ["vlie", "vlied"] {
        let binary = binaries.join(format!("{name}{suffix}"));
        fs::write(&binary, name.as_bytes())?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o644))?;
    }
    let status = root.join("status");
    fs::write(&status, "signed and notarized\n")?;
    let out = root.join("dist");
    fs::write(root.join("NOTICE"), "upstream attribution\n")?;

    let metadata = json!({
        "workspace_members": [],
        "packages": [{
            "id": "fixture",
            "name": "fixture",
            "version": "1.0.0",
            "source": "registry+https://github.com/rust-lang/crates.io-index",
            "manifest_path": root.join("Cargo.toml").to_string_lossy(),
        }]
    });
    let sbom_metadata = json!({
        "packages": [
            {"id": "vlie", "name": "vlie", "version": "1.2.3", "source": Value::Null},
            {"id": "vlied", "name": "vlied", "version": "1.2.3", "source": Value::Null},
        ],
        "resolve": {
            "nodes": [
                {"id": "vlie", "deps": []},
                {"id": "vlied", "deps": []},
            ]
        }
    });

    let cargo = root.join("cargo");
    fs::write(
        &cargo,
        r#"#!/bin/sh
case "$1" in
  about)
    test "$3 $4 $5 $6" = "--locked --fail --target fixture-target" &&
      test "$7 $8 $9 ${10}" = "--config about.toml --manifest-path crates/vlied/Cargo.toml" &&
      test -n "$ABOUT_OUTPUT" && printf '%s\n' "$ABOUT_OUTPUT"
    ;;
  metadata)
    if [ "$5" = "--filter-platform" ]; then
      printf '%s\n' "$SBOM_METADATA_FIXTURE"
    else
      printf '%s\n' "$CARGO_METADATA_FIXTURE"
    fi ;;
  tree) printf '%s\n' 'fixture v1.0.0' ;;
  --locked) test "$2" = xtask && shift 2 && exec "$XTASK_BINARY" "$@" ;;
  *) exit 2 ;;
esac
"#,
    )?;
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755))?;

    let result = Command::new("bash")
        .arg(repo_root()?.join("tools/package-server-archive.sh"))
        .args([platform, "1.2.3"])
        .arg(&binaries)
        .arg(&status)
        .arg(&out)
        .arg("fixture-target")
        .env("PATH", prepend_path(root)?)
        .env("ABOUT_OUTPUT", about_output)
        .env("XTASK_BINARY", env!("CARGO_BIN_EXE_xtask"))
        .env("CARGO_METADATA_FIXTURE", metadata.to_string())
        .env("SBOM_METADATA_FIXTURE", sbom_metadata.to_string())
        .output()?;

    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr).into_owned();
        assert!(!out.exists(), "{stderr}");
        return Ok(Err(stderr));
    }

    let mut files: Vec<String> = fs::read_dir(&out)?
        .map(|e| Ok(e?.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_>>()?;
    files.sort();
    let record = fs::read_to_string(out.join(format!("{platform}.signing")))?;
    let inventory: Value = serde_json::from_str(&fs::read_to_string(
        out.join(format!("vlie-1.2.3-{platform}.cdx.json")),
    )?)?;
    assert_eq!(inventory["bomFormat"], "CycloneDX");
    let comp_names: Vec<&str> = inventory["components"]
        .as_array()
        .context("components array")?
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    assert_eq!(comp_names, ["vlie", "vlied"]);

    let archive_name = files
        .iter()
        .find(|n| n.ends_with(".zip") || n.ends_with(".tar.gz"))
        .context("archive file")?;
    let archive_path = out.join(archive_name);
    let mut entries = BTreeMap::new();
    let mut modes = BTreeMap::new();

    if archive_name.ends_with(".zip") {
        let file = File::open(&archive_path)?;
        let mut zf = ZipArchive::new(file)?;
        for i in 0..zf.len() {
            let mut entry = zf.by_index(i)?;
            let name = entry.name()?.into_owned();
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            entries.insert(name, data);
        }
    } else {
        let file = File::open(&archive_path)?;
        let mut tar = Archive::new(GzDecoder::new(file));
        for entry in tar.entries()? {
            let mut entry = entry?;
            let name = entry.path()?.to_string_lossy().into_owned();
            let mode = entry.header().mode()?;
            let uid = entry.header().uid()?;
            let gid = entry.header().gid()?;
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            entries.insert(name.clone(), data);
            modes.insert(name, (mode, uid, gid));
        }
    }

    Ok(Ok(PackagedArchive {
        files,
        record,
        entries,
        modes,
    }))
}

const DEFAULT_ABOUT: &str = "  Crate: fixture 1.0.0\ncrate license text";

#[test]
fn release_archive_tar_has_executable_binaries_and_license_at_root() -> Result<()> {
    let pkg = package_archive("darwin-arm64", DEFAULT_ABOUT)?.unwrap();
    assert_eq!(
        pkg.files,
        [
            "darwin-arm64.signing",
            "vlie-1.2.3-darwin-arm64.cdx.json",
            "vlie-1.2.3-darwin-arm64.tar.gz",
        ]
    );
    assert_eq!(pkg.record, "signed and notarized\n");
    let keys: Vec<&str> = pkg.entries.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        ["LICENSE", "THIRD-PARTY-NOTICES.txt", "vlie", "vlied"]
    );
    let notices = String::from_utf8_lossy(&pkg.entries["THIRD-PARTY-NOTICES.txt"]);
    assert!(notices.contains("crate license text"));
    assert!(notices.contains("grammars/NOTICE"));
    assert!(notices.contains("upstream attribution"));
    for name in ["vlie", "vlied"] {
        assert_eq!(pkg.entries[name], name.as_bytes());
        assert_eq!(pkg.modes[name], (0o755, 0, 0));
    }
    Ok(())
}

#[test]
fn release_archive_windows_is_zip_of_executables_and_license() -> Result<()> {
    let pkg = package_archive("win32-arm64", DEFAULT_ABOUT)?.unwrap();
    assert_eq!(
        pkg.files,
        [
            "vlie-1.2.3-win32-arm64.cdx.json",
            "vlie-1.2.3-win32-arm64.zip",
            "win32-arm64.signing",
        ]
    );
    assert_eq!(pkg.record, "signed and notarized\n");
    let keys: Vec<&str> = pkg.entries.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "LICENSE",
            "THIRD-PARTY-NOTICES.txt",
            "vlie.exe",
            "vlied.exe"
        ]
    );
    assert_eq!(pkg.entries["vlie.exe"], b"vlie");
    assert_eq!(pkg.entries["vlied.exe"], b"vlied");
    Ok(())
}

#[test]
fn release_archive_packages_the_complete_eight_target_matrix() -> Result<()> {
    let workflow = fs::read_to_string(repo_root()?.join(".github/workflows/release-build.yml"))?;
    let job = workflow
        .split("\n  package:\n")
        .nth(1)
        .unwrap()
        .split("\n  checksums:\n")
        .next()
        .unwrap();
    let platform_re = Regex::new(r"platform: ([\w-]+),")?;
    let platforms: BTreeSet<&str> = platform_re
        .captures_iter(job)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    assert_eq!(platforms.len(), 8);
    for platform in platforms {
        let pkg = package_archive(platform, DEFAULT_ABOUT)?.unwrap();
        let suffix = if platform.starts_with("win32-") {
            ".exe"
        } else {
            ""
        };
        let keys: Vec<&str> = pkg.entries.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "LICENSE".to_owned(),
                "THIRD-PARTY-NOTICES.txt".to_owned(),
                format!("vlie{suffix}"),
                format!("vlied{suffix}"),
            ]
        );
        if suffix.is_empty() {
            assert_eq!(pkg.modes["vlie"], (0o755, 0, 0));
            assert_eq!(pkg.modes["vlied"], (0o755, 0, 0));
        }
    }
    Ok(())
}

#[test]
fn release_archive_license_and_missing_binary_failures_prevent_packaging() -> Result<()> {
    let err = package_archive("darwin-arm64", "")?.err().unwrap();
    assert!(err.contains("returned non-zero exit status"), "{err}");

    let err = package_archive("darwin-arm64", "license for another crate")?
        .err()
        .unwrap();
    assert!(
        err.contains("no license text generated for fixture 1.0.0"),
        "{err}"
    );

    let err = package_archive(
        "darwin-arm64",
        "  Crate: fixture 1.0.0\n  SPDX fallback: fixture 1.0.0 MIT",
    )?
    .err()
    .unwrap();
    assert!(
        err.contains("missing original license text for fixture 1.0.0"),
        "{err}"
    );

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let res = Command::new("bash")
        .arg(repo_root()?.join("tools/package-server-archive.sh"))
        .args(["darwin-x64", "1.2.3"])
        .arg(root.join("none"))
        .arg(root.join("none"))
        .arg(root.join("dist"))
        .arg("fixture-target")
        .output()?;
    assert_eq!(res.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&res.stderr).contains("::error::darwin-x64"));
    assert!(!root.join("dist").exists());
    Ok(())
}
