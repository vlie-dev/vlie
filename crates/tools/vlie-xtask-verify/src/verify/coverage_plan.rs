// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The jobs of a coverage run. The crates and their tools come from the
//! workspace and the fixtures from the gold trees, so no list of either is
//! kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use super::EditScope;
use super::changes::{changed_files_with, rust_diff_with};
use super::graph::WorkspaceGraph;
use super::jobs::subjects;
use super::jobs::{TestTool, validate_package_coverage};
use super::scope::ChangeScope;
use super::selection;
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};

const LANGUAGES: [&str; 2] = ["java", "kotlin"];
/// Which packages and fixtures a coverage run measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Changed,
    Full,
}

/// The published coverage job plan and package inventory.
#[derive(Debug, Serialize, Deserialize)]
pub struct Plan {
    pub commit: String,
    pub tree: String,
    pub mode: Mode,
    pub jobs: Vec<Job>,
    /// Every crate of the workspace.
    pub crates: BTreeMap<String, CrateInfo>,
}

/// The role and source location of one workspace package.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CrateInfo {
    /// The folder from the root of the repository, empty at the root.
    pub dir: String,
    /// A crate with the tools for tests, which is no part of the product.
    pub test_crate: bool,
    /// The gold runners render their fixtures with its code.
    pub analysis: bool,
    pub integration_targets: Vec<String>,
    /// Production dependencies exercised by this package’s tests.
    #[serde(default)]
    pub test_dependencies: BTreeSet<String>,
}

impl CrateInfo {
    /// The folder of its sources from the root of the repository.
    pub fn prefix(&self) -> String {
        if self.dir.is_empty() {
            "src/".to_owned()
        } else {
            format!("{}/", self.dir)
        }
    }
}

/// A single coverage job, with its work and tools.
#[derive(Debug, Serialize, Deserialize)]
pub struct Job {
    pub name: String,
    #[serde(flatten)]
    pub work: Work,
    /// The tools to install, by their names in `mise.toml`.
    pub mise: String,
    /// The tools to install from `tests/toolchains/sync`.
    pub sync: String,
    pub tools: BTreeSet<TestTool>,
    /// The same filter and partition used by the ordinary crate test jobs.
    #[serde(default)]
    pub filter: String,
    #[serde(default)]
    pub partition: String,
    /// Exact selected fixtures when planned from the CI test inventory.
    #[serde(default)]
    pub gold_fixtures: Vec<String>,
    /// Gold edit-test policy used by the required verdict.
    #[serde(default)]
    pub edits: String,
}

/// The work a job measures.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Work {
    /// The unit tests of these crates.
    Unit { crates: Vec<String> },
    /// A share of the fixtures of one gold tree and language.
    Gold {
        suite: Suite,
        language: String,
        shard: usize,
        shards: usize,
    },
}

/// One gold fixture runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Suite {
    Diagnostics,
    Layers,
    Pipeline,
    Commands,
}

impl Suite {
    const ALL: [Self; 4] = [
        Self::Diagnostics,
        Self::Layers,
        Self::Pipeline,
        Self::Commands,
    ];

    /// The fixture languages owned by this suite.
    pub fn languages(self) -> &'static [&'static str] {
        match self {
            Self::Commands => &["independent"],
            _ => &LANGUAGES,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Diagnostics => "diagnostics",
            Self::Layers => "layers",
            Self::Pipeline => "pipeline",
            Self::Commands => "commands",
        }
    }
}

impl Job {
    fn new(name: String, work: Work, tools: BTreeSet<TestTool>) -> Self {
        let named = |pin: fn(TestTool) -> Option<&'static str>| {
            let names: Vec<_> = tools.iter().filter_map(|tool| pin(*tool)).collect();
            names.join(" ")
        };
        Self {
            name,
            work,
            mise: named(TestTool::mise),
            sync: named(TestTool::sync_toolchain),
            tools,
            filter: String::new(),
            partition: String::new(),
            gold_fixtures: Vec::new(),
            edits: String::new(),
        }
    }
}

/// The fixtures of one gold tree and language, as the gold runners name them.
///
/// # Errors
/// Reports an unreadable fixture tree.
pub fn fixtures(root: &Path, suite: Suite, language: &str) -> Result<Vec<String>> {
    fixtures_with(root, suite, language, &OsFiles)
}

/// Discovers the fixture inventory through the filesystem boundary.
fn fixtures_with(
    root: &Path,
    suite: Suite,
    language: &str,
    fs: &impl FileSystem,
) -> Result<Vec<String>> {
    if suite == Suite::Commands {
        let directory = root.join("tests/commands");
        let mut found = Vec::new();
        match fs.entry_kind(&directory) {
            Ok(EntryKind::Directory) => sources(root, &directory, &["json"], &mut found, fs)?,
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", directory.display()));
            }
        }
        found.sort();
        return Ok(found);
    }
    if suite == Suite::Layers {
        let tree = root.join("tests/layers");
        let mut found = Vec::new();
        for layer in fs.children(&tree).context("listing tests/layers")? {
            if fs.entry_kind(&layer)? != EntryKind::Directory {
                continue;
            }
            let folder = layer.join(language);
            match fs.entry_kind(&folder) {
                Ok(EntryKind::Directory) => {
                    sources(root, &folder, &["java", "kt", "kts"], &mut found, fs)?;
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error).with_context(|| format!("reading {}", folder.display()));
                }
            }
        }
        found.sort();
        return Ok(found);
    }
    let prefix = format!("tests/{}/{language}/", suite.name());
    let all = selection::all_with(root, fs)?;
    Ok(all
        .into_iter()
        .filter(|path| path.starts_with(&prefix))
        .collect())
}

/// Exact fixture identities owed by the gold report of a full checkout.
///
/// # Errors
/// Reports an unreadable fixture tree.
pub fn gold_inventory(root: &Path) -> Result<BTreeMap<String, BTreeSet<String>>> {
    gold_inventory_with(root, &OsFiles)
}

/// Exact gold identities from the supplied filesystem.
///
/// # Errors
/// Returns an error when the gold fixture trees cannot be read.
pub fn gold_inventory_with(
    root: &Path,
    fs: &impl FileSystem,
) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let mut inventory = BTreeMap::<String, BTreeSet<String>>::new();
    for suite in Suite::ALL {
        for &language in suite.languages() {
            let ids: BTreeSet<_> = fixtures_with(root, suite, language, fs)?
                .into_iter()
                .map(|fixture| format!("{}:{language}:{fixture}", suite.name()))
                .collect();
            if ids.is_empty() {
                continue;
            }
            for division in [
                "all".to_owned(),
                format!("kind:{}", suite.name()),
                format!("language:{language}"),
            ] {
                inventory
                    .entry(division)
                    .or_default()
                    .extend(ids.iter().cloned());
            }
        }
    }
    Ok(inventory)
}

fn sources(
    root: &Path,
    folder: &Path,
    extensions: &[&str],
    found: &mut Vec<String>,
    fs: &impl FileSystem,
) -> Result<()> {
    let mut pending = vec![PathBuf::from(folder)];
    while let Some(path) = pending.pop() {
        match fs.entry_kind(&path)? {
            EntryKind::Directory => pending.extend(fs.children(&path)?),
            EntryKind::File
                if path
                    .extension()
                    .is_some_and(|ext| extensions.iter().any(|known| ext == *known)) =>
            {
                found.push(
                    path.strip_prefix(root)?
                        .iter()
                        .map(|part| part.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/"),
                );
            }
            _ => {}
        }
    }
    Ok(())
}

/// Workspace source inventory used by planning and by report reuse.
///
/// # Errors
/// Reports a malformed workspace graph or unavailable Git checkout
/// identity.
pub fn inventory(root: &Path, mode: Mode) -> Result<Plan> {
    let graph = WorkspaceGraph::load(root)?;
    inventory_with_graph(&graph, mode, checked_out(root)?)
}

fn inventory_with_graph(
    graph: &WorkspaceGraph,
    mode: Mode,
    (commit, tree): (String, String),
) -> Result<Plan> {
    let crates: BTreeMap<_, _> = graph
        .crate_dirs()
        .map(|(dir, name)| {
            let info = CrateInfo {
                dir: dir.to_owned(),
                test_crate: dir.starts_with("tests/crates/") || graph.test_crates.contains(name),
                analysis: graph.gold_crates.contains(name),
                test_dependencies: graph
                    .tested_dependency_closure(&BTreeSet::from([name.to_owned()]))?,
                integration_targets: graph
                    .integration_targets
                    .get(name)
                    .cloned()
                    .unwrap_or_default(),
            };
            Ok((name.to_owned(), info))
        })
        .collect::<Result<_>>()?;
    Ok(Plan {
        commit,
        tree,
        mode,
        jobs: Vec::new(),
        crates,
    })
}

/// The commit and tree that a plan describes.
///
/// # Errors
/// Reports a missing or malformed Git checkout identity.
pub fn checked_out(root: &Path) -> Result<(String, String)> {
    checked_out_with(|args| git_output(root, args))
}

fn git_output(root: &Path, args: &[&str]) -> std::io::Result<Output> {
    Command::new("git").args(args).current_dir(root).output()
}

fn checked_out_with(
    mut git: impl FnMut(&[&str]) -> std::io::Result<Output>,
) -> Result<(String, String)> {
    let output = git(&["rev-parse", "HEAD", "HEAD^{tree}"]).context("git can't name the commit")?;
    ensure!(
        output.status.success(),
        "git can't name the commit: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = String::from_utf8(output.stdout)?;
    let mut lines = output
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned);
    match (lines.next(), lines.next(), lines.next()) {
        (Some(commit), Some(tree), None) => Ok((commit, tree)),
        _ => anyhow::bail!("git can't name the commit"),
    }
}

/// Plan the required test jobs from the checked-out manifests and subject
/// configuration, before any test executable is built.
///
/// # Errors
/// Reports manifest, subject, Git, or fixture inventory errors.
pub fn from_workspace(root: &Path, mode: Mode) -> Result<Plan> {
    let extra = std::env::var(selection::EXTRA_VAR).unwrap_or_default();
    from_workspace_with(root, mode, &OsFiles, &extra, |args| git_output(root, args))
}

/// Plans from manifests, test-subject groups, fixture inventory, and Git outputs
/// acquired through explicit effects. The normal command uses this same plan.
///
/// # Errors
/// Reports manifest, subject, Git, or fixture inventory errors.
pub fn from_workspace_with(
    root: &Path,
    mode: Mode,
    fs: &impl FileSystem,
    extra: &str,
    mut git: impl FnMut(&[&str]) -> std::io::Result<Output>,
) -> Result<Plan> {
    let graph = WorkspaceGraph::load_with(root, fs)?.with_inputs_in(root, fs)?;
    let subjects = subjects::Subjects::read(root, fs)?;
    let all = subjects.configured_packages(&graph)?;
    validate_package_coverage(all.clone(), &graph)?;
    let (selected_names, selected_fixtures, layers, commands, edits) = match mode {
        Mode::Full => (
            all,
            selection::all_with(root, fs)?,
            true,
            true,
            EditScope::Full,
        ),
        Mode::Changed => {
            let (changed, available) = changed_files_with(Some("HEAD^1"), &mut git)?;
            let scope = ChangeScope::classify(&graph, changed, available);
            ensure!(scope.git_available, "git cannot tell what changed");
            if scope.run_all_crates {
                (
                    all,
                    selection::all_with(root, fs)?,
                    true,
                    true,
                    EditScope::Stated,
                )
            } else {
                let diff = rust_diff_with(root, Some("HEAD^1"), fs, &mut git);
                let selected = all
                    .intersection(&scope.pull_request_crates(&graph))
                    .cloned()
                    .collect();
                (
                    selected,
                    selection::select_with(root, &scope, &diff, extra, fs)?,
                    scope.run_layers,
                    scope.run_commands,
                    EditScope::Stated,
                )
            }
        }
    };
    let mut plan = inventory_with_graph(&graph, mode, checked_out_with(&mut git)?)?;
    let mut jobs: Vec<_> = subjects
        .planned_jobs(&graph, &selected_names)?
        .into_iter()
        .map(|crate_job| {
            let work = Work::Unit {
                crates: crate_job
                    .crates
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
            };
            let mut job = Job::new(crate_job.name, work, crate_job.tools);
            job.filter = crate_job.filter;
            job.partition = crate_job.partition;
            job
        })
        .collect();
    let mut covered_fixtures = BTreeSet::new();
    let gold_topics = subjects.gold_topics()?;
    for suite in Suite::ALL {
        for &language in suite.languages() {
            let chosen: Vec<_> = if suite == Suite::Commands {
                if commands {
                    fixtures_with(root, suite, language, fs)?
                } else {
                    Vec::new()
                }
            } else if suite == Suite::Layers {
                if layers {
                    fixtures_with(root, suite, language, fs)?
                } else {
                    Vec::new()
                }
            } else {
                let prefix = format!("tests/{}/{language}/", suite.name());
                selected_fixtures
                    .iter()
                    .filter(|path| path.starts_with(&prefix))
                    .cloned()
                    .collect()
            };
            if chosen.is_empty() {
                continue;
            }
            if matches!(suite, Suite::Diagnostics | Suite::Pipeline) {
                covered_fixtures.extend(chosen.iter().cloned());
            }
            let mut topics: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for path in chosen {
                let topic = if suite == Suite::Diagnostics {
                    subjects::topic_for(&gold_topics, &path)?.to_owned()
                } else {
                    suite.name().to_owned()
                };
                topics.entry(topic).or_default().push(path);
            }
            for (topic, fixtures) in topics {
                let work = Work::Gold {
                    suite,
                    language: language.to_owned(),
                    shard: 1,
                    shards: 1,
                };
                let language_label = if language == "java" { "Java" } else { "Kotlin" };
                let label = if suite == Suite::Commands {
                    subjects.command_gold_name()?.to_owned()
                } else if suite == Suite::Diagnostics {
                    format!("Gold diagnostics / {language_label}: {topic}")
                } else {
                    format!("Gold {} / {language_label}", suite.name())
                };
                let tools = if suite == Suite::Commands {
                    [TestTool::Jdk].into()
                } else {
                    [TestTool::Jdk, TestTool::Gold].into()
                };
                let mut job = Job::new(label, work, tools);
                job.gold_fixtures = fixtures;
                job.edits = edits.as_env().to_owned();
                jobs.push(job);
            }
        }
    }
    ensure!(
        covered_fixtures == selected_fixtures,
        "a selected gold fixture has no job"
    );
    plan.jobs = jobs;
    Ok(plan)
}
