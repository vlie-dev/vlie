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
    let root = repo_root().unwrap();
    let graph = WorkspaceGraph::load(&root).unwrap();
    // Exercise both split test targets and recently relocated modules,
    // including the root-level test case nextest names without a module.
    let cases: [(&str, &str, &[&str], &[&str]); 12] = [
        (
            "vlie-inference-tests",
            "it",
            &["java_constraints::fixture", "kotlin_solver_forks::fixture"],
            &[
                "Inference: Java and shared types",
                "Inference: Kotlin and bodies",
            ],
        ),
        (
            "vlie-inference-tests",
            "restored",
            &["walk::fixture"],
            &["Inference: Java and shared types"],
        ),
        (
            "vlie-ide-tests",
            "it",
            &[
                "file_edit_work_contract::fixture",
                "signature_list_text_contract::fixture",
                "workspace_symbol_index_contract::fixture",
                "library_symbol_identity_contract::fixture",
                "library_rendering_contract::names::fixture",
                "owned_type_depth_contract::fixture",
                "documentation_markup_work_contract::fixture",
                "root_test",
            ],
            &[
                "IDE: Code actions and edits",
                "IDE: Completion and symbols",
                "IDE: Navigation, rendering and diagnostics",
            ],
        ),
        (
            "vlie-ide-tests",
            "core",
            &["workspace_symbols::fixture"],
            &["IDE: Navigation, rendering and diagnostics"],
        ),
        (
            "vlie-ide-tests",
            "scale",
            &["fixture"],
            &["IDE: Navigation, rendering and diagnostics"],
        ),
        (
            "vlie-sync-dispatch-tests",
            "it",
            &[
                "sync_dispatch_contracts::fixture",
                "bazel_public::fixture",
                "private_network::fixture",
            ],
            &[
                "Project model and sync orchestration",
                "Bazel sync",
                "Gradle sync",
            ],
        ),
        (
            "vlie-project-model-tests",
            "it",
            &["model_api::fixture"],
            &["Project model"],
        ),
        (
            "vlie-sync-core-tests",
            "it",
            &["sync_core_api::fixture"],
            &["Shared sync runtime"],
        ),
        (
            "vlie-sync-inputs-tests",
            "input_hash",
            &["fixture"],
            &["Build input discovery and freshness"],
        ),
        (
            "vlie-sync-bazel-tests",
            "it",
            &["bazel_public::contracts::fixture"],
            &["Bazel backend contracts"],
        ),
        (
            "vlie-sync-gradle-tests",
            "it",
            &["gradle_public::contracts::fixture"],
            &["Gradle backend contracts"],
        ),
        (
            "vlie-sync-maven-tests",
            "it",
            &["maven_public::contracts::fixture"],
            &["Maven sync"],
        ),
    ];
    for (package, target, tests, expected) in cases {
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
        let owns_whole_package = [
            "vlie-project-model-tests",
            "vlie-sync-core-tests",
            "vlie-sync-bazel-tests",
            "vlie-sync-inputs-tests",
            "vlie-sync-gradle-tests",
            "vlie-sync-maven-tests",
        ]
        .contains(&package);
        assert!(
            jobs.iter()
                .all(|job| job.crates == package && job.filter.is_empty() == owns_whole_package)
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
