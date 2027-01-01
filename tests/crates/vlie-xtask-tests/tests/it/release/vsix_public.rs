// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::public_call::{public_call, public_child};
use anyhow::{Result, ensure};
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

pub(super) const TARGETS: [(&str, &str, &str); 8] = [
    ("linux-x64-glibc", "linux-x64", "tar.gz"),
    ("linux-arm64-glibc", "linux-arm64", "tar.gz"),
    ("linux-x64-musl", "alpine-x64", "tar.gz"),
    ("linux-arm64-musl", "alpine-arm64", "tar.gz"),
    ("darwin-x64", "darwin-x64", "tar.gz"),
    ("darwin-arm64", "darwin-arm64", "tar.gz"),
    ("win32-x64", "win32-x64", "zip"),
    ("win32-arm64", "win32-arm64", "zip"),
];

fn write(path: &Path, files: &[(&str, u32)]) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, mode) in files {
        let options = SimpleFileOptions::default().unix_permissions(*mode);
        zip.start_file(format!("extension/server/{name}"), options)
            .unwrap();
        zip.write_all(name.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn packages() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (platform, vsix, _) in TARGETS {
        let [client, engine] = if platform.starts_with("win32-") {
            ["vlie.exe", "vlied.exe"]
        } else {
            ["vlie", "vlied"]
        };
        write(
            &dir.path().join(format!("vlie-1.2.3-{vsix}.vsix")),
            &[
                (client, 0o755),
                (engine, 0o755),
                ("THIRD-PARTY-NOTICES.txt", 0o644),
            ],
        );
    }
    dir
}

fn checked(dir: &tempfile::TempDir) -> Result<()> {
    let result = public_call(
        None,
        &[
            "release",
            "check-vsix",
            dir.path().to_str().unwrap(),
            "1.2.3",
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
fn each_package_has_its_pair_and_the_notices() {
    if public_child() {
        return;
    }
    let dir = packages();
    checked(&dir).unwrap();
    let notices = ("THIRD-PARTY-NOTICES.txt", 0o644);
    let linux = dir.path().join("vlie-1.2.3-linux-x64.vsix");
    for files in [
        &[("vlie", 0o755), ("vlied", 0o644), notices][..],
        &[("vlie", 0o755), notices],
        &[("vlie", 0o755), ("vlied", 0o755)],
    ] {
        write(&linux, files);
        assert!(checked(&dir).is_err(), "{files:?}");
    }
    // Windows takes no mode from a package.
    let dir = packages();
    write(
        &dir.path().join("vlie-1.2.3-win32-x64.vsix"),
        &[("vlie.exe", 0o644), ("vlied.exe", 0o644), notices],
    );
    checked(&dir).unwrap();
}

#[test]
fn a_missing_or_an_extra_package_is_refused() {
    if public_child() {
        return;
    }
    let dir = packages();
    write(&dir.path().join("vlie-1.2.3-linux-riscv64.vsix"), &[]);
    assert!(checked(&dir).is_err());
    let dir = packages();
    std::fs::remove_file(dir.path().join("vlie-1.2.3-alpine-x64.vsix")).unwrap();
    assert!(checked(&dir).is_err());
}
