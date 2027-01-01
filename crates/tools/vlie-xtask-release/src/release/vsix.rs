// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release check-vsix`: the packages of the Visual Studio Code
//! extension.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;

use super::checksums;
use super::platforms::{PLATFORMS, Platform};

#[derive(Args)]
pub(crate) struct CheckVsixArgs {
    /// The folder with the packages.
    directory: PathBuf,
    version: String,
}

/// Requires a package for each platform, with the notices and a pair that can
/// be started where a file has a mode.
pub(super) fn run(args: &CheckVsixArgs) -> Result<()> {
    let mut expected: Vec<String> = PLATFORMS
        .iter()
        .map(|platform| platform.vsix_package(&args.version))
        .collect();
    expected.sort();
    let found = checksums::names(&args.directory, &[".vsix"])?;
    ensure!(
        found == expected,
        "expected the 8 packages {}, found {}",
        expected.join(", "),
        found.join(", ")
    );
    for platform in &PLATFORMS {
        let name = platform.vsix_package(&args.version);
        check(&args.directory.join(&name), platform).with_context(|| name.clone())?;
        let _ = writeln!(std::io::stdout(), "{name}: OK");
    }
    Ok(())
}

fn check(package: &Path, platform: &Platform) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(package)?)?;
    let mut notices = String::new();
    zip.by_name("extension/server/THIRD-PARTY-NOTICES.txt")
        .context("no server notices")?
        .read_to_string(&mut notices)?;
    ensure!(!notices.trim().is_empty(), "empty server notices");
    for binary in platform.binaries() {
        let entry = zip
            .by_name(&format!("extension/server/{binary}"))
            .with_context(|| format!("no {binary}"))?;
        ensure!(entry.is_file() && entry.size() > 0, "{binary} is empty");
        let mode = entry.unix_mode().unwrap_or(0);
        ensure!(
            platform.is_windows() || mode & 0o700 == 0o700,
            "{binary} is not executable"
        );
    }
    Ok(())
}
