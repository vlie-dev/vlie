// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci test-crates`: run the archived tests of the crates that share
//! a CI job.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, ensure};
use clap::Args;

use vlie_xtask_core::workspace::workspace_root;

#[derive(Args)]
pub(crate) struct TestCratesArgs {
    /// The crates, separated by spaces.
    #[arg(long, env = "CRATES")]
    crates: String,
    /// The folder of the archives, `nextest-<crate>.tar.zst`.
    #[arg(long, env = "ARCHIVES")]
    archives: PathBuf,
    /// The nextest filterset that picks the tests. Empty picks all.
    #[arg(long, env = "FILTER", default_value = "")]
    filter: String,
    /// The part of the picked tests to run, as `slice:1/3`. Empty runs all.
    #[arg(long, env = "PARTITION", default_value = "")]
    partition: String,
}

/// Runs every crate, so the failures of one don't hide those of the next.
pub(crate) fn run(args: &TestCratesArgs) -> Result<ExitCode> {
    let root = workspace_root()?;
    let mut failed = Vec::new();
    let crates: Vec<_> = args.crates.split_whitespace().collect();
    ensure!(!crates.is_empty(), "no crate is named");
    for krate in crates {
        println!("::group::{krate}");
        let status = command(&root, args, krate)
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

/// The `ci` profile runs the picked tests of the archive past a failure.
fn command(root: &Path, args: &TestCratesArgs, krate: &str) -> Command {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_runs_its_part_of_the_archive_or_all_of_it() {
        let arguments = |filter: &str, partition: &str| {
            let args = TestCratesArgs {
                crates: "vlie-cfg-queries".to_owned(),
                archives: PathBuf::from("/archives"),
                filter: filter.to_owned(),
                partition: partition.to_owned(),
            };
            let command = command(Path::new("/repo"), &args, "vlie-cfg-queries");
            let arguments: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
            arguments.join(" ")
        };
        let all = "nextest run --profile ci --workspace-remap . --archive-file \
                   /archives/nextest-vlie-cfg.tar.zst";
        assert_eq!(arguments("", ""), all);
        assert_eq!(
            arguments("not (test(/bazel/))", "slice:1/3"),
            format!("{all} --filterset not (test(/bazel/)) --partition slice:1/3")
        );
    }
}
