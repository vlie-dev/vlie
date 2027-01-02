// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-contribution`: check squash text, contributor sign-offs
//! and verified Dependabot updates.

mod dependabot;

pub use dependabot::{DependencyPolicy, Update};

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::Value;

use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};
use vlie_xtask_core::github::{GitHub, Transport, pipe};
use vlie_xtask_core::workspace::workspace_root;

static SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^(?:feat|fix|perf|docs|refactor|test|chore|build|ci)\([a-z0-9][a-z0-9-]*\)!?: \S.+$")
});
static REFS: LazyLock<Regex> = LazyLock::new(|| pattern(r"^Refs: (#\d+(?:, #\d+)*)$"));
static CLOSES: LazyLock<Regex> = LazyLock::new(|| pattern(r"^Closes (#\d+)$"));
static SIGNOFF: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^Signed-off-by: .+ <([^<>]+)>$"));
static COMMIT_ID: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:[a-f0-9]{40}|[a-f0-9]{64})$"));

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a constant pattern compiles")
}

/// Arguments for `cargo xtask check-contribution`.
#[derive(clap::Args)]
pub struct CheckContributionArgs {
    /// Write the squash title and body of a verified Dependabot PR.
    #[arg(long)]
    normalize_dependabot: bool,
}

/// Result of a contribution check, with the exact command messages.
pub struct Report {
    /// Informational messages from Dependabot normalization.
    pub messages: Vec<String>,
    /// Escaped GitHub workflow error annotations.
    pub annotations: Vec<String>,
}

/// Checks pull request squash text, DCO sign-offs, and Dependabot updates.
///
/// # Errors
/// Returns an error when the workflow event path is unavailable or unreadable.
pub fn run(args: &CheckContributionArgs) -> Result<ExitCode> {
    let path = variable("GITHUB_EVENT_PATH")?;
    let report = check_event_file_with(
        Path::new(&path),
        &OsFiles,
        args.normalize_dependabot,
        GitHub::from_env,
        || DependencyPolicy::load_with(&workspace_root()?, &OsFiles),
        |args, input| {
            let cwd = std::env::current_dir().context("reading the current directory")?;
            git(&cwd, args, input)
        },
    )?;
    for message in &report.messages {
        let _ = writeln!(std::io::stdout(), "{message}");
    }
    for problem in &report.annotations {
        let _ = writeln!(std::io::stderr(), "{problem}");
    }
    Ok(if report.annotations.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Reads and checks the workflow event with explicit effects.
///
/// # Errors
/// Refuses an unreadable or malformed event file. Invalid contributions are
/// returned as workflow annotations in the report.
pub fn check_event_file_with<T: Transport>(
    path: &Path,
    fs: &impl ReadFileSystem,
    normalize: bool,
    github: impl FnOnce() -> Result<GitHub<T>>,
    policy: impl FnOnce() -> Result<DependencyPolicy>,
    git: impl FnMut(&[&str], Option<&str>) -> Result<String>,
) -> Result<Report> {
    let source = fs
        .read_text(path)
        .with_context(|| format!("reading {}", path.display()))?;
    let event: Value =
        serde_json::from_str(&source).with_context(|| format!("parsing {}", path.display()))?;
    Ok(check_event_with(&event, normalize, github, policy, git))
}

/// Checks one workflow event with explicit Git, GitHub, and policy effects.
/// The client and dependency configuration are acquired only for Dependabot.
pub fn check_event_with<T: Transport>(
    event: &Value,
    normalize: bool,
    github: impl FnOnce() -> Result<GitHub<T>>,
    policy: impl FnOnce() -> Result<DependencyPolicy>,
    git: impl FnMut(&[&str], Option<&str>) -> Result<String>,
) -> Report {
    let outcome = check_event(event, normalize, github, policy, git);
    match outcome {
        Ok(report) => report,
        Err(error) => Report {
            messages: Vec::new(),
            annotations: vec![annotation(&format!("{error:#}"))],
        },
    }
}

/// The workflow command that shows `problem` on the pull request.
fn annotation(problem: &str) -> String {
    let escaped = problem
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A");
    format!("::error::{escaped}")
}

fn variable(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("reading {name}"))
}

fn check_event<T: Transport>(
    event: &Value,
    normalize: bool,
    github: impl FnOnce() -> Result<GitHub<T>>,
    policy: impl FnOnce() -> Result<DependencyPolicy>,
    git: impl FnMut(&[&str], Option<&str>) -> Result<String>,
) -> Result<Report> {
    if normalize {
        let message = dependabot::normalize(event, &github()?, policy)?;
        return Ok(Report {
            messages: vec![message],
            annotations: Vec::new(),
        });
    }
    let pr = field(event, "pull_request")?;
    let problems = if dependabot::is_dependabot(pr) {
        let number = integer(pr, "number")?;
        let head = text(field(pr, "head")?, "sha")?;
        let (pr, _) = dependabot::read(&github()?, number, Some(head), policy)?;
        message_problems(&pr)?
    } else {
        let mut problems = message_problems(pr)?;
        let base = text(field(pr, "base")?, "sha")?;
        let head = text(field(pr, "head")?, "sha")?;
        problems.extend(check_signoffs(base, head, git)?);
        problems
    };
    Ok(Report {
        messages: Vec::new(),
        annotations: problems.iter().map(|problem| annotation(problem)).collect(),
    })
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a Value> {
    value
        .get(key)
        .with_context(|| format!("missing field `{key}`"))
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    field(value, key)?
        .as_str()
        .with_context(|| format!("field `{key}` is not a string"))
}

fn integer(value: &Value, key: &str) -> Result<u64> {
    field(value, key)?
        .as_u64()
        .with_context(|| format!("field `{key}` is not a number"))
}

/// The problems of a pull request's title and body as squash text.
fn message_problems(pr: &Value) -> Result<Vec<String>> {
    Ok(check_message(
        text(pr, "title")?,
        pr.get("body").and_then(Value::as_str).unwrap_or_default(),
        integer(pr, "number")?,
    ))
}

/// Reports defects in the title and body of a proposed squash commit.
pub fn check_message(title: &str, body: &str, number: u64) -> Vec<String> {
    let mut problems = Vec::new();
    if !SUBJECT.is_match(title) || title.ends_with('.') {
        problems.push("Use a Conventional Commit PR title with a scope and no final period.");
    }
    if format!("{title} (#{number})").chars().count() > 72 {
        problems
            .push("Keep the squash subject, including the GitHub PR suffix, within 72 characters.");
    }

    let mut refs = Vec::new();
    let mut closed = Vec::new();
    let mut prose = Vec::new();
    let mut footer = "";
    let mut saw_signoff = false;
    let mut after_signoff = false;
    for line in body.split(['\n', '\r']).map(str::trim) {
        if line.is_empty() {
            continue;
        }
        if SIGNOFF.is_match(line) {
            saw_signoff = true;
            continue;
        }
        after_signoff |= saw_signoff;
        if let Some(found) = REFS.captures(line).and_then(|c| c.get(1)) {
            refs.extend(found.as_str().split(", "));
        } else if let Some(found) = CLOSES.captures(line).and_then(|c| c.get(1)) {
            closed.push(found.as_str());
        } else {
            prose.push(line);
        }
        footer = line;
    }
    if refs.is_empty() || !REFS.is_match(footer) || after_signoff {
        problems.push("End the PR description with a Refs: #N trailer before any DCO sign-off.");
    }
    if !closed.iter().all(|issue| refs.contains(issue)) {
        problems.push("List each closed issue in the Refs trailer as well.");
    }
    if prose.is_empty() || prose.join(" ").chars().count() > 320 {
        problems.push(
            "Write a short squash body of 1–320 characters. Link detailed checks separately.",
        );
    }
    problems.into_iter().map(str::to_owned).collect()
}

/// Each commit in `base..head` without a sign-off by its author.
fn check_signoffs(
    base: &str,
    head: &str,
    mut git: impl FnMut(&[&str], Option<&str>) -> Result<String>,
) -> Result<Vec<String>> {
    if [base, head].iter().any(|sha| !COMMIT_ID.is_match(sha)) {
        bail!("Invalid pull request commit ID");
    }
    let range = format!("{base}..{head}");
    let output = git(
        &["log", "-z", "--format=%H%x00%ae%x00%B", &range, "--"],
        None,
    )?;
    let fields: Vec<&str> = output
        .strip_suffix('\0')
        .unwrap_or(&output)
        .split('\0')
        .collect();
    if output.is_empty() || !fields.len().is_multiple_of(3) {
        bail!("Could not read the pull request commits");
    }
    let mut problems = Vec::new();
    for &[sha, email, message] in fields.as_chunks::<3>().0 {
        anyhow::ensure!(
            COMMIT_ID.is_match(sha) && !email.is_empty(),
            "Could not read the pull request commits"
        );
        let trailers = git(&["interpret-trailers", "--parse"], Some(message))?;
        let signed = trailers.lines().any(|line| {
            SIGNOFF
                .captures(line)
                .is_some_and(|c| c[1].to_lowercase() == email.to_lowercase())
        });
        if !signed {
            let short = sha.get(..12).unwrap_or(sha);
            problems.push(format!(
                "{short}: missing Signed-off-by trailer for the commit author."
            ));
        }
    }
    Ok(problems)
}

fn git(cwd: &Path, args: &[&str], input: Option<&str>) -> Result<String> {
    let mut command = Command::new("git");
    command.args(args).current_dir(cwd);
    let output = pipe(command, input)?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let text = String::from_utf8(output.stdout).context("git printed non-UTF-8 text")?;
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}
