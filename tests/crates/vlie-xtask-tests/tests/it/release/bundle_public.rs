// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::public_call::{public_call, public_child};
use super::vsix_public::TARGETS;
use anyhow::{Result, ensure};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use vlie_xtask_release::release::checksums;

const VERSION: &str = "1.2.3-alpha";

fn assets() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let directory = dir.path();
    let mut sums = String::new();
    for (platform, vsix, ext) in TARGETS {
        let archive = format!("vlie-{VERSION}-{platform}.{ext}");
        let package = format!("vlie-{VERSION}-{vsix}.vsix");
        for name in [
            &archive,
            &package,
            &format!("vlie-{VERSION}-{platform}.cdx.json"),
            &format!("{package}.cdx.json"),
        ] {
            fs::write(directory.join(name), name).unwrap();
        }
        sums.push_str(
            &checksums::record_for(
                &archive,
                &checksums::sha256(&directory.join(&archive)).unwrap(),
            )
            .unwrap(),
        );
        fs::write(directory.join(format!("{platform}.signing")), "unsigned\n").unwrap();
    }
    for arch in ["x64", "arm64"] {
        for ext in ["deb", "rpm"] {
            let package = format!("vlie-{VERSION}-linux-{arch}.{ext}");
            fs::write(directory.join(&package), package).unwrap();
        }
    }
    fs::write(directory.join(checksums::SUMS), sums).unwrap();
    dir
}

fn bundle(dir: &Path) -> Result<()> {
    let result = public_call(
        None,
        &[
            "release",
            "bundle",
            dir.to_str().unwrap(),
            VERSION,
            "--build-id",
            "dev+1",
            "--commit",
            "abc",
        ],
    )?;
    ensure!(
        result.status == ExitCode::SUCCESS,
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

#[test]
fn a_bundle_has_the_checksums_of_every_download_and_one_signing_record() {
    if public_child() {
        return;
    }
    let dir = assets();
    fs::write(
        dir.path().join("darwin-arm64.signing"),
        "signed and notarized\n",
    )
    .unwrap();
    bundle(dir.path()).unwrap();
    assert_eq!(checksums::check(dir.path()).unwrap().len(), 20);
    let text = fs::read_to_string(dir.path().join("build-info.json")).unwrap();
    let info: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(info["build_id"], "dev+1");
    assert_eq!(info["commit"], "abc");
    assert_eq!(info["version"], VERSION);
    assert_eq!(info["signing"]["darwin-arm64"], "signed and notarized");
    assert_eq!(info["signing"].as_object().unwrap().len(), 8);
    assert!(fs::read_dir(dir.path()).unwrap().all(|entry| {
        entry
            .unwrap()
            .path()
            .extension()
            .is_none_or(|ext| ext != "signing")
    }));
    assert!(dir.path().join("install.sh").is_file());
    assert!(dir.path().join("install.ps1").is_file());
}

#[test]
fn a_missing_or_a_changed_file_stops_the_bundle() {
    if public_child() {
        return;
    }
    for name in [
        "vlie-1.2.3-alpha-darwin-x64.tar.gz",
        "vlie-1.2.3-alpha-alpine-x64.vsix",
        "vlie-1.2.3-alpha-linux-arm64.rpm",
        "vlie-1.2.3-alpha-win32-x64.cdx.json",
        "vlie-1.2.3-alpha-win32-x64.vsix.cdx.json",
        "linux-x64-musl.signing",
        checksums::SUMS,
    ] {
        let dir = assets();
        fs::remove_file(dir.path().join(name)).unwrap();
        assert!(bundle(dir.path()).is_err(), "{name}");
    }
    for name in ["vlie-1.2.3-alpha-darwin-x64.tar.gz", "win32-x64.signing"] {
        let dir = assets();
        fs::write(dir.path().join(name), "\n").unwrap();
        let sums = fs::read(dir.path().join(checksums::SUMS)).unwrap();
        let records = TARGETS.map(|(platform, _, _)| {
            let path = dir.path().join(format!("{platform}.signing"));
            let content = fs::read(&path).unwrap();
            (path, content)
        });
        assert!(bundle(dir.path()).is_err(), "{name}");
        assert_eq!(fs::read(dir.path().join(checksums::SUMS)).unwrap(), sums);
        for (path, content) in records {
            assert_eq!(fs::read(path).unwrap(), content);
        }
    }
}
