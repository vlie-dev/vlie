// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's crate graph keeps its layers (REQ-1000): a crate depends
//! only on crates in a lower layer, the two inputs of the workspace bridge,
//! `vlie-vfs` and `vlie-salsa`, never depend on each other, shipped binaries
//! never depend on test or development tools, and test suites live under
//! `tests/crates/` rather than `crates/*/tests/`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use vlie_gold::layer::workspace_root;

use crate::sources;

/// Each crate's layer, lowest first. A crate's `[dependencies]` and
/// `[build-dependencies]` name only crates of a lower layer.
const LAYERS: &[(&str, i8)] = &[
    // Layer 0.
    ("vlie-core", 0),
    ("vlie-ipc", 0),
    ("vlie-xtask-core", 0),
    // Layer 1.
    ("vlie-agent-setup", 1),
    ("vlie-binary-declarations", 1),
    ("vlie-config", 1),
    ("vlie-extension-abi", 1),
    ("vlie-syntax-kind", 1),
    ("vlie-xtask-guide", 1),
    ("vlie-xtask-release", 1),
    ("vlie-xtask-test-stores", 1),
    // Layer 2.
    ("vlie-diagnostics", 2),
    ("vlie-extension-wasm", 2),
    ("vlie-metadata-kotlin", 2),
    ("vlie-release-check", 2),
    ("vlie-xtask-editor-checks", 2),
    ("vlie-xtask-verify", 2),
    // Layer 3.
    ("vlie", 3),
    ("vlie-class-file", 3),
    ("vlie-compiler-options", 3),
    ("vlie-fixtures", 3),
    ("vlie-xtask", 3),
    // Layer 4.
    ("vlie-runtime", 4),
    // Layer 5.
    ("vlie-extension-starlark", 5),
    ("vlie-lexing", 5),
    ("vlie-mcp", 5),
    ("vlie-project-model", 5),
    ("vlie-salsa", 5),
    ("vlie-store", 5),
    ("vlie-vfs", 5),
    // Layer 6.
    ("vlie-binary-archives", 6),
    ("vlie-script-api", 6),
    ("vlie-sync-inputs", 6),
    ("vlie-syntax", 6),
    ("vlie-type-model", 6),
    ("vlie-workspace-writes", 6),
    // Layer 7.
    ("vlie-format-document", 7),
    ("vlie-library-index", 7),
    ("vlie-parser-java", 7),
    ("vlie-parser-kotlin", 7),
    ("vlie-sync-core", 7),
    ("vlie-workspace-extensions", 7),
    // Layer 8.
    ("vlie-ast-java", 8),
    ("vlie-ast-kotlin", 8),
    ("vlie-documentation-comment", 8),
    ("vlie-formatter", 8),
    ("vlie-sync-bazel", 8),
    ("vlie-sync-gradle", 8),
    ("vlie-sync-maven", 8),
    ("vlie-workspace", 8),
    // Layer 9.
    ("vlie-sync-dispatch", 9),
    ("vlie-syntax-check-java", 9),
    ("vlie-syntax-check-kotlin", 9),
    ("vlie-workspace-git", 9),
    // Layer 10.
    ("vlie-bench-harness", 10),
    ("vlie-lsp-build-state", 10),
    ("vlie-oracle", 10),
    ("vlie-parse-queries", 10),
    ("vlie-real-project-corpus", 10),
    // Layer 11.
    ("vlie-bench-interactive", 11),
    ("vlie-bench-servers", 11),
    ("vlie-item-tree", 11),
    // Layer 12.
    ("vlie-declaration-types", 12),
    ("vlie-declaration-visibility", 12),
    // Layer 13.
    ("vlie-workspace-type-index", 13),
    // Layer 14.
    ("vlie-declaration-index", 14),
    // Layer 15.
    ("vlie-declarations-kotlin", 15),
    ("vlie-hir-model", 15),
    // Layer 16.
    ("vlie-extension-declarations", 16),
    ("vlie-hir-lower-kotlin", 16),
    // Layer 17.
    ("vlie-hir-lower-java", 17),
    // Layer 18.
    ("vlie-hir-queries", 18),
    // Layer 19.
    ("vlie-constant-evaluation", 19),
    ("vlie-declaration-resolution", 19),
    ("vlie-inference-interface", 19),
    ("vlie-source-conformance-corpus", 19),
    ("vlie-statement-flow", 19),
    ("vlie-type-display", 19),
    // Layer 20.
    ("vlie-name-resolution", 20),
    // Layer 21.
    ("vlie-cfg-model", 21),
    ("vlie-name-completion", 21),
    ("vlie-source-index", 21),
    ("vlie-type-views", 21),
    // Layer 22.
    ("vlie-type-hierarchy", 22),
    // Layer 23.
    ("vlie-type-relations", 23),
    // Layer 24.
    ("vlie-inference-constraints", 24),
    ("vlie-inference-flow-facts", 24),
    ("vlie-type-overrides", 24),
    // Layer 25.
    ("vlie-inference-constraints-java", 25),
    ("vlie-inference-constraints-kotlin", 25),
    ("vlie-type-nullability-java", 25),
    // Layer 26.
    ("vlie-inference-context", 26),
    // Layer 27.
    ("vlie-inference-call-snapshots", 27),
    ("vlie-inference-receiver-lookup", 27),
    // Layer 28.
    ("vlie-inference-type-attribution", 28),
    // Layer 29.
    ("vlie-inference-dataframe-kotlin", 29),
    ("vlie-inference-type-lookup", 29),
    // Layer 30.
    ("vlie-inference-operand-attribution", 30),
    ("vlie-inference-receiver-constraints", 30),
    // Layer 31.
    ("vlie-inference-functional", 31),
    ("vlie-inference-member-attribution", 31),
    // Layer 32.
    ("vlie-inference-invocation-checks", 32),
    // Layer 33.
    ("vlie-inference-overload-applicability", 33),
    // Layer 34.
    ("vlie-inference-callback-attribution", 34),
    // Layer 35.
    ("vlie-inference-candidate-preparation", 35),
    // Layer 36.
    ("vlie-inference-candidate-mapping", 36),
    ("vlie-inference-contract-attribution-kotlin", 36),
    // Layer 37.
    ("vlie-inference-flow-attribution", 37),
    // Layer 38.
    ("vlie-inference-branch-coverage", 38),
    ("vlie-inference-expression-disambiguation", 38),
    ("vlie-inference-lowering-facts", 38),
    // Layer 39.
    ("vlie-inference-nullability-kotlin", 39),
    // Layer 40.
    ("vlie-inference-call-selection", 40),
    // Layer 41.
    ("vlie-inference-call-completion", 41),
    // Layer 42.
    ("vlie-inference-expressions", 42),
    // Layer 43.
    ("vlie-inference-diagnostics", 43),
    // Layer 44.
    ("vlie-inference-bodies", 44),
    // Layer 45.
    ("vlie-analysis-symbols", 45),
    ("vlie-cfg-queries", 45),
    // Layer 46.
    ("vlie-analysis-semantic-context", 46),
    ("vlie-analysis-suppression", 46),
    // Layer 47.
    ("vlie-analysis-declarations-kotlin", 47),
    ("vlie-analysis-hir-context", 47),
    ("vlie-analysis-modules", 47),
    // Layer 48.
    ("vlie-analysis-compilation", 48),
    ("vlie-analysis-declarations-java", 48),
    ("vlie-analysis-documentation", 48),
    ("vlie-analysis-hir-kotlin", 48),
    ("vlie-analysis-inheritance-kotlin", 48),
    // Layer 49.
    ("vlie-analysis-annotations-java", 49),
    ("vlie-analysis-documentation-java", 49),
    ("vlie-analysis-inheritance-java", 49),
    ("vlie-analysis-references", 49),
    // Layer 50.
    ("vlie-analysis-hir-java", 50),
    ("vlie-analysis-types-java", 50),
    ("vlie-ide-invalidation", 50),
    // Layer 51.
    ("vlie-analysis", 51),
    // Layer 52.
    ("vlie-ide-diagnostic-reports", 52),
    ("vlie-ide-symbol-queries", 52),
    // Layer 53.
    ("vlie-ide-declaration-rendering", 53),
    ("vlie-ide-symbol-search", 53),
    // Layer 54.
    ("vlie-ide-decorations", 54),
    ("vlie-ide-navigation-targets", 54),
    ("vlie-ide-semantic-tokens", 54),
    ("vlie-ide-signature", 54),
    ("vlie-ide-source-generation", 54),
    ("vlie-ide-text-search", 54),
    // Layer 55.
    ("vlie-ide-completion", 55),
    ("vlie-ide-edit", 55),
    ("vlie-ide-workspace-indexes", 55),
    ("vlied-navigation", 55),
    // Layer 56.
    ("vlie-ide-rename", 56),
    ("vlie-script-execution", 56),
    // Layer 57.
    ("vlie-ide-parameter-edits", 57),
    ("vlie-lsp-protocol", 57),
    // Layer 58.
    ("vlie-ide-change-signature", 58),
    ("vlie-ide-extract", 58),
    ("vlie-lsp-editor-state", 58),
    ("vlie-lsp-memory", 58),
    ("vlie-lsp-scheduling", 58),
    ("vlie-lsp-watch", 58),
    ("vlie-test-support", 58),
    ("vlied-output", 58),
    // Layer 59.
    ("vlie-gold", 59),
    ("vlie-ide-code-actions", 59),
    ("vlie-lsp-execution", 59),
    ("vlie-script", 59),
    ("vlied-check", 59),
    ("vlied-logging", 59),
    ("vlied-transport", 59),
    // Layer 60.
    ("vlie-lsp-delivery", 60),
    ("vlie-lsp-usage-collection", 60),
    ("vlie-testsuite", 60),
    ("vlied-format", 60),
    ("vlied-watch", 60),
    // Layer 61.
    ("vlie-agent-setup-tests", 61),
    ("vlie-analysis-tests", 61),
    ("vlie-bench-harness-tests", 61),
    ("vlie-bench-interactive-tests", 61),
    ("vlie-bench-tests", 61),
    ("vlie-binary-library-tests", 61),
    ("vlie-cfg-tests", 61),
    ("vlie-compiler-options-tests", 61),
    ("vlie-config-tests", 61),
    ("vlie-core-tests", 61),
    ("vlie-corpus-tests", 61),
    ("vlie-declaration-tests", 61),
    ("vlie-diagnostics-tests", 61),
    ("vlie-extension-abi-tests", 61),
    ("vlie-extension-starlark-tests", 61),
    ("vlie-extension-wasm-tests", 61),
    ("vlie-fixtures-tests", 61),
    ("vlie-format-document-tests", 61),
    ("vlie-formatter-tests", 61),
    ("vlie-gold-tests", 61),
    ("vlie-hir-tests", 61),
    ("vlie-ide-tests", 61),
    ("vlie-ide-text-search-tests", 61),
    ("vlie-inference-branch-coverage-tests", 61),
    ("vlie-inference-call-completion-tests", 61),
    ("vlie-inference-dataframe-kotlin-tests", 61),
    ("vlie-inference-expression-disambiguation-tests", 61),
    ("vlie-inference-flow-attribution-tests", 61),
    ("vlie-inference-functional-tests", 61),
    ("vlie-inference-lowering-facts-tests", 61),
    ("vlie-inference-member-attribution-tests", 61),
    ("vlie-inference-operand-attribution-tests", 61),
    ("vlie-inference-receiver-constraints-tests", 61),
    ("vlie-inference-receiver-lookup-tests", 61),
    ("vlie-inference-type-attribution-tests", 61),
    ("vlie-inference-type-lookup-tests", 61),
    ("vlie-inference-tests", 61),
    ("vlie-ipc-tests", 61),
    ("vlie-lsp-disk-changes", 61),
    ("vlie-lsp-scheduling-tests", 61),
    ("vlie-lsp-watch-tests", 61),
    ("vlie-lsp-workspace-indexing", 61),
    ("vlie-mcp-tests", 61),
    ("vlie-name-resolution-tests", 61),
    ("vlie-oracle-tests", 61),
    ("vlie-parser-tests", 61),
    ("vlie-project-tests", 61),
    ("vlie-release-check-tests", 61),
    ("vlie-runtime-tests", 61),
    ("vlie-salsa-tests", 61),
    ("vlie-script-api-tests", 61),
    ("vlie-script-execution-tests", 61),
    ("vlie-script-tests", 61),
    ("vlie-store-tests", 61),
    ("vlie-sync-inputs-tests", 61),
    ("vlie-syntax-check-java-tests", 61),
    ("vlie-syntax-check-kotlin-tests", 61),
    ("vlie-syntax-kind-tests", 61),
    ("vlie-test-mocks-tests", 61),
    ("vlie-test-support-tests", 61),
    ("vlie-tests", 61),
    ("vlie-type-tests", 61),
    ("vlie-vfs-tests", 61),
    ("vlie-workspace-extensions-tests", 61),
    ("vlie-workspace-git-tests", 61),
    ("vlie-workspace-tests", 61),
    ("vlie-workspace-writes-tests", 61),
    ("vlie-xtask-core-tests", 61),
    ("vlie-xtask-editor-checks-tests", 61),
    ("vlie-xtask-guide-tests", 61),
    ("vlie-xtask-release-tests", 61),
    ("vlie-xtask-test-stores-tests", 61),
    ("vlie-xtask-tests", 61),
    ("vlie-xtask-verify-tests", 61),
    // Layer 62.
    ("vlie-lsp-session", 62),
    // Layer 63.
    ("vlie-lsp", 63),
    ("vlie-lsp-tests", 63),
    // Layer 64.
    ("vlied-edit-commands", 64),
    ("vlied-tests", 64),
    // Layer 65.
    ("vlied-script-commands", 65),
    // Layer 66.
    ("vlie-test-mocks", 66),
    ("vlied-engine", 66),
    // Layer 67.
    ("vlied", 67),
    // Layer 68.
    ("vlie-bench", 68),
];

fn layer_of(name: &str) -> i8 {
    LAYERS
        .iter()
        .find_map(|&(krate, layer)| (krate == name).then_some(layer))
        .unwrap_or_else(|| panic!("{name} has no layer in LAYERS: place the new crate"))
}

/// Every workspace crate, the root package included, with the workspace crates
/// it names in `sections`. When `include_optional` is false, optional
/// dependencies (such as `test-utils`-gated helpers) are excluded.
fn dependencies(sections: &[&str], include_optional: bool) -> BTreeMap<String, Vec<String>> {
    let mut graph = BTreeMap::new();
    for dir in sources::all_package_dirs() {
        let manifest = dir.join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let table = std::fs::read_to_string(&manifest)
            .expect("a manifest must be readable")
            .parse::<toml::Table>()
            .expect("a manifest must be valid TOML");
        let name = table["package"]["name"]
            .as_str()
            .expect("a package must have a name")
            .to_string();
        let mut tables: Vec<&toml::Table> = Vec::new();
        tables.push(&table);
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            tables.extend(targets.values().filter_map(toml::Value::as_table));
        }
        let mut named = Vec::new();
        for table in tables {
            for section in sections {
                let Some(entries) = table.get(*section).and_then(toml::Value::as_table) else {
                    continue;
                };
                for (key, spec) in entries {
                    if !include_optional
                        && spec
                            .get("optional")
                            .and_then(toml::Value::as_bool)
                            .unwrap_or(false)
                    {
                        continue;
                    }
                    let package = spec
                        .get("package")
                        .and_then(toml::Value::as_str)
                        .unwrap_or(key);
                    if package.starts_with("vlie-")
                        || package.starts_with("vlied-")
                        || package == "vlie"
                        || package == "vlied"
                    {
                        named.push(package.to_string());
                    }
                }
            }
        }
        named.sort();
        named.dedup();
        graph.insert(name, named);
    }
    graph
}

fn layer_order_violations(
    graph: &BTreeMap<String, Vec<String>>,
    layers: &BTreeMap<&str, i8>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (krate, named) in graph {
        let Some(&krate_layer) = layers.get(krate.as_str()) else {
            violations.push(format!("{krate} has no layer"));
            continue;
        };
        for dependency in named {
            let Some(&dep_layer) = layers.get(dependency.as_str()) else {
                violations.push(format!("{dependency} has no layer"));
                continue;
            };
            if dep_layer >= krate_layer {
                violations.push(format!(
                    "{krate} (layer {krate_layer}) depends on {dependency} (layer {dep_layer})"
                ));
            }
        }
    }
    violations
}

/// REQ-1000: no crate depends on a crate of its own layer or a higher one.
#[test]
fn dependencies_flow_to_lower_layers_only() {
    let graph = dependencies(&["dependencies", "build-dependencies"], true);
    for krate in graph.keys() {
        layer_of(krate);
    }
    for (krate, _) in LAYERS {
        assert!(graph.contains_key(*krate), "LAYERS names no crate {krate}");
    }
    let layers: BTreeMap<&str, i8> = LAYERS.iter().copied().collect();
    let violations = layer_order_violations(&graph, &layers);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn layer_order_and_inline_test_scanners_reject_violations() {
    let layers = BTreeMap::from([("low", 1), ("mid", 2), ("high", 3)]);
    let bad_graph = BTreeMap::from([
        ("low".to_string(), vec!["high".to_string()]),
        ("mid".to_string(), vec!["mid".to_string()]),
        ("high".to_string(), vec!["low".to_string()]),
    ]);
    let violations = layer_order_violations(&bad_graph, &layers);
    assert_eq!(violations.len(), 2, "{violations:?}");

    assert!(is_test_attr("#[test]"));
    assert!(is_test_attr("#[core::prelude::v1::test]"));
    assert!(is_test_attr("#[tokio::test]"));
    assert!(is_test_attr("#[tokio::test(flavor = \"multi_thread\")]"));
    assert!(!is_test_attr("#[cfg(test)]"));
    assert!(!is_test_attr("#[tokio::test_helper]"));

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("clean.rs"), "pub fn a() {}\n").unwrap();
    assert_eq!(count_inline_tests(dir.path()), 0);
    std::fs::write(dir.path().join("dirty.rs"), "#[test]\nfn stray() {}\n").unwrap();
    assert_eq!(count_inline_tests(dir.path()), 1);
}

fn reader_writer_violations(
    graph: &BTreeMap<String, Vec<String>>,
    readers: &BTreeSet<String>,
    writers: &[&str],
) -> Vec<String> {
    let mut violations = Vec::new();
    for reader in readers {
        let mut pending = vec![reader.as_str()];
        let mut seen = BTreeSet::new();
        while let Some(package) = pending.pop() {
            if !seen.insert(package) {
                continue;
            }
            if writers.contains(&package) {
                violations.push(format!(
                    "reader {reader} reaches source-writing crate {package}"
                ));
            }
            match graph.get(package) {
                Some(deps) => pending.extend(deps.iter().map(String::as_str)),
                None => violations.push(format!("{package} missing from dependency graph")),
            }
        }
    }
    violations
}

/// The source-editing owners and the readers of the language model. Readers
/// can return text or edit descriptions as values, but never depend on the
/// transaction or source-writing mechanism, directly or through a dependency.
#[test]
fn reading_crates_do_not_depend_on_source_writers() {
    const WRITERS: &[&str] = &[
        "vlie-workspace-writes",
        "vlie-ide-edit",
        "vlie-ide-code-actions",
        "vlie-ide-change-signature",
        "vlie-ide-extract",
        "vlie-ide-parameter-edits",
        "vlie-ide-rename",
        "vlied-format",
        "vlie-script-execution",
        "vlied-edit-commands",
        "vlied-script-commands",
    ];
    let graph = dependencies(&["dependencies", "build-dependencies"], true);
    let root = workspace_root();
    let mut readers = BTreeSet::new();
    for directory in sources::all_package_dirs() {
        let Ok(relative) = directory.strip_prefix(root) else {
            continue;
        };
        let path = relative.to_string_lossy();
        if ["crates/analysis/", "crates/frontend/", "crates/infer/"]
            .iter()
            .any(|prefix| path.starts_with(*prefix))
            || path.starts_with("crates/ide/")
        {
            let name = relative.file_name().unwrap().to_string_lossy().into_owned();
            if !WRITERS.contains(&name.as_str()) {
                readers.insert(name);
            }
        }
    }
    readers.extend(
        [
            "vlie-script-api",
            "vlied-check",
            "vlied-watch",
            "vlied-navigation",
            "vlied-output",
            "vlie-lsp-protocol",
            "vlie-lsp-execution",
            "vlie-lsp-scheduling",
            "vlie-lsp-usage-collection",
            "vlie-lsp-delivery",
            "vlie-lsp-memory",
            "vlie-lsp-workspace-indexing",
            "vlie-lsp-watch",
            "vlie-lsp-editor-state",
            "vlie-lsp-disk-changes",
        ]
        .map(str::to_owned),
    );
    let violations = reader_writer_violations(&graph, &readers, WRITERS);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn reader_writer_check_rejects_direct_and_transitive_writer_dependencies() {
    let graph = BTreeMap::from([
        ("reader-direct".to_owned(), vec!["writer".to_owned()]),
        ("reader-transitive".to_owned(), vec!["middle".to_owned()]),
        ("middle".to_owned(), vec!["writer".to_owned()]),
        ("reader-clean".to_owned(), vec!["helper".to_owned()]),
        ("helper".to_owned(), vec![]),
        ("writer".to_owned(), vec![]),
    ]);
    let readers = BTreeSet::from([
        "reader-direct".to_owned(),
        "reader-transitive".to_owned(),
        "reader-clean".to_owned(),
        "reader-missing".to_owned(),
    ]);
    let violations = reader_writer_violations(&graph, &readers, &["writer"]);
    assert_eq!(violations.len(), 3, "{violations:?}");
    assert!(violations.iter().any(|v| v.contains("reader-direct")));
    assert!(violations.iter().any(|v| v.contains("reader-transitive")));
    assert!(
        violations
            .iter()
            .any(|v| v.contains("reader-missing missing from dependency graph"))
    );
    assert!(!violations.iter().any(|v| v.contains("reader-clean")));
}

fn lsp_protocol_disk_access_violations(src_dir: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for file in sources::rust_files(src_dir, |_| false) {
        let text = sources::read(&file);
        if text.contains("std::fs::")
            || text.contains("use std::fs")
            || text.contains("rewrite_workspace_file")
            || text.contains("tempfile::")
        {
            violations.push(format!(
                "{} accesses the filesystem from the protocol",
                file.display()
            ));
        }
    }
    violations
}

/// The protocol owns codecs and conversions; file paths and file content
/// storage are the responsibility of editor and usage state.
#[test]
fn lsp_protocol_has_no_disk_access() {
    let root = workspace_root().join("crates/app/vlie-lsp-protocol/src");
    let violations = lsp_protocol_disk_access_violations(&root);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn lsp_protocol_disk_access_check_rejects_filesystem_usage() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("clean.rs"), "pub fn codec() {}\n").unwrap();
    assert!(lsp_protocol_disk_access_violations(dir.path()).is_empty());

    std::fs::write(
        dir.path().join("fs_call.rs"),
        "pub fn bad() { let _ = std::fs::read(\"a\"); }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("fs_use.rs"), "use std::fs;\n").unwrap();
    std::fs::write(
        dir.path().join("rewrite.rs"),
        "pub fn bad() { rewrite_workspace_file(); }\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("tmp.rs"),
        "pub fn bad() { let _ = tempfile::tempdir(); }\n",
    )
    .unwrap();
    let violations = lsp_protocol_disk_access_violations(dir.path());
    assert_eq!(violations.len(), 4, "{violations:?}");
}

/// Parsed dependency metadata for feature-aware closure resolution.
struct DepSpec {
    key: String,
    package: String,
    optional: bool,
    default_features: bool,
    features: Vec<String>,
}

/// Parsed manifest metadata for workspace feature-closure checks.
struct PackageManifest {
    deps: Vec<DepSpec>,
    features: BTreeMap<String, Vec<String>>,
}

fn load_package_manifests() -> BTreeMap<String, PackageManifest> {
    let mut manifests = BTreeMap::new();
    for dir in sources::all_package_dirs() {
        let manifest = dir.join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let table = std::fs::read_to_string(&manifest)
            .expect("a manifest must be readable")
            .parse::<toml::Table>()
            .expect("a manifest must be valid TOML");
        let name = table["package"]["name"]
            .as_str()
            .expect("a package must have a name")
            .to_string();

        let mut features = BTreeMap::new();
        if let Some(tbl) = table.get("features").and_then(toml::Value::as_table) {
            for (feat, val) in tbl {
                let items = val
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(toml::Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect();
                features.insert(feat.clone(), items);
            }
        }

        let mut tables: Vec<&toml::Table> = vec![&table];
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            tables.extend(targets.values().filter_map(toml::Value::as_table));
        }

        let mut deps = Vec::new();
        for tbl in tables {
            for section in ["dependencies", "build-dependencies"] {
                let Some(entries) = tbl.get(section).and_then(toml::Value::as_table) else {
                    continue;
                };
                for (key, spec) in entries {
                    let package = spec
                        .get("package")
                        .and_then(toml::Value::as_str)
                        .unwrap_or(key)
                        .to_owned();
                    let optional = spec
                        .get("optional")
                        .and_then(toml::Value::as_bool)
                        .unwrap_or(false);
                    let default_features = spec
                        .get("default-features")
                        .and_then(toml::Value::as_bool)
                        .unwrap_or(true);
                    let dep_features = spec
                        .get("features")
                        .and_then(toml::Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(toml::Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect();
                    deps.push(DepSpec {
                        key: key.clone(),
                        package,
                        optional,
                        default_features,
                        features: dep_features,
                    });
                }
            }
        }
        manifests.insert(name, PackageManifest { deps, features });
    }
    manifests
}

/// Resolve the transitive workspace package and feature closure of `root_pkg`
/// starting with its `default` feature, including optional dependencies
/// activated by default or transitive features.
fn resolve_feature_closure(
    root_pkg: &str,
    manifests: &BTreeMap<String, PackageManifest>,
) -> (BTreeSet<String>, BTreeSet<(String, String)>) {
    let mut visited_pkgs = BTreeSet::new();
    let mut enabled_deps: BTreeSet<(String, String)> = BTreeSet::new();
    let mut active_features: BTreeSet<(String, String)> = BTreeSet::new();
    let mut weak_features: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let mut pkg_queue = vec![root_pkg.to_owned()];
    let mut feat_queue: Vec<(String, String)> = Vec::new();
    if manifests
        .get(root_pkg)
        .is_some_and(|m| m.features.contains_key("default"))
    {
        feat_queue.push((root_pkg.to_owned(), "default".to_owned()));
    }

    let enable_dep =
        |pkg: &str,
         dep: &DepSpec,
         manifests: &BTreeMap<String, PackageManifest>,
         enabled_deps: &mut BTreeSet<(String, String)>,
         pkg_queue: &mut Vec<String>,
         feat_queue: &mut Vec<(String, String)>,
         weak_features: &BTreeMap<(String, String), Vec<String>>| {
            if !enabled_deps.insert((pkg.to_owned(), dep.key.clone())) {
                return;
            }
            if manifests.contains_key(&dep.package) {
                pkg_queue.push(dep.package.clone());
                if dep.default_features
                    && manifests
                        .get(&dep.package)
                        .is_some_and(|m| m.features.contains_key("default"))
                {
                    feat_queue.push((dep.package.clone(), "default".to_owned()));
                }
                for f in &dep.features {
                    feat_queue.push((dep.package.clone(), f.clone()));
                }
                if let Some(weak) = weak_features.get(&(pkg.to_owned(), dep.key.clone())) {
                    for f in weak {
                        feat_queue.push((dep.package.clone(), f.clone()));
                    }
                }
            }
        };

    while !pkg_queue.is_empty() || !feat_queue.is_empty() {
        while let Some(pkg) = pkg_queue.pop() {
            if !visited_pkgs.insert(pkg.clone()) {
                continue;
            }
            if let Some(manifest) = manifests.get(&pkg) {
                for dep in &manifest.deps {
                    if !dep.optional {
                        enable_dep(
                            &pkg,
                            dep,
                            manifests,
                            &mut enabled_deps,
                            &mut pkg_queue,
                            &mut feat_queue,
                            &weak_features,
                        );
                    }
                }
            }
        }

        while let Some((pkg, feat)) = feat_queue.pop() {
            if !active_features.insert((pkg.clone(), feat.clone())) {
                continue;
            }
            let Some(manifest) = manifests.get(&pkg) else {
                continue;
            };
            // Implicit optional-dependency feature.
            for dep in manifest.deps.iter().filter(|d| d.optional && d.key == feat) {
                enable_dep(
                    &pkg,
                    dep,
                    manifests,
                    &mut enabled_deps,
                    &mut pkg_queue,
                    &mut feat_queue,
                    &weak_features,
                );
            }
            let Some(directives) = manifest.features.get(&feat) else {
                continue;
            };
            for directive in directives {
                if let Some(dep_key) = directive.strip_prefix("dep:") {
                    for dep in manifest.deps.iter().filter(|d| d.key == dep_key) {
                        enable_dep(
                            &pkg,
                            dep,
                            manifests,
                            &mut enabled_deps,
                            &mut pkg_queue,
                            &mut feat_queue,
                            &weak_features,
                        );
                    }
                } else if let Some((raw_dep, sub_feat)) = directive.split_once('/') {
                    let (dep_key, is_weak) = raw_dep
                        .strip_suffix('?')
                        .map_or((raw_dep, false), |k| (k, true));
                    if is_weak {
                        weak_features
                            .entry((pkg.clone(), dep_key.to_owned()))
                            .or_default()
                            .push(sub_feat.to_owned());
                        if enabled_deps.contains(&(pkg.clone(), dep_key.to_owned())) {
                            for dep in manifest.deps.iter().filter(|d| d.key == dep_key) {
                                feat_queue.push((dep.package.clone(), sub_feat.to_owned()));
                            }
                        }
                    } else {
                        for dep in manifest.deps.iter().filter(|d| d.key == dep_key) {
                            enable_dep(
                                &pkg,
                                dep,
                                manifests,
                                &mut enabled_deps,
                                &mut pkg_queue,
                                &mut feat_queue,
                                &weak_features,
                            );
                            feat_queue.push((dep.package.clone(), sub_feat.to_owned()));
                        }
                    }
                } else {
                    feat_queue.push((pkg.clone(), directive.clone()));
                }
            }
        }
    }

    (visited_pkgs, active_features)
}

fn shipped_binary_leak_violations(
    binary: &str,
    manifests: &BTreeMap<String, PackageManifest>,
    forbidden: &BTreeSet<String>,
) -> Vec<String> {
    let mut violations = Vec::new();
    let (seen, active_features) = resolve_feature_closure(binary, manifests);
    let leaked: Vec<&String> = seen.intersection(forbidden).collect();
    if !leaked.is_empty() {
        violations.push(format!(
            "shipped binary `{binary}` transitively depends on test/dev crates: {leaked:?}"
        ));
    }
    let test_utils_leaks: Vec<String> = active_features
        .iter()
        .filter(|(_, feat)| feat == "test-utils")
        .map(|(pkg, feat)| format!("{pkg}/{feat}"))
        .collect();
    if !test_utils_leaks.is_empty() {
        violations.push(format!(
            "shipped binary `{binary}` transitively enables `test-utils`: {test_utils_leaks:?}"
        ));
    }
    violations
}

fn production_test_utils_violations(root: &Path, package_dirs: &[PathBuf]) -> Vec<String> {
    let mut feature_leaks = Vec::new();
    for dir in package_dirs {
        let rel = dir
            .strip_prefix(root)
            .unwrap_or(dir.as_path())
            .to_string_lossy()
            .replace('\\', "/");
        if rel.starts_with("tests/crates/") || rel.starts_with("crates/tools/") {
            continue;
        }
        let table: toml::Table = sources::read(&dir.join("Cargo.toml"))
            .parse()
            .expect("package Cargo.toml");
        if let Some(deps) = table.get("dependencies").and_then(toml::Value::as_table) {
            for (dep, spec) in deps {
                if let Some(features) = spec.get("features").and_then(toml::Value::as_array)
                    && features.iter().any(|f| f.as_str() == Some("test-utils"))
                {
                    feature_leaks.push(format!("{rel}: [dependencies].{dep} enables test-utils"));
                }
            }
        }
    }
    feature_leaks
}

/// Shipped binaries (`vlie`, `vlied`) never depend transitively on any test
/// crate (`tests/crates/*`), any development tool (`crates/tools/*`), or any
/// `test-utils` feature — including optional dependencies enabled through
/// default or transitive features.
#[test]
fn shipped_binaries_depend_on_no_test_or_dev_tools() {
    let root = workspace_root();
    let manifests = load_package_manifests();
    let mut forbidden = BTreeSet::new();
    for dir in sources::workspace_member_dirs() {
        let rel = dir
            .strip_prefix(root)
            .expect("member inside workspace")
            .to_string_lossy()
            .replace('\\', "/");
        if rel.starts_with("tests/crates/") || rel.starts_with("crates/tools/") {
            let table: toml::Table = sources::read(&dir.join("Cargo.toml"))
                .parse()
                .expect("member Cargo.toml");
            let name = table["package"]["name"].as_str().expect("package name");
            forbidden.insert(name.to_owned());
        }
    }
    assert!(
        !forbidden.is_empty(),
        "expected test/dev crates under tests/crates/ and crates/tools/"
    );

    let mut violations = Vec::new();
    for binary in ["vlie", "vlied"] {
        violations.extend(shipped_binary_leak_violations(
            binary, &manifests, &forbidden,
        ));
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));

    let feature_leaks = production_test_utils_violations(root, &sources::all_package_dirs());
    assert!(
        feature_leaks.is_empty(),
        "production crates must not enable `test-utils`:\n    {}",
        feature_leaks.join("\n    ")
    );
}

#[test]
fn shipped_binary_check_rejects_test_crates_and_test_utils_features() {
    let manifests = BTreeMap::from([
        (
            "vlie".to_owned(),
            PackageManifest {
                deps: vec![DepSpec {
                    key: "mid".to_owned(),
                    package: "mid".to_owned(),
                    optional: false,
                    default_features: true,
                    features: vec![],
                }],
                features: BTreeMap::from([(
                    "default".to_owned(),
                    vec!["mid/test-utils".to_owned()],
                )]),
            },
        ),
        (
            "mid".to_owned(),
            PackageManifest {
                deps: vec![DepSpec {
                    key: "vlie-test-support".to_owned(),
                    package: "vlie-test-support".to_owned(),
                    optional: true,
                    default_features: true,
                    features: vec![],
                }],
                features: BTreeMap::from([(
                    "test-utils".to_owned(),
                    vec!["dep:vlie-test-support".to_owned()],
                )]),
            },
        ),
        (
            "vlie-test-support".to_owned(),
            PackageManifest {
                deps: vec![],
                features: BTreeMap::new(),
            },
        ),
        (
            "clean-bin".to_owned(),
            PackageManifest {
                deps: vec![],
                features: BTreeMap::new(),
            },
        ),
    ]);
    let forbidden = BTreeSet::from(["vlie-test-support".to_owned()]);
    let leaks = shipped_binary_leak_violations("vlie", &manifests, &forbidden);
    assert_eq!(leaks.len(), 2, "{leaks:?}");
    assert!(shipped_binary_leak_violations("clean-bin", &manifests, &forbidden).is_empty());

    let dir = tempfile::tempdir().unwrap();
    let prod = dir.path().join("crates/app/demo");
    let tool = dir.path().join("crates/tools/demo-tool");
    std::fs::create_dir_all(&prod).unwrap();
    std::fs::create_dir_all(&tool).unwrap();
    let bad_toml = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n\
                    [dependencies]\nhelper = { path = \"../h\", features = [\"test-utils\"] }\n";
    std::fs::write(prod.join("Cargo.toml"), bad_toml).unwrap();
    std::fs::write(tool.join("Cargo.toml"), bad_toml).unwrap();
    let feature_leaks = production_test_utils_violations(dir.path(), &[prod, tool]);
    assert_eq!(feature_leaks.len(), 1, "{feature_leaks:?}");
    assert!(feature_leaks[0].contains("crates/app/demo"));
}

fn client_dependency_violations(graph: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    const EXPECTED: &[(&str, &[&str])] = &[
        (
            "vlie",
            &[
                "vlie-agent-setup",
                "vlie-config",
                "vlie-ipc",
                "vlie-release-check",
            ],
        ),
        ("vlie-agent-setup", &["vlie-ipc"]),
        ("vlie-config", &["vlie-core"]),
        ("vlie-ipc", &[]),
    ];
    let mut violations = Vec::new();
    for &(krate, expected) in EXPECTED {
        let actual = graph.get(krate).map(Vec::as_slice);
        let matches = actual.is_some_and(|deps| {
            deps.len() == expected.len() && deps.iter().zip(expected).all(|(a, b)| a == b)
        });
        if !matches {
            violations.push(format!(
                "{krate}: expected dependencies {expected:?}, got {actual:?}"
            ));
        }
    }
    violations
}

/// REQ-0762: the client links only lightweight CLI/transport crates and never
/// links the analysis engine.
#[test]
fn the_client_depends_on_transport_and_configuration() {
    let graph = dependencies(&["dependencies", "build-dependencies"], false);
    let violations = client_dependency_violations(&graph);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn client_dependency_check_rejects_forbidden_dependencies() {
    let mut graph = BTreeMap::from([
        (
            "vlie".to_owned(),
            vec![
                "vlie-agent-setup".to_owned(),
                "vlie-config".to_owned(),
                "vlie-ipc".to_owned(),
                "vlie-release-check".to_owned(),
            ],
        ),
        ("vlie-agent-setup".to_owned(), vec!["vlie-ipc".to_owned()]),
        ("vlie-config".to_owned(), vec!["vlie-core".to_owned()]),
        ("vlie-ipc".to_owned(), vec![]),
    ]);
    assert!(client_dependency_violations(&graph).is_empty());

    graph
        .get_mut("vlie")
        .unwrap()
        .push("vlie-analysis".to_owned());
    let violations = client_dependency_violations(&graph);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("vlie-analysis"));
}

fn vfs_salsa_coupling_violations(graph: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut violations = Vec::new();
    for (krate, other) in [("vlie-vfs", "vlie-salsa"), ("vlie-salsa", "vlie-vfs")] {
        let Some(deps) = graph.get(krate) else {
            violations.push(format!("{krate} missing from dependency graph"));
            continue;
        };
        if deps.iter().any(|d| d == other) {
            violations.push(format!("{krate} must not depend on {other}"));
        }
    }
    violations
}

/// REQ-1000: the VFS and the Salsa database stay independent of each other,
/// in every dependency section, because `vlie-workspace` bridges them.
#[test]
fn vfs_and_salsa_do_not_depend_on_each_other() {
    let graph = dependencies(
        &["dependencies", "build-dependencies", "dev-dependencies"],
        true,
    );
    let violations = vfs_salsa_coupling_violations(&graph);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn vfs_salsa_coupling_check_rejects_mutual_dependencies() {
    let clean = BTreeMap::from([
        ("vlie-vfs".to_owned(), vec!["vlie-core".to_owned()]),
        ("vlie-salsa".to_owned(), vec!["vlie-core".to_owned()]),
    ]);
    assert!(vfs_salsa_coupling_violations(&clean).is_empty());

    let vfs_to_salsa = BTreeMap::from([
        ("vlie-vfs".to_owned(), vec!["vlie-salsa".to_owned()]),
        ("vlie-salsa".to_owned(), vec![]),
    ]);
    assert_eq!(vfs_salsa_coupling_violations(&vfs_to_salsa).len(), 1);

    let salsa_to_vfs = BTreeMap::from([
        ("vlie-vfs".to_owned(), vec![]),
        ("vlie-salsa".to_owned(), vec!["vlie-vfs".to_owned()]),
    ]);
    assert_eq!(vfs_salsa_coupling_violations(&salsa_to_vfs).len(), 1);
}

fn workspace_bridge_violations(graph: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let Some(bridge) = graph.get("vlie-workspace") else {
        return vec!["vlie-workspace missing from dependency graph".to_owned()];
    };
    let mut violations = Vec::new();
    for side in ["vlie-vfs", "vlie-salsa", "vlie-project-model"] {
        if !bridge.iter().any(|d| d == side) {
            violations.push(format!("vlie-workspace must depend on {side}"));
        }
    }
    violations
}

/// REQ-1000: the bridge sits above both of its sides.
#[test]
fn workspace_bridge_sits_above_both_inputs() {
    let graph = dependencies(&["dependencies"], false);
    let violations = workspace_bridge_violations(&graph);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn workspace_bridge_check_rejects_missing_inputs() {
    let complete = BTreeMap::from([(
        "vlie-workspace".to_owned(),
        vec![
            "vlie-project-model".to_owned(),
            "vlie-salsa".to_owned(),
            "vlie-vfs".to_owned(),
        ],
    )]);
    assert!(workspace_bridge_violations(&complete).is_empty());

    let missing_vfs = BTreeMap::from([(
        "vlie-workspace".to_owned(),
        vec!["vlie-project-model".to_owned(), "vlie-salsa".to_owned()],
    )]);
    assert_eq!(
        workspace_bridge_violations(&missing_vfs),
        vec!["vlie-workspace must depend on vlie-vfs"]
    );

    let missing_salsa = BTreeMap::from([(
        "vlie-workspace".to_owned(),
        vec!["vlie-project-model".to_owned(), "vlie-vfs".to_owned()],
    )]);
    assert_eq!(
        workspace_bridge_violations(&missing_salsa),
        vec!["vlie-workspace must depend on vlie-salsa"]
    );
}

/// Counts non-comment `#[test]` and `#[tokio::test]` attributes under `src_dir`.
fn count_inline_tests(src_dir: &Path) -> usize {
    let mut total = 0usize;
    for file in sources::rust_files(src_dir, |_| false) {
        let text = sources::read(&file);
        let mut block_depth = 0usize;
        for line in text.lines() {
            let bytes = line.as_bytes();
            let mut out = Vec::with_capacity(bytes.len());
            let mut i = 0;
            while i < bytes.len() {
                if block_depth > 0 {
                    if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                        block_depth += 1;
                        i += 2;
                    } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        block_depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    block_depth += 1;
                    i += 2;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            let code = String::from_utf8_lossy(&out);
            let trimmed = code.trim();
            if is_test_attr(trimmed) {
                total += 1;
            }
        }
    }
    total
}

fn is_test_attr(trimmed: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix("#[") else {
        return false;
    };
    let Some(inner) = rest.strip_suffix(']') else {
        return false;
    };
    let inner = inner.trim();
    if inner == "test" || inner == "core::prelude::v1::test" {
        return true;
    }
    if let Some(after) = inner.strip_prefix("tokio::test") {
        let after = after.trim();
        return after.is_empty() || (after.starts_with('(') && after.ends_with(')'));
    }
    false
}

fn stray_test_location_violations(root: &Path, package_dirs: &[PathBuf]) -> Vec<String> {
    let mut stray = Vec::new();
    if root.join("tests/it").exists() {
        stray.push("root integration tests belong under tests/crates".to_owned());
    }
    for dir in package_dirs {
        let is_root = dir.as_path() == root;
        if !is_root && !dir.starts_with(root.join("crates")) {
            continue;
        }
        if !is_root && dir.join("tests").exists() {
            stray.push(format!("{} owns a tests directory", dir.display()));
        }
        let src = dir.join("src");
        if src.is_dir() {
            let count = count_inline_tests(&src);
            if count > 0 {
                stray.push(format!("{} has {count} inline tests", src.display()));
            }
        }
    }
    stray
}

/// Every shipped test is held by a companion crate.
#[test]
fn no_tests_directories_under_crates_or_root_it() {
    let root = workspace_root();
    let stray = stray_test_location_violations(root, &sources::all_package_dirs());
    assert!(
        stray.is_empty(),
        "all test code belongs under tests/crates:\n{}",
        stray.join("\n")
    );
}

#[test]
fn stray_test_location_check_rejects_crate_tests_dirs_root_it_and_inline_tests() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clean = root.join("crates/clean");
    let companion = root.join("tests/crates/clean-tests");
    std::fs::create_dir_all(clean.join("src")).unwrap();
    std::fs::create_dir_all(companion.join("tests")).unwrap();
    std::fs::write(clean.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    assert!(
        stray_test_location_violations(
            root,
            &[root.to_path_buf(), clean.clone(), companion.clone()]
        )
        .is_empty()
    );

    let bad_crate = root.join("crates/dirty");
    std::fs::create_dir_all(bad_crate.join("tests")).unwrap();
    std::fs::create_dir_all(bad_crate.join("src")).unwrap();
    std::fs::write(bad_crate.join("src/lib.rs"), "#[test]\nfn inline() {}\n").unwrap();
    std::fs::create_dir_all(root.join("tests/it")).unwrap();
    let violations =
        stray_test_location_violations(root, &[root.to_path_buf(), clean, bad_crate, companion]);
    assert_eq!(violations.len(), 3, "{violations:?}");
}

/// The part of a source file above its test module. Tests write fixtures and
/// read them back. A `#[cfg(test)]` item before the module, such as a
/// test-only helper or a test module in a file of its own, doesn't end it.
fn above_the_tests(text: &str) -> &str {
    text.split("#[cfg(test)]\nmod tests {")
        .next()
        .unwrap_or_default()
}

#[test]
fn a_test_module_in_its_own_file_hides_no_code_below_it() {
    let text = "#[cfg(test)]\nmod tests;\n\nfn read() {}\n\n\
                #[cfg(test)]\nmod tests {\n    fn fixture() {}\n}\n";
    let code = above_the_tests(text);
    assert!(code.contains("fn read()"), "{code}");
    assert!(!code.contains("fn fixture()"), "{code}");
}

fn direct_fs_read_violations(source_dir: &Path, required_stages: &[(&str, &str)]) -> Vec<String> {
    let files = sources::rust_files(source_dir, |_| false);
    let mut visited = vec![false; required_stages.len()];
    let mut violations = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(source_dir)
            .expect("a workspace source path");
        if relative
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "tests.rs" || n.ends_with("_tests.rs"))
        {
            continue;
        }
        let text = sources::read(&file);
        let code = above_the_tests(&text);
        for (idx, (stage, sentinel)) in required_stages.iter().enumerate() {
            if relative == Path::new(*stage) {
                if !code.contains(*sentinel) {
                    violations.push(format!("the scan must reach {sentinel} in {stage}"));
                }
                visited[idx] = true;
            }
        }
        for call in ["fs::read(", "fs::read_to_string(", "File::open("] {
            if code.contains(call) {
                violations.push(format!(
                    "{} reads a file with {call} instead of vlie_vfs::DiskReader",
                    file.display()
                ));
            }
        }
    }
    for ((stage, _), was_visited) in required_stages.iter().zip(visited) {
        if !was_visited {
            violations.push(format!("the scan must visit {stage}"));
        }
    }
    violations
}

/// REQ-1008: `vlie-workspace` reads no source file from the filesystem itself:
/// source text arrives through the VFS `TextLoader` / `DiskReader`.
#[test]
fn workspace_reads_source_text_through_the_vfs_only() {
    let source = workspace_root().join("crates/workspace/vlie-workspace/src");
    // Each sentinel must be reached by the production-code scan in its
    // source-relative stage, even when a test-only item precedes it.
    let stages = [
        ("bootstrap/model.rs", "fn synced_model("),
        ("bootstrap/discovery.rs", "fn discover_workspace("),
        ("bootstrap/apply.rs", "fn apply_workspace_scan("),
        ("bootstrap/synced.rs", "fn synced_modules("),
        ("bootstrap/walk.rs", "fn walk_source_files("),
    ];
    let violations = direct_fs_read_violations(&source, &stages);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn direct_fs_read_check_rejects_fs_reads_above_test_module() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("clean.rs"),
        "fn stage() {}\n\n#[cfg(test)]\nmod tests {\n    fn ok() { let _ = std::fs::read(\"x\"); }\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("extra_tests.rs"),
        "fn ok() { let _ = std::fs::read_to_string(\"x\"); }\n",
    )
    .unwrap();
    assert!(direct_fs_read_violations(root, &[("clean.rs", "fn stage(")]).is_empty());

    std::fs::write(
        root.join("bad_read.rs"),
        "fn a() { let _ = fs::read(\"x\"); }\n\
         fn b() { let _ = fs::read_to_string(\"y\"); }\n\
         fn c() { let _ = File::open(\"z\"); }\n",
    )
    .unwrap();
    let violations = direct_fs_read_violations(root, &[("missing.rs", "fn nope(")]);
    assert_eq!(violations.len(), 4, "{violations:?}");
    assert!(violations.iter().any(|v| v.contains("fs::read(")));
    assert!(violations.iter().any(|v| v.contains("fs::read_to_string(")));
    assert!(violations.iter().any(|v| v.contains("File::open(")));
    assert!(violations.iter().any(|v| v.contains("missing.rs")));
}

fn responsibility_description_violations(
    specification: &str,
    package_dirs: &[PathBuf],
) -> Vec<String> {
    let mut violations = Vec::new();
    let Some((_, section)) = specification.split_once("### Workspace crates\n") else {
        return vec!["missing `### Workspace crates` section".to_owned()];
    };
    let Some((inventory, _)) = section.split_once("### Crate naming rule\n") else {
        return vec!["missing `### Crate naming rule` section".to_owned()];
    };
    let mut descriptions = BTreeMap::new();
    for line in inventory.lines() {
        let Some(row) = line.strip_prefix("| `") else {
            continue;
        };
        let Some((name, rest)) = row.split_once('`') else {
            violations.push(format!("malformed crate name row: {line}"));
            continue;
        };
        let Some((_, description)) = rest.split_once(" | ") else {
            violations.push(format!("malformed purpose column: {line}"));
            continue;
        };
        let Some(description) = description.strip_suffix(" |") else {
            violations.push(format!("missing end of purpose row: {line}"));
            continue;
        };
        let description = description.trim();
        if descriptions.insert(name, description).is_some() {
            violations.push(format!("duplicate purpose for {name}"));
        }
    }
    for directory in package_dirs {
        let manifest: toml::Table = sources::read(&directory.join("Cargo.toml"))
            .parse()
            .expect("valid package manifest");
        let package = &manifest["package"];
        let name = package["name"].as_str().expect("package name");
        let description = package["description"]
            .as_str()
            .expect("package description");
        let spec_description = descriptions.remove(name);
        if spec_description != Some(description) {
            violations.push(format!(
                "{name}: manifest {description:?} disagrees with SPC-0100 {spec_description:?}"
            ));
        }
        // Binary-only and integration-test-only packages document their
        // responsibility at the executable or integration target root.
        let source_root = ["src/lib.rs", "src/main.rs", "tests/it/main.rs"]
            .into_iter()
            .map(|path| directory.join(path))
            .find(|path| path.is_file())
            .or_else(|| {
                manifest
                    .get("test")
                    .and_then(toml::Value::as_array)
                    .and_then(|tests| tests.iter().find_map(|test| test.get("path")?.as_str()))
                    .map(|path| directory.join(path))
            })
            .or_else(|| {
                let mut roots: Vec<_> = std::fs::read_dir(directory.join("tests"))
                    .ok()?
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .map(|path| {
                        if path.is_dir() {
                            path.join("main.rs")
                        } else {
                            path
                        }
                    })
                    .filter(|path| {
                        path.is_file() && path.extension().is_some_and(|ext| ext == "rs")
                    })
                    .collect();
                roots.sort();
                roots.into_iter().next()
            });
        let Some(source_root) = source_root else {
            violations.push(format!("{name} has no crate or integration target root"));
            continue;
        };
        let source = sources::read(&source_root);
        let documented = source
            .lines()
            .skip_while(|line| !line.starts_with("//!"))
            .map_while(|line| line.strip_prefix("//!"))
            .map(str::trim)
            .skip_while(|line| line.is_empty())
            .take_while(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if documented != description {
            violations.push(format!(
                "{name}: {} doc {documented:?} disagrees with Cargo.toml {description:?}",
                source_root.display()
            ));
        }
    }
    if !descriptions.is_empty() {
        violations.push(format!("SPC-0100 names absent crates: {descriptions:?}"));
    }
    violations
}

/// The package description, crate documentation and architecture record use
/// the same responsibility sentence for each workspace package.
#[test]
fn every_crate_has_one_responsibility_description() {
    let specification =
        sources::read(&workspace_root().join("project/specs/SPC-0100-vlie-architecture.md"));
    let violations =
        responsibility_description_violations(&specification, &sources::all_package_dirs());
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn responsibility_description_check_rejects_mismatched_manifest_spec_or_doc() {
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("demo");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::write(
        pkg.join("Cargo.toml"),
        "[package]\nname = \"vlie-demo\"\nversion = \"0.1.0\"\n\
         description = \"One clear sentence.\"\n",
    )
    .unwrap();
    std::fs::write(pkg.join("src/lib.rs"), "//! One clear sentence.\n").unwrap();

    let matching_spec = "### Workspace crates\n\
                         | Crate | Purpose |\n\
                         | `vlie-demo` | One clear sentence. |\n\
                         ### Crate naming rule\n";
    assert!(
        responsibility_description_violations(matching_spec, std::slice::from_ref(&pkg)).is_empty()
    );

    let wrong_spec = "### Workspace crates\n\
                      | `vlie-demo` | Different SPC sentence. |\n\
                      | `vlie-ghost` | Absent crate. |\n\
                      ### Crate naming rule\n";
    let spec_violations =
        responsibility_description_violations(wrong_spec, std::slice::from_ref(&pkg));
    assert_eq!(spec_violations.len(), 2, "{spec_violations:?}");
    assert!(spec_violations.iter().any(|v| v.contains("SPC-0100")));
    assert!(spec_violations.iter().any(|v| v.contains("vlie-ghost")));

    std::fs::write(pkg.join("src/lib.rs"), "//! Drifted doc sentence.\n").unwrap();
    let doc_violations = responsibility_description_violations(matching_spec, &[pkg]);
    assert_eq!(doc_violations.len(), 1, "{doc_violations:?}");
    assert!(doc_violations[0].contains("Drifted doc sentence."));
}

/// SPC-0340: formatting reads a CST outside Salsa and defines no queries.
#[test]
fn formatter_defines_no_salsa_query() {
    for name in ["vlie-formatter", "vlie-format-document"] {
        let root = workspace_root().join("crates/syntax").join(name);
        let manifest = sources::read(&root.join("Cargo.toml"));
        assert!(
            !manifest.contains("salsa"),
            "{name} must not depend on Salsa"
        );
        for path in sources::rust_files(&root.join("src"), |_| false) {
            let text = sources::read(&path);
            for needle in ["salsa::tracked", "salsa::input", "salsa::interned"] {
                assert!(!text.contains(needle), "{} uses {needle}", path.display());
            }
        }
    }
}
