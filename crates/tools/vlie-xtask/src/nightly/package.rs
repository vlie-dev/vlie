// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly package`: the files of a nightly build.
//!
//! The archives have the names of a release's, which the installers read from
//! `SHA256SUMS`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::json;

use super::{BUILD_INFO, is_nightly};
use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_release::release::archive;
use vlie_xtask_release::release::checksums::{self, SUMS};
use vlie_xtask_release::release::platforms::Platform;

/// The builds of a night: what follows `release-binaries-` in the name of the
/// artifact, and the platform. `binaries.yml` names the first three after the
/// system of the runner, and `platforms.yml` builds the others.
pub const BUILDS: [(&str, &str); 6] = [
    ("Linux", "linux-x64-glibc"),
    ("macOS", "darwin-arm64"),
    ("Windows", "win32-x64"),
    ("linux-arm64-glibc", "linux-arm64-glibc"),
    ("darwin-x64", "darwin-x64"),
    ("win32-arm64", "win32-arm64"),
];

/// No job of the nightly run has a certificate.
const SIGNING: &str = "unsigned";

#[derive(Args)]
pub(crate) struct PackageArgs {
    /// The folder with a folder for each artifact `release-binaries-*`.
    #[arg(long)]
    binaries: PathBuf,
    /// A file to publish beside the archives.
    #[arg(long)]
    attach: Vec<PathBuf>,
    /// The folder for the packages, which must not exist yet.
    #[arg(long)]
    out: PathBuf,
    /// The commit of the run.
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
}

pub(crate) fn run(args: &PackageArgs) -> Result<()> {
    let manifest = fs::read_to_string(workspace_root()?.join("Cargo.toml"))?;
    let date = jiff::Timestamp::now().strftime("%Y%m%d").to_string();
    let summary = package(
        &mut OsFiles,
        &PackageInputs {
            manifest: &manifest,
            date: &date,
            commit: &args.commit,
            binaries: &args.binaries,
            attach: &args.attach,
            out: &args.out,
        },
        |_, request| {
            archive::package(
                request.platform,
                request.version,
                &request.binaries,
                SIGNING,
                request.out,
            )?;
            Ok(())
        },
        |_, path| checksums::sha256(path),
    )?;
    actions::summary(&summary)
}

/// Inputs to the package workflow.
pub struct PackageInputs<'a> {
    pub manifest: &'a str,
    pub date: &'a str,
    pub commit: &'a str,
    pub binaries: &'a Path,
    pub attach: &'a [PathBuf],
    pub out: &'a Path,
}

/// The release archive operation for a single platform's nightly build.
pub struct ArchiveRequest<'a> {
    pub platform: &'a Platform,
    pub version: &'a str,
    pub binaries: PathBuf,
    pub out: &'a Path,
}

/// Packages the build using the filesystem, archive writer and checksum reader.
pub fn package(
    files: &mut dyn FileSystem,
    inputs: &PackageInputs<'_>,
    mut archive: impl FnMut(&mut dyn FileSystem, &ArchiveRequest<'_>) -> Result<()>,
    digest: impl FnMut(&dyn FileSystem, &Path) -> Result<String>,
) -> Result<String> {
    let version = version(inputs.manifest)?;
    let id = build_id(inputs.date, inputs.commit)?;
    let mut names = std::collections::BTreeSet::from([BUILD_INFO.to_owned(), SUMS.to_owned()]);
    for (_, name) in BUILDS {
        let platform = Platform::find(name)?;
        names.extend([
            platform.archive(&version),
            platform.inventory(&version),
            platform.signing(),
        ]);
    }
    for file in inputs.attach {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .context("the name of an attached file")?;
        // Validate that the name can be represented in the checksum manifest.
        checksums::record_for(name, &"0".repeat(64))?;
        ensure!(
            names.insert(name.to_owned()),
            "duplicate package name {name}"
        );
    }
    match files.entry_kind(inputs.out) {
        Ok(_) => anyhow::bail!("{} exists already", inputs.out.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    files
        .create_dir_all(inputs.out)
        .with_context(|| format!("creating {}", inputs.out.display()))?;
    let mut signing = BTreeMap::new();
    for (build, name) in BUILDS {
        let platform = Platform::find(name)?;
        archive(
            files,
            &ArchiveRequest {
                platform,
                version: &version,
                binaries: inputs.binaries.join(format!("release-binaries-{build}")),
                out: inputs.out,
            },
        )?;
        // `build-info.json` holds the record for all platforms.
        files.remove_file(&inputs.out.join(platform.signing()))?;
        signing.insert(name, SIGNING);
    }
    for file in inputs.attach {
        let name = file.file_name().context("the name of an attached file")?;
        files
            .copy_file(file, &inputs.out.join(name))
            .with_context(|| format!("copying {}", file.display()))?;
    }
    let info = json!({
        "build_id": id,
        "commit": inputs.commit,
        "version": version,
        "signing": signing,
    });
    files.write(
        &inputs.out.join(BUILD_INFO),
        (serde_json::to_string_pretty(&info)? + "\n").as_bytes(),
    )?;
    write_sums(files, inputs.out, digest)?;
    Ok(format!("Packaged Vlie {version}, build `{id}`."))
}

/// The version of the workspace, which its packages inherit.
pub fn version(manifest: &str) -> Result<String> {
    let manifest: toml::Table = toml::from_str(manifest).context("parsing Cargo.toml")?;
    manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("package")?.get("version")?.as_str())
        .map(str::to_owned)
        .context("Cargo.toml has no workspace version")
}

pub fn build_id(date: &str, commit: &str) -> Result<String> {
    ensure!(
        commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{commit} is not a commit"
    );
    ensure!(
        is_nightly(&format!("nightly-{date}")),
        "{date} is not a nightly date"
    );
    Ok(format!("nightly+{date}.g{}", &commit[..12]))
}

/// Every regular file in a package directory, sorted by name.
pub(super) fn package_files(
    files: &dyn FileSystem,
    directory: &Path,
) -> Result<BTreeMap<String, PathBuf>> {
    let mut names = BTreeMap::new();
    for path in files.children(directory)? {
        ensure!(
            files.entry_kind(&path)? == EntryKind::File,
            "{} is not a regular file",
            path.display()
        );
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .context("the name of a package")?;
        names.insert(name.to_owned(), path);
    }
    Ok(names)
}

/// Lists every asset of `directory` in `SHA256SUMS`, excluding the manifest itself.
pub fn write_sums(
    files: &mut dyn FileSystem,
    directory: &Path,
    mut digest: impl FnMut(&dyn FileSystem, &Path) -> Result<String>,
) -> Result<()> {
    let mut names = package_files(files, directory)?;
    names.remove(SUMS);
    ensure!(!names.is_empty(), "no package files");
    let sums = names
        .iter()
        .map(|(name, path)| checksums::record_for(name, &digest(files, path)?))
        .collect::<Result<String>>()?;
    files.write(&directory.join(SUMS), sums.as_bytes())?;
    write!(std::io::stdout(), "{sums}")?;
    Ok(())
}
