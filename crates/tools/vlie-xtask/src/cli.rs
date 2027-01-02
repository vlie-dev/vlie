// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Command-line syntax shared by the development dispatcher and its callers.

use clap::{Parser, Subcommand};

use crate::{ci, nightly};
use vlie_xtask_core::{sweep, worktree};
use vlie_xtask_editor_checks::editor_test;
use vlie_xtask_guide::guide;
use vlie_xtask_release::{pgo, release};
use vlie_xtask_test_stores::gradle_store;
use vlie_xtask_verify::{
    check_jobs, check_python, check_zed, contribution, editor_protocol, license_headers,
    server_notices, verify,
};

/// Command-line syntax of the development dispatcher.
#[derive(Parser)]
#[command(name = "xtask", about = "Vlie development automation")]
pub struct Cli {
    #[command(subcommand)]
    /// Command selected by the caller.
    pub command: Command,
}

/// Development jobs selected by the dispatcher.
#[derive(Subcommand)]
pub enum Command {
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
pub struct Forwarded {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    /// Arguments forwarded verbatim to the selected Cargo package.
    pub args: Vec<String>,
}
