// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly package`: the files of a nightly build.
//!
//! The archives have the names of a release's, which the installers read from
//! `SHA256SUMS`.

use std::io::Write as _;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::json;

use super::BUILD_INFO;
use vlie_xtask_core::actions;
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
    let version = version(&manifest)?;
    let date = jiff::Timestamp::now().strftime("%Y%m%d").to_string();
    let id = build_id(&date, &args.commit)?;
    ensure!(!args.out.exists(), "{} exists already", args.out.display());
    fs::create_dir_all(&args.out).with_context(|| format!("creating {}", args.out.display()))?;
    let mut signing = BTreeMap::new();
    for (build, name) in BUILDS {
        let platform = Platform::find(name)?;
        let binaries = args.binaries.join(format!("release-binaries-{build}"));
        archive::package(platform, &version, &binaries, SIGNING, &args.out)?;
        // `build-info.json` holds the record for all platforms.
        fs::remove_file(args.out.join(platform.signing()))?;
        signing.insert(name, SIGNING);
    }
    for file in &args.attach {
        let name = file.file_name().context("the name of an attached file")?;
        fs::copy(file, args.out.join(name))
            .with_context(|| format!("copying {}", file.display()))?;
    }
    let info = json!({
        "build_id": id,
        "commit": args.commit,
        "version": version,
        "signing": signing,
    });
    fs::write(
        args.out.join(BUILD_INFO),
        serde_json::to_string_pretty(&info)? + "\n",
    )?;
    write_sums(&args.out)?;
    actions::summary(&format!("Packaged Vlie {version}, build `{id}`."))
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
    Ok(format!("nightly+{date}.g{}", &commit[..12]))
}

/// Lists every file of `directory` in `SHA256SUMS`.
pub fn write_sums(directory: &Path) -> Result<()> {
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        let name = entry?.file_name();
        names.push(name.to_str().context("the name of a package")?.to_owned());
    }
    names.sort();
    let sums = names
        .iter()
        .map(|name| checksums::record(directory, name))
        .collect::<Result<String>>()?;
    fs::write(directory.join(SUMS), &sums)?;
    write!(std::io::stdout(), "{sums}").expect("writing task output");
    Ok(())
}

