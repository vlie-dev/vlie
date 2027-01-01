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

use super::TESTSUITE;
use super::inputs::Inputs;
use super::jobs::TestTool;
use super::jobs::split::{TestGroup, TestSplit};

/// The crates that turn a fixture into its gold.
const GOLD_RENDERERS: [&str; 2] = ["vlie-analysis", "vlie-gold"];

/// The tests of [`TESTSUITE`] that run the gold fixtures.
const GOLD_RUNNERS: [&str; 2] = ["diagnostics", "layers"];

/// What the graph needs of one package.
pub(super) struct Package {
    pub(super) name: String,
    /// The folder of the manifest from the workspace root, empty at the root.
    pub(super) dir: String,
    /// Every package it depends on, in a normal, test, or build dependency of
    /// any platform.
    pub(super) dependencies: Vec<String>,
    /// Those of [`Self::dependencies`] that not only its tests use.
    pub(super) library_dependencies: Vec<String>,
    /// The names of its integration tests.
    pub(super) test_targets: Vec<String>,
    pub(super) tests: TestNeeds,
}

/// The table `[package.metadata.vlie]` of a manifest.
#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(super) struct TestNeeds {
    /// What the crate's tests start besides the JDK and nextest.
    #[serde(default)]
    test_tools: Vec<TestTool>,
    /// A crate with the tools for tests, which the coverage of the product
    /// doesn't count.
    #[serde(default)]
    test_crate: bool,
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
        let mut package =
            Self::parse(dir, &text).with_context(|| format!("parsing {}", path.display()))?;
        let manifest: Table = toml::from_str(&text)?;
        let named: Vec<_> = manifest
            .get("test")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|test| Some(test.get("path")?.as_str()?.to_owned()))
            .collect();
        package.find_tests(&root.join(dir), &named)?;
        Ok(package)
    }

    /// Adds the tests that Cargo finds in `tests/` without an entry in the
    /// manifest: a file, or a folder with a `main.rs`. `named` are the paths
    /// that entries of the manifest give.
    fn find_tests(&mut self, dir: &Path, named: &[String]) -> Result<()> {
        let tests = dir.join("tests");
        if !tests.is_dir() {
            return Ok(());
        }
        let entries =
            std::fs::read_dir(&tests).with_context(|| format!("listing {}", tests.display()))?;
        for entry in entries {
            let path = entry?.path();
            let main = path.join("main.rs");
            let (source, stem) = if main.is_file() {
                (main, path.file_name())
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                (path.clone(), path.file_stem())
            } else {
                continue;
            };
            if let Some(name) = stem.and_then(|name| name.to_str())
                && self.test_targets.iter().all(|known| known != name)
                && !named.iter().any(|named| dir.join(named) == source)
            {
                self.test_targets.push(name.to_owned());
            }
        }
        self.test_targets.sort_unstable();
        Ok(())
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
        let tables: Vec<&Table> = std::iter::once(&manifest).chain(platforms).collect();
        let dependencies = |kind: &str| -> Vec<String> {
            tables
                .iter()
                .filter_map(|table| table.get(kind)?.as_table())
                .flatten()
                .map(|(key, value)| {
                    let renamed = value.get("package").and_then(Value::as_str);
                    renamed.unwrap_or(key).to_owned()
                })
                .collect()
        };
        let mut library_dependencies = dependencies("dependencies");
        library_dependencies.extend(dependencies("build-dependencies"));
        let mut all_dependencies = library_dependencies.clone();
        all_dependencies.extend(dependencies("dev-dependencies"));
        let test_targets = manifest
            .get("test")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|test| Some(test.get("name")?.as_str()?.to_owned()))
            .collect();
        Ok(Self {
            name: name.context("the package has no name")?.to_owned(),
            dir: dir.to_owned(),
            dependencies: all_dependencies,
            library_dependencies,
            test_targets,
            tests,
        })
    }
}

/// Workspace dependency graph used to map changed files to crates and
/// transitive reverse dependencies.
pub struct WorkspaceGraph {
    /// `(relative_dir_prefix, package_name)` sorted longest-prefix first.
    pub(super) crate_dirs: Vec<(String, String)>,
    /// `dep_name -> set of direct dependent workspace crate names`.
    reverse_deps: BTreeMap<String, BTreeSet<String>>,
    /// All workspace package names.
    pub all_packages: BTreeSet<String>,
    /// The tools each package's tests start, for those that name any.
    pub test_tools: BTreeMap<String, Vec<TestTool>>,
    /// The programs of other packages each package's tests start, for those
    /// that name any.
    pub(super) test_binaries: BTreeMap<String, Vec<String>>,
    /// How the tests of a package are spread over several jobs, for those whose
    /// tests are.
    pub(super) test_splits: BTreeMap<String, TestSplit>,
    /// The packages whose code the gold runners render a fixture with.
    pub gold_crates: BTreeSet<String>,
    /// The integration tests of [`TESTSUITE`] besides [`GOLD_RUNNERS`].
    pub(super) testsuite_tests: Vec<String>,
    /// The packages that their manifest names as `test-crate`.
    pub test_crates: BTreeSet<String>,
    /// The integration test targets of each package that has some, besides
    /// [`GOLD_RUNNERS`].
    pub integration_targets: BTreeMap<String, Vec<String>>,
    /// What each package reads outside its own directory. Empty until
    /// [`Self::with_inputs`].
    pub(super) inputs: Inputs,
}

impl WorkspaceGraph {
    /// Reads the manifests alone.
    pub fn load(root: &Path) -> Result<Self> {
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

    /// Adds the files that each package's sources name.
    pub fn with_inputs(mut self, root: &Path) -> Result<Self> {
        self.inputs = Inputs::scan(root, &self.crate_dirs)?;
        Ok(self)
    }

    pub(super) fn new(packages: Vec<Package>) -> Self {
        let all_packages: BTreeSet<String> = packages.iter().map(|p| p.name.clone()).collect();
        let mut crate_dirs = Vec::new();
        let mut reverse_deps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut test_tools = BTreeMap::new();
        let mut test_binaries = BTreeMap::new();
        let mut test_splits = BTreeMap::new();
        let mut testsuite_tests = Vec::new();
        let mut library_dependencies = BTreeMap::new();
        let mut test_crates = BTreeSet::new();
        let mut integration_targets = BTreeMap::new();

        for package in packages {
            if package.tests.test_crate {
                test_crates.insert(package.name.clone());
            }
            let gold_runners: &[&str] = if package.name == TESTSUITE {
                &GOLD_RUNNERS
            } else {
                &[]
            };
            let integration: Vec<_> = package
                .test_targets
                .iter()
                .filter(|name| !gold_runners.contains(&name.as_str()))
                .cloned()
                .collect();
            if !integration.is_empty() {
                integration_targets.insert(package.name.clone(), integration);
            }
            if package.name == TESTSUITE {
                testsuite_tests = package.test_targets;
                testsuite_tests.retain(|name| !GOLD_RUNNERS.contains(&name.as_str()));
            }
            library_dependencies.insert(package.name.clone(), package.library_dependencies);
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
        let mut gold_crates = BTreeSet::new();
        let mut pending: Vec<String> = GOLD_RENDERERS.map(str::to_owned).into();
        while let Some(krate) = pending.pop() {
            if all_packages.contains(&krate) && gold_crates.insert(krate.clone()) {
                let dependencies = library_dependencies.get(&krate).into_iter().flatten();
                pending.extend(dependencies.cloned());
            }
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
            gold_crates,
            testsuite_tests,
            test_crates,
            integration_targets,
            inputs: Inputs::default(),
        }
    }

    /// The folder from the workspace root and the name of every package.
    pub fn crate_dirs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.crate_dirs
            .iter()
            .map(|(dir, name)| (dir.as_str(), name.as_str()))
    }

    /// Map a workspace-relative path to its owning crate, if it belongs to one.
    pub(super) fn crate_for_path(&self, rel_path: &str) -> Option<&str> {
        if rel_path == "build.rs"
            || ["src/", "tests/it/", "skills/", "tests/fixtures/skills/"]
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

    /// The package `name`, which depends on `dependencies`.
    pub(in super::super) fn package(name: &str, dependencies: &[&str]) -> Package {
        let dependencies: Vec<_> = dependencies.iter().map(|d| (*d).to_owned()).collect();
        Package {
            name: name.to_owned(),
            dir: match name {
                "vlie" => String::new(),
                "vlie-core" | "vlie-config" | "vlie-diagnostics" | "vlie-ipc" | "vlie-store" => {
                    format!("crates/base/{name}")
                }
                "vlie-parser" | "vlie-formatter" | "vlie-syntax-kind" => {
                    format!("crates/syntax/{name}")
                }
                "vlie-ext-abi" | "vlie-ext-wasm" | "vlie-ext-starlark" | "vlie-script" => {
                    format!("crates/ext/{name}")
                }
                "vlie-def" | "vlie-stubs" => format!("crates/frontend/{name}"),
                "vlie-project" | "vlie-workspace" => format!("crates/workspace/{name}"),
                "vlie-service" => format!("crates/ide/{name}"),
                "vlie-lsp" | "vlied" => format!("crates/app/{name}"),
                "vlie-xtask" => format!("crates/tools/{name}"),
                "vlie-gold" | "vlie-testsuite" | "vlie-test-support" => {
                    format!("tests/crates/{name}")
                }
                _ => format!("crates/{name}"),
            },
            library_dependencies: dependencies.clone(),
            dependencies,
            test_targets: Vec::new(),
            tests: TestNeeds::default(),
        }
    }

    /// A small workspace with the dependencies `scope`'s tests need.
    pub(in super::super) fn sample_graph() -> WorkspaceGraph {
        WorkspaceGraph::new(vec![
            package("vlie", &[]),
            package("vlie-script", &[]),
            package("vlie-core", &[]),
            package("vlie-ext-abi", &["vlie-core"]),
            package("vlie-ext-wasm", &["vlie-ext-abi"]),
            package("vlie-diagnostics", &["vlie-core"]),
            package("vlie-parser", &["vlie-diagnostics"]),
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
        let mut library = package.library_dependencies;
        library.sort_unstable();
        assert_eq!(library, ["build", "normal", "renamed", "unix"]);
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
    fn the_tests_of_a_package_are_named_or_found() {
        let root = tempfile::tempdir().expect("a scratch directory");
        let tests = root.path().join("tests");
        std::fs::create_dir_all(tests.join("it")).expect("a directory");
        std::fs::create_dir_all(tests.join("nested")).expect("a directory");
        for file in [
            "counts.rs",
            "layers.rs",
            "it/main.rs",
            "nested/main.rs",
            "notes.txt",
        ] {
            std::fs::write(tests.join(file), "").expect("a file");
        }
        let manifest = r#"
[package]
name = "a"
[[test]]
name = "layers"
harness = false
[[test]]
name = "meta"
path = "tests/it/main.rs"
"#;
        std::fs::write(root.path().join("Cargo.toml"), manifest).expect("a manifest");
        let package = Package::read(root.path(), "").expect("a package");
        assert_eq!(package.test_targets, ["counts", "layers", "meta", "nested"]);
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
