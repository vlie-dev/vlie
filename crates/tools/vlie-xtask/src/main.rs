// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cargo xtask command dispatcher for development automation without
//! linking analysis crates.
//!
//! Development automation tasks for Vlie, the one entry point for every
//! development job (ADR-0408).
//!
//! Run via `cargo xtask <command>`. This crate links no analysis crate, so it
//! builds in seconds and its code generator runs even when the parser it
//! generates doesn't compile. It runs `codegen`, `check-jobs`, `sweep` and the
//! repository checks itself and forwards the jobs that need the engine in process to their own
//! crates.

#![expect(
    clippy::print_stderr,
    reason = "xtask is a command-line binary that reports task diagnostics to stderr"
)]

use vlie_xtask::cli::{Cli, Command, Forwarded};
use vlie_xtask::{ci, exit_code, nightly};

use std::process::{Command as Process, ExitCode};

use anyhow::{Context, Result};
use clap::Parser;
use vlie_xtask_core::{sweep, workspace, worktree};
use vlie_xtask_editor_checks::editor_test;
use vlie_xtask_guide::guide;
use vlie_xtask_release::{pgo, release};
use vlie_xtask_test_stores::{gradle_store, maven_repository};
use vlie_xtask_verify::{
    check_jobs, check_python, check_zed, codegen, contribution, editor_protocol, license_headers,
    server_notices, verify,
};

fn main() -> Result<ExitCode> {
    match Cli::parse().command {
        Command::Codegen { check } => {
            codegen::run(if check {
                codegen::Mode::Check
            } else {
                codegen::Mode::Write
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Command::CheckJobs(args) => {
            check_jobs::run(args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::CheckContribution(args) => contribution::run(&args),
        Command::CheckEditorProtocol(args) => editor_protocol::run(&args),
        Command::EditorTest(args) => editor_test::run(args),
        Command::CheckPython(args) => check_python::run(&args),
        Command::Ci(args) => ci::run(args),
        Command::Pgo(args) => pgo::run(args),
        Command::Nightly(args) => nightly::run(args),
        Command::Release(args) => Ok(release::run(args)),
        Command::CheckZed(args) => check_zed::run(args),
        Command::GradleTestStore(args) => {
            gradle_store::run(&workspace::workspace_root()?, &args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::GuideTest(args) => {
            guide::run(args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::MavenTestRepository => {
            maven_repository::run(&workspace::workspace_root()?)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::LicenseHeaders(args) => license_headers::run(&args),
        Command::ReleaseVersion(args) => release_result(release::version::run(&args)),
        Command::ReleaseNotes(args) => release_result(release::notes::run(args)),
        Command::ReleaseSbom(args) => release_result(release::sbom::run(args)),
        Command::ReleaseSmoke(args) => release::smoke::run(&args),
        Command::InstallerSmoke(args) => release::installer_smoke::run(args),
        Command::ReleaseAcceptance(args) => release_result(release::acceptance::run(&args)),
        #[cfg(target_os = "linux")]
        Command::ReleaseFirstUse(args) => release_result(release::first_use::run(&args)),
        Command::PgoTrain(args) => release::pgo_train::run(&args),
        Command::ServerNotices(args) => server_notices::run(&args),
        Command::Sweep(args) => {
            sweep::run(&args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::TestJobs(args) => {
            verify::jobs::run(&args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Verify(args) => {
            verify::run(&args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::WorktreeSeed(args) => {
            worktree::run(&args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Corpus(f) => forward("vlie-source-conformance-corpus", "corpus", f),
        Command::CheckCorpus(f) => forward("vlie-source-conformance-corpus", "check-corpus", f),
        Command::Bench(f) => forward("vlie-bench", "bench", f),
        Command::Oracle(f) => forward("vlie-oracle", "oracle", f),
        Command::Verdict(f) => forward("vlie-oracle", "verdict", f),
    }
}

/// Runs `job` in `package` with the same arguments, in the build profile this
/// dispatcher was built with, and exits with the job's status.
fn forward(package: &str, job: &str, forwarded: Forwarded) -> Result<ExitCode> {
    let mut command = Process::new(env!("CARGO"));
    command.args(["run", "--quiet", "-p", package]);
    if !cfg!(debug_assertions) {
        command.arg("--release");
    }
    command.arg("--").arg(job).args(forwarded.args);
    let status = command
        .status()
        .with_context(|| format!("running `cargo run -p {package}`"))?;
    Ok(exit_code(status))
}

fn release_result(result: Result<()>) -> Result<ExitCode> {
    match result {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(error) => {
            eprintln!("release: {error:#}");
            Ok(ExitCode::FAILURE)
        }
    }
}
