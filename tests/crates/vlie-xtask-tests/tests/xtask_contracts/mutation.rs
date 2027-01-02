// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use clap::Parser;
use std::path::Path;
use vlie_xtask::ci::mutation::MutationPlan;
use vlie_xtask::cli::Cli;
use vlie_xtask_verify::verify::graph::{Package, WorkspaceGraph};
use vlie_xtask_verify::verify::jobs::TestTool;

fn graph() -> WorkspaceGraph {
    WorkspaceGraph::new(
        [
            ("crates/infer", "[package]\nname='infer'"),
            ("crates/flow", "[package]\nname='flow'"),
            ("crates/unrelated", "[package]\nname='unrelated'"),
            (
                "tests/infer",
                concat!(
                    "[package]\nname='infer-tests'\n",
                    "[package.metadata.vlie]\ntest-tools=['kotlinc','jdk']\n",
                    "[dev-dependencies]\ninfer={path='../../crates/infer'}"
                ),
            ),
            (
                "tests/flow",
                concat!(
                    "[package]\nname='flow-tests'\n",
                    "[package.metadata.vlie]\ntest-tools=['gradle-5','jdk-11','maven']\n",
                    "[dev-dependencies]\nflow={path='../../crates/flow'}"
                ),
            ),
        ]
        .into_iter()
        .map(|(dir, text)| Package::parse(dir, text).unwrap())
        .collect(),
    )
}

#[test]
fn mutation_selection_passes_each_package_separately_and_prepares_its_tools() {
    let graph = graph();
    let plan = MutationPlan::new(&graph, "infer, flow", "flow-tests,infer-tests").unwrap();
    assert_eq!(
        plan.tools.iter().copied().collect::<Vec<_>>(),
        [
            TestTool::Gradle5,
            TestTool::Jdk,
            TestTool::Jdk11,
            TestTool::Kotlinc,
            TestTool::Maven
        ]
    );
    assert_eq!(plan.mise(), "kotlin maven");
    assert_eq!(plan.sync(), "gradle java");
    let command = plan.command(Path::new("workspace"), Path::new("output with spaces"));
    assert_eq!(command.get_program(), "cargo");
    assert_eq!(command.get_current_dir(), Some(Path::new("workspace")));
    assert!(command.get_envs().any(|(key, value)| {
        key == "VLIE_TEST_EXACT_BUILD" && value == Some(std::ffi::OsStr::new("1"))
    }));
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            "mutants",
            "--in-place",
            "--test-tool=nextest",
            "--cargo-arg=--locked",
            "--package",
            "infer",
            "--package",
            "flow",
            "--test-package",
            "flow-tests",
            "--test-package",
            "infer-tests",
            "--output",
            "output with spaces",
        ]
    );
}

#[test]
fn mutation_selection_refuses_unknown_duplicate_uncovered_or_empty_packages() {
    let graph = graph();
    for (packages, tests) in [
        ("", "infer-tests"),
        ("infer,", "infer-tests"),
        ("infer", ""),
        ("infer,infer", "infer-tests"),
        ("infer", "infer-tests,infer-tests"),
        ("unknown", "infer-tests"),
        ("infer", "unknown"),
        ("infer,flow", "infer-tests"),
        ("unrelated", "infer-tests"),
        ("infer", "infer,infer-tests"),
        ("--workspace", "infer-tests"),
    ] {
        assert!(
            MutationPlan::new(&graph, packages, tests).is_err(),
            "{packages}: {tests}"
        );
    }
}

#[test]
fn mutation_cli_has_a_plan_and_accepts_explicit_package_lists() {
    let command = [
        "xtask",
        "ci",
        "mutation",
        "--packages",
        "infer",
        "--test-packages",
        "infer-tests",
        "--plan",
    ];
    assert!(Cli::try_parse_from(command).is_ok());
    assert!(Cli::try_parse_from(command.into_iter().chain(["--unknown"])).is_err());
    let run = &command[..command.len() - 1];
    assert!(Cli::try_parse_from(run.iter().copied()).is_err());
    assert!(Cli::try_parse_from(run.iter().copied().chain(["--output", "out"])).is_ok());
}

#[test]
fn mutation_requires_current_mutant_fixture_programs() {
    let graph = WorkspaceGraph::new(
        [
            (
                "crates/infer",
                "[package]\nname='infer'\n[[bin]]\nname='external'\npath='src/main.rs'",
            ),
            (
                "tests/own",
                concat!(
                    "[package]\nname='own'\n",
                    "[package.metadata.vlie]\ntest-binaries=['fixture']\n",
                    "[dev-dependencies]\ninfer={path='../../crates/infer'}\n",
                    "[[bin]]\nname='fixture'\npath='src/main.rs'\n",
                    "[[test]]\nname='it'\npath='tests/it.rs'"
                ),
            ),
            (
                "tests/external",
                concat!(
                    "[package]\nname='external-tests'\n",
                    "[package.metadata.vlie]\ntest-binaries=['external']\n",
                    "[[test]]\nname='it'\npath='tests/it.rs'"
                ),
            ),
            (
                "tests/unit",
                concat!(
                    "[package]\nname='unit'\n",
                    "[package.metadata.vlie]\ntest-binaries=['unit-fixture']\n",
                    "[dev-dependencies]\ninfer={path='../../crates/infer'}\n",
                    "[[bin]]\nname='unit-fixture'\npath='src/main.rs'"
                ),
            ),
        ]
        .into_iter()
        .map(|(dir, text)| Package::parse(dir, text).unwrap())
        .collect(),
    );
    assert!(MutationPlan::new(&graph, "infer", "own").is_ok());
    for package in ["external-tests", "unit"] {
        let Err(error) = MutationPlan::new(&graph, "infer", package) else {
            panic!("expected rejected program for {package}");
        };
        assert!(
            error.to_string().contains("nextest cannot supply"),
            "{error}"
        );
    }
}
