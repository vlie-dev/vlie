// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci test-crates`: run the archived tests of the crates that share
//! a CI job.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, ensure};
use clap::Args;

use vlie_xtask_core::workspace::workspace_root;

#[derive(Args)]
pub struct TestCratesArgs {
    /// The crates, separated by spaces.
    #[arg(long, env = "CRATES")]
    pub crates: String,
    /// The folder of the archives, `nextest-<crate>.tar.zst`.
    #[arg(long, env = "ARCHIVES")]
    pub archives: PathBuf,
    /// The nextest filterset that picks the tests. Empty picks all.
    #[arg(long, env = "FILTER", default_value = "")]
    pub filter: String,
    /// The part of the picked tests to run, as `slice:1/3`. Empty runs all.
    #[arg(long, env = "PARTITION", default_value = "")]
    pub partition: String,
}

/// Runs every crate, so the failures of one don't hide those of the next.
pub(crate) fn run(args: &TestCratesArgs) -> Result<ExitCode> {
    let root = workspace_root()?;
    let mut failed = Vec::new();
    let crates: Vec<_> = args.crates.split_whitespace().collect();
    ensure!(!crates.is_empty(), "no crate is named");
    for krate in crates {
        writeln!(std::io::stdout(), "::group::{krate}").expect("writing task output");
        let status = command(&root, args, krate)
            .status()
            .context("running cargo-nextest")?;
        writeln!(std::io::stdout(), "::endgroup::").expect("writing task output");
        if !status.success() {
            writeln!(std::io::stdout(), "::error::the tests of {krate} failed")
                .expect("writing task output");
            failed.push(krate);
        }
    }
    Ok(if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// The `ci` profile runs the picked tests of the archive past a failure.
pub fn command(root: &Path, args: &TestCratesArgs, krate: &str) -> Command {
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
        .arg(args.archives.join(format!("nextest-{krate}.tar.zst")))
        .current_dir(root)
        .env("VLIE_TEST_EXACT_ARCHIVE", "1");
    for (option, value) in [
        ("--filterset", &args.filter),
        ("--partition", &args.partition),
    ] {
        if !value.is_empty() {
            command.args([option, value]);
        }
    }
    // The machine has a Java of its own. A test that reads it instead of the
    // JDK its crate should name must fail, not pass with the wrong one.
    if std::env::var_os("KOTLIN_STDLIB").is_none() {
        command.env_remove("JAVA_HOME");
    }
    command
}
