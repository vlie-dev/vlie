// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use vlie_xtask_release::release::checksums::{SUMS, check, record_for, sha256};
use vlie_xtask_release::release::{ReleaseArgs, run};

#[derive(Parser)]
struct ReleaseCall {
    #[command(flatten)]
    args: ReleaseArgs,
}

fn write(directory: &Path, version: &str) -> ExitCode {
    let args = ReleaseCall::parse_from([
        "release",
        "checksums",
        directory.to_str().unwrap(),
        "--version",
        version,
    ]);
    run(args.args)
}

fn archives(version: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (platform, extension) in [
        ("linux-x64-glibc", "tar.gz"),
        ("linux-arm64-glibc", "tar.gz"),
        ("linux-x64-musl", "tar.gz"),
        ("linux-arm64-musl", "tar.gz"),
        ("darwin-x64", "tar.gz"),
        ("darwin-arm64", "tar.gz"),
        ("win32-x64", "zip"),
        ("win32-arm64", "zip"),
    ] {
        fs::write(
            dir.path()
                .join(format!("vlie-{version}-{platform}.{extension}")),
            platform,
        )
        .unwrap();
    }
    dir
}

#[test]
fn eight_archives_get_a_record_each_and_one_list() {
    let dir = archives("1.2.3");
    assert_eq!(write(dir.path(), "1.2.3"), ExitCode::SUCCESS);
    let sums = check(dir.path()).unwrap();
    assert_eq!(sums.len(), 8);
    let one = fs::read_to_string(dir.path().join("vlie-1.2.3-win32-x64.zip.sha256")).unwrap();
    assert_eq!(
        one,
        format!(
            "{}  vlie-1.2.3-win32-x64.zip\n",
            sums["vlie-1.2.3-win32-x64.zip"]
        )
    );
}

#[test]
fn a_missing_extra_or_misnamed_archive_stops_the_checksums() {
    let dir = archives("1.2.3");
    assert_eq!(write(dir.path(), "1.2.4"), ExitCode::FAILURE);
    fs::write(dir.path().join("vlie-1.2.3-linux-s390x.tar.gz"), "").unwrap();
    assert_eq!(write(dir.path(), "1.2.3"), ExitCode::FAILURE);
    let dir = archives("1.2.3");
    fs::remove_file(dir.path().join("vlie-1.2.3-darwin-x64.tar.gz")).unwrap();
    assert_eq!(write(dir.path(), "1.2.3"), ExitCode::FAILURE);
    assert!(!dir.path().join(SUMS).exists());
}

/// A record of another file whose name contains the archive's says nothing
/// about the archive.
#[test]
fn a_record_counts_only_for_its_whole_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("old-a.zip"), "first archive").unwrap();
    fs::write(root.join("a.zip.sha256"), "separate checksum").unwrap();
    let records = record_for("old-a.zip", &sha256(&root.join("old-a.zip")).unwrap()).unwrap()
        + &record_for("a.zip.sha256", &sha256(&root.join("a.zip.sha256")).unwrap()).unwrap();
    fs::write(root.join(SUMS), records).unwrap();
    let sums = check(root).unwrap();
    let digest = "a".repeat(64);
    assert!(!sums.contains_key("a.zip"));
    for malformed in [
        format!("{digest} a.zip"),
        format!("{digest}  ./a.zip"),
        format!("{}  a.zip", &digest[1..]),
        format!("Z{}  a.zip", &digest[1..]),
        format!("{digest}  a.zip\n{digest}  a.zip"),
        String::new(),
    ] {
        fs::write(root.join(SUMS), &malformed).unwrap();
        let error = check(root).unwrap_err().to_string();
        assert!(
            error.contains("malformed checksum record")
                || error.contains("two checksums")
                || error.contains("no checksum records"),
            "{malformed}: {error}"
        );
    }
}
