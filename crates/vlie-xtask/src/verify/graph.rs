// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The crates of the workspace and their dependencies on each other, read
//! from their manifests. Cargo isn't asked, so a CI job can select its checks
//! before a toolchain is installed.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroUsize;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;
use toml::{Table, Value};

use super::jobs::TestTool;
use super::jobs::split::{TestGroup, TestSplit};

/// What the graph needs of one package.
pub(super) struct Package {
    pub(super) name: String,
    /// The folder of the manifest from the workspace root, empty at the root.
    pub(super) dir: String,
    /// Every package it depends on, in a normal, test, or build dependency of
    /// any platform.
    pub(super) dependencies: Vec<String>,
    pub(super) tests: TestNeeds,
}

/// The table `[package.metadata.vlie]` of a manifest.
#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(super) struct TestNeeds {
    /// What the crate's tests start besides the JDK and nextest.
    #[serde(default)]
    test_tools: Vec<TestTool>,
    /// The programs of other workspace crates that the crate's tests start.
    #[serde(default)]
    test_binaries: Vec<String>,
    /// How many jobs share the crate's tests, if one isn't enough.
    test_jobs: Option<NonZeroUsize>,
    /// Tests that run in a job of their own, apart from the others.
    test_group: Option<TestGroup>,
}

impl TestNeeds {
    /// How the tests are spread over several jobs, if they are.
    fn split(&self) -> Option<TestSplit> {
        if self.test_jobs.is_none() && self.test_group.is_none() {
            return None;
        }
        Some(TestSplit {
            jobs: self.test_jobs.unwrap_or(NonZeroUsize::MIN),
            tools: self.test_tools.clone(),
            group: self.test_group.clone(),
        })
    }

    /// What any test of the crate starts.
    fn all_tools(&self) -> Vec<TestTool> {
        let group = self.test_group.iter().flat_map(|group| &group.test_tools);
        let tools: BTreeSet<_> = self.test_tools.iter().chain(group).copied().collect();
        tools.into_iter().collect()
    }
}

#[derive(Deserialize)]
struct Root {
    workspace: Members,
}

#[derive(Deserialize)]
struct Members {
    members: Vec<String>,
}

impl Package {
    fn read(root: &Path, dir: &str) -> Result<Self> {
        let path = root.join(dir).join("Cargo.toml");
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        Self::parse(dir, &text).with_context(|| format!("parsing {}", path.display()))
    }

    fn parse(dir: &str, manifest: &str) -> Result<Self> {
        let manifest: Table = toml::from_str(manifest)?;
        let package = &manifest.get("package").context("no [package]")?;
        let name = package.get("name").and_then(Value::as_str);
        let needs = package
            .get("metadata")
            .and_then(|metadata| metadata.get("vlie"));
        let tests = match needs {
            Some(needs) => needs.clone().try_into()?,
            None => TestNeeds::default(),
        };
        let platforms = manifest
            .get("target")
            .and_then(Value::as_table)
            .into_iter()
            .flat_map(|targets| targets.values().filter_map(Value::as_table));
        let dependencies = std::iter::once(&manifest)
            .chain(platforms)
            .flat_map(|table| {
                ["dependencies", "dev-dependencies", "build-dependencies"]
                    .into_iter()
                    .filter_map(|kind| table.get(kind)?.as_table())
            })
            .flatten()
            .map(|(key, value)| {
                let renamed = value.get("package").and_then(Value::as_str);
                renamed.unwrap_or(key).to_owned()
            })
            .collect();
        Ok(Self {
            name: name.context("the package has no name")?.to_owned(),
            dir: dir.to_owned(),
            dependencies,
            tests,
        })
    }
}

/// Workspace dependency graph used to map changed files to crates and
/// transitive reverse dependencies.
pub(crate) struct WorkspaceGraph {
    /// `(relative_dir_prefix, package_name)` sorted longest-prefix first.
    crate_dirs: Vec<(String, String)>,
    /// `dep_name -> set of direct dependent workspace crate names`.
    reverse_deps: BTreeMap<String, BTreeSet<String>>,
    /// All workspace package names.
    pub(super) all_packages: BTreeSet<String>,
    /// The tools each package's tests start, for those that name any.
    pub(super) test_tools: BTreeMap<String, Vec<TestTool>>,
    /// The programs of other packages each package's tests start, for those
    /// that name any.
    pub(super) test_binaries: BTreeMap<String, Vec<String>>,
    /// How the tests of a package are spread over several jobs, for those whose
    /// tests are.
    pub(super) test_splits: BTreeMap<String, TestSplit>,
}

impl WorkspaceGraph {
    pub(crate) fn load(root: &Path) -> Result<Self> {
        let path = root.join("Cargo.toml");
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let workspace: Root =
            toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        let packages = std::iter::once("")
            .chain(workspace.workspace.members.iter().map(String::as_str))
            .map(|dir| Package::read(root, dir))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self::new(packages))
    }

    pub(super) fn new(packages: Vec<Package>) -> Self {
        let all_packages: BTreeSet<String> = packages.iter().map(|p| p.name.clone()).collect();
        let mut crate_dirs = Vec::new();
        let mut reverse_deps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut test_tools = BTreeMap::new();
        let mut test_binaries = BTreeMap::new();
        let mut test_splits = BTreeMap::new();

        for package in packages {
            let tools = package.tests.all_tools();
            if !tools.is_empty() {
                test_tools.insert(package.name.clone(), tools);
            }
            if let Some(split) = package.tests.split() {
                test_splits.insert(package.name.clone(), split);
            }
            if !package.tests.test_binaries.is_empty() {
                test_binaries.insert(package.name.clone(), package.tests.test_binaries);
            }
            for dependency in package.dependencies {
                if all_packages.contains(&dependency) {
                    let dependents = reverse_deps.entry(dependency).or_default();
                    dependents.insert(package.name.clone());
                }
            }
            crate_dirs.push((package.dir, package.name));
        }
        // Match nested `crates/<name>` before the root crate `""`.
        crate_dirs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        Self {
            crate_dirs,
            reverse_deps,
            all_packages,
            test_tools,
            test_splits,
            test_binaries,
        }
    }

    /// Map a workspace-relative path to its owning crate, if it belongs to one.
    pub(super) fn crate_for_path(&self, rel_path: &str) -> Option<&str> {
        if ["src/", "tests/it/", "skills/", "tests/fixtures/skills/"]
            .iter()
            .any(|prefix| rel_path.starts_with(prefix))
        {
            return self.all_packages.contains("vlie").then_some("vlie");
        }
        for (prefix, package) in &self.crate_dirs {
            if prefix.is_empty() {
                continue;
            }
            if rel_path == prefix || rel_path.starts_with(&format!("{prefix}/")) {
                return Some(package.as_str());
            }
        }
        None
    }

    /// The crates that name one of `crates` in their own manifest.
    pub(super) fn direct_dependents(&self, crates: &BTreeSet<String>) -> BTreeSet<String> {
        crates
            .iter()
            .filter_map(|krate| self.reverse_deps.get(krate))
            .flatten()
            .cloned()
            .collect()
    }

    /// Transitive closure of `seeds` plus every workspace crate that depends on
    /// them directly or indirectly.
    pub(super) fn reverse_closure(&self, seeds: &BTreeSet<String>) -> BTreeSet<String> {
        let mut visited = BTreeSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        for seed in seeds {
            if self.all_packages.contains(seed) && visited.insert(seed.clone()) {
                queue.push_back(seed.clone());
            }
        }
        while let Some(package) = queue.pop_front() {
            for dependent in self.reverse_deps.get(&package).into_iter().flatten() {
                if visited.insert(dependent.clone()) {
                    queue.push_back(dependent.clone());
                }
            }
        }
        visited
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A small workspace with the dependencies `scope`'s tests need.
    pub(in super::super) fn sample_graph() -> WorkspaceGraph {
        let package = |name: &str, dependencies: &[&str]| Package {
            name: name.to_owned(),
            dir: match name {
                "vlie" => String::new(),
                _ => format!("crates/{name}"),
            },
            dependencies: dependencies.iter().map(|d| (*d).to_owned()).collect(),
            tests: TestNeeds::default(),
        };
        WorkspaceGraph::new(vec![
            package("vlie", &[]),
            package("vlie-script", &[]),
            package("vlie-ext-abi", &[]),
            package("vlie-wasm", &["vlie-ext-abi"]),
            package("vlie-common", &[]),
            package("vlie-parser", &["vlie-common"]),
            package("vlie-def", &["vlie-parser"]),
            package("vlie-lsp", &["vlie-def"]),
            Package {
                tests: TestNeeds {
                    test_tools: vec![TestTool::Bazel],
                    ..TestNeeds::default()
                },
                ..package("vlie-project", &["vlie-parser"])
            },
            package("vlie-xtask", &[]),
        ])
    }

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn computes_direct_and_transitive_reverse_dependencies() {
        let graph = sample_graph();
        let seeds = names(&["vlie-parser"]);
        assert_eq!(
            graph.reverse_closure(&seeds),
            names(&["vlie-parser", "vlie-def", "vlie-lsp", "vlie-project"])
        );
        assert_eq!(
            graph.direct_dependents(&seeds),
            names(&["vlie-def", "vlie-project"])
        );
    }

    #[test]
    fn reads_every_kind_of_dependency_of_a_manifest() {
        let package = Package::parse(
            "crates/a",
            r#"
[package]
name = "a"
[package.metadata.vlie]
test-tools = ["gradle", "jdk-11"]
test-binaries = ["vlie"]
[dependencies]
normal = { workspace = true }
alias = { package = "renamed", path = "../renamed" }
[dev-dependencies]
dev = "1"
[build-dependencies]
build = "1"
[target.'cfg(unix)'.dependencies]
unix = "1"
[target.'cfg(windows)'.dev-dependencies]
windows = "1"
"#,
        )
        .expect("a package");
        let mut dependencies = package.dependencies;
        dependencies.sort_unstable();
        assert_eq!(
            dependencies,
            ["build", "dev", "normal", "renamed", "unix", "windows"]
        );
        assert_eq!(
            package.tests.test_tools,
            [TestTool::Gradle, TestTool::Jdk11]
        );
        assert_eq!(package.tests.test_binaries, ["vlie"]);
        assert_eq!(package.tests.split(), None);
        let unknown = "[package]\nname = \"a\"\n[package.metadata.vlie]\ntools = []\n";
        assert!(Package::parse("", unknown).is_err());
    }

    #[test]
    fn a_group_of_tests_has_tools_of_its_own() {
        let manifest = r#"
[package]
name = "a"
[package.metadata.vlie]
test-tools = ["gradle", "jdk"]
test-jobs = 2
[package.metadata.vlie.test-group]
name = "Bazel"
filter = "test(/bazel/)"
test-tools = ["bazel", "jdk"]
"#;
        let package = Package::parse("crates/a", manifest).expect("a package");
        assert_eq!(
            package.tests.all_tools(),
            [TestTool::Bazel, TestTool::Gradle, TestTool::Jdk]
        );
        let split = package.tests.split().expect("several jobs");
        assert_eq!(split.jobs.get(), 2);
        assert_eq!(split.tools, [TestTool::Gradle, TestTool::Jdk]);
        let none = manifest.replace("test-jobs = 2", "test-jobs = 0");
        assert!(Package::parse("crates/a", &none).is_err());
    }
}
