// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use serde_json::json;

    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use vlie_xtask_core::workspace::workspace_root;
    use vlie_xtask_verify::verify::{
        graph::WorkspaceGraph, jobs::*, scope::ChangeScope, selection,
    };

    pub(crate) fn workspace() -> (PathBuf, WorkspaceGraph) {
        let root = workspace_root().expect("workspace root");
        let graph = WorkspaceGraph::load(&root).expect("the workspace's manifests");
        (root, graph)
    }

    /// A list with two test binaries for each package of `graph`, one test each.
    pub(crate) fn listing(graph: &WorkspaceGraph) -> TestList {
        let suites: serde_json::Map<_, _> = graph
            .all_packages
            .iter()
            .flat_map(|package| ["", "::it"].map(|binary| (package, format!("{package}{binary}"))))
            .map(|(package, id)| {
                let suite = json!({
                    "package-name": package,
                    "testcases": {"works": {"ignored": false, "filter-match": {"status": "matches"}}},
                });
                (id, suite)
            })
            .collect();
        serde_json::from_value(json!({"rust-suites": suites})).expect("a test list")
    }

    fn scope(graph: &WorkspaceGraph, files: &[&str]) -> ChangeScope {
        let files = files.iter().map(|file| (*file).to_owned()).collect();
        ChangeScope::classify(graph, files, true)
    }

    fn names(crates: &[CrateTests]) -> Vec<&str> {
        crates.iter().map(|c| c.krate.as_str()).collect()
    }

    #[test]
    fn a_change_gets_the_tests_of_the_crates_it_selects() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let selected = |files: &[&str]| -> Vec<String> {
            let selected = scope(&graph, files).pull_request_crates(&graph);
            let tested = tested_crates(&list, &graph, Some(&selected));
            names(&tested).into_iter().map(str::to_owned).collect()
        };
        // The client and the engine start each other. Every existing caller
        // must be present even if additional indirect consumers are selected.
        for (path, required) in [
            (
                "src/main.rs",
                &[
                    "vlie",
                    "vlie-oracle-tests",
                    "vlied",
                    "vlied-engine",
                    "vlied-output",
                    "vlied-tests",
                ][..],
            ),
            (
                "crates/app/vlied/src/lib.rs",
                &[
                    "vlie",
                    "vlie-bench",
                    "vlie-oracle-tests",
                    "vlie-test-mocks-tests",
                    "vlied",
                    "vlied-tests",
                ][..],
            ),
            (
                ".github/actions/save-compiler-cache/action.yml",
                &["vlie-xtask", "vlie-xtask-release", "vlie-xtask-tests"][..],
            ),
        ] {
            let crates = selected(&[path]);
            for krate in required {
                assert!(
                    crates.iter().any(|name| name == krate),
                    "{path}: {krate}: {crates:?}"
                );
            }
        }
        assert!(selected(&["guide/book.toml"]).is_empty());
        assert!(
            selected(&["guide/src/index.md"])
                .iter()
                .any(|name| name == "vlie-xtask-guide-tests")
        );
        let xtask = selected(&["crates/tools/vlie-xtask/src/main.rs"]);
        assert!(
            xtask.iter().any(|name| name == "vlie-xtask-tests"),
            "{xtask:?}"
        );
        // The release crate is a dependency of the dispatcher. Its contract
        // tests live in the selected companion; a change to the release
        // crate also selects the dispatcher that consumes it.
        let release = selected(&["crates/tools/vlie-xtask-release/src/lib.rs"]);
        for krate in [
            "vlie-xtask-release",
            "vlie-xtask",
            "vlie-xtask-tests",
            "vlie-xtask-release-tests",
        ] {
            assert!(
                release.iter().any(|name| name == krate),
                "{release:?}: {krate}"
            );
        }
        // The crates that use the declaration index transitively, including
        // those whose tests start build tools, and the diagnostics suite.
        let def = selected(&["crates/frontend/vlie-declaration-index/src/lib.rs"]);
        for krate in [
            "vlie-declaration-index",
            "vlie-declaration-tests",
            "vlie-name-resolution",
            "vlie-testsuite",
        ] {
            assert!(def.iter().any(|name| name == krate), "{krate}: {def:?}");
        }
        let declaration_change = scope(
            &graph,
            &["crates/frontend/vlie-declaration-index/src/lib.rs"],
        );
        assert_eq!(
            def.into_iter().collect::<BTreeSet<_>>(),
            declaration_change.pull_request_crates(&graph)
        );
        let everything = scope(&graph, &[".config/nextest.toml"]).pull_request_crates(&graph);
        assert_eq!(everything, graph.all_packages);
    }

    /// The lock file is no crate's own, and any crate can use what it moved.
    #[test]
    fn a_dependency_change_tests_every_crate() {
        let (root, graph) = workspace();
        let list = listing(&graph);
        let select = |file: &str| {
            Selected::for_change(&root, &list, &graph, &scope(&graph, &[file]), "").expect("tests")
        };
        for file in ["Cargo.lock", "Cargo.toml"] {
            let selected = select(file);
            assert_eq!(
                names(&selected.crates).len(),
                graph.all_packages.len(),
                "{file}"
            );
            assert_eq!(
                selected.fixtures,
                selection::all(&root).expect("fixtures"),
                "{file}"
            );
            assert!(selected.layers, "{file}");
        }
        assert!(select("guide/book.toml").crates.is_empty());
        assert!(
            select("guide/src/index.md")
                .crates
                .iter()
                .any(|entry| entry.krate == "vlie-xtask-guide-tests")
        );
    }

    /// The suite's own tests use these crates, though no fixture depends on them.
    #[test]
    fn the_suite_is_tested_with_the_crates_it_uses() {
        let (_, graph) = workspace();
        for (krate, path) in [
            (
                "vlie-ide-code-actions",
                "crates/ide/vlie-ide-code-actions/src/lib.rs",
            ),
            (
                "vlie-test-support",
                "tests/crates/vlie-test-support/src/lib.rs",
            ),
        ] {
            let scope = scope(&graph, &[path]);
            assert!(!scope.run_meta_testsuite, "{krate}");
            assert!(
                scope.pull_request_crates(&graph).contains("vlie-testsuite"),
                "{krate}"
            );
        }
    }

    #[test]
    fn a_crate_whose_tests_never_run_gets_no_job() {
        let (_, graph) = workspace();
        let suite = |package: &str, statuses: &[&str]| {
            let tests: serde_json::Map<_, _> = statuses
                .iter()
                .enumerate()
                .map(|(n, status)| (format!("t{n}"), json!({"filter-match": {"status": status}})))
                .collect();
            json!({"package-name": package, "testcases": tests})
        };
        let list = serde_json::from_value(json!({"rust-suites": {
            "vlie-config": suite("vlie-config", &["mismatch", "matches"]),
            "vlie-ipc": suite("vlie-ipc", &["mismatch"]),
            "vlie-mcp": suite("vlie-mcp", &[]),
            "vlie-testsuite::layers": {"package-name": "vlie-testsuite", "status": "skipped"},
        }}))
        .expect("a test list");
        assert_eq!(names(&tested_crates(&list, &graph, None)), ["vlie-config"]);
    }

    #[test]
    fn testless_dependencies_are_accounted_for_but_orphans_are_reported() {
        use crate::graph::cases::package;

        let packages = || {
            vec![
                package("library", &[]),
                package("test-driver", &["library"]),
            ]
        };
        let graph = WorkspaceGraph::new(packages());
        let list = serde_json::from_value(json!({"rust-suites": {
            "test-driver": {
                "package-name": "test-driver",
                "testcases": {"works": {"filter-match": {"status": "matches"}}},
            },
            "orphan": {
                "package-name": "orphan",
                "testcases": {"ignored": {"ignored": true, "filter-match": {"status": "matches"}}},
            },
        }}))
        .expect("a test list");
        validate_test_coverage(&list, &graph).expect("the test covers its library");
        let mut packages = packages();
        packages.push(package("orphan", &[]));
        let graph = WorkspaceGraph::new(packages);
        let error = validate_test_coverage(&list, &graph).expect_err("unmapped package");
        assert!(error.to_string().contains("orphan"));
        assert_eq!(names(&tested_crates(&list, &graph, None)), ["test-driver"]);
    }

    /// Whether `matches` holds for the text of a source file below `dir`.

    #[test]
    fn a_few_fixtures_get_one_job() {
        let (root, _) = workspace();
        let topics = subjects::gold_topics(&root).unwrap();
        let left =
            subjects::topic_for(&topics, "tests/diagnostics/java/00-lexical/A.java").unwrap();
        let right =
            subjects::topic_for(&topics, "tests/diagnostics/java/00-lexical/B.java").unwrap();
        assert_eq!(left, right);
    }
}
