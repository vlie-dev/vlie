// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci test-crates`: run the archived tests of the crates that share
//! a CI job.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, ensure};
use clap::Args;

use crate::workspace::workspace_root;

#[derive(Args)]
pub(crate) struct TestCratesArgs {
    /// The crates, separated by spaces.
    #[arg(long, env = "CRATES")]
    crates: String,
    /// The folder of the archives, `nextest-<crate>.tar.zst`.
    #[arg(long, env = "ARCHIVES")]
    archives: PathBuf,
}

/// Runs every crate, so the failures of one don't hide those of the next.
pub(crate) fn run(args: &TestCratesArgs) -> Result<ExitCode> {
    let root = workspace_root()?;
    let mut failed = Vec::new();
    let crates: Vec<_> = args.crates.split_whitespace().collect();
    ensure!(!crates.is_empty(), "no crate is named");
    for krate in crates {
        println!("::group::{krate}");
        let status = command(&root, &args.archives, krate)
            .status()
            .context("running cargo-nextest")?;
        println!("::endgroup::");
        if !status.success() {
            println!("::error::the tests of {krate} failed");
            failed.push(krate);
        }
    }
    Ok(if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// The `ci` profile runs every test of the archive past a failure.
fn command(root: &Path, archives: &Path, krate: &str) -> Command {
    let mut command = Command::new("cargo-nextest");
    command
        .args([
            "nextest",
            "run",
            "--profile",
            "ci",
            "--workspace-remap",
            ".",
        ])
        .arg("--archive-file")
        .arg(archives.join(format!("nextest-{krate}.tar.zst")))
        .current_dir(root);
    // The machine has a Java of its own. A test that reads it instead of the
    // JDK its crate should name must fail, not pass with the wrong one.
    if std::env::var_os("KOTLIN_STDLIB").is_none() {
        command.env_remove("JAVA_HOME");
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crate_runs_every_test_of_its_archive() {
        let command = command(Path::new("/repo"), Path::new("/archives"), "vlie-cfg");
        let arguments: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        assert_eq!(
            arguments.join(" "),
            "nextest run --profile ci --workspace-remap . --archive-file \
             /archives/nextest-vlie-cfg.tar.zst"
        );
    }
}
