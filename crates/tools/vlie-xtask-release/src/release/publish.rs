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
struct Target {
    version: String,
    /// The folder with every asset of the release.
    dist: PathBuf,
    #[arg(long, env = "GITHUB_REF_NAME")]
    tag: String,
    /// The performance figures of the run's report. They are an asset too, which
    /// the next report compares with, and not a file that users verify.
    #[arg(long)]
    snapshot: PathBuf,
}

impl Target {
    /// Every asset of the release: its name, its file, and the checksum.
    fn assets(&self) -> Result<Assets> {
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
type Assets = BTreeMap<String, (PathBuf, String)>;

#[derive(Args)]
pub(crate) struct PublishDraftArgs {
    #[command(flatten)]
    target: Target,
    /// The folder with the text files that say what the macOS jobs verified.
    #[arg(long)]
    verification: PathBuf,
    /// The result of the verification workflow.
    #[arg(long, env = "VERIFY_RESULT")]
    verify_result: String,
    /// The run of Release preparation that passed for this commit.
    #[arg(long, env = "PREP_RUN_ID")]
    preparation_run: String,
    /// The subject of the certificate that signs the Windows executables.
    #[arg(long, env = "SIGNER_SUBJECT", default_value = "")]
    signer: String,
    #[arg(long, env = "GITHUB_SERVER_URL")]
    server_url: String,
    #[arg(long, env = "GITHUB_RUN_ID")]
    run_id: String,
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
fn differences(local: &Assets, release: &Value) -> Vec<String> {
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

fn release_notes(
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn arguments(verification: &Path, signer: &str) -> PublishDraftArgs {
        PublishDraftArgs {
            target: Target {
                version: "1.2.3-alpha".to_owned(),
                dist: PathBuf::from("dist"),
                tag: "v1.2.3-alpha".to_owned(),
                snapshot: PathBuf::from("perf-snapshot.json"),
            },
            verification: verification.to_owned(),
            verify_result: "success".to_owned(),
            preparation_run: "11".to_owned(),
            signer: signer.to_owned(),
            server_url: "https://github.example".to_owned(),
            run_id: "22".to_owned(),
        }
    }

    #[test]
    fn a_release_is_public_only_with_the_assets_of_the_run() {
        let local = Assets::from(
            [("a.zip", "aa"), ("b.zip", "bb")]
                .map(|(name, sum)| (name.to_owned(), (PathBuf::from(name), sum.to_owned()))),
        );
        let asset = |name: &str, digest: Value| json!({"name": name, "digest": digest});
        let a = asset("a.zip", json!("sha256:aa"));
        let b = asset("b.zip", json!("sha256:bb"));
        let found = |assets: Value| differences(&local, &json!({ "assets": assets }));
        assert!(found(json!([b, a])).is_empty());
        assert_eq!(found(json!([a])), ["b.zip is missing"]);
        assert_eq!(
            found(json!([a, b, asset("c.zip", json!("sha256:cc"))])),
            ["c.zip is not an asset of this run"]
        );
        assert_eq!(
            found(json!([a, asset("b.zip", json!("sha256:xx"))])),
            ["b.zip has sha256:xx, not sha256:bb"]
        );
        assert_eq!(
            found(json!([a, asset("b.zip", Value::Null)])),
            ["b.zip has no digest, not sha256:bb"]
        );
        assert_eq!(found(Value::Null).len(), 2);
    }

    #[test]
    fn the_performance_figures_are_an_asset_of_the_release() {
        let dir = tempfile::tempdir().unwrap();
        let dist = dir.path().join("dist");
        let snapshot = dir.path().join("perf-snapshot.json");
        fs::create_dir(&dist).unwrap();
        fs::write(dist.join("a.zip"), "").unwrap();
        let mut target = arguments(dir.path(), "").target;
        target.dist = dist;
        target.snapshot.clone_from(&snapshot);
        assert!(target.assets().is_err(), "a release without its figures");

        fs::write(&snapshot, "{}").unwrap();
        let assets = target.assets().unwrap();
        assert_eq!(
            assets.keys().collect::<Vec<_>>(),
            ["a.zip", "perf-snapshot.json"]
        );
        assert_eq!(assets["perf-snapshot.json"].0, snapshot);
    }

    #[test]
    fn the_notes_name_the_build_the_signatures_and_the_evidence() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("darwin-x64.txt"), "darwin-x64 verified\n").unwrap();
        let info = json!({"build_id": "1.2.3+1.gabc", "signing": {
            "darwin-x64": "signed and notarized", "win32-x64": "unsigned",
        }});
        let args = arguments(dir.path(), "");
        let text = release_notes("### Added\n\n- A thing.", &info, "o/r", &args).unwrap();
        for part in [
            "### Added\n\n- A thing.\n\nBuild: `1.2.3+1.gabc`\n",
            "- darwin-x64: signed and notarized\n- win32-x64: unsigned\n",
            "[release acceptance run](https://github.example/o/r/actions/runs/11).",
            "tools/verify-release.sh v1.2.3-alpha <directory> o/r",
            "after download\n\n- darwin-x64 verified\n",
            "[workflow run](https://github.example/o/r/actions/runs/22). Its verification finished with `success`.",
        ] {
            assert!(text.contains(part), "{part}\n---\n{text}");
        }
        assert!(!text.contains("Windows signer"));

        let signed = json!({"build_id": "b", "signing": {"win32-arm64": "signed"}});
        assert!(release_notes("x", &signed, "o/r", &args).is_err());
        let args = arguments(dir.path(), "CN=Vlie");
        let text = release_notes("x", &signed, "o/r", &args).unwrap();
        assert!(text.ends_with("\nWindows signer: `CN=Vlie`\n"));
    }

    #[test]
    fn the_notes_need_a_result_of_the_macos_verification() {
        let dir = tempfile::tempdir().unwrap();
        let info = json!({"build_id": "b", "signing": {}});
        let args = arguments(dir.path(), "");
        assert!(release_notes("x", &info, "o/r", &args).is_err());
    }
}
