// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for `cargo xtask release package-archive`, and for the
//! commands that sign and publish a release.

#![cfg(unix)]

mod publication;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use anyhow::{Context, Result};
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use tar::Archive;
use zip::ZipArchive;

use crate::support::{prepend_path, workflow};
use vlie_test_support::write_executable;

struct PackagedArchive {
    files: Vec<String>,
    record: String,
    entries: BTreeMap<String, Vec<u8>>,
    modes: BTreeMap<String, (u32, u64, u64)>,
}

/// The target of each row that packages an archive, by its platform. The rows
/// that build the pairs name it.
fn targets() -> Result<BTreeMap<String, String>> {
    let matrix = |name: &str, job: &str| -> Result<Vec<Value>> {
        let parsed: Value = oneyaml::from_str(&workflow(name)?)?;
        parsed["jobs"][job]["strategy"]["matrix"]["include"]
            .as_array()
            .cloned()
            .context("the matrix")
    };
    let platforms: BTreeSet<_> = matrix("release-package", "package")?
        .iter()
        .filter_map(|row| row["platform"].as_str().map(str::to_owned))
        .collect();
    let targets: BTreeMap<_, _> = matrix("release-build", "build")?
        .iter()
        .filter_map(|row| {
            let platform = row["platform"].as_str()?.to_owned();
            Some((platform, row["target"].as_str()?.to_owned()))
        })
        .collect();
    assert!(platforms.iter().eq(targets.keys()));
    Ok(targets)
}

fn signing_status(platform: &str) -> &'static str {
    match platform.split('-').next() {
        Some("darwin") => "signed and notarized\n",
        Some("win32") => "signed\n",
        Some("linux") => "unsigned\n",
        _ => panic!("unknown platform {platform}"),
    }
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
    fs::write(binaries.join("signing"), signing_status(platform))?;
    let out = root.join("dist");
    fs::write(root.join("NOTICE"), "upstream attribution\n")?;

    let metadata = json!({
        "workspace_members": ["vlie", "vlied"],
        "packages": [
            {"id": "vlie", "name": "vlie", "version": "1.2.3"},
            {"id": "vlied", "name": "vlied", "version": "1.2.3"},
            {
                "id": "fixture",
                "name": "fixture",
                "version": "1.0.0",
                "source": "registry+https://github.com/rust-lang/crates.io-index",
                "manifest_path": root.join("Cargo.toml").to_string_lossy(),
            },
        ]
    });
    let sbom_metadata = json!({
        "packages": [
            {"id": "vlie", "name": "vlie", "version": "1.2.3", "source": Value::Null},
            {"id": "vlied", "name": "vlied", "version": "1.2.3", "source": Value::Null},
            {"id": "fixture", "name": "fixture", "version": "1.0.0", "source": Value::Null},
        ],
        "resolve": {
            "nodes": [
                {"id": "vlie", "deps": []},
                {"id": "vlied", "deps": [{"pkg": "fixture", "dep_kinds": [{"kind": null}]}]},
                {"id": "fixture", "deps": []},
            ]
        }
    });

    let cargo = root.join("cargo");
    write_executable(
        &cargo,
        r#"#!/bin/sh
case "$1" in
  about)
    test "$#" -eq 11 &&
      test "$2 $3 $4 $5 $6" = "generate --locked --fail --target $EXPECTED_TARGET" &&
      test "$7 $8 $9 ${10}" = "--config about.toml --manifest-path crates/app/vlied/Cargo.toml" &&
      test "${11}" = "tools/server-notices.hbs" &&
      test -n "$ABOUT_OUTPUT" && printf '%s\n' "$ABOUT_OUTPUT"
    ;;
  metadata)
    if [ "$5" = "--filter-platform" ]; then
      printf '%s\n' "$SBOM_METADATA_FIXTURE"
    else
      printf '%s\n' "$CARGO_METADATA_FIXTURE"
    fi ;;
  tree) printf '%s\n' 'vlied v1.2.3 (/w)' 'vlie v1.2.3 (/w)' 'fixture v1.0.0' ;;
  *) exit 2 ;;
esac
"#,
    )?;

    let result = Command::new(crate::xtask())
        .args(["release", "package-archive", platform, "1.2.3"])
        .arg(&binaries)
        .arg(&out)
        .env("PATH", prepend_path(root)?)
        .env("ABOUT_OUTPUT", about_output)
        .env("EXPECTED_TARGET", &targets()?[platform])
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
    assert_eq!(comp_names, ["fixture", "vlie", "vlied"]);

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
    for name in ["LICENSE", "THIRD-PARTY-NOTICES.txt"] {
        assert_eq!(pkg.modes[name], (0o644, 0, 0));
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
    assert_eq!(pkg.record, "signed\n");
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
    let targets = targets()?;
    assert_eq!(targets.len(), 8);
    for platform in targets.keys() {
        let pkg = package_archive(platform, DEFAULT_ABOUT)?.unwrap();
        assert_eq!(pkg.record, signing_status(platform));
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
    // Neither a signing record nor a binary, and then only no binary.
    for missing in ["signing", "vlie"] {
        let res = Command::new(crate::xtask())
            .args(["release", "package-archive", "darwin-x64", "1.2.3"])
            .arg(root)
            .arg(root.join("dist"))
            .output()?;
        assert_eq!(res.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(stderr.contains("::error::darwin-x64: "), "{stderr}");
        assert!(stderr.contains(&format!("/{missing}: ")), "{stderr}");
        assert!(!root.join("dist").exists());
        fs::write(root.join("signing"), "unsigned\n")?;
    }
    Ok(())
}
