// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release bundle`: the assets of a release in one folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::json;

use super::checksums;
use super::platforms::{AssetKind, PLATFORMS, Platform, linux_packages};
use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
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
    bundle(
        &mut OsFiles,
        &BundlePlan {
            root: &workspace_root()?,
            directory: &args.directory,
            version: &args.version,
            build_id: &args.build_id,
            commit: &args.commit,
        },
        |_, path| checksums::sha256(path),
    )?;
    actions::output("artifact", &args.build_id)
}

/// Workspace and release artifact inputs for bundle assembly.
pub struct BundlePlan<'a> {
    /// Workspace containing the installers.
    pub root: &'a Path,
    /// Staging directory holding the archives and packages.
    pub directory: &'a Path,
    /// Release version.
    pub version: &'a str,
    /// Build identity of the artifacts.
    pub build_id: &'a str,
    /// Commit built by the release.
    pub commit: &'a str,
}

/// Validates the complete inputs before assembling a release bundle.
///
/// # Errors
/// Any required artifact, checksum, signing record or installer is invalid, or the bundle cannot be written.
pub fn bundle(
    files: &mut dyn FileSystem,
    plan: &BundlePlan<'_>,
    mut digest: impl FnMut(&dyn FileSystem, &Path) -> Result<String>,
) -> Result<()> {
    let BundlePlan {
        root,
        directory,
        version,
        build_id,
        commit,
    } = *plan;
    let names = |name: fn(&Platform, &str) -> String| {
        PLATFORMS
            .iter()
            .map(|platform| name(platform, version))
            .collect::<Vec<_>>()
    };
    let archives = AssetKind::Archives.names(version);
    // Keep the published checksum record order: VSIX packages then Linux.
    let packages = [names(Platform::vsix_package), linux_packages(version)].concat();
    for kind in [
        AssetKind::Archives,
        AssetKind::Packages,
        AssetKind::Inventories,
        AssetKind::Signing,
    ] {
        let found = checksums::names_with(files, directory, kind.extensions())?;
        kind.validate(version, &found)?;
    }
    let sums_path = directory.join(checksums::SUMS);
    ensure!(
        files.entry_kind(&sums_path)? == EntryKind::File,
        "{} is not a regular checksum manifest",
        sums_path.display()
    );
    let text = files.read_text(&sums_path)?;
    let sums = checksums::parse(&text)?;
    for archive in &archives {
        ensure!(sums.contains_key(archive), "no checksum for {archive}");
    }
    ensure!(
        sums.len() == archives.len(),
        "{} has a checksum of another file than an archive",
        checksums::SUMS
    );
    checksums::verify(&text, |name| digest(files, &directory.join(name)))?;
    let mut package_sums = String::new();
    for package in &packages {
        package_sums.push_str(&checksums::record_for(
            package,
            &digest(files, &directory.join(package))?,
        )?);
    }
    let mut signing = BTreeMap::new();
    for platform in &PLATFORMS {
        let record = directory.join(platform.signing());
        let text = files.read_text(&record)?;
        let status = text.lines().next().unwrap_or_default().trim();
        ensure!(!status.is_empty(), "{} is empty", record.display());
        signing.insert(platform.name, status.to_owned());
    }
    let info = json!({
        "build_id": build_id,
        "commit": commit,
        "version": version,
        "signing": signing,
    });
    // Finish validating every input before changing the distribution.
    for installer in ["install.sh", "install.ps1"] {
        ensure!(
            files
                .entry_kind(&root.join(installer))
                .is_ok_and(|kind| kind == EntryKind::File),
            "missing installer {installer}"
        );
    }
    for name in ["install.sh", "install.ps1", "build-info.json"] {
        match files.entry_kind(&directory.join(name)) {
            Ok(EntryKind::File) => {}
            Ok(_) => anyhow::bail!("{name} in the bundle is not a regular file"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    // An existing checksum manifest need not end in a newline.
    let mut list = text;
    if !list.ends_with('\n') {
        list.push('\n');
    }
    list.push_str(&package_sums);
    files.write(&sums_path, list.as_bytes())?;
    files.write(
        &directory.join("build-info.json"),
        format!("{}\n", serde_json::to_string_pretty(&info)?).as_bytes(),
    )?;
    for installer in ["install.sh", "install.ps1"] {
        files
            .copy_file(&root.join(installer), &directory.join(installer))
            .with_context(|| format!("copying {installer}"))?;
    }
    for platform in &PLATFORMS {
        files.remove_file(&directory.join(platform.signing()))?;
    }
    Ok(())
}
