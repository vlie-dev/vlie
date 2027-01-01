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
        WorkspaceGraph::new(vec![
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
        ])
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
