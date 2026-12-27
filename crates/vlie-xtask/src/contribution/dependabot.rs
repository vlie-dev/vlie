// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which Dependabot pull requests are trusted, and their squash text.

use std::fmt::Write;
use std::process::Command;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::{Value, json};

use super::{field, integer, message_problems, pattern, pipe, text};

const DEPENDABOT: &str = "dependabot[bot]";

static WORKFLOW_FILE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^\.github/workflows/[^/]+\.ya?ml$"));
static DEPENDENCY_FILE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^(?:Cargo\.(?:toml|lock)|fuzz/Cargo\.(?:toml|lock)|crates/[^/]+/Cargo\.toml|",
        r"(?:editors/(?:vscode|sublime|vim/coc-vlie)|grammars)/package(?:-lock)?\.json|",
        r"editors/vscode/test/e2e/maven/pom\.xml)$",
    ))
});

pub(super) fn is_dependabot(pr: &Value) -> bool {
    pr["user"]["login"] == DEPENDABOT && pr["user"]["type"] == "Bot"
}

fn api(endpoint: &str, paginate: bool, payload: Option<&Value>) -> Result<Value> {
    let mut command = Command::new("gh");
    let method = if payload.is_some() { "PATCH" } else { "GET" };
    command.args(["api", "--method", method, endpoint]);
    if paginate {
        command.args(["--paginate", "--slurp"]);
    }
    if payload.is_some() {
        command.args(["--input", "-"]);
    }
    let input = payload.map(Value::to_string);
    let output = pipe(command, input.as_deref())?;
    if !output.status.success() {
        bail!(
            "GitHub API request failed for {endpoint}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let value: Value = serde_json::from_slice(&output.stdout)
        .with_context(|| format!("parsing the GitHub API response for {endpoint}"))?;
    if !paginate {
        return Ok(value);
    }
    let pages = value.as_array().context("expected a list of pages")?;
    Ok(Value::Array(
        pages
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .cloned()
            .collect(),
    ))
}

/// The changed paths of an update that only Dependabot and GitHub wrote.
pub(super) fn scope(
    pr: &Value,
    repository: &str,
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
        if text(item, "status")? != "modified"
            || !(DEPENDENCY_FILE.is_match(path) || WORKFLOW_FILE.is_match(path))
        {
            bail!("{path} is outside the supported dependency and workflow changes.");
        }
        paths.push(path.to_owned());
    }
    Ok(paths)
}

pub(super) fn read(
    endpoint: &str,
    repository: &str,
    expected_head: Option<&str>,
) -> Result<(Value, Vec<String>)> {
    let pr = api(endpoint, false, None)?;
    if let Some(expected) = expected_head
        && text(field(&pr, "head")?, "sha")? != expected
    {
        bail!("Dependabot PR head changed. Check the latest revision.");
    }
    let list = |what: &str| -> Result<Vec<Value>> {
        let value = api(&format!("{endpoint}/{what}?per_page=100"), true, None)?;
        Ok(value.as_array().cloned().unwrap_or_default())
    };
    let commits = list("commits")?;
    let files = list("files")?;
    let paths = scope(&pr, repository, &commits, &files)?;
    Ok((pr, paths))
}

/// The squash title and body of an update that changes `paths`.
pub(super) fn message(number: u64, paths: &[String]) -> Value {
    let mut component = "";
    if paths.iter().all(|p| p.starts_with("editors/vscode/")) {
        component = "VS Code ";
    }
    if paths.iter().all(|p| WORKFLOW_FILE.is_match(p)) {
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

/// Percent-encodes a query value, with `+` for a space.
fn encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b' ' => out.push('+'),
            b if b.is_ascii_alphanumeric() || b"_.-~".contains(&b) => out.push(char::from(b)),
            b => {
                // Writing to a `String` cannot fail.
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

pub(super) fn normalize(event: &Value, repository: &str) -> Result<()> {
    let prefix = format!("repos/{repository}/pulls");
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
            let owner = repository.split('/').next().unwrap_or(repository);
            let head = format!("{owner}:{}", text(run, "head_branch")?);
            let query = format!("state=open&head={}&per_page=100", encode(&head));
            let expected = text(run, "head_sha")?;
            let listed = api(&format!("{prefix}?{query}"), true, None)?;
            let matches: Vec<&Value> = listed
                .as_array()
                .into_iter()
                .flatten()
                .filter(|pr| is_dependabot(pr) && pr["head"]["sha"] == expected)
                .collect();
            match matches.as_slice() {
                [] => {
                    println!("No open Dependabot PR matches this CI run.");
                    return Ok(());
                }
                [pr] => (integer(pr, "number")?, Some(expected)),
                _ => bail!("Expected one Dependabot PR for the CI run."),
            }
        }
    };
    let endpoint = format!("{prefix}/{number}");
    let (pr, paths) = read(&endpoint, repository, expected_head)?;
    // The number checked is the listed one, which the fetched PR repeats.
    if message_problems(&pr)?.is_empty() {
        println!("Dependabot PR #{number} already has valid squash text.");
    } else {
        api(&endpoint, false, Some(&message(number, &paths)))?;
        println!("Prepared squash text for Dependabot PR #{number}.");
    }
    Ok(())
}
