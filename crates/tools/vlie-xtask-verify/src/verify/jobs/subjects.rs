// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Stable subject groups for the required test run and its coverage.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};

use super::split::CrateJob;
use super::{TestList, TestTool};
use crate::verify::graph::WorkspaceGraph;

#[derive(Deserialize)]
pub struct Subjects {
    command_gold: Option<String>,
    group: Vec<Group>,
    gold: Vec<GoldTopic>,
}

#[derive(Deserialize)]
struct Group {
    name: String,
    #[serde(default)]
    packages: Vec<String>,
    package: Option<String>,
    #[serde(default)]
    modules: Vec<String>,
    #[serde(default)]
    targets: Vec<String>,
    tools: Option<BTreeSet<TestTool>>,
}

#[derive(Deserialize)]
struct GoldTopic {
    name: String,
    diagnostics: Vec<u32>,
}

impl Subjects {
    /// Reads the stable subject definitions from the checkout.
    ///
    /// # Errors
    /// Reports an unreadable or malformed subject configuration.
    pub fn read(root: &Path, fs: &impl ReadFileSystem) -> Result<Self> {
        let path = root.join(".config/test-jobs.toml");
        let source = fs
            .read_text(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&source).context("reading the test subject groups")
    }
}

impl Group {
    fn owns_package(&self, package: &str) -> bool {
        self.packages.iter().any(|name| name == package) || self.package.as_deref() == Some(package)
    }

    fn includes(&self, package: &str, target: &str, test: &str) -> bool {
        if self.packages.iter().any(|name| name == package) {
            return true;
        }
        if self.package.as_deref() != Some(package) {
            return false;
        }
        if self.targets.iter().any(|name| name == target) {
            return true;
        }
        if target != "it" {
            return false;
        }
        let module = test.split_once("::").map_or("@root", |(module, _)| module);
        self.modules
            .iter()
            .any(|pattern| match pattern.strip_suffix('*') {
                Some(prefix) => module.starts_with(prefix),
                None => module == pattern,
            })
    }

    fn filter(&self) -> String {
        if self.package.is_none() {
            return String::new();
        }
        let mut filters: Vec<_> = self
            .targets
            .iter()
            .map(|name| format!("binary(={name})"))
            .collect();
        if !self.modules.is_empty() {
            let tests: Vec<_> = self
                .modules
                .iter()
                .map(|module| {
                    if module == "@root" {
                        "test(/^[^:]+$/)".to_owned()
                    } else if let Some(prefix) = module.strip_suffix('*') {
                        format!("test(/^{}[^:]*::/)", regex::escape(prefix))
                    } else {
                        format!("test(/^{}::/)", regex::escape(module))
                    }
                })
                .collect();
            filters.push(format!("(binary(=it) and ({}))", tests.join(" or ")));
        }
        filters.join(" or ")
    }
}

impl Subjects {
    fn validate(&self, graph: &WorkspaceGraph) -> Result<()> {
        let mut names = BTreeSet::new();
        if let Some(name) = &self.command_gold {
            ensure!(!name.is_empty(), "empty command gold job name");
            names.insert(name.as_str());
        }
        let mut whole = BTreeSet::new();
        let mut split = BTreeSet::new();
        for group in &self.group {
            ensure!(
                names.insert(group.name.as_str()),
                "duplicate job name {}",
                group.name
            );
            ensure!(
                group.package.is_some() != !group.packages.is_empty(),
                "{} must name whole packages or one split package",
                group.name
            );
            ensure!(
                group.package.is_none() == (group.modules.is_empty() && group.targets.is_empty()),
                "{} has invalid split selectors",
                group.name
            );
            if let Some(package) = &group.package {
                split.insert(package);
            }
            for package in &group.packages {
                ensure!(
                    whole.insert(package),
                    "{package} has several whole-package subjects"
                );
            }
            for package in group.packages.iter().chain(group.package.iter()) {
                ensure!(
                    graph.all_packages.contains(package),
                    "{} names a missing crate {package}",
                    group.name
                );
            }
        }
        ensure!(
            whole.is_disjoint(&split),
            "a package has both whole and split subjects"
        );
        for (dir, package) in graph.crate_dirs() {
            // A shared test-tool library (`test-crate = true`) without its own
            // integration targets is exempt only when its companion `<package>-tests`
            // crate exists and is owned by a configured test subject.
            let companion = format!("{package}-tests");
            let covered_by_companion = graph.test_crates.contains(package)
                && !graph.integration_targets.contains_key(package)
                && graph.all_packages.contains(&companion)
                && self
                    .group
                    .iter()
                    .any(|group| group.owns_package(&companion));
            if (dir.starts_with("tests/crates/") && !covered_by_companion)
                || graph.integration_targets.contains_key(package)
            {
                ensure!(
                    self.group.iter().any(|group| group.owns_package(package)),
                    "{package} has no test subject"
                );
            }
        }
        Ok(())
    }

    /// The statically named packages that have a unit-test subject.
    ///
    /// # Errors
    /// Reports invalid subjects or workspace package ownership.
    pub fn configured_packages(&self, graph: &WorkspaceGraph) -> Result<BTreeSet<String>> {
        self.validate(graph)?;
        Ok(self
            .group
            .iter()
            .flat_map(|group| group.packages.iter().chain(group.package.iter()))
            .cloned()
            .collect())
    }
}

fn job(
    group: &Group,
    graph: &WorkspaceGraph,
    packages: BTreeMap<String, BTreeSet<String>>,
) -> CrateJob {
    let tools = group.tools.clone().unwrap_or_else(|| {
        packages
            .keys()
            .flat_map(|package| graph.test_tools.get(package).into_iter().flatten().copied())
            .collect()
    });
    let named = |pin: fn(TestTool) -> Option<&'static str>| {
        tools
            .iter()
            .filter_map(|tool| pin(*tool))
            .collect::<Vec<_>>()
            .join(" ")
    };
    CrateJob {
        name: group.name.clone(),
        crates: packages.keys().cloned().collect::<Vec<_>>().join(" "),
        mise: named(TestTool::mise),
        sync: named(TestTool::sync_toolchain),
        tools,
        filter: group.filter(),
        partition: String::new(),
        test_ids: packages,
    }
}

impl Subjects {
    /// Plans configured subjects before tests are built.
    ///
    /// # Errors
    /// Reports invalid subjects or workspace package ownership.
    pub fn planned_jobs(
        &self,
        graph: &WorkspaceGraph,
        selected: &BTreeSet<String>,
    ) -> Result<Vec<CrateJob>> {
        self.validate(graph)?;
        Ok(self
            .group
            .iter()
            .filter_map(|group| {
                let packages: BTreeMap<_, _> = selected
                    .iter()
                    .filter(|package| group.owns_package(package))
                    .cloned()
                    .map(|package| (package, BTreeSet::new()))
                    .collect();
                (!packages.is_empty()).then(|| job(group, graph, packages))
            })
            .collect())
    }
}

/// Check every runnable test against the configured subject groups, returning
/// exact test IDs for the selected packages. The inventory can be local to
/// one job; every subject of each listed package still participates.
///
/// # Errors
/// Reports invalid subjects or runnable tests without exactly one
/// owner.
pub fn jobs(
    root: &Path,
    list: &TestList,
    graph: &WorkspaceGraph,
    selected: &BTreeSet<String>,
) -> Result<Vec<CrateJob>> {
    Subjects::read(root, &OsFiles)?.jobs(list, graph, selected)
}

impl Subjects {
    /// Checks exact test ownership in the supplied test inventory.
    ///
    /// # Errors
    /// Reports invalid subjects or runnable tests without exactly one
    /// owner.
    pub fn jobs(
        &self,
        list: &TestList,
        graph: &WorkspaceGraph,
        selected: &BTreeSet<String>,
    ) -> Result<Vec<CrateJob>> {
        self.validate(graph)?;
        let mut packages: BTreeMap<&str, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
        for (package, id, test) in list.runnable_tests() {
            let target = id.split_once("::").map_or(id, |(_, target)| target);
            let owners: Vec<_> = self
                .group
                .iter()
                .filter(|group| group.includes(package, target, test))
                .collect();
            ensure!(
                owners.len() == 1,
                "{id} {test} is in {} subject groups: {:?}",
                owners.len(),
                owners.iter().map(|group| &group.name).collect::<Vec<_>>()
            );
            if selected.contains(package) {
                packages
                    .entry(&owners[0].name)
                    .or_default()
                    .entry(package.to_owned())
                    .or_default()
                    .insert(format!("{id}::{test}"));
            }
        }
        let mut jobs = Vec::new();
        for group in &self.group {
            let Some(packages) = packages.remove(group.name.as_str()) else {
                continue;
            };
            jobs.push(job(group, graph, packages));
        }
        Ok(jobs)
    }
}

/// The named subjects of all diagnostic topics.
///
/// # Errors
/// Reports invalid or overlapping diagnostic subject definitions.
pub fn gold_topics(root: &Path) -> Result<BTreeMap<u32, String>> {
    Subjects::read(root, &OsFiles)?.gold_topics()
}

impl Subjects {
    /// The named subjects of all diagnostic topics.
    ///
    /// # Errors
    /// Reports invalid or overlapping diagnostic subject definitions.
    pub fn gold_topics(&self) -> Result<BTreeMap<u32, String>> {
        let mut topics = BTreeMap::new();
        for topic in &self.gold {
            for &number in &topic.diagnostics {
                ensure!(
                    topics.insert(number, topic.name.clone()).is_none(),
                    "diagnostic topic {number} has several subjects"
                );
            }
        }
        Ok(topics)
    }
}

/// Which named diagnostic subject a fixture directory belongs to.
///
/// # Errors
/// Reports an invalid fixture path or missing diagnostic subject.
pub fn topic_for<'a>(topics: &'a BTreeMap<u32, String>, path: &str) -> Result<&'a str> {
    let path_topic = path
        .strip_prefix("tests/diagnostics/java/")
        .or_else(|| path.strip_prefix("tests/diagnostics/kotlin/"))
        .context("fixture has no diagnostic topic")?;
    let number: u32 = path_topic
        .split('/')
        .next()
        .and_then(|topic| topic.split('-').next())
        .context("fixture has no diagnostic topic")?
        .parse()?;
    topics
        .get(&number)
        .map(String::as_str)
        .with_context(|| format!("{path} has no gold subject"))
}

///
/// # Errors
/// Reports invalid configuration or a fixture without a diagnostic
/// subject.
pub fn gold_topic(root: &Path, path: &str) -> Result<String> {
    Ok(topic_for(&gold_topics(root)?, path)?.to_owned())
}

impl Subjects {
    /// The subject for the language-independent command-line gold fixtures.
    ///
    /// # Errors
    /// Reports an absent command gold subject.
    pub fn command_gold_name(&self) -> Result<&str> {
        self.command_gold
            .as_deref()
            .context("command fixtures have no gold subject")
    }
}

/// The subject for the language-independent command-line gold fixtures.
///
/// # Errors
/// Reports an unreadable configuration or an absent command gold subject.
pub fn command_gold_name(root: &Path) -> Result<String> {
    Ok(Subjects::read(root, &OsFiles)?
        .command_gold_name()?
        .to_owned())
}
