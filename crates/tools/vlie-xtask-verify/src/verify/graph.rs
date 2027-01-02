// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The crates of the workspace and their dependencies on each other, read
//! from their manifests. Cargo isn't asked, so a CI job can select its checks
//! before a toolchain is installed.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use toml::{Table, Value};

use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem, effects::FileSystem};

use super::TESTSUITE;
use super::inputs::Inputs;
use super::jobs::TestTool;

/// The crates that turn a fixture into its gold.
const GOLD_RENDERERS: [&str; 2] = ["vlie-analysis", "vlie-gold"];

/// The tests of [`TESTSUITE`] that run the gold fixtures.
const GOLD_RUNNERS: [&str; 3] = ["diagnostics", "layers", "commands"];

/// What the graph needs of one package.
pub struct Package {
    pub name: String,
    /// The folder of the manifest from the workspace root, empty at the root.
    pub dir: String,
    /// Every package it depends on, in a normal, test, or build dependency of
    /// any platform.
    pub dependencies: Vec<String>,
    /// Those of [`Self::dependencies`] that not only its tests use.
    pub library_dependencies: Vec<String>,
    /// The names of its integration tests.
    pub test_targets: Vec<String>,
    /// The executable targets it owns.
    pub binary_targets: Vec<String>,
    pub tests: TestNeeds,
}

/// The table `[package.metadata.vlie]` of a manifest.
#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TestNeeds {
    /// What the crate's tests start besides the JDK and nextest.
    #[serde(default)]
    pub test_tools: Vec<TestTool>,
    /// A crate with the tools for tests, which the coverage of the product
    /// doesn't count.
    #[serde(default)]
    pub test_crate: bool,
    /// The programs of other workspace crates that the crate's tests start.
    #[serde(default)]
    pub test_binaries: Vec<String>,
}

impl TestNeeds {
    /// What any test of the crate starts.
    pub fn all_tools(&self) -> Vec<TestTool> {
        let tools: BTreeSet<_> = self.test_tools.iter().copied().collect();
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

/// The member directories listed in the root Cargo workspace manifest.
pub(crate) fn workspace_member_dirs(root: &Path, fs: &impl ReadFileSystem) -> Result<Vec<String>> {
    let path = root.join("Cargo.toml");
    let text = fs
        .read_text(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    let workspace: Root =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(workspace.workspace.members)
}

impl Package {
    fn read(root: &Path, dir: &str, fs: &impl ReadFileSystem) -> Result<Self> {
        let path = root.join(dir).join("Cargo.toml");
        let text = fs
            .read_text(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let mut package =
            Self::parse(dir, &text).with_context(|| format!("parsing {}", path.display()))?;
        let manifest: Table = toml::from_str(&text)?;
        let named_paths = |kind: &str| -> Vec<String> {
            manifest
                .get(kind)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|target| Some(target.get("path")?.as_str()?.to_owned()))
                .collect()
        };
        let dir = root.join(dir);
        let auto_tests = manifest["package"]
            .get("autotests")
            .and_then(Value::as_bool)
            != Some(false);
        if auto_tests {
            Self::find_targets(
                &dir,
                "tests",
                &named_paths("test"),
                &mut package.test_targets,
                fs,
            )?;
        }
        let auto_bins = manifest["package"].get("autobins").and_then(Value::as_bool) != Some(false);
        if auto_bins {
            let named = named_paths("bin");
            if fs.file_len(&dir.join("src/main.rs")).is_some()
                && !named.iter().any(|path| path == "src/main.rs")
                && !package.binary_targets.contains(&package.name)
            {
                package.binary_targets.push(package.name.clone());
            }
            Self::find_targets(&dir, "src/bin", &named, &mut package.binary_targets, fs)?;
        }
        Ok(package)
    }

    /// Adds Cargo's automatically discovered targets in `folder`: a file,
    /// or a folder with a `main.rs`. `named` are the explicitly named paths.
    fn find_targets(
        dir: &Path,
        folder: &str,
        named: &[String],
        targets: &mut Vec<String>,
        fs: &impl ReadFileSystem,
    ) -> Result<()> {
        let folder = dir.join(folder);
        if !fs.is_dir(&folder) {
            return Ok(());
        }
        let entries = fs
            .children(&folder)
            .with_context(|| format!("listing {}", folder.display()))?;
        for path in entries {
            let main = path.join("main.rs");
            let (source, stem) = if fs.file_len(&main).is_some() {
                (main, path.file_name())
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && fs.file_len(&path).is_some()
            {
                (path.clone(), path.file_stem())
            } else {
                continue;
            };
            if let Some(name) = stem.and_then(|name| name.to_str())
                && targets.iter().all(|known| known != name)
                && !named.iter().any(|named| dir.join(named) == source)
            {
                targets.push(name.to_owned());
            }
        }
        targets.sort_unstable();
        Ok(())
    }

    ///
    /// # Errors
    /// Reports an invalid package manifest or metadata.
    pub fn parse(dir: &str, manifest: &str) -> Result<Self> {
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
        let targets = |kind: &str| {
            manifest
                .get(kind)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|test| Some(test.get("name")?.as_str()?.to_owned()))
                .collect()
        };
        Ok(Self {
            name: name.context("the package has no name")?.to_owned(),
            dir: dir.to_owned(),
            dependencies: all_dependencies,
            library_dependencies,
            test_targets: targets("test"),
            binary_targets: targets("bin"),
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
    library_dependencies: BTreeMap<String, Vec<String>>,
    all_dependencies: BTreeMap<String, Vec<String>>,
    /// All workspace package names.
    pub all_packages: BTreeSet<String>,
    /// The tools each package's tests start, for those that name any.
    pub test_tools: BTreeMap<String, Vec<TestTool>>,
    /// The programs of other packages each package's tests start, for those
    /// that name any.
    pub(super) test_binaries: BTreeMap<String, Vec<String>>,
    /// Workspace packages that own each executable target.
    binary_owners: BTreeMap<String, BTreeSet<String>>,
    /// How the tests of a package are spread over several jobs, for those whose
    /// tests are.
    /// The packages whose code the gold runners render a fixture with.
    pub gold_crates: BTreeSet<String>,
    /// The integration tests of [`TESTSUITE`] besides `GOLD_RUNNERS`.
    pub testsuite_tests: Vec<String>,
    /// The packages that their manifest names as `test-crate`.
    pub test_crates: BTreeSet<String>,
    /// The integration test targets of each package that has some, besides
    /// `GOLD_RUNNERS`.
    pub integration_targets: BTreeMap<String, Vec<String>>,
    /// What each package reads outside its own directory. Empty until
    /// [`Self::with_inputs`].
    pub(super) inputs: Inputs,
}

impl WorkspaceGraph {
    /// Reads the manifests alone.
    ///
    /// # Errors
    /// Reports missing or malformed workspace manifests.
    pub fn load(root: &Path) -> Result<Self> {
        Self::load_with(root, &OsFiles)
    }

    /// Reads the manifests and the Cargo targets visible through a filesystem.
    ///
    /// # Errors
    /// Returns an error on an unreadable or malformed manifest, unavailable
    /// target directory, or a test executable without a unique owner.
    pub fn load_with(root: &Path, fs: &impl ReadFileSystem) -> Result<Self> {
        let members = workspace_member_dirs(root, fs)?;
        let packages = std::iter::once("")
            .chain(members.iter().map(String::as_str))
            .map(|dir| Package::read(root, dir, fs))
            .collect::<Result<Vec<_>>>()?;
        let graph = Self::new(packages);
        for krate in graph.test_binaries.keys() {
            graph.test_programs(krate)?;
        }
        Ok(graph)
    }

    /// Adds the files that each package's sources name.
    ///
    /// # Errors
    /// Reports an unreadable source tree.
    pub fn with_inputs(self, root: &Path) -> Result<Self> {
        self.with_inputs_in(root, &OsFiles)
    }

    /// Adds the source inputs visible through the supplied filesystem.
    ///
    /// # Errors
    /// Returns an error when a source directory or source file is unreadable.
    pub fn with_inputs_in(mut self, root: &Path, fs: &impl FileSystem) -> Result<Self> {
        self.inputs = Inputs::scan(root, &self.crate_dirs, fs)?;
        Ok(self)
    }

    pub fn new(packages: Vec<Package>) -> Self {
        let all_packages: BTreeSet<String> = packages.iter().map(|p| p.name.clone()).collect();
        let mut crate_dirs = Vec::new();
        let mut reverse_deps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut test_tools = BTreeMap::new();
        let mut test_binaries = BTreeMap::new();
        let mut testsuite_tests = Vec::new();
        let mut library_dependencies = BTreeMap::new();
        let mut all_dependencies = BTreeMap::new();
        let mut test_crates = BTreeSet::new();
        let mut integration_targets = BTreeMap::new();
        let mut binary_owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for package in &packages {
            for name in &package.binary_targets {
                binary_owners
                    .entry(name.clone())
                    .or_default()
                    .insert(package.name.clone());
            }
        }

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
            if !package.tests.test_binaries.is_empty() {
                for name in &package.tests.test_binaries {
                    for owner in binary_owners.get(name).into_iter().flatten() {
                        if owner != &package.name {
                            reverse_deps
                                .entry(owner.clone())
                                .or_default()
                                .insert(package.name.clone());
                        }
                    }
                }
                test_binaries.insert(package.name.clone(), package.tests.test_binaries);
            }
            all_dependencies.insert(package.name.clone(), package.dependencies.clone());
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
            library_dependencies,
            all_dependencies,
            all_packages,
            test_tools,
            test_binaries,
            binary_owners,
            gold_crates,
            testsuite_tests,
            test_crates,
            integration_targets,
            inputs: Inputs::default(),
        }
    }

    /// The ordinary executables that the tests of `krate` start, by target
    /// name, with the package that owns each one.
    ///
    /// # Errors
    ///
    /// A named executable has no owner or more than one owner.
    pub fn test_programs(&self, krate: &str) -> Result<BTreeMap<&str, &str>> {
        let mut programs = BTreeMap::new();
        for name in self.test_binaries.get(krate).into_iter().flatten() {
            let owners = self
                .binary_owners
                .get(name)
                .with_context(|| format!("{krate} names the unknown executable {name}"))?;
            ensure!(
                owners.len() == 1,
                "{krate} names the ambiguous executable {name}: {owners:?}"
            );
            let owner = owners.first().context("an executable owner")?;
            programs.insert(name.as_str(), owner.as_str());
        }
        Ok(programs)
    }

    /// The crates linked or started by the named test packages. The direct
    /// dependencies of each test package include its dev-dependencies;
    /// transitive libraries and executable owners use production edges.
    ///
    /// # Errors
    /// Returns an error when a named test executable has no unique owner.
    pub fn tested_dependency_closure(&self, tests: &BTreeSet<String>) -> Result<BTreeSet<String>> {
        let mut pending = Vec::new();
        for test in tests {
            pending.push(test.clone());
            pending.extend(
                self.all_dependencies
                    .get(test)
                    .into_iter()
                    .flatten()
                    .cloned(),
            );
            pending.extend(self.test_programs(test)?.into_values().map(str::to_owned));
        }
        let mut covered = BTreeSet::new();
        while let Some(package) = pending.pop() {
            if self.all_packages.contains(&package) && covered.insert(package.clone()) {
                pending.extend(
                    self.library_dependencies
                        .get(&package)
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
            }
        }
        Ok(covered)
    }

    /// The folder from the workspace root and the name of every package.
    pub fn crate_dirs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.crate_dirs
            .iter()
            .map(|(dir, name)| (dir.as_str(), name.as_str()))
    }

    /// The named companion packages that directly test any changed owner.
    pub(super) fn companion_tests(&self, owners: &BTreeSet<String>) -> BTreeSet<String> {
        self.crate_dirs
            .iter()
            .filter(|(dir, _)| dir.starts_with("tests/crates/"))
            .filter_map(|(_, name)| {
                let owner = name.strip_suffix("-tests")?;
                let dependencies = self.all_dependencies.get(name)?;
                (owners.contains(owner) && dependencies.iter().any(|dep| dep == owner))
                    .then(|| name.clone())
            })
            .collect()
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

    /// Transitive closure of `seeds` plus every workspace crate that depends on
    /// them directly or indirectly.
    pub fn reverse_closure(&self, seeds: &BTreeSet<String>) -> BTreeSet<String> {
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
