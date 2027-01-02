// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which Dependabot pull requests are trusted, and their squash text.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{field, integer, message_problems, pattern, text};
use crate::verify::graph::workspace_member_dirs;
use vlie_xtask_core::filesystem::ReadFileSystem;
use vlie_xtask_core::github::{GitHub, Transport, encode_query};

const DEPENDABOT: &str = "dependabot[bot]";

/// What Dependabot updates, relative to the repository root.
const CONFIGURATION: &str = ".github/dependabot.yml";

/// A workflow, or the definition of a local action.
static ACTIONS_FILE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^\.github/(?:workflows/[^/]+|actions/[^/]+/action)\.ya?ml$"));

/// Manifests that get security updates only, which Dependabot sends without an
/// entry in its configuration.
const SECURITY_ONLY: [&str; 1] = ["editors/vscode/test/e2e/maven/pom.xml"];

/// The files that a Dependabot update can change: the manifests and the lock
/// files of each location that `.github/dependabot.yml` names, including the
/// manifests of the members that share the root workspace's lock file.
pub struct DependencyPolicy(Vec<Regex>);

#[derive(Deserialize)]
struct Configuration {
    updates: Vec<Ecosystem>,
}

#[derive(Deserialize)]
struct Ecosystem {
    #[serde(rename = "package-ecosystem")]
    name: String,
    directories: Vec<String>,
}

impl DependencyPolicy {
    /// Loads the dependency policy and workspace members through a filesystem boundary.
    ///
    /// # Errors
    /// Reports missing or malformed dependency or workspace
    /// configuration.
    pub fn load_with(root: &Path, fs: &impl ReadFileSystem) -> Result<Self> {
        let path = root.join(CONFIGURATION);
        let text = fs
            .read_text(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let members = workspace_member_dirs(root, fs)?;
        Self::parse(&text, &members).with_context(|| format!("parsing {}", path.display()))
    }

    /// Builds the set of changeable dependency files from the update
    /// configuration and the root workspace's members.
    ///
    /// # Errors
    /// Rejects malformed configuration or unsupported ecosystems.
    pub fn parse(configuration: &str, workspace_members: &[String]) -> Result<Self> {
        let configuration: Configuration = oneyaml::from_str(configuration)?;
        let mut files: Vec<Regex> = SECURITY_ONLY
            .iter()
            .map(|path| pattern(&format!("^{}$", regex::escape(path))))
            .collect();
        for ecosystem in &configuration.updates {
            let filenames = match ecosystem.name.as_str() {
                "cargo" => r"Cargo\.(?:toml|lock)",
                "npm" => r"package(?:-lock)?\.json",
                "github-actions" => r"action\.ya?ml",
                other => bail!("the ecosystem {other} is not supported"),
            };
            for directory in &ecosystem.directories {
                let directory = directory.trim_matches('/');
                let names = match (ecosystem.name.as_str(), directory) {
                    ("cargo", "") => {
                        // The members of the root workspace share its lock file.
                        files.extend(workspace_members.iter().map(|member| {
                            pattern(&format!(r"^{}/Cargo\.toml$", regex::escape(member)))
                        }));
                        filenames
                    }
                    ("github-actions", "") => r"\.github/workflows/[^/]+\.ya?ml",
                    _ => filenames,
                };
                let prefix = match directory {
                    "" => String::new(),
                    _ => regex::escape(directory).replace(r"\*", "[^/]+") + "/",
                };
                files.push(pattern(&format!("^{prefix}{names}$")));
            }
        }
        Ok(Self(files))
    }

    fn contains(&self, path: &str) -> bool {
        self.0.iter().any(|file| file.is_match(path))
    }
}

/// A pull request and the corresponding GitHub commit and file listings.
#[derive(Copy, Clone, Debug)]
pub struct Update<'a> {
    /// Repository in which the change must originate and land.
    pub repository: &'a str,
    /// GitHub pull request record.
    pub pull_request: &'a Value,
    /// Full commit listing, in GitHub's order.
    pub commits: &'a [Value],
    /// Full changed-file listing.
    pub files: &'a [Value],
}

impl DependencyPolicy {
    /// Returns the changed paths of a verified dependency update.
    ///
    /// # Errors
    /// Rejects a different repository, untrusted authors or signatures,
    /// incomplete listings, or changes outside the permitted files.
    pub fn verify(&self, update: Update<'_>) -> Result<Vec<String>> {
        scope(
            update.pull_request,
            update.repository,
            self,
            update.commits,
            update.files,
        )
    }
}

pub(super) fn is_dependabot(pr: &Value) -> bool {
    pr["user"]["login"] == DEPENDABOT && pr["user"]["type"] == "Bot"
}

/// The changed paths of an update that only Dependabot and GitHub wrote.
fn scope(
    pr: &Value,
    repository: &str,
    supported: &DependencyPolicy,
    commits: &[Value],
    files: &[Value],
) -> Result<Vec<String>> {
    let head = field(pr, "head")?;
    let base = field(pr, "base")?;
    if !is_dependabot(pr)
        || text(pr, "state")? != "open"
        || text(base, "ref")? != "main"
        || [head, base]
            .iter()
            .any(|side| side["repo"]["full_name"] != repository)
    {
        bail!("Expected an open Dependabot PR from this repository targeting main.");
    }
    let count = integer(pr, "commits")?;
    let last_matches = match commits.last() {
        Some(last) => text(last, "sha")? == text(head, "sha")?,
        None => false,
    };
    if !last_matches || commits.len() as u64 != count {
        bail!("Dependabot commit listing does not match the reviewed head.");
    }
    let mut commit_ids = BTreeSet::new();
    for item in commits {
        anyhow::ensure!(
            commit_ids.insert(text(item, "sha")?),
            "Dependabot commit listing repeats a commit."
        );
        let verification = field(field(item, "commit")?, "verification")?;
        if item["author"]["login"] != DEPENDABOT
            || item["committer"]["login"] != "web-flow"
            || field(verification, "verified")?.as_bool() != Some(true)
        {
            bail!("Every Dependabot commit must be verified and signed by GitHub.");
        }
    }
    if files.is_empty() || files.len() as u64 != integer(pr, "changed_files")? {
        bail!("Dependabot file listing is incomplete.");
    }
    let mut paths = Vec::new();
    let mut names = BTreeSet::new();
    for item in files {
        let path = text(item, "filename")?;
        anyhow::ensure!(
            names.insert(path),
            "Dependabot file listing repeats {path}."
        );
        if text(item, "status")? != "modified" || !supported.contains(path) {
            bail!("{path} is outside the supported dependency and workflow changes.");
        }
        paths.push(path.to_owned());
    }
    Ok(paths)
}

pub(super) fn read(
    github: &GitHub<impl Transport>,
    number: u64,
    expected_head: Option<&str>,
    policy: impl FnOnce() -> Result<DependencyPolicy>,
) -> Result<(Value, Vec<String>)> {
    let endpoint = format!("pulls/{number}");
    let pr = github.get(&endpoint)?;
    anyhow::ensure!(
        integer(&pr, "number")? == number,
        "Dependabot PR number changed. Check the latest revision."
    );
    if let Some(expected) = expected_head
        && text(field(&pr, "head")?, "sha")? != expected
    {
        bail!("Dependabot PR head changed. Check the latest revision.");
    }
    let list = |what: &str| github.list(&format!("{endpoint}/{what}?per_page=100"), None);
    let commits = list("commits")?;
    let files = list("files")?;
    let supported = policy()?;
    let paths = supported.verify(Update {
        repository: github.repository(),
        pull_request: &pr,
        commits: &commits,
        files: &files,
    })?;
    Ok((pr, paths))
}

/// The squash title and body of an update that changes `paths`.
pub(super) fn message(number: u64, paths: &[String]) -> Value {
    let mut component = "";
    if paths.iter().all(|p| p.starts_with("editors/vscode/")) {
        component = "VS Code ";
    }
    if paths.iter().all(|p| ACTIONS_FILE.is_match(p)) {
        component = "GitHub Actions ";
    }
    json!({
        "title": format!("build(deps): update {component}dependencies"),
        "body": format!(
            "Apply the verified Dependabot update to keep repository dependencies current.\n\n\
             Refs: #{number}"
        ),
    })
}

pub(super) fn normalize(
    event: &Value,
    github: &GitHub<impl Transport>,
    policy: impl FnOnce() -> Result<DependencyPolicy>,
) -> Result<String> {
    let (number, expected_head) = match event.get("workflow_run").filter(|run| !run.is_null()) {
        None => {
            let input = field(field(event, "inputs")?, "pull_request")?;
            let number = input
                .as_u64()
                .or_else(|| input.as_str().and_then(|s| s.trim().parse().ok()))
                .context("`pull_request` is not a number")?;
            (number, None)
        }
        Some(run) => {
            let repository = github.repository();
            let owner = repository.split('/').next().unwrap_or(repository);
            let head = format!("{owner}:{}", text(run, "head_branch")?);
            let query = format!("state=open&head={}&per_page=100", encode_query(&head));
            let expected = text(run, "head_sha")?;
            let listed = github.list(&format!("pulls?{query}"), None)?;
            let matches: Vec<&Value> = listed
                .iter()
                .filter(|pr| is_dependabot(pr) && pr["head"]["sha"] == expected)
                .collect();
            match matches.as_slice() {
                [] => return Ok("No open Dependabot PR matches this CI run.".to_owned()),
                [pr] => (integer(pr, "number")?, Some(expected)),
                _ => bail!("Expected one Dependabot PR for the CI run."),
            }
        }
    };
    let (pr, paths) = read(github, number, expected_head, policy)?;
    // The number checked is the listed one, which the fetched PR repeats.
    if message_problems(&pr)?.is_empty() {
        Ok(format!(
            "Dependabot PR #{number} already has valid squash text."
        ))
    } else {
        github.patch(&format!("pulls/{number}"), &message(number, &paths))?;
        Ok(format!("Prepared squash text for Dependabot PR #{number}."))
    }
}
