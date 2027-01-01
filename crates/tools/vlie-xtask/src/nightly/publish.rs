// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly publish`: publish the packages of a night as the
//! pre-release `nightly-<date>`.
//!
//! A date has one build, which never changes. Publishing the same commit again
//! does nothing, and another commit fails.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::Value;

use super::parts::{self, Failures};
use super::{BUILD_INFO, is_nightly};
use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;
use vlie_xtask_release::release::checksums::{self, SUMS};

#[derive(Args)]
pub(crate) struct PublishArgs {
    /// The folder that `nightly package` wrote.
    directory: PathBuf,
    /// The commit of the run.
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
    /// The ref of the run. The installers accept only a build that `main`
    /// attested.
    #[arg(long, env = "GITHUB_REF")]
    reference: String,
    /// The parts that failed without stopping the publication, as
    /// `nightly decide` names them.
    #[arg(long, env = "FAILED", default_value = "")]
    failed: String,
    #[arg(long, env = "GITHUB_SERVER_URL")]
    server: String,
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
}

pub(crate) fn run(args: &PublishArgs) -> Result<()> {
    ensure!(
        args.reference == "refs/heads/main",
        "a nightly build is published from main, not from {}",
        args.reference
    );
    let failed = parts::from_line(&args.failed)?;
    let info = args.directory.join(BUILD_INFO);
    let info: Value = serde_json::from_slice(
        &fs::read(&info).with_context(|| format!("reading {}", info.display()))?,
    )
    .with_context(|| format!("parsing {}", info.display()))?;
    let tag = tag(&info, &args.commit)?;
    let assets = assets(&args.directory)?;

    let github = GitHub::from_env()?;
    let refs = github.list(&format!("git/matching-refs/tags/{tag}?per_page=100"), None)?;
    let releases = github.list("releases?per_page=100", None)?;
    if is_published(&tag, &args.commit, &refs, &releases)? {
        return actions::summary(&format!("{tag} is already published from this commit."));
    }
    // An upload that was stopped leaves a draft, which nobody could install.
    for draft in releases
        .iter()
        .filter(|release| release["tag_name"] == tag.as_str() && release["draft"] == true)
    {
        let id = draft["id"].as_u64().context("the id of a release")?;
        github.delete(&format!("releases/{id}"))?;
    }
    let url = format!(
        "{}/{}/actions/runs/{}",
        args.server,
        github.repository(),
        args.run
    );
    // `gh` uploads to a draft, and publishes it when every asset is there.
    let status = Command::new("gh")
        .args(["release", "create", &tag])
        .args(&assets)
        .args(["--repo", github.repository()])
        .args(["--target", &args.commit])
        .arg("--prerelease")
        .args(["--title", &title(&tag)])
        .args(["--notes", &notes(&tag, &args.commit, &failed, &url)])
        .status()
        .context("running gh")?;
    ensure!(status.success(), "gh release create failed: {status}");
    actions::summary(&format!("Published {tag} with {} files.", assets.len()))
}

/// The tag for the date in the build ID, which must belong to this commit.
fn tag(info: &Value, commit: &str) -> Result<String> {
    let id = info["build_id"].as_str().context("no build ID")?;
    let tag = id
        .strip_prefix("nightly+")
        .and_then(|rest| rest.split_once(".g"))
        .filter(|(_, revision)| revision.len() == 12 && commit.starts_with(revision))
        .map(|(date, _)| format!("nightly-{date}"))
        .filter(|tag| is_nightly(tag))
        .with_context(|| format!("{id} is not a nightly build of {commit}"))?;
    ensure!(
        info["commit"] == commit,
        "the packages are of the commit {}, not {commit}",
        info["commit"]
    );
    Ok(tag)
}

/// Every file of the folder. Each must have its checksum in `SHA256SUMS`.
fn assets(directory: &Path) -> Result<Vec<PathBuf>> {
    let sums = checksums::check(directory)?;
    let listed: BTreeSet<&str> = sums.keys().map(String::as_str).chain([SUMS]).collect();
    let mut assets = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        ensure!(
            name.to_str().is_some_and(|name| listed.contains(name)),
            "{} has no checksum in {SUMS}",
            entry.path().display()
        );
        assets.push(entry.path());
    }
    assets.sort();
    Ok(assets)
}

/// Whether `commit` is published as `tag` already.
fn is_published(tag: &str, commit: &str, refs: &[Value], releases: &[Value]) -> Result<bool> {
    let name = format!("refs/tags/{tag}");
    let tagged = refs
        .iter()
        .find(|reference| reference["ref"] == name.as_str())
        .map(|reference| reference["object"]["sha"].as_str().unwrap_or_default());
    let released = releases
        .iter()
        .any(|release| release["tag_name"] == tag && release["draft"] == false);
    match tagged {
        Some(other) if other != commit => bail!(
            "{tag} is the build of {other}. A date has one build, so {commit} can be published \
             tomorrow"
        ),
        None if released => bail!("the release {tag} has no tag"),
        _ => Ok(released),
    }
}

fn title(tag: &str) -> String {
    let date = tag.trim_start_matches("nightly-");
    format!("Nightly {}-{}-{}", &date[..4], &date[4..6], &date[6..])
}

/// The text of the release. It names each part that failed, and nothing that a
/// part printed.
fn notes(tag: &str, commit: &str, failed: &Failures, url: &str) -> String {
    let mut text = format!("A build of `main` at {commit}. ");
    if failed.is_empty() {
        let _ = writeln!(text, "[The nightly run]({url}) passed.");
    } else {
        let _ = writeln!(
            text,
            "The tests of [the nightly run]({url}) passed, and these parts of it didn't:\n"
        );
        for (name, failure) in failed {
            let _ = writeln!(text, "- `{name}`: {}", failure.name());
        }
        text.push_str(
            "\nThey compare Vlie with the compilers, measure its performance, and fuzz its readers. \
             The summary of the run names each finding.\n",
        );
    }
    let _ = write!(
        text,
        "\nThe binaries are neither signed nor notarized, and only the newest nightly builds are \
         kept.\n\nInstall it with `--version {tag}`, or the newest one with `--channel nightly`."
    );
    text
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    const TAG: &str = "nightly-20261231";

    fn reference(commit: &str) -> Value {
        json!({"ref": format!("refs/tags/{TAG}"), "object": {"sha": commit, "type": "commit"}})
    }

    fn release(draft: bool) -> Value {
        json!({"id": 1, "tag_name": TAG, "draft": draft})
    }

    #[test]
    fn the_tag_has_the_date_of_the_build() {
        let info = |id: &str| json!({"build_id": id, "commit": COMMIT});
        assert_eq!(
            tag(&info("nightly+20261231.g0123456789ab"), COMMIT).unwrap(),
            TAG
        );
        assert_eq!(title(TAG), "Nightly 2026-12-31");
        for id in [
            "0.0.5+20261231.g0123456789ab",
            "nightly+20261231.gba9876543210",
            "nightly+2026123.g0123456789ab",
            "nightly+20261231.g0123456",
            "nightly+20261231",
            "",
        ] {
            assert!(tag(&info(id), COMMIT).is_err(), "{id}");
        }
        let other = json!({"build_id": "nightly+20261231.g0123456789ab", "commit": "0123456789ab"});
        assert!(tag(&other, COMMIT).is_err());
    }

    #[test]
    fn the_text_names_what_failed() {
        let url = "https://example.org/1";
        let text = notes(TAG, COMMIT, &Failures::new(), url);
        assert!(
            text.contains("[The nightly run](https://example.org/1) passed."),
            "{text}"
        );
        assert!(!text.contains("didn't"), "{text}");
        let failed = parts::from_line("corpora=failed fuzz=failed memory=cancelled").unwrap();
        let text = notes(TAG, COMMIT, &failed, url);
        assert!(
            text.contains("\n\n- `corpora`: failed\n- `fuzz`: failed\n- `memory`: cancelled\n\n"),
            "{text}"
        );
        assert!(text.contains("fuzz its readers"), "{text}");
        assert!(text.contains("--version nightly-20261231"), "{text}");
    }

    #[test]
    fn a_date_is_published_once() {
        let released = [release(false)];
        let published =
            |refs: &[Value], releases: &[Value]| is_published(TAG, COMMIT, refs, releases);
        assert!(!published(&[], &[]).unwrap());
        assert!(published(&[reference(COMMIT)], &released).unwrap());
        for releases in [&released[..], &[]] {
            let error = published(&[reference("other")], releases).unwrap_err();
            assert!(
                error.to_string().contains("is the build of other"),
                "{error}"
            );
        }
        assert!(published(&[], &released).is_err());
    }

    /// GitHub makes the tag when a draft is published.
    #[test]
    fn a_stopped_upload_is_tried_again() {
        assert!(!is_published(TAG, COMMIT, &[], &[release(true)]).unwrap());
        assert!(!is_published(TAG, COMMIT, &[reference(COMMIT)], &[]).unwrap());
    }

    #[test]
    fn a_file_without_a_checksum_is_not_published() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.zip"), "a").unwrap();
        let record = checksums::record(dir.path(), "a.zip").unwrap();
        fs::write(dir.path().join(SUMS), record).unwrap();
        assert_eq!(assets(dir.path()).unwrap().len(), 2);
        fs::write(dir.path().join("b.zip"), "b").unwrap();
        assert!(assets(dir.path()).is_err());
        fs::remove_file(dir.path().join("b.zip")).unwrap();
        fs::write(dir.path().join("a.zip"), "changed").unwrap();
        assert!(assets(dir.path()).is_err());
    }
}
