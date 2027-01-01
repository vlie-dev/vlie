// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release check-prepare` and `check-tag`: what must hold before
//! a release is prepared, and before its tag builds anything.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use clap::builder::FalseyValueParser;
use semver::Version;
use serde_json::Value;

use super::passes::Passes;
use super::{notes, output, version};
use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;
use vlie_xtask_core::workspace::workspace_root;

/// The jobs of `ci.yml` that a run without the full gate skips. The queue
/// skips them for a change that no Rust check reads, and a push skips them
/// once the queue has passed its commit.
const FULL_GATE: [&str; 2] = ["Code checks", "Tests"];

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
    /// Whether the run compares the optimized build with the plain one.
    #[arg(long, env = "MEASURE", value_parser = FalseyValueParser::new())]
    measure: bool,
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
    notes::check(&root, &release)?;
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
    let passes = args.passes.of_run(publish, args.measure)?;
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
    let object = &github.get(&format!("git/ref/tags/{tag}"))?["object"];
    let annotated = object["sha"]
        .as_str()
        .filter(|_| object["type"] == "tag")
        .with_context(|| format!("{tag} must be an annotated, signed tag"))?;
    let signed = github.get(&format!("git/tags/{annotated}"))?;
    check_signed_tag(&signed, tag, &commit)?;
    // Preparation may have been started on another branch that names the
    // commit, so the query has no branch.
    let runs = github.get(&format!(
        "actions/workflows/release-prepare.yml/runs?head_sha={commit}&event=workflow_dispatch&status=success&per_page=100"
    ))?;
    passed_preparation(&runs, &commit).with_context(|| {
        format!(
            "run Release preparation (.github/workflows/release-prepare.yml) successfully on {commit} before tagging {tag}"
        )
    })
}

/// Checks that the signature of a tag object is verified, and that what it
/// signs is this tag of this commit. A ref can name any tag object, also one
/// that was signed for another version.
fn check_signed_tag(signed: &Value, tag: &str, commit: &str) -> Result<()> {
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

fn passed_preparation(runs: &Value, commit: &str) -> Option<u64> {
    runs["workflow_runs"]
        .as_array()?
        .iter()
        .find(|run| run["head_sha"] == commit && run["conclusion"] == "success")?["id"]
        .as_u64()
}

/// Requires a passed run of `ci.yml` on this commit with the full gate, from
/// the merge queue, from a push, or by hand.
fn require_full_ci(github: &GitHub, commit: &str) -> Result<()> {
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
fn ci_candidates(runs: &Value, commit: &str) -> Vec<(u64, bool)> {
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
fn ran_full_gate(jobs: &[Value]) -> bool {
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn run(id: u64, event: &str, branch: &str, commit: &str, conclusion: &str) -> Value {
        json!({
            "id": id, "event": event, "head_branch": branch, "head_sha": commit,
            "conclusion": conclusion,
        })
    }

    #[test]
    fn ci_counts_from_the_queue_a_push_and_by_hand_on_the_same_commit() {
        let runs = json!({"workflow_runs": [
            run(1, "push", "main", "a", "success"),
            run(2, "merge_group", "gh-readonly-queue/main/pr-1", "a", "success"),
            run(3, "workflow_dispatch", "main", "a", "success"),
            run(4, "workflow_dispatch", "topic", "a", "success"),
            run(5, "pull_request", "topic", "a", "success"),
            run(6, "workflow_dispatch", "main", "b", "success"),
            run(7, "workflow_dispatch", "main", "a", "failure"),
        ]});
        assert_eq!(
            ci_candidates(&runs, "a"),
            [(3, true), (1, false), (2, false)]
        );
        assert!(ci_candidates(&json!({}), "a").is_empty());
    }

    #[test]
    fn a_run_that_skipped_the_rust_gate_is_not_full() {
        let job = |name: &str, conclusion: &str| json!({"name": name, "conclusion": conclusion});
        let full = [
            job("Code checks / Clippy", "success"),
            job("Tests / vlie-hir-queries", "success"),
            job("Grammars", "skipped"),
        ];
        assert!(ran_full_gate(&full));
        // What the queue reports for a change of a workflow alone.
        let partial = [
            job("Code checks", "skipped"),
            job("Tests", "skipped"),
            job("CI", "success"),
        ];
        assert!(!ran_full_gate(&partial));
        assert!(!ran_full_gate(&full[..1]));
        assert!(!ran_full_gate(&[
            job("Code checks and more", "success"),
            job("Tests / vlie-hir-queries", "success"),
        ]));
    }

    /// The gate is recognized by the names that `ci.yml` gives its jobs.
    #[test]
    fn ci_has_the_jobs_of_the_full_gate() {
        let root = workspace_root().unwrap();
        let text = fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
        let ci: Value = oneyaml::from_str(&text).unwrap();
        let names: Vec<_> = ci["jobs"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(|job| job["name"].as_str())
            .collect();
        for gate in FULL_GATE {
            assert!(names.contains(&gate), "{gate}: {names:?}");
        }
    }

    #[test]
    fn a_verified_tag_object_counts_for_its_own_name_and_commit() {
        let signed = json!({
            "tag": "v1.0.0",
            "object": {"type": "commit", "sha": "a"},
            "verification": {"verified": true},
        });
        check_signed_tag(&signed, "v1.0.0", "a").unwrap();
        for (field, value, message) in [
            (
                "/verification/verified",
                json!(false),
                "no verified signature",
            ),
            (
                "/verification/verified",
                json!("true"),
                "no verified signature",
            ),
            ("/tag", json!("v0.9.0"), "signed as tag 'v0.9.0'"),
            ("/tag", Value::Null, "signed as tag ''"),
            // A tag of a tag, whose signature covers no commit.
            ("/object/type", json!("tag"), "of type 'tag'"),
            ("/object/type", json!("tree"), "of type 'tree'"),
            ("/object/type", Value::Null, "of type ''"),
            ("/object/sha", json!("b"), "the tag of commit 'b'"),
            ("/object/sha", Value::Null, "the tag of commit ''"),
        ] {
            let mut other = signed.clone();
            *other.pointer_mut(field).unwrap() = value;
            let error = check_signed_tag(&other, "v1.0.0", "a").unwrap_err();
            assert!(error.to_string().contains(message), "{field}: {error}");
        }
    }

    #[test]
    fn only_a_passed_preparation_of_the_commit_unlocks_a_tag() {
        let runs = |runs: Value| json!({"workflow_runs": runs});
        let prepared = run(9, "workflow_dispatch", "release/1", "a", "success");
        assert_eq!(passed_preparation(&runs(json!([prepared])), "a"), Some(9));
        for others in [
            json!([]),
            json!([run(9, "workflow_dispatch", "main", "b", "success")]),
            json!([run(9, "workflow_dispatch", "main", "a", "failure")]),
        ] {
            assert_eq!(passed_preparation(&runs(others), "a"), None);
        }
    }

    #[test]
    fn the_version_comes_from_the_workspace_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("Cargo.toml");
        fs::write(
            &manifest,
            "[workspace.package]\nversion = \"0.1.0-alpha\"\n",
        )
        .unwrap();
        assert_eq!(
            workspace_version(dir.path()).unwrap().to_string(),
            "0.1.0-alpha"
        );
        fs::write(&manifest, "[workspace]\n").unwrap();
        assert!(workspace_version(dir.path()).is_err());
    }
}
