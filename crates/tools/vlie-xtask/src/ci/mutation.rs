// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The selection and invocation of a manual milestone mutation report.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, ensure};
use clap::Args;
use vlie_xtask_core::{actions, workspace::workspace_root};
use vlie_xtask_verify::verify::{graph::WorkspaceGraph, jobs::TestTool};

#[derive(Args)]
pub(crate) struct MutationArgs {
    /// Comma-separated production packages to mutate.
    #[arg(long, env = "MUTATION_PACKAGES")]
    packages: String,
    /// Comma-separated packages whose tests exercise the production packages.
    #[arg(long, env = "MUTATION_TEST_PACKAGES")]
    test_packages: String,
    /// The directory to receive the cargo-mutants results.
    #[arg(long, env = "MUTATION_OUTPUT", required_unless_present = "plan")]
    output: Option<PathBuf>,
    /// Only publish the tool requirements for the workflow's setup steps.
    #[arg(long)]
    plan: bool,
}

/// The exact package selection and tools needed for a mutation run.
pub struct MutationPlan {
    packages: Vec<String>,
    tests: Vec<String>,
    /// Additional tools that the selected tests declare.
    pub tools: BTreeSet<TestTool>,
}

impl MutationPlan {
    /// Validates that both lists name distinct workspace packages and that the
    /// selected test packages exercise every production package.
    ///
    /// # Errors
    /// Refuses invalid package selections or executables that nextest cannot
    /// build for each mutation.
    pub fn new(graph: &WorkspaceGraph, packages: &str, tests: &str) -> Result<Self> {
        let packages = package_names(graph, packages)?;
        let tests = package_names(graph, tests)?;
        let roots: BTreeSet<_> = tests.iter().cloned().collect();
        let covered = graph.tested_dependency_closure(&roots)?;
        for package in &packages {
            ensure!(
                !roots.contains(package),
                "{package} is both mutated and tested"
            );
            ensure!(
                covered.contains(package),
                "the selected tests do not exercise {package}"
            );
        }
        // A binary from a previous build would test unmutated code. Nextest
        // builds the ordinary binaries of a package with integration tests.
        for test in &tests {
            for (name, owner) in graph.test_programs(test)? {
                ensure!(
                    owner == test && graph.integration_targets.contains_key(test),
                    "{test} requires {name} from {owner}, which nextest cannot supply for every mutation"
                );
            }
        }
        let tools = tests
            .iter()
            .filter_map(|test| graph.test_tools.get(test))
            .flatten()
            .copied()
            .collect();
        Ok(Self {
            packages,
            tests,
            tools,
        })
    }

    /// The additional pins in the root mise configuration.
    pub fn mise(&self) -> String {
        self.tools
            .iter()
            .filter_map(|tool| tool.mise())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The additional pins in the sync toolchain configuration.
    pub fn sync(&self) -> String {
        self.tools
            .iter()
            .filter_map(|tool| tool.sync_toolchain())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Constructs the pinned cargo-mutants invocation without running it.
    /// Each selected package becomes its own argument.
    pub fn command(&self, root: &Path, output: &Path) -> Command {
        let mut command = Command::new("cargo");
        command.current_dir(root).args([
            "mutants",
            "--in-place",
            "--test-tool=nextest",
            "--cargo-arg=--locked",
        ]);
        command.env("VLIE_TEST_EXACT_BUILD", "1");
        for package in &self.packages {
            command.args(["--package", package]);
        }
        for test in &self.tests {
            command.args(["--test-package", test]);
        }
        command.arg("--output").arg(output);
        command
    }
}

fn package_names(graph: &WorkspaceGraph, list: &str) -> Result<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut names = Vec::new();
    for name in list.split(',').map(str::trim) {
        ensure!(!name.is_empty(), "empty package selection");
        ensure!(
            graph.all_packages.contains(name),
            "unknown workspace package {name:?}"
        );
        ensure!(seen.insert(name), "duplicate package {name}");
        names.push(name.to_owned());
    }
    Ok(names)
}

pub(crate) fn run(args: &MutationArgs) -> Result<ExitCode> {
    let root = workspace_root()?;
    let graph = WorkspaceGraph::load(&root)?;
    let selection = MutationPlan::new(&graph, &args.packages, &args.test_packages)?;
    if args.plan {
        actions::output("mise", &selection.mise())?;
        actions::output("sync", &selection.sync())?;
        actions::output("tools", &serde_json::to_string(&selection.tools)?)?;
        return Ok(ExitCode::SUCCESS);
    }
    let output = args
        .output
        .as_deref()
        .context("missing mutation output directory")?;
    let status = selection
        .command(&root, output)
        .status()
        .context("running cargo mutants")?;
    Ok(crate::exit_code(status))
}
