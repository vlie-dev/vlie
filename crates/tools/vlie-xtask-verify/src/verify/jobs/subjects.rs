// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Stable subject groups for the required test run and its coverage.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use super::split::CrateJob;
use super::{TestList, TestTool};
use crate::verify::graph::WorkspaceGraph;

#[derive(Deserialize)]
struct Config {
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

fn configuration(root: &Path) -> Result<Config> {
    let path = root.join(".config/test-jobs.toml");
    toml::from_str(
        &std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?,
    )
    .context("reading the test subject groups")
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
                        format!("test(/^{prefix}[^:]*::/)")
                    } else {
                        format!("test(/^{module}::/)")
                    }
                })
                .collect();
            filters.push(format!("(binary(=it) and ({}))", tests.join(" or ")));
        }
        filters.join(" or ")
    }
}

fn validated_configuration(root: &Path, graph: &WorkspaceGraph) -> Result<Config> {
    let config = configuration(root)?;
    let mut names = BTreeSet::new();
    for group in &config.group {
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
        for package in group.packages.iter().chain(group.package.iter()) {
            ensure!(
                graph.all_packages.contains(package),
                "{} names a missing crate {package}",
                group.name
            );
        }
    }
    for (dir, package) in graph.crate_dirs() {
        if dir.starts_with("tests/crates/") || graph.integration_targets.contains_key(package) {
            ensure!(
                config.group.iter().any(|group| group.owns_package(package)),
                "{package} has no test subject"
            );
        }
    }
    Ok(config)
}

/// The statically named packages that have a unit-test subject.
pub fn configured_packages(root: &Path, graph: &WorkspaceGraph) -> Result<BTreeSet<String>> {
    let config = validated_configuration(root, graph)?;
    Ok(config
        .group
        .into_iter()
        .flat_map(|group| group.packages.into_iter().chain(group.package))
        .collect())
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

/// Plan subject jobs from the manifest and subject configuration alone.
/// Each job checks its actual test inventory when it builds its packages.
pub fn planned_jobs(
    root: &Path,
    graph: &WorkspaceGraph,
    selected: &BTreeSet<String>,
) -> Result<Vec<CrateJob>> {
    let config = validated_configuration(root, graph)?;
    Ok(config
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

/// Check every runnable test against the configured subject groups, returning
/// exact test IDs for the selected packages. The inventory can be local to
/// one job; every subject of each listed package still participates.
pub fn jobs(
    root: &Path,
    list: &TestList,
    graph: &WorkspaceGraph,
    selected: &BTreeSet<String>,
) -> Result<Vec<CrateJob>> {
    let config = validated_configuration(root, graph)?;
    let mut packages: BTreeMap<&str, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for (package, id, test) in list.runnable_tests() {
        let target = id.split_once("::").map_or(id, |(_, target)| target);
        let owners: Vec<_> = config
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
    for group in &config.group {
        let Some(packages) = packages.remove(group.name.as_str()) else {
            continue;
        };
        jobs.push(job(group, graph, packages));
    }
    Ok(jobs)
}

/// The named subjects of all diagnostic topics.
pub fn gold_topics(root: &Path) -> Result<BTreeMap<u32, String>> {
    let mut topics = BTreeMap::new();
    for topic in configuration(root)?.gold {
        for number in topic.diagnostics {
            ensure!(
                topics.insert(number, topic.name.clone()).is_none(),
                "diagnostic topic {number} has several subjects"
            );
        }
    }
    Ok(topics)
}

/// Which named diagnostic subject a fixture directory belongs to.
pub fn topic_for<'a>(topics: &'a BTreeMap<u32, String>, path: &str) -> Result<&'a str> {
    let number: u32 = path
        .split('/')
        .nth(3)
        .and_then(|topic| topic.split('-').next())
        .context("fixture has no diagnostic topic")?
        .parse()?;
    topics
        .get(&number)
        .map(String::as_str)
        .with_context(|| format!("{path} has no gold subject"))
}

pub fn gold_topic(root: &Path, path: &str) -> Result<String> {
    Ok(topic_for(&gold_topics(root)?, path)?.to_owned())
}
