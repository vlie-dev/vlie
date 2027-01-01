// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which Dependabot pull requests are trusted, and their squash text.

use std::io::Write as _;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{field, integer, message_problems, pattern, text};
use crate::verify::graph::workspace_member_dirs;
use vlie_xtask_core::github::{GitHub, encode_query};
use vlie_xtask_core::workspace::workspace_root;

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
pub(super) struct SupportedFiles(Vec<Regex>);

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

impl SupportedFiles {
    pub(super) fn load(root: &Path) -> Result<Self> {
        let path = root.join(CONFIGURATION);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let members = workspace_member_dirs(root)?;
        Self::parse(&text, &members).with_context(|| format!("parsing {}", path.display()))
    }

    pub(super) fn parse(configuration: &str, workspace_members: &[String]) -> Result<Self> {
        let configuration: Configuration = oneyaml::from_str(configuration)?;
        let mut files: Vec<Regex> = SECURITY_ONLY
            .iter()
            .map(|path| pattern(&format!("^{}$", regex::escape(path))))
            .collect();
        for ecosystem in &configuration.updates {
            for directory in &ecosystem.directories {
                let directory = directory.trim_matches('/');
                let names = match (ecosystem.name.as_str(), directory) {
                    ("cargo", "") => {
                        // The members of the root workspace share its lock file.
                        files.extend(workspace_members.iter().map(|member| {
                            pattern(&format!(r"^{}/Cargo\.toml$", regex::escape(member)))
                        }));
                        r"Cargo\.(?:toml|lock)"
                    }
                    ("cargo", _) => r"Cargo\.(?:toml|lock)",
                    ("npm", _) => r"package(?:-lock)?\.json",
                    ("github-actions", "") => r"\.github/workflows/[^/]+\.ya?ml",
                    ("github-actions", _) => r"action\.ya?ml",
                    (other, _) => bail!("the ecosystem {other} is not supported"),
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

    pub(super) fn contains(&self, path: &str) -> bool {
        self.0.iter().any(|file| file.is_match(path))
    }
}

pub(super) fn is_dependabot(pr: &Value) -> bool {
    pr["user"]["login"] == DEPENDABOT && pr["user"]["type"] == "Bot"
}

/// The changed paths of an update that only Dependabot and GitHub wrote.
pub(super) fn scope(
    pr: &Value,
    repository: &str,
    supported: &SupportedFiles,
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
    for item in commits {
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
    for item in files {
        let path = text(item, "filename")?;
        if text(item, "status")? != "modified" || !supported.contains(path) {
            bail!("{path} is outside the supported dependency and workflow changes.");
        }
        paths.push(path.to_owned());
    }
    Ok(paths)
}

pub(super) fn read(
    github: &GitHub,
    number: u64,
    expected_head: Option<&str>,
) -> Result<(Value, Vec<String>)> {
    let endpoint = format!("pulls/{number}");
    let pr = github.get(&endpoint)?;
    if let Some(expected) = expected_head
        && text(field(&pr, "head")?, "sha")? != expected
    {
        bail!("Dependabot PR head changed. Check the latest revision.");
    }
    let list = |what: &str| github.list(&format!("{endpoint}/{what}?per_page=100"), None);
    let commits = list("commits")?;
    let files = list("files")?;
    let supported = SupportedFiles::load(&workspace_root()?)?;
    let paths = scope(&pr, github.repository(), &supported, &commits, &files)?;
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

pub(super) fn normalize(event: &Value, github: &GitHub) -> Result<()> {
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
                [] => {
                    let _ = writeln!(
                        std::io::stdout(),
                        "No open Dependabot PR matches this CI run."
                    );
                    return Ok(());
                }
                [pr] => (integer(pr, "number")?, Some(expected)),
                _ => bail!("Expected one Dependabot PR for the CI run."),
            }
        }
    };
    let (pr, paths) = read(github, number, expected_head)?;
    // The number checked is the listed one, which the fetched PR repeats.
    if message_problems(&pr)?.is_empty() {
        let _ = writeln!(
            std::io::stdout(),
            "Dependabot PR #{number} already has valid squash text."
        );
    } else {
        github.patch(&format!("pulls/{number}"), &message(number, &paths))?;
        let _ = writeln!(
            std::io::stdout(),
            "Prepared squash text for Dependabot PR #{number}."
        );
    }
    Ok(())
}
