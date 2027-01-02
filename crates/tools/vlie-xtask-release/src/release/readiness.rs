// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release check-prepare` and `check-tag`: what must hold before
//! a release is prepared, and before its tag builds anything.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use semver::Version;
use serde_json::Value;

use super::passes::Passes;
use super::{notes, output, version};
use vlie_xtask_core::actions;
use vlie_xtask_core::github::{GitHub, Transport};
use vlie_xtask_core::workspace::workspace_root;

/// The jobs of `ci.yml` that a run without the full gate skips. The queue
/// skips them for a change that no Rust check reads, and a push skips them
/// once the queue has passed its commit.
pub const FULL_GATE: [&str; 3] = ["Code checks", "Tests", "Parallel determinism"];

#[derive(Args)]
pub(crate) struct CheckPrepareArgs {}

#[derive(Args)]
pub(crate) struct CheckTagArgs {
    /// The event that started the run. Only a push of a tag publishes.
    #[arg(long, env = "GITHUB_EVENT_NAME")]
    event: String,
    /// The name of the tag, or of the branch of a run by hand.
    #[arg(long, env = "GITHUB_REF_NAME")]
    ref_name: String,
    /// The passes that a run by hand asks for.
    #[command(flatten)]
    passes: Passes,
}

/// Sets the outputs `version` and `build_id`.
pub(super) fn prepare(_args: &CheckPrepareArgs) -> Result<()> {
    let root = workspace_root()?;
    let release = workspace_version(&root)?;
    let tags = output(&root, "git", &["tag", "--list", "v*"])?;
    version::check_reuse(&release, &version::tagged(&tags))?;
    notes::check_workspace(&root, &release)?;
    let commit = head(&root)?;
    require_main(&root, &commit)?;
    let github = GitHub::from_env()?;
    require_full_ci(&github, &commit)?;
    let milestones = github.list("milestones?state=all&per_page=100", None)?;
    let milestones =
        serde_json::from_value(Value::Array(milestones)).context("parsing the milestones")?;
    version::check_milestone(&format!("v{release}"), &[milestones])?;
    actions::output("version", &release.to_string())?;
    actions::output("build_id", &build_id(&root, "prep")?)
}

/// Sets the outputs `version`, `publish`, `build_id`, `prep_run`, `pgo`, and
/// `bolt`. A tag builds without either pass.
pub(super) fn tag(args: &CheckTagArgs) -> Result<()> {
    let root = workspace_root()?;
    let release = workspace_version(&root)?.to_string();
    let publish = args.event == "push";
    let passes = args.passes.of_run(publish);
    let preparation = if publish {
        Some(verify_tag(&root, &release, &args.ref_name)?)
    } else {
        None
    };
    let build = if publish { release.as_str() } else { "dev" };
    actions::output("version", &release)?;
    actions::output("publish", &publish.to_string())?;
    actions::output("pgo", &passes.pgo.to_string())?;
    actions::output("bolt", &passes.bolt.to_string())?;
    actions::output("build_id", &build_id(&root, build)?)?;
    actions::output(
        "prep_run",
        &preparation.map(|id| id.to_string()).unwrap_or_default(),
    )
}

/// Checks a pushed tag, and returns the preparation run of its commit.
fn verify_tag(root: &Path, release: &str, tag: &str) -> Result<u64> {
    ensure!(
        tag == format!("v{release}"),
        "tag {tag} doesn't name the workspace version v{release}"
    );
    let commit = head(root)?;
    require_main(root, &commit)?;
    let github = GitHub::from_env()?;
    verify_remote_tag(&github, tag, &commit)
}

/// Verifies the remotely annotated tag and finds its successful preparation.
/// The caller has already checked the tag name and ancestry on main.
///
/// # Errors
///
/// The ref, signature, preparation, or GitHub request is invalid.
pub fn verify_remote_tag(github: &GitHub<impl Transport>, tag: &str, commit: &str) -> Result<u64> {
    let object = &github.get(&format!("git/ref/tags/{tag}"))?["object"];
    let annotated = object["sha"]
        .as_str()
        .filter(|_| object["type"] == "tag")
        .with_context(|| format!("{tag} must be an annotated, signed tag"))?;
    let signed = github.get(&format!("git/tags/{annotated}"))?;
    check_signed_tag(&signed, tag, commit)?;
    // Preparation may have been started on another branch that names the
    // commit, so the query has no branch.
    let runs = github.get(&format!(
        "actions/workflows/release-prepare.yml/runs?head_sha={commit}&event=workflow_dispatch&status=success&per_page=100"
    ))?;
    passed_preparation(&runs, commit).with_context(|| {
        format!(
            "run Release preparation (.github/workflows/release-prepare.yml) successfully on {commit} before tagging {tag}"
        )
    })
}

/// Checks that the signature of a tag object is verified, and that what it
/// signs is this tag of this commit. A ref can name any tag object, also one
/// that was signed for another version.
pub fn check_signed_tag(signed: &Value, tag: &str, commit: &str) -> Result<()> {
    ensure!(
        signed["verification"]["verified"] == true,
        "{tag} has no verified signature"
    );
    let name = signed["tag"].as_str().unwrap_or_default();
    ensure!(name == tag, "{tag} names an object signed as tag '{name}'");
    let kind = signed["object"]["type"].as_str().unwrap_or_default();
    ensure!(
        kind == "commit",
        "{tag} must be a tag of a commit, not of an object of type '{kind}'"
    );
    let tagged = signed["object"]["sha"].as_str().unwrap_or_default();
    ensure!(
        tagged == commit,
        "{tag} is the tag of commit '{tagged}', and this run is on {commit}"
    );
    Ok(())
}

pub fn passed_preparation(runs: &Value, commit: &str) -> Option<u64> {
    runs["workflow_runs"]
        .as_array()?
        .iter()
        .filter(|run| run["head_sha"] == commit && run["conclusion"] == "success")
        .find_map(|run| run["id"].as_u64())
}

/// Requires a passed run of `ci.yml` on this commit with the full gate, from
/// the merge queue, from a push, or by hand.
///
/// # Errors
///
/// No eligible CI run passed the full gate or GitHub could not be queried.
pub fn require_full_ci(github: &GitHub<impl Transport>, commit: &str) -> Result<()> {
    let runs = github.get(&format!(
        "actions/workflows/ci.yml/runs?head_sha={commit}&status=success&per_page=100"
    ))?;
    for (id, by_hand) in ci_candidates(&runs, commit) {
        let full = by_hand
            || ran_full_gate(&github.list(
                &format!("actions/runs/{id}/jobs?per_page=100"),
                Some("jobs"),
            )?);
        if full {
            let _ = writeln!(
                std::io::stdout(),
                "CI run {id} passed the full gate on {commit}"
            );
            return Ok(());
        }
    }
    bail!(
        "no CI run passed the full gate on {commit}: start CI by hand on main before preparing the release"
    )
}

/// The passed runs of `commit` that count, and whether each was started by
/// hand, which always runs everything.
pub fn ci_candidates(runs: &Value, commit: &str) -> Vec<(u64, bool)> {
    let mut found: Vec<_> = runs["workflow_runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|run| run["head_sha"] == commit && run["conclusion"] == "success")
        .filter_map(|run| {
            let by_hand = match run["event"].as_str()? {
                "workflow_dispatch" if run["head_branch"] == "main" => true,
                "push" if run["head_branch"] == "main" => false,
                "merge_group" => false,
                _ => return None,
            };
            Some((run["id"].as_u64()?, by_hand))
        })
        .collect();
    found.sort_by_key(|(_, by_hand)| !by_hand);
    found
}

/// Whether each job of [`FULL_GATE`] ran. A skipped job that calls a workflow
/// is listed under its own name alone, and one that ran as `<name> / <job>`.
pub fn ran_full_gate(jobs: &[Value]) -> bool {
    FULL_GATE.iter().all(|gate| {
        jobs.iter().any(|job| {
            job["conclusion"] == "success"
                && job["name"].as_str().is_some_and(|name| {
                    name == *gate
                        || name
                            .strip_prefix(gate)
                            .is_some_and(|rest| rest.starts_with(" / "))
                })
        })
    })
}

fn head(root: &Path) -> Result<String> {
    Ok(output(root, "git", &["rev-parse", "HEAD"])?
        .trim()
        .to_owned())
}

fn require_main(root: &Path, commit: &str) -> Result<()> {
    output(
        root,
        "git",
        &["merge-base", "--is-ancestor", commit, "origin/main"],
    )
    .with_context(|| format!("a release needs a commit of main, and {commit} is none"))?;
    Ok(())
}

/// `<prefix>+<date of the commit>.g<commit>`.
fn build_id(root: &Path, prefix: &str) -> Result<String> {
    let seconds = output(root, "git", &["show", "-s", "--format=%ct", "HEAD"])?;
    let date = jiff::Timestamp::from_second(seconds.trim().parse()?)?
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .strftime("%Y%m%d")
        .to_string();
    let commit = output(root, "git", &["rev-parse", "--short=12", "HEAD"])?;
    Ok(format!("{prefix}+{date}.g{}", commit.trim()))
}

/// The version in `[workspace.package]`, which every crate inherits.
pub(super) fn workspace_version(root: &Path) -> Result<Version> {
    let manifest: toml::Table = toml::from_str(&fs::read_to_string(root.join("Cargo.toml"))?)
        .context("parsing Cargo.toml")?;
    let text = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("package")?.get("version")?.as_str())
        .context("Cargo.toml has no workspace version")?;
    version::parse(text)
}
