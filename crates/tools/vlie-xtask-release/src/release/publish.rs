// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release publish-draft` and `publish-final`: the GitHub
//! release.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::Value;

use super::{checksums, notes, run_command, version};
use vlie_xtask_core::github::GitHub;
use vlie_xtask_core::workspace::workspace_root;

#[derive(Args)]
pub struct Target {
    pub version: String,
    /// The folder with every asset of the release.
    pub dist: PathBuf,
    #[arg(long, env = "GITHUB_REF_NAME")]
    pub tag: String,
    /// The performance figures of the run's report. They are an asset too, which
    /// the next report compares with, and not a file that users verify.
    #[arg(long)]
    pub snapshot: PathBuf,
}

impl Target {
    /// Every asset of the release: its name, its file, and the checksum.
    pub fn assets(&self) -> Result<Assets> {
        let mut assets = Assets::new();
        for name in checksums::names(&self.dist, &[""])? {
            let path = self.dist.join(&name);
            let digest = checksums::sha256(&path)?;
            assets.insert(name, (path, digest));
        }
        let name = self.snapshot.file_name().and_then(OsStr::to_str);
        let name = name.context("the performance figures have a file name")?;
        let digest = checksums::sha256(&self.snapshot)?;
        let replaced = assets.insert(name.to_owned(), (self.snapshot.clone(), digest));
        ensure!(replaced.is_none(), "the distribution has a {name} already");
        Ok(assets)
    }
}

/// The file and the checksum of each asset, by its name.
pub type Assets = BTreeMap<String, (PathBuf, String)>;

#[derive(Args)]
pub struct PublishDraftArgs {
    #[command(flatten)]
    pub target: Target,
    /// The folder with the text files that say what the macOS jobs verified.
    #[arg(long)]
    pub verification: PathBuf,
    /// The result of the verification workflow.
    #[arg(long, env = "VERIFY_RESULT")]
    pub verify_result: String,
    /// The run of Release preparation that passed for this commit.
    #[arg(long, env = "PREP_RUN_ID")]
    pub preparation_run: String,
    /// The subject of the certificate that signs the Windows executables.
    #[arg(long, env = "SIGNER_SUBJECT", default_value = "")]
    pub signer: String,
    #[arg(long, env = "GITHUB_SERVER_URL")]
    pub server_url: String,
    #[arg(long, env = "GITHUB_RUN_ID")]
    pub run_id: String,
}

#[derive(Args)]
pub(crate) struct PublishFinalArgs {
    #[command(flatten)]
    target: Target,
}

/// Uploads the assets to a draft. A retry completes a draft, deletes the assets
/// that this run doesn't have, and never changes a public release. The draft is
/// then verified as a recipient would verify a download.
pub(super) fn draft(args: &PublishDraftArgs) -> Result<()> {
    let root = workspace_root()?;
    let github = GitHub::from_env()?;
    let target = &args.target;
    let changelog = fs::read_to_string(root.join("CHANGELOG.md"))?.replace("\r\n", "\n");
    let changes = notes::notes(&changelog, &target.version)?;
    let info: Value =
        serde_json::from_str(&fs::read_to_string(target.dist.join("build-info.json"))?)
            .context("parsing build-info.json")?;
    let work = tempfile::tempdir()?;
    let text = release_notes(&changes, &info, github.repository(), args)?;
    let notes_file = work.path().join("release-notes.md");
    fs::write(&notes_file, text)?;

    let assets = target.assets()?;
    let files = || assets.values().map(|(path, _)| path);
    if let Some(release) = find(&github, &target.tag)? {
        ensure!(
            release["draft"] == true,
            "{} is already published",
            target.tag
        );
        for (name, id) in foreign(&assets, &release)? {
            let _ = writeln!(
                std::io::stdout(),
                "deleting {name}, which is not an asset of this run"
            );
            github.delete(&format!("releases/assets/{id}"))?;
        }
        let mut upload = release_command(&github, "upload", &target.tag);
        upload.arg("--clobber");
        run_command("gh release upload", upload.args(files()))?;
        let mut edit = release_command(&github, "edit", &target.tag);
        edit.arg("--notes-file").arg(&notes_file);
        run_command("gh release edit", &mut edit)?;
    } else {
        let prerelease = !version::parse(&target.version)?.pre.is_empty();
        let mut create = release_command(&github, "create", &target.tag);
        create.args(["--draft", "--verify-tag", "--title"]);
        create.arg(format!("Vlie {}", target.version));
        create.arg("--notes-file").arg(&notes_file);
        create.arg(format!("--prerelease={prerelease}"));
        run_command("gh release create", create.args(files()))?;
    }
    verify_download(&root, &github, &target.tag)
}

/// Makes the draft public when its assets are the ones of this run, and checks
/// a download of it.
pub(super) fn publish(args: &PublishFinalArgs) -> Result<()> {
    let root = workspace_root()?;
    let github = GitHub::from_env()?;
    let target = &args.target;
    checksums::check(&target.dist)?;
    let release = find(&github, &target.tag)?
        .with_context(|| format!("there is no draft of {}", target.tag))?;
    let problems = differences(&target.assets()?, &release);
    ensure!(
        problems.is_empty(),
        "the assets of {} are not those of this run:\n{}",
        target.tag,
        problems.join("\n")
    );
    // A retry after a failed download finds the release public, with the same
    // assets.
    let prerelease = !version::parse(&target.version)?.pre.is_empty();
    let mut edit = release_command(&github, "edit", &target.tag);
    edit.args(["--draft=false", &format!("--prerelease={prerelease}")]);
    run_command("gh release edit", &mut edit)?;
    verify_download(&root, &github, &target.tag)
}

fn release_command(github: &GitHub, action: &str, tag: &str) -> Command {
    let mut command = Command::new("gh");
    command.args(["release", action, tag, "--repo", github.repository()]);
    command
}

/// The release or the draft of a tag. GitHub finds a draft only in the list.
fn find(github: &GitHub, tag: &str) -> Result<Option<Value>> {
    let releases = github.list("releases?per_page=100", None)?;
    let mut found = releases
        .into_iter()
        .filter(|release| release["tag_name"] == tag);
    let release = found.next();
    ensure!(found.next().is_none(), "{tag} has more than one release");
    Ok(release)
}

fn verify_download(root: &Path, github: &GitHub, tag: &str) -> Result<()> {
    let work = tempfile::tempdir()?;
    let mut download = release_command(github, "download", tag);
    download.arg("--dir").arg(work.path());
    download.args(["--pattern", "vlie-*", "--pattern", checksums::SUMS]);
    run_command("gh release download", &mut download)?;
    let mut verify = Command::new(root.join("tools/verify-release.sh"));
    verify.arg(format!("refs/tags/{tag}")).arg(work.path());
    run_command("tools/verify-release.sh", verify.arg(github.repository()))
}

/// The name and the ID of each asset of the release that is not a local one.
fn foreign(local: &Assets, release: &Value) -> Result<Vec<(String, u64)>> {
    let assets = release["assets"].as_array();
    let assets = assets.context("the release has no list of assets")?;
    let mut found = Vec::new();
    for asset in assets {
        let name = asset["name"].as_str().context("an asset has no name")?;
        if !local.contains_key(name) {
            let id = asset["id"].as_u64();
            let id = id.with_context(|| format!("{name} has no ID"))?;
            found.push((name.to_owned(), id));
        }
    }
    Ok(found)
}

/// How the assets that GitHub holds differ from the local ones.
pub fn differences(local: &Assets, release: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let mut missing = local.clone();
    for asset in release["assets"].as_array().into_iter().flatten() {
        let name = asset["name"].as_str().unwrap_or_default();
        let digest = asset["digest"].as_str().unwrap_or("no digest");
        match missing.remove(name) {
            None => problems.push(format!("{name} is not an asset of this run")),
            Some((_, expected)) if digest == format!("sha256:{expected}") => {}
            Some((_, expected)) => {
                problems.push(format!("{name} has {digest}, not sha256:{expected}"));
            }
        }
    }
    problems.extend(missing.keys().map(|name| format!("{name} is missing")));
    problems
}

pub fn release_notes(
    changes: &str,
    info: &Value,
    repository: &str,
    args: &PublishDraftArgs,
) -> Result<String> {
    let run = |id: &str| format!("{}/{repository}/actions/runs/{id}", args.server_url);
    let build = info["build_id"].as_str().context("no build ID")?;
    let signing = info["signing"].as_object().context("no signing records")?;
    let mut text = format!("{changes}\n\nBuild: `{build}`\n\n### Native binary signing\n\n");
    for (platform, status) in signing {
        let status = status.as_str().context("a signing status")?;
        writeln!(text, "- {platform}: {status}")?;
    }
    writeln!(
        text,
        "\nAcceptance: [release acceptance run]({}).\n",
        run(&args.preparation_run)
    )?;
    let evidence = run(&args.run_id);
    text.push_str(&notes::verification(
        &args.target.tag,
        repository,
        &evidence,
    ));
    text.push_str("\n\n### macOS verification after download\n\n");
    let results = checksums::names(&args.verification, &[".txt"])?;
    ensure!(!results.is_empty(), "no result of the macOS verification");
    for name in results {
        for line in fs::read_to_string(args.verification.join(name))?.lines() {
            writeln!(text, "- {line}")?;
        }
    }
    writeln!(
        text,
        "\nEvidence: [workflow run]({evidence}). Its verification finished with `{}`. For each `signed` win32 archive, it includes `tools/verify-windows-release.ps1`.",
        args.verify_result
    )?;
    if ["win32-x64", "win32-arm64"].iter().any(|platform| {
        signing
            .get(*platform)
            .is_some_and(|status| status == "signed")
    }) {
        ensure!(!args.signer.is_empty(), "no signer to name in the notes");
        writeln!(text, "\nWindows signer: `{}`", args.signer)?;
    }
    Ok(text)
}

