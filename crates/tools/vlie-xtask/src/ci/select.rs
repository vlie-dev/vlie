// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci select`: the jobs of a CI run.
//!
//! What a path affects is decided by [`ChangeScope::classify`](vlie_xtask_verify::verify::scope::ChangeScope::classify), as for
//! `cargo xtask verify`. This module adds what depends on the event: a pull
//! request gets quick feedback, the merge queue runs the full gate of what
//! changed, and a push that the queue has verified runs nothing again.

use std::io::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, ValueEnum};
use serde_json::Value;

use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;
use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_verify::verify::graph::WorkspaceGraph;
use vlie_xtask_verify::verify::scope::{ChangeScope, Editor};

/// The name of the job of `ci.yml` that the merge queue requires.
pub const REQUIRED_JOB: &str = "CI";

#[derive(Args)]
pub(crate) struct SelectArgs {
    /// The event that started the run.
    #[arg(long, value_enum, env = "GITHUB_EVENT_NAME")]
    event: Event,
    /// The commit to check.
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
    /// The preceding merge group or the commit before a push.
    #[arg(long, env = "BEFORE", default_value = "")]
    before: String,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
pub enum Event {
    PullRequest,
    MergeGroup,
    Push,
    WorkflowDispatch,
}

/// The outputs of the job, by name.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// The rules for the contribution and the repository.
    pub policies: bool,
    /// The checks that compile the workspace for themselves.
    pub rust: bool,
    /// The tests of the workspace.
    pub tests: bool,
    /// Every test and the minimum Rust version, not only what the change picks.
    pub full: bool,
    pub deny: bool,
    pub grammars: bool,
    pub guide: bool,
    pub editors: Vec<Editor>,
}

impl Selection {
    pub fn everything() -> Self {
        Self {
            policies: true,
            rust: true,
            tests: true,
            full: true,
            deny: true,
            grammars: true,
            guide: true,
            editors: Editor::ALL.to_vec(),
        }
    }

    /// The jobs that `event` runs for a change. `verified` tells that the merge
    /// queue passed this commit.
    pub fn new(event: Event, scope: &ChangeScope, verified: bool) -> Self {
        match event {
            Event::Push if verified => Self::default(),
            Event::Push | Event::WorkflowDispatch => Self::everything(),
            Event::PullRequest | Event::MergeGroup => {
                let queue = event == Event::MergeGroup;
                Self {
                    policies: true,
                    rust: scope.run_rust,
                    tests: scope.run_rust || scope.run_tooling,
                    // A tool or a workflow that no Rust check uses gets the
                    // tests that hold it to its rules, and no others.
                    full: queue && scope.run_rust,
                    deny: scope.run_deny,
                    grammars: scope.run_grammars,
                    guide: scope.run_guide,
                    editors: scope.editors.iter().copied().collect(),
                }
            }
        }
    }

    /// Whether a job runs the built `vlie` without the tests: those of the editors
    /// that start a server.
    pub fn debug(&self) -> bool {
        self.editors.iter().copied().any(runs_server)
    }

    fn determinism(&self) -> bool {
        self.tests && self.full
    }

    fn binaries(&self) -> bool {
        self.determinism() || self.debug()
    }

    /// The jobs of `ci.yml` that must succeed, by id.
    pub fn expected(&self) -> String {
        [
            ("changes", true),
            ("policies", self.policies),
            ("code-checks", self.rust),
            ("binaries", self.binaries()),
            ("build-and-test", self.tests),
            ("determinism", self.determinism()),
            ("grammars", self.grammars),
            (
                "editors",
                self.editors
                    .iter()
                    .copied()
                    .any(|editor| !runs_server(editor)),
            ),
            ("server-editors", self.debug()),
            ("guide", self.guide),
        ]
        .into_iter()
        .filter_map(|(job, selected)| selected.then_some(job))
        .collect::<Vec<_>>()
        .join(" ")
    }

    fn outputs(&self) -> Vec<(&'static str, String)> {
        let editors = |server| {
            self.editors
                .iter()
                .copied()
                .filter(|&editor| runs_server(editor) == server)
                .map(Editor::name)
                .collect::<Vec<_>>()
                .join(" ")
        };
        vec![
            ("policies", self.policies.to_string()),
            ("rust", self.rust.to_string()),
            ("tests", self.tests.to_string()),
            ("full", self.full.to_string()),
            ("deny", self.deny.to_string()),
            ("grammars", self.grammars.to_string()),
            ("guide", self.guide.to_string()),
            ("editors", editors(false)),
            ("server-editors", editors(true)),
            ("debug", self.debug().to_string()),
            ("binaries", self.binaries().to_string()),
            ("determinism", self.determinism().to_string()),
            ("expected", self.expected()),
        ]
    }
}

fn runs_server(editor: Editor) -> bool {
    matches!(editor, Editor::Vscode | Editor::Neovim | Editor::Vim)
}

pub(crate) fn run(args: &SelectArgs) -> Result<()> {
    let root = workspace_root()?;
    let graph = WorkspaceGraph::load(&root)?;
    let queue_run = match args.event {
        Event::Push => queue_run(&args.commit),
        _ => None,
    };
    if let Some(url) = &queue_run {
        actions::summary(&format!(
            "Full CI for {} passed in the [merge queue run]({url}).",
            args.commit
        ))?;
    }
    let base = base(&root, args);
    let detected = match &base {
        Ok(base) => ChangeScope::detect(&root, &graph, Some(base)),
        Err(error) => Err(anyhow!("{error:#}")),
    };
    let scope = detected.unwrap_or_else(|error| {
        writeln!(
            std::io::stdout(),
            "::warning::every check runs, as the change is unknown: {error:#}"
        )
        .expect("writing task output");
        ChangeScope::classify(&graph, Vec::new(), false)
    });
    let selection = Selection::new(args.event, &scope, queue_run.is_some());
    for (name, value) in selection.outputs() {
        writeln!(std::io::stdout(), "{name}: {value}").expect("writing task output");
        actions::output(name, &value)?;
    }
    // The contribution check of a dependency update is built from the base.
    if args.event == Event::PullRequest
        && let Ok(base) = &base
    {
        actions::output("pr-base", base)?;
    }
    Ok(())
}

/// The commit that the change is compared with.
fn base(root: &Path, args: &SelectArgs) -> Result<String> {
    let commit = args.commit.as_str();
    match args.event {
        // GitHub checks out a merge of the request into its base. The base that
        // the request records can lag behind `main`.
        Event::PullRequest => git(root, &["rev-parse", "--verify", &format!("{commit}^1")]),
        // Each queue entry has its own gate. Its event names the commit
        // against which that entry's own changes are checked.
        Event::MergeGroup | Event::Push => git(
            root,
            &[
                "rev-parse",
                "--verify",
                &format!("{}^{{commit}}", args.before),
            ],
        ),
        Event::WorkflowDispatch => bail!("a run by hand has no base"),
    }
}

fn git(root: &Path, arguments: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(root)
        .output()
        .context("running git")?;
    if !output.status.success() {
        bail!(
            "git {}: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

/// The page of the merge queue's run that passed `commit`, if GitHub can tell.
fn queue_run(commit: &str) -> Option<String> {
    let found = GitHub::from_env().and_then(|github| {
        let endpoint = format!(
            "actions/workflows/ci.yml/runs?event=merge_group&head_sha={commit}&per_page=100"
        );
        let repository = std::env::var("GITHUB_REPOSITORY_ID")
            .context("reading GITHUB_REPOSITORY_ID")?
            .parse::<u64>()
            .context("invalid GITHUB_REPOSITORY_ID")?;
        let runs = github.list(&endpoint, Some("workflow_runs"))?;
        passed_run(&runs, commit, repository, |id| {
            github.list(
                &format!("actions/runs/{id}/jobs?per_page=100"),
                Some("jobs"),
            )
        })
    });
    found.unwrap_or_else(|error| {
        writeln!(
            std::io::stdout(),
            "::warning::the merge queue run is unknown: {error:#}"
        )
        .expect("writing task output");
        None
    })
}

/// The page of the run of this repository's queue whose required job passed
/// exactly `commit`. The
/// queue merges when that job does, while the run's report is still being
/// written, so the run itself has no conclusion yet.
pub fn passed_run(
    runs: &[Value],
    commit: &str,
    repository: u64,
    jobs: impl Fn(u64) -> Result<Vec<Value>>,
) -> Result<Option<String>> {
    for run in runs {
        if run["head_sha"] != commit
            || run["event"] != "merge_group"
            || run["head_repository"]["id"].as_u64() != Some(repository)
        {
            continue;
        }
        let id = run["id"].as_u64().context("a run without an ID")?;
        let passed = jobs(id)?
            .iter()
            .any(|job| job["name"] == REQUIRED_JOB && job["conclusion"] == "success");
        if passed {
            let page = run["html_url"].as_str().context("a run without a page")?;
            return Ok(Some(page.to_owned()));
        }
    }
    Ok(None)
}
