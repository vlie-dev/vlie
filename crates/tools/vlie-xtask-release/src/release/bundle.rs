// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release bundle`: the assets of a release in one folder.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::json;

use super::checksums;
use super::platforms::{PLATFORMS, Platform, linux_packages};
use vlie_xtask_core::actions;
use vlie_xtask_core::workspace::workspace_root;

#[derive(Args)]
pub(crate) struct BundleArgs {
    /// The folder with the archives, the packages, their inventories, the
    /// signing records, and the `SHA256SUMS` of the archives.
    directory: PathBuf,
    version: String,
    #[arg(long, env = "BUILD_ID")]
    build_id: String,
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
}

/// Adds the installers, the checksums of the packages, and `build-info.json`.
/// The signing records go into `build-info.json`. Sets the output `artifact`.
pub(super) fn run(args: &BundleArgs) -> Result<()> {
    bundle(&workspace_root()?, args)?;
    actions::output("artifact", &args.build_id)
}

fn bundle(root: &Path, args: &BundleArgs) -> Result<()> {
    let (directory, version) = (&args.directory, args.version.as_str());
    let names = |name: fn(&Platform, &str) -> String| {
        PLATFORMS
            .iter()
            .map(|platform| name(platform, version))
            .collect::<Vec<_>>()
    };
    let archives = names(Platform::archive);
    let packages = [names(Platform::vsix_package), linux_packages(version)].concat();
    let inventories = [names(Platform::inventory), names(Platform::vsix_inventory)].concat();
    let records = names(|platform, _| platform.signing());
    for (extensions, expected) in [
        (&[".tar.gz", ".zip"][..], &archives),
        (&[".vsix", ".deb", ".rpm"], &packages),
        (&[".cdx.json"], &inventories),
        (&[".signing"], &records),
    ] {
        let mut expected = expected.clone();
        expected.sort();
        let found = checksums::names(directory, extensions)?;
        ensure!(
            found == expected,
            "expected {} files, {}, and found {}, {}",
            expected.len(),
            expected.join(", "),
            found.len(),
            found.join(", ")
        );
    }
    let sums = checksums::check(directory)?;
    for archive in &archives {
        ensure!(sums.contains_key(archive), "no checksum for {archive}");
    }
    ensure!(
        sums.len() == archives.len(),
        "{} has a checksum of another file than an archive",
        checksums::SUMS
    );
    let mut list = OpenOptions::new()
        .append(true)
        .open(directory.join(checksums::SUMS))?;
    for package in &packages {
        list.write_all(checksums::record(directory, package)?.as_bytes())?;
    }

    let mut signing = BTreeMap::new();
    for platform in &PLATFORMS {
        let record = directory.join(platform.signing());
        let text = fs::read_to_string(&record)?;
        let status = text.lines().next().unwrap_or_default().trim();
        ensure!(!status.is_empty(), "{} is empty", record.display());
        signing.insert(platform.name, status.to_owned());
        fs::remove_file(&record)?;
    }
    let info = json!({
        "build_id": args.build_id,
        "commit": args.commit,
        "version": version,
        "signing": signing,
    });
    fs::write(
        directory.join("build-info.json"),
        format!("{}\n", serde_json::to_string_pretty(&info)?),
    )?;
    for installer in ["install.sh", "install.ps1"] {
        fs::copy(root.join(installer), directory.join(installer))
            .with_context(|| format!("copying {installer}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    const VERSION: &str = "1.2.3-alpha";

    fn assets() -> (tempfile::TempDir, BundleArgs) {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path();
        let mut sums = String::new();
        for platform in &PLATFORMS {
            let archive = platform.archive(VERSION);
            for name in [
                &archive,
                &platform.vsix_package(VERSION),
                &platform.inventory(VERSION),
                &platform.vsix_inventory(VERSION),
            ] {
                fs::write(directory.join(name), name).unwrap();
            }
            sums.push_str(&checksums::record(directory, &archive).unwrap());
            fs::write(directory.join(platform.signing()), "unsigned\n").unwrap();
        }
        for package in linux_packages(VERSION) {
            fs::write(directory.join(&package), package).unwrap();
        }
        fs::write(directory.join(checksums::SUMS), sums).unwrap();
        let args = BundleArgs {
            directory: directory.to_owned(),
            version: VERSION.to_owned(),
            build_id: "dev+1".to_owned(),
            commit: "abc".to_owned(),
        };
        (dir, args)
    }

    #[test]
    fn a_bundle_has_the_checksums_of_every_download_and_one_signing_record() {
        let root = workspace_root().unwrap();
        let (dir, args) = assets();
        fs::write(
            dir.path().join("darwin-arm64.signing"),
            "signed and notarized\n",
        )
        .unwrap();
        bundle(&root, &args).unwrap();
        assert_eq!(checksums::check(dir.path()).unwrap().len(), 20);
        let text = fs::read_to_string(dir.path().join("build-info.json")).unwrap();
        let info: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(info["build_id"], "dev+1");
        assert_eq!(info["commit"], "abc");
        assert_eq!(info["version"], VERSION);
        assert_eq!(info["signing"]["darwin-arm64"], "signed and notarized");
        assert_eq!(info["signing"].as_object().unwrap().len(), 8);
        assert!(
            checksums::names(dir.path(), &[".signing"])
                .unwrap()
                .is_empty()
        );
        assert!(dir.path().join("install.sh").is_file());
        assert!(dir.path().join("install.ps1").is_file());
    }

    #[test]
    fn a_missing_or_a_changed_file_stops_the_bundle() {
        let root = workspace_root().unwrap();
        for name in [
            "vlie-1.2.3-alpha-darwin-x64.tar.gz",
            "vlie-1.2.3-alpha-alpine-x64.vsix",
            "vlie-1.2.3-alpha-linux-arm64.rpm",
            "vlie-1.2.3-alpha-win32-x64.cdx.json",
            "vlie-1.2.3-alpha-win32-x64.vsix.cdx.json",
            "linux-x64-musl.signing",
            checksums::SUMS,
        ] {
            let (dir, args) = assets();
            fs::remove_file(dir.path().join(name)).unwrap();
            assert!(bundle(&root, &args).is_err(), "{name}");
        }
        for name in ["vlie-1.2.3-alpha-darwin-x64.tar.gz", "win32-x64.signing"] {
            let (dir, args) = assets();
            fs::write(dir.path().join(name), "\n").unwrap();
            assert!(bundle(&root, &args).is_err(), "{name}");
        }
    }
}
