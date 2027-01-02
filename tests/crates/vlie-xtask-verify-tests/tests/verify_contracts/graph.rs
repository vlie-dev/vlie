// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_xtask_verify::verify::graph::{Package, TestNeeds, WorkspaceGraph};
    use vlie_xtask_verify::verify::jobs::TestTool;

    /// The package `name`, which depends on `dependencies`.
    pub(crate) fn package(name: &str, dependencies: &[&str]) -> Package {
        let dependencies: Vec<_> = dependencies.iter().map(|d| (*d).to_owned()).collect();
        Package {
            name: name.to_owned(),
            dir: match name {
                "vlie" => String::new(),
                "vlie-core" | "vlie-config" | "vlie-diagnostics" | "vlie-ipc" | "vlie-store" => {
                    format!("crates/base/{name}")
                }
                "vlie-parse-queries" | "vlie-formatter" | "vlie-syntax-kind" => {
                    format!("crates/syntax/{name}")
                }
                "vlie-extension-abi"
                | "vlie-extension-wasm"
                | "vlie-extension-starlark"
                | "vlie-script" => {
                    format!("crates/ext/{name}")
                }
                "vlie-declaration-index" | "vlie-library-index" => {
                    format!("crates/frontend/{name}")
                }
                "vlie-sync-dispatch" | "vlie-workspace" => format!("crates/workspace/{name}"),
                "vlie-ide-code-actions" => format!("crates/ide/{name}"),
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
            binary_targets: Vec::new(),
            tests: TestNeeds::default(),
        }
    }

    /// A small workspace with the dependencies `scope`'s tests need.
    pub(crate) fn sample_graph() -> WorkspaceGraph {
        WorkspaceGraph::new(sample_packages())
    }

    pub(crate) fn sample_graph_with_suite() -> WorkspaceGraph {
        let mut packages = sample_packages();
        let mut suite = package("vlie-testsuite", &[]);
        suite.test_targets = vec![
            "diagnostics".to_owned(),
            "layers".to_owned(),
            "meta".to_owned(),
        ];
        packages.push(suite);
        WorkspaceGraph::new(packages)
    }

    fn sample_packages() -> Vec<Package> {
        vec![
            package("vlie", &[]),
            package("vlie-script", &[]),
            package("vlie-core", &[]),
            package("vlie-extension-abi", &["vlie-core"]),
            package("vlie-extension-wasm", &["vlie-extension-abi"]),
            package("vlie-diagnostics", &["vlie-core"]),
            package("vlie-parse-queries", &["vlie-diagnostics"]),
            package("vlie-declaration-index", &["vlie-parse-queries"]),
            package("vlie-lsp", &["vlie-declaration-index"]),
            Package {
                tests: TestNeeds {
                    test_tools: vec![TestTool::Bazel],
                    ..TestNeeds::default()
                },
                ..package("vlie-sync-dispatch", &["vlie-parse-queries"])
            },
            package("vlie-xtask", &[]),
        ]
    }

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn computes_transitive_reverse_dependencies() {
        let graph = sample_graph();
        let seeds = names(&["vlie-parse-queries"]);
        assert_eq!(
            graph.reverse_closure(&seeds),
            names(&[
                "vlie-parse-queries",
                "vlie-declaration-index",
                "vlie-lsp",
                "vlie-sync-dispatch"
            ])
        );

        let owner = Package {
            binary_targets: vec!["tool".to_owned()],
            ..package("tool-package", &[])
        };
        let consumer = Package {
            tests: TestNeeds {
                test_binaries: vec!["tool".to_owned()],
                ..TestNeeds::default()
            },
            ..package("tool-tests", &[])
        };
        let graph = WorkspaceGraph::new(vec![owner, consumer]);
        assert_eq!(
            graph.reverse_closure(&names(&["tool-package"])),
            names(&["tool-package", "tool-tests"])
        );
        assert_eq!(
            graph.test_programs("tool-tests").expect("a named binary"),
            BTreeMap::from([("tool", "tool-package")])
        );
    }

    #[test]
    fn a_group_of_tests_has_tools_of_its_own() {
        let manifest = r#"
[package]
name = "a"
[package.metadata.vlie]
test-tools = ["bazel", "gradle", "jdk"]
"#;
        let package = Package::parse("crates/a", manifest).expect("a package");
        assert_eq!(
            package.tests.all_tools(),
            [TestTool::Bazel, TestTool::Gradle, TestTool::Jdk]
        );
        let unknown = manifest.replace("bazel", "unknown-tool");
        assert!(Package::parse("crates/a", &unknown).is_err());
    }
}

#[test]
fn tested_dependency_closure_follows_dev_edges_only_of_test_roots() {
    use std::collections::BTreeSet;
    use vlie_xtask_verify::verify::graph::WorkspaceGraph;

    let mut intermediate = cases::package("intermediate", &["leaf"]);
    intermediate.dependencies.push("private-dev".to_owned());
    let graph = WorkspaceGraph::new(vec![
        cases::package("owner-tests", &["intermediate"]),
        intermediate,
        cases::package("leaf", &[]),
        cases::package("private-dev", &[]),
    ]);
    let root = BTreeSet::from(["owner-tests".to_owned()]);
    assert_eq!(
        graph.tested_dependency_closure(&root).unwrap(),
        BTreeSet::from([
            "owner-tests".to_owned(),
            "intermediate".to_owned(),
            "leaf".to_owned()
        ])
    );
    let root = BTreeSet::from(["intermediate".to_owned()]);
    assert!(
        graph
            .tested_dependency_closure(&root)
            .unwrap()
            .contains("private-dev")
    );
}

#[test]
fn named_test_program_must_have_one_unique_workspace_owner() {
    use vlie_xtask_verify::verify::graph::{Package, TestNeeds, WorkspaceGraph};

    let consumer = || Package {
        tests: TestNeeds {
            test_binaries: vec!["program".to_owned()],
            ..TestNeeds::default()
        },
        ..cases::package("consumer-tests", &[])
    };
    let missing = WorkspaceGraph::new(vec![consumer()]);
    assert!(
        missing
            .test_programs("consumer-tests")
            .unwrap_err()
            .to_string()
            .contains("unknown executable")
    );
    let owner = |name| Package {
        binary_targets: vec!["program".to_owned()],
        ..cases::package(name, &[])
    };
    let ambiguous = WorkspaceGraph::new(vec![consumer(), owner("one"), owner("two")]);
    let error = ambiguous
        .test_programs("consumer-tests")
        .unwrap_err()
        .to_string();
    assert!(error.contains("ambiguous executable"));
    assert!(error.contains("one"));
    assert!(error.contains("two"));
}

#[test]
fn manifest_renames_and_platform_dependencies_enter_the_graph_with_real_names() {
    use vlie_xtask_verify::verify::graph::Package;

    let package = Package::parse("crates/tested", "[package]\nname='tested'\n[dependencies]\nrenamed={package='actual',version='1'}\n[build-dependencies]\nbuilder='1'\n[dev-dependencies]\nhelper='1'\n[target.'cfg(windows)'.dependencies]\nplatform='1'\n[[bin]]\nname='tool'\n[[test]]\nname='custom'\n").unwrap();
    assert_eq!(package.name, "tested");
    assert_eq!(package.dir, "crates/tested");
    assert_eq!(package.test_targets, ["custom"]);
    assert_eq!(package.binary_targets, ["tool"]);
    assert_eq!(
        package.library_dependencies,
        ["actual", "platform", "builder"]
    );
    assert_eq!(
        package.dependencies,
        ["actual", "platform", "builder", "helper"]
    );
    assert!(Package::parse("crates/tested", "[workspace]").is_err());
    assert!(Package::parse("crates/tested", "[package]\nname=1").is_err());
}
