// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly publish`: publish the packages of a night as the
//! pre-release `nightly-<date>`.
//!
//! A date has one build, which never changes. Publishing the same commit again
//! does nothing, and another commit fails.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::Value;

use super::parts::{self, Failures};
use super::{BUILD_INFO, is_nightly, package};
use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
use vlie_xtask_core::github::{GitHub, Transport};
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
    let summary = publish(
        &OsFiles,
        &GitHub::from_env()?,
        &PublishInputs {
            directory: &args.directory,
            commit: &args.commit,
            reference: &args.reference,
            failed: &args.failed,
            server: &args.server,
            run: args.run,
        },
        |_, path| checksums::sha256(path),
        Command::status,
    )?;
    actions::summary(&summary)
}

/// Inputs to the nightly publication workflow.
pub struct PublishInputs<'a> {
    pub directory: &'a Path,
    pub commit: &'a str,
    pub reference: &'a str,
    pub failed: &'a str,
    pub server: &'a str,
    pub run: u64,
}

/// Validates the packages and publishes the nightly using the supplied transports.
pub fn publish<T: Transport>(
    files: &dyn FileSystem,
    github: &GitHub<T>,
    inputs: &PublishInputs<'_>,
    digest: impl FnMut(&dyn FileSystem, &Path) -> Result<String>,
    mut execute: impl FnMut(&mut Command) -> io::Result<ExitStatus>,
) -> Result<String> {
    ensure!(
        inputs.reference == "refs/heads/main",
        "a nightly build is published from main, not from {}",
        inputs.reference
    );
    let failed = parts::from_line(inputs.failed)?;
    let info = inputs.directory.join(BUILD_INFO);
    ensure!(
        files.entry_kind(&info)? == EntryKind::File,
        "{} is not a regular file",
        info.display()
    );
    let info: Value = serde_json::from_slice(
        &files
            .read_bytes(&info)
            .with_context(|| format!("reading {}", info.display()))?,
    )
    .with_context(|| format!("parsing {}", info.display()))?;
    let tag = tag(&info, inputs.commit)?;
    let assets = assets(files, inputs.directory, digest)?;

    let refs = github.list(&format!("git/matching-refs/tags/{tag}?per_page=100"), None)?;
    let releases = github.list("releases?per_page=100", None)?;
    if is_published(&tag, inputs.commit, &refs, &releases)? {
        return Ok(format!("{tag} is already published from this commit."));
    }
    // An upload that was stopped leaves a draft, which nobody could install.
    let drafts = releases
        .iter()
        .filter(|release| release["tag_name"] == tag.as_str() && release["draft"] == true)
        .map(|draft| draft["id"].as_u64().context("the id of a release"))
        .collect::<Result<Vec<_>>>()?;
    for id in drafts {
        github.delete(&format!("releases/{id}"))?;
    }
    let url = format!(
        "{}/{}/actions/runs/{}",
        inputs.server,
        github.repository(),
        inputs.run
    );
    // `gh` uploads to a draft, and publishes it when every asset is there.
    let mut command = Command::new("gh");
    command
        .args(["release", "create", &tag])
        .args(&assets)
        .args(["--repo", github.repository()])
        .args(["--target", inputs.commit])
        .arg("--prerelease")
        .args(["--title", &title(&tag)?])
        .args(["--notes", &notes(&tag, inputs.commit, &failed, &url)]);
    let status = execute(&mut command).context("running gh")?;
    ensure!(status.success(), "gh release create failed: {status}");
    Ok(format!("Published {tag} with {} files.", assets.len()))
}

/// The tag for the date in the build ID, which must belong to this commit.
pub fn tag(info: &Value, commit: &str) -> Result<String> {
    let id = info["build_id"].as_str().context("no build ID")?;
    let tag = id
        .strip_prefix("nightly+")
        .and_then(|rest| rest.split_once(".g"))
        .filter(|(date, _)| package::build_id(date, commit).is_ok_and(|expected| expected == id))
        .map(|(date, _)| format!("nightly-{date}"))
        .with_context(|| format!("{id} is not a nightly build of {commit}"))?;
    ensure!(
        info["commit"] == commit,
        "the packages are of the commit {}, not {commit}",
        info["commit"]
    );
    Ok(tag)
}

/// Every file of the folder. Each must have its checksum in `SHA256SUMS`.
pub fn assets(
    files: &dyn FileSystem,
    directory: &Path,
    mut digest: impl FnMut(&dyn FileSystem, &Path) -> Result<String>,
) -> Result<Vec<PathBuf>> {
    let names = package::package_files(files, directory)?;
    let sums = names.get(SUMS).context("missing SHA256SUMS")?;
    let text = files.read_text(sums)?;
    let listed = checksums::parse(&text)?;
    ensure!(!listed.contains_key(SUMS), "{SUMS} lists itself");
    for (name, path) in &names {
        ensure!(
            name == SUMS || listed.contains_key(name),
            "{} has no checksum in {SUMS}",
            path.display()
        );
    }
    checksums::verify(&text, |name| {
        let path = names
            .get(name)
            .with_context(|| format!("{SUMS} names a missing file {name}"))?;
        digest(files, path)
    })?;
    Ok(names.into_values().collect())
}

/// Whether `commit` is published as `tag` already.
pub fn is_published(tag: &str, commit: &str, refs: &[Value], releases: &[Value]) -> Result<bool> {
    let name = format!("refs/tags/{tag}");
    let mut tagged = None;
    for reference in refs
        .iter()
        .filter(|reference| reference["ref"] == name.as_str())
    {
        let sha = reference["object"]["sha"]
            .as_str()
            .context("the tag's commit")?;
        ensure!(
            reference["object"]["type"] == "commit",
            "{tag} does not name a commit"
        );
        ensure!(
            tagged.replace(sha).is_none_or(|old| old == sha),
            "conflicting references for {tag}"
        );
    }
    let mut released = false;
    for release in releases.iter().filter(|release| release["tag_name"] == tag) {
        released |= !release["draft"]
            .as_bool()
            .context("the draft status of a release")?;
    }
    match tagged {
        Some(other) if other != commit => bail!(
            "{tag} is the build of {other}. A date has one build, so {commit} can be published \
             tomorrow"
        ),
        None if released => bail!("the release {tag} has no tag"),
        _ => Ok(released),
    }
}

pub fn title(tag: &str) -> Result<String> {
    ensure!(is_nightly(tag), "{tag} is not a nightly tag");
    let date = tag.trim_start_matches("nightly-");
    Ok(format!(
        "Nightly {}-{}-{}",
        &date[..4],
        &date[4..6],
        &date[6..]
    ))
}

/// The text of the release. It names each part that failed, and nothing that a
/// part printed.
pub fn notes(tag: &str, commit: &str, failed: &Failures, url: &str) -> String {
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
