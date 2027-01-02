// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release check-vsix`: the packages of the Visual Studio Code
//! extension.

use std::fs::File;
use std::path::PathBuf;

use anyhow::Result;
use clap::Args;

use super::zip_archive;
use vlie_xtask_core::filesystem::OsFiles;

#[derive(Args)]
pub(crate) struct CheckVsixArgs {
    /// The folder with the packages.
    directory: PathBuf,
    version: String,
}

/// Requires a package for each platform, with the notices and a pair that can
/// be started where a file has a mode.
pub(super) fn run(args: &CheckVsixArgs) -> Result<()> {
    zip_archive::check_packages(&OsFiles, &args.directory, &args.version, |_, path| {
        Ok(File::open(path)?)
    })
}
