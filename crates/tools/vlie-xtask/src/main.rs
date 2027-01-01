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
    clippy::print_stdout,
    reason = "xtask is a command-line binary that reports task output to stdout"
)]
#![expect(
    clippy::print_stderr,
    reason = "xtask is a command-line binary that reports task diagnostics to stderr"
)]

#[cfg(test)]
use vlie_test_support as _;

mod ci;
mod nightly;

use std::process::{Command as Process, ExitCode, ExitStatus};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use vlie_xtask_core::{sweep, workspace, worktree};
use vlie_xtask_editor_checks::editor_test;
use vlie_xtask_guide::guide;
use vlie_xtask_release::{pgo, release};
use vlie_xtask_test_stores::{gradle_store, maven_repository};
use vlie_xtask_verify::{
    check_jobs, check_python, check_zed, codegen, contribution, editor_protocol, license_headers,
    server_notices, verify,
};

#[derive(Parser)]
#[command(name = "xtask", about = "Vlie development automation")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate typed AST node wrappers from .ungram files.
    Codegen {
        /// Write nothing, and fail when a committed file differs from a fresh
        /// run, so a grammar edit can't land without its regeneration.
        #[arg(long)]
        check: bool,
    },
    /// Assert `vlie check` reports identical diagnostics at every worker count.
    CheckJobs(check_jobs::CheckJobsArgs),
    /// Check squash text, contributor sign-offs and verified Dependabot
    /// updates of the pull request in `GITHUB_EVENT_PATH`.
    CheckContribution(contribution::CheckContributionArgs),
    /// Require an editor protocol bump for changes to its wire surface.
    CheckEditorProtocol(editor_protocol::CheckEditorProtocolArgs),
    /// Test the editor clients and prepare their end-to-end projects.
    EditorTest(editor_test::EditorTestArgs),
    /// Refuse tracked `.py` files outside the documented allowlist and corpus/test data.
    CheckPython(check_python::CheckPythonArgs),
    /// Run one step of the CI and nightly workflows, as the `ci:*` tasks do.
    Ci(ci::CiArgs),
    /// Train the release builds, as the `pgo:*` tasks do.
    Pgo(pgo::PgoArgs),
    /// Run one step of the nightly workflow alone, as the `nightly:*` tasks do.
    Nightly(nightly::NightlyArgs),
    /// Run one step of the release workflows, as the `release:*` tasks do.
    Release(release::ReleaseArgs),
    /// Check the Zed extension against the grammar pins and the server version.
    CheckZed(check_zed::CheckZedArgs),
    /// Prepare a read-only Gradle store of derived caches for Gradle sync tests.
    GradleTestStore(gradle_store::GradleTestStoreArgs),
    /// Run the verified shell blocks of the user guide on a Maven and a Gradle
    /// project.
    GuideTest(guide::GuideTestArgs),
    /// Download the Maven plugins the offline Maven sync tests build with.
    MavenTestRepository,
    /// Check or add SPDX headers on the source files Git selects.
    LicenseHeaders(license_headers::LicenseHeadersArgs),
    /// Read release version metadata.
    ReleaseVersion(release::version::VersionArgs),
    /// Prepare a release or print its notes.
    ReleaseNotes(release::notes::NotesArgs),
    /// Generate CycloneDX release inventories.
    ReleaseSbom(release::sbom::SbomArgs),
    /// Exercise a release binary's CLI analysis and LSP stdio transport.
    ReleaseSmoke(release::smoke::SmokeArgs),
    /// Exercise the release installers against local assets or a draft release.
    InstallerSmoke(release::installer_smoke::InstallerSmokeArgs),
    /// Run the release acceptance scenario on the assembled Linux assets.
    ReleaseAcceptance(release::acceptance::AcceptanceArgs),
    /// Measure first-use diagnostics on installed Linux release assets.
    #[cfg(target_os = "linux")]
    ReleaseFirstUse(release::first_use::FirstUseArgs),
    /// List or run the release PGO and BOLT training workload.
    PgoTrain(release::pgo_train::PgoTrainArgs),
    /// Generate the third-party notices for locked release targets.
    ServerNotices(server_notices::ServerNoticesArgs),
    /// Remove the build variants in `target/` no build has used for days.
    Sweep(sweep::SweepArgs),
    /// Plan the test jobs of a CI run, one for each crate and gold topic.
    TestJobs(verify::jobs::TestJobsArgs),
    /// Run the tiered, multi-agent-aware local verification loop.
    Verify(verify::VerifyArgs),
    /// Seed this worktree's `target/` from a sibling worktree via copy-on-write.
    WorktreeSeed(worktree::WorktreeSeedArgs),
    /// Download and check upstream source corpora (runs `vlie-corpus`).
    #[command(disable_help_flag = true)]
    Corpus(Forwarded),
    /// Run `vlie check` against real-world project snapshots and compare to
    /// baselines (runs `vlie-corpus`).
    #[command(disable_help_flag = true)]
    CheckCorpus(Forwarded),
    /// Measure time and memory locally: `check`, `edit`, `parse` and `compare`
    /// (runs `vlie-bench`).
    #[command(disable_help_flag = true)]
    Bench(Forwarded),
    /// Compare `vlie check` with `javac` and `kotlinc` on the same files (runs
    /// `vlie-oracle`).
    #[command(disable_help_flag = true)]
    Oracle(Forwarded),
    /// Record javac's verdict in each diagnostics fixture's `//! verdict:`
    /// line (runs `vlie-oracle`).
    #[command(disable_help_flag = true)]
    Verdict(Forwarded),
}

/// A job's arguments, passed on unparsed to the crate that runs it.
#[derive(clap::Args)]
struct Forwarded {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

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

/// The status a child ended with, as this process's own.
fn exit_code(status: ExitStatus) -> ExitCode {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None::<i32>;
    // A shell reports a child that a signal ended as 128 and the signal.
    let code = status.code().or(signal.map(|signal| 128 + signal));
    ExitCode::from(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn run(script: &str) -> ExitCode {
        let status = Process::new("sh").args(["-c", script]).status();
        exit_code(status.expect("a shell"))
    }

    /// The caller of a forwarded job sees the job's own status, and of a job
    /// that a signal ended, 128 and the signal, as from a shell.
    #[test]
    fn a_forwarded_job_keeps_its_exit_status() {
        for code in [0, 1, 2, 101, 255] {
            assert_eq!(run(&format!("exit {code}")), ExitCode::from(code));
        }
        assert_eq!(run("kill -TERM $$"), ExitCode::from(143));
    }
}
