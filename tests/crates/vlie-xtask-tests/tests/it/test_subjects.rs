// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subject routing uses the binary and the top-level module of each test.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use serde_json::json;
use vlie_xtask_verify::verify::{
    graph::WorkspaceGraph,
    jobs::{TestList, subjects},
};

use crate::support::repo_root;

#[test]
fn migrated_subjects_own_every_representative_test_once() {
    struct Case {
        package: &'static str,
        target: &'static str,
        tests: &'static [&'static str],
        expected: &'static [&'static str],
        split: bool,
    }

    let root = repo_root().unwrap();
    let graph = WorkspaceGraph::load(&root).unwrap();
    // Exercise both split test targets and recently relocated modules,
    // including the root-level test case nextest names without a module.
    let cases = [
        Case {
            package: "vlie-inference-tests",
            target: "it",
            tests: &["java_constraints::fixture", "kotlin_solver_forks::fixture"],
            expected: &[
                "Inference: Java and shared types",
                "Inference: Kotlin and bodies",
            ],
            split: true,
        },
        Case {
            package: "vlie-inference-tests",
            target: "restored",
            tests: &["walk::fixture"],
            expected: &["Inference: Java and shared types"],
            split: true,
        },
        Case {
            package: "vlie-ide-tests",
            target: "it",
            tests: &[
                "file_edit_work_contract::fixture",
                "signature_list_text_contract::fixture",
                "library_symbol_identity_contract::fixture",
                "root_test",
            ],
            expected: &[
                "IDE: Code actions and edits",
                "IDE: Completion and symbols",
                "IDE: Navigation, rendering and diagnostics",
            ],
            split: true,
        },
        Case {
            package: "vlie-ide-symbol-search-tests",
            target: "it",
            tests: &[
                "workspace_symbol_index_contract::fixture",
                "workspace_symbols::fixture",
            ],
            expected: &["IDE: Symbol search"],
            split: false,
        },
        Case {
            package: "vlie-ide-declaration-rendering-tests",
            target: "it",
            tests: &[
                "library_rendering_contract::names::fixture",
                "owned_type_depth_contract::fixture",
                "documentation_markup_work_contract::fixture",
            ],
            expected: &["IDE: Declaration rendering"],
            split: false,
        },
        Case {
            package: "vlie-ide-tests",
            target: "scale",
            tests: &["fixture"],
            expected: &["IDE: Navigation, rendering and diagnostics"],
            split: true,
        },
        Case {
            package: "vlie-project-tests",
            target: "it",
            tests: &[
                "model_api::fixture",
                "bazel_public::fixture",
                "maven_public::fixture",
            ],
            expected: &[
                "Project model and sync orchestration",
                "Bazel sync",
                "Maven sync",
            ],
            split: true,
        },
        Case {
            package: "vlie-project-tests",
            target: "it",
            tests: &["gradle_public::contracts::fixture"],
            expected: &["Gradle sync"],
            split: true,
        },
    ];
    for Case {
        package,
        target,
        tests,
        expected,
        split,
    } in cases
    {
        let testcases: BTreeMap<_, _> = tests
            .iter()
            .map(|&name| {
                (
                    name,
                    json!({"ignored": false, "filter-match": {"status": "matches"}}),
                )
            })
            .collect();
        let list: TestList = serde_json::from_value(json!({
            "rust-suites": {
                (format!("{package}::{target}")): {
                    "package-name": package,
                    "testcases": testcases,
                }
            }
        }))
        .unwrap();
        let selected = BTreeSet::from([package.to_owned()]);
        let jobs = subjects::jobs(&root, &list, &graph, &selected).unwrap();
        let found: BTreeSet<_> = jobs.iter().map(|job| job.name.as_str()).collect();
        assert_eq!(
            found,
            expected.iter().copied().collect(),
            "{package}::{target}"
        );
        assert!(
            jobs.iter()
                .all(|job| job.crates == package && (job.filter.is_empty() != split))
        );
        let assigned: Vec<_> = jobs
            .iter()
            .flat_map(|job| job.test_ids[package].iter().cloned())
            .collect();
        assert_eq!(assigned.len(), tests.len());
        assert_eq!(
            assigned.into_iter().collect::<BTreeSet<_>>(),
            tests
                .iter()
                .map(|test| format!("{package}::{target}::{test}"))
                .collect()
        );
    }
}

#[test]
fn every_diagnostic_topic_has_one_gold_subject() {
    let root = repo_root().unwrap();
    for language in ["java", "kotlin"] {
        let dir = root.join("tests/diagnostics").join(language);
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if !entry.file_type().unwrap().is_dir() {
                continue;
            }
            let topic = entry.file_name();
            let relative = format!("tests/diagnostics/{language}/{}", topic.to_str().unwrap());
            assert!(!subjects::gold_topic(&root, &relative).unwrap().is_empty());
        }
    }
}
