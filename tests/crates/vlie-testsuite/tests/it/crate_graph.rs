// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's crate graph keeps its layers (REQ-1000): a crate depends
//! only on crates in a lower layer, the two inputs of the workspace bridge,
//! `vlie-vfs` and `vlie-salsa`, never depend on each other, shipped binaries
//! never depend on test or development tools, and test suites live under
//! `tests/crates/` rather than `crates/*/tests/`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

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
    ("vlie-xtask-release", 1),
    // Layer 2.
    ("vlie-diagnostics", 2),
    ("vlie-extension-wasm", 2),
    ("vlie-metadata-kotlin", 2),
    ("vlie-release-check", 2),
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
    ("vlie-mcp", 5),
    ("vlie-project-model", 5),
    ("vlie-salsa", 5),
    ("vlie-store", 5),
    ("vlie-syntax", 5),
    ("vlie-vfs", 5),
    // Layer 6.
    ("vlie-binary-archives", 6),
    ("vlie-parser-java", 6),
    ("vlie-parser-kotlin", 6),
    ("vlie-sync-core", 6),
    ("vlie-type-model", 6),
    ("vlie-workspace-writes", 6),
    // Layer 7.
    ("vlie-ast-java", 7),
    ("vlie-ast-kotlin", 7),
    ("vlie-documentation-comment", 7),
    ("vlie-formatter", 7),
    ("vlie-library-index", 7),
    ("vlie-sync-bazel", 7),
    ("vlie-sync-gradle", 7),
    ("vlie-sync-maven", 7),
    ("vlie-workspace-extensions", 7),
    // Layer 8.
    ("vlie-sync-dispatch", 8),
    ("vlie-syntax-check-java", 8),
    ("vlie-syntax-check-kotlin", 8),
    ("vlie-workspace", 8),
    // Layer 9.
    ("vlie-bench-harness", 9),
    ("vlie-oracle", 9),
    ("vlie-parse-queries", 9),
    ("vlie-workspace-git", 9),
    // Layer 10.
    ("vlie-bench-servers", 10),
    ("vlie-item-tree", 10),
    // Layer 11.
    ("vlie-declaration-types", 11),
    // Layer 12.
    ("vlie-declaration-index", 12),
    // Layer 13.
    ("vlie-declarations-kotlin", 13),
    // Layer 14.
    ("vlie-extension-declarations", 14),
    // Layer 15.
    ("vlie-hir-model", 15),
    // Layer 16.
    ("vlie-hir-lower-java", 16),
    ("vlie-hir-lower-kotlin", 16),
    // Layer 17.
    ("vlie-hir-queries", 17),
    // Layer 18.
    ("vlie-constant-evaluation", 18),
    ("vlie-corpus", 18),
    ("vlie-inference-interface", 18),
    ("vlie-statement-flow", 18),
    ("vlie-type-display", 18),
    // Layer 19.
    ("vlie-name-resolution", 19),
    // Layer 20.
    ("vlie-cfg-model", 20),
    ("vlie-name-completion", 20),
    ("vlie-source-index", 20),
    ("vlie-type-views", 20),
    // Layer 21.
    ("vlie-type-hierarchy", 21),
    // Layer 22.
    ("vlie-type-relations", 22),
    // Layer 23.
    ("vlie-inference-constraints", 23),
    ("vlie-inference-refinements", 23),
    ("vlie-type-overrides", 23),
    // Layer 24.
    ("vlie-inference-constraints-java", 24),
    ("vlie-inference-constraints-kotlin", 24),
    ("vlie-type-nullability-java", 24),
    // Layer 25.
    ("vlie-inference-context", 25),
    // Layer 26.
    ("vlie-inference-receiver-lookup", 26),
    // Layer 27.
    ("vlie-inference-type-attribution", 27),
    // Layer 28.
    ("vlie-inference-functional", 28),
    // Layer 29.
    ("vlie-inference-dataframe-kotlin", 29),
    ("vlie-inference-invocation-java", 29),
    // Layer 30.
    ("vlie-inference-overload-applicability", 30),
    // Layer 31.
    ("vlie-inference-candidate-mapping-kotlin", 31),
    // Layer 32.
    ("vlie-inference-refinement-kotlin", 32),
    // Layer 33.
    ("vlie-inference-lowering-facts", 33),
    ("vlie-inference-references-kotlin", 33),
    // Layer 34.
    ("vlie-inference-nullability-kotlin", 34),
    // Layer 35.
    ("vlie-inference-call-completion-kotlin", 35),
    // Layer 36.
    ("vlie-inference-expressions", 36),
    // Layer 37.
    ("vlie-inference-diagnostics", 37),
    // Layer 38.
    ("vlie-inference-bodies", 38),
    // Layer 39.
    ("vlie-analysis-symbols", 39),
    ("vlie-cfg-queries", 39),
    // Layer 40.
    ("vlie-analysis-semantic-context", 40),
    ("vlie-analysis-suppression", 40),
    // Layer 41.
    ("vlie-analysis-modules", 41),
    // Layer 42.
    ("vlie-analysis-compilation", 42),
    ("vlie-analysis-declarations-java", 42),
    ("vlie-analysis-documentation", 42),
    // Layer 43.
    ("vlie-analysis-annotations-java", 43),
    ("vlie-analysis-documentation-java", 43),
    ("vlie-analysis-inheritance-java", 43),
    ("vlie-analysis-references", 43),
    // Layer 44.
    ("vlie-analysis-hir-java", 44),
    ("vlie-analysis-types-java", 44),
    // Layer 45.
    ("vlie-analysis-kotlin", 45),
    // Layer 46.
    ("vlie-analysis", 46),
    // Layer 47.
    ("vlie-ide-core", 47),
    // Layer 48.
    ("vlie-ide-symbol-search", 48),
    // Layer 49.
    ("vlie-ide-view", 49),
    // Layer 50.
    ("vlie-ide-edit", 50),
    ("vlie-ide-text-search", 50),
    // Layer 51.
    ("vlie-ide-completion", 51),
    ("vlie-ide-rename", 51),
    // Layer 52.
    ("vlie-ide-parameter-edits", 52),
    // Layer 53.
    ("vlie-ide-change-signature", 53),
    ("vlie-ide-extract-local", 53),
    // Layer 54.
    ("vlie-ide-quick-fixes", 54),
    // Layer 55.
    ("vlie-service", 55),
    // Layer 56.
    ("vlie-lsp-protocol", 56),
    ("vlie-script", 56),
    // Layer 57.
    ("vlie-lsp-scheduling", 57),
    ("vlie-lsp-watch", 57),
    ("vlied-output", 57),
    // Layer 58.
    ("vlie-lsp-session", 58),
    ("vlie-test-support", 58),
    // Layer 59.
    ("vlie-gold", 59),
    ("vlie-lsp", 59),
    ("vlie-test-mocks", 59),
    // Layer 60.
    ("vlie-testsuite", 60),
    ("vlied-engine", 60),
    // Layer 61.
    ("vlie-agent-setup-tests", 61),
    ("vlie-analysis-tests", 61),
    ("vlie-bench-harness-tests", 61),
    ("vlie-binary-library-tests", 61),
    ("vlie-cfg-tests", 61),
    ("vlie-compiler-options-tests", 61),
    ("vlie-config-tests", 61),
    ("vlie-core-tests", 61),
    ("vlie-corpus-tests", 61),
    ("vlie-declaration-tests", 61),
    ("vlie-diagnostics-tests", 61),
    ("vlie-extension-abi-tests", 61),
    ("vlie-extension-wasm-tests", 61),
    ("vlie-formatter-tests", 61),
    ("vlie-hir-tests", 61),
    ("vlie-ide-text-search-tests", 61),
    ("vlie-inference-tests", 61),
    ("vlie-ipc-tests", 61),
    ("vlie-lsp-scheduling-tests", 61),
    ("vlie-lsp-tests", 61),
    ("vlie-lsp-watch-tests", 61),
    ("vlie-mcp-tests", 61),
    ("vlie-name-resolution-tests", 61),
    ("vlie-oracle-tests", 61),
    ("vlie-parser-tests", 61),
    ("vlie-project-tests", 61),
    ("vlie-release-check-tests", 61),
    ("vlie-runtime-tests", 61),
    ("vlie-salsa-tests", 61),
    ("vlie-script-tests", 61),
    ("vlie-service-tests", 61),
    ("vlie-store-tests", 61),
    ("vlie-syntax-kind-tests", 61),
    ("vlie-tests", 61),
    ("vlie-type-tests", 61),
    ("vlie-vfs-tests", 61),
    ("vlie-workspace-extensions-tests", 61),
    ("vlie-workspace-git-tests", 61),
    ("vlie-workspace-tests", 61),
    ("vlie-xtask-tests", 61),
    ("vlied", 61),
    ("vlied-tests", 61),
    // Layer 62.
    ("vlie-bench", 62),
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
                    if package.starts_with("vlie-") || package == "vlie" || package == "vlied" {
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
    for (krate, named) in &graph {
        for dependency in named {
            assert!(
                layer_of(dependency) < layer_of(krate),
                "{krate} (layer {}) depends on {dependency} (layer {})",
                layer_of(krate),
                layer_of(dependency),
            );
        }
    }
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

    for binary in ["vlie", "vlied"] {
        let (seen, active_features) = resolve_feature_closure(binary, &manifests);
        let leaked: Vec<&String> = seen.intersection(&forbidden).collect();
        assert!(
            leaked.is_empty(),
            "shipped binary `{binary}` transitively depends on test/dev crates: {leaked:?}"
        );
        let test_utils_leaks: Vec<String> = active_features
            .iter()
            .filter(|(_, feat)| feat == "test-utils")
            .map(|(pkg, feat)| format!("{pkg}/{feat}"))
            .collect();
        assert!(
            test_utils_leaks.is_empty(),
            "shipped binary `{binary}` transitively enables `test-utils`: {test_utils_leaks:?}"
        );
    }

    // Also verify no production crate under crates/ (excluding crates/tools/)
    // enables a `test-utils` feature in its `[dependencies]`.
    let mut feature_leaks = Vec::new();
    for dir in sources::all_package_dirs() {
        let rel = dir
            .strip_prefix(root)
            .unwrap_or(&dir)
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
    assert!(
        feature_leaks.is_empty(),
        "production crates must not enable `test-utils`:\n    {}",
        feature_leaks.join("\n    ")
    );
}

/// REQ-0762: the client links only lightweight CLI/transport crates and never
/// links the analysis engine.
#[test]
fn the_client_depends_on_transport_and_configuration() {
    let graph = dependencies(&["dependencies", "build-dependencies"], false);
    assert_eq!(
        graph["vlie"],
        ["vlie-agent-setup", "vlie-config", "vlie-ipc", "vlie-release-check"]
    );
    assert_eq!(graph["vlie-agent-setup"], ["vlie-ipc"]);
    assert_eq!(graph["vlie-config"], ["vlie-core"]);
    assert_eq!(graph["vlie-ipc"], Vec::<String>::new());
}

/// REQ-1000: the VFS and the Salsa database stay independent of each other,
/// in every dependency section, because `vlie-workspace` bridges them.
#[test]
fn vfs_and_salsa_do_not_depend_on_each_other() {
    let graph = dependencies(
        &["dependencies", "build-dependencies", "dev-dependencies"],
        true,
    );
    for (krate, other) in [("vlie-vfs", "vlie-salsa"), ("vlie-salsa", "vlie-vfs")] {
        assert!(
            !graph[krate].iter().any(|d| d == other),
            "{krate} must not depend on {other}"
        );
    }
}

/// REQ-1000: the bridge sits above both of its sides.
#[test]
fn workspace_bridge_sits_above_both_inputs() {
    let graph = dependencies(&["dependencies"], false);
    let bridge = &graph["vlie-workspace"];
    for side in ["vlie-vfs", "vlie-salsa", "vlie-project-model"] {
        assert!(
            bridge.iter().any(|d| d == side),
            "vlie-workspace must depend on {side}"
        );
    }
}

/// Exact per-crate count of legacy inline `#[test]` / `#[tokio::test]`
/// attributes in shipped crates (`src/` and `crates/**/src/`). Any new
/// inline test in any shipped crate — including root `vlie` — fails the
/// guard, and migrating tests out requires lowering or removing the entry.
const INLINE_TEST_COUNTS: &[(&str, usize)] = &[
    ("vlie", 67),
    ("vlie-agent-setup", 16),
    ("vlie-analysis", 75),
    ("vlie-analysis-compilation", 30),
    ("vlie-analysis-declarations-java", 5),
    ("vlie-analysis-documentation", 7),
    ("vlie-analysis-hir-java", 19),
    ("vlie-analysis-inheritance-java", 1),
    ("vlie-analysis-kotlin", 22),
    ("vlie-analysis-modules", 35),
    ("vlie-analysis-references", 7),
    ("vlie-analysis-suppression", 7),
    ("vlie-analysis-symbols", 31),
    ("vlie-ast-java", 17),
    ("vlie-ast-kotlin", 14),
    ("vlie-bench", 96),
    ("vlie-bench-harness", 177),
    ("vlie-bench-servers", 148),
    ("vlie-binary-archives", 19),
    ("vlie-cfg-model", 15),
    ("vlie-cfg-queries", 7),
    ("vlie-class-file", 35),
    ("vlie-core", 9),
    ("vlie-corpus", 254),
    ("vlie-declaration-index", 118),
    ("vlie-declarations-kotlin", 39),
    ("vlie-diagnostics", 6),
    ("vlie-documentation-comment", 13),
    ("vlie-extension-abi", 8),
    ("vlie-extension-declarations", 20),
    ("vlie-extension-starlark", 67),
    ("vlie-extension-wasm", 35),
    ("vlie-fixtures", 49),
    ("vlie-formatter", 8),
    ("vlie-hir-lower-java", 9),
    ("vlie-hir-lower-kotlin", 20),
    ("vlie-hir-model", 16),
    ("vlie-hir-queries", 96),
    ("vlie-ide-change-signature", 108),
    ("vlie-ide-completion", 174),
    ("vlie-ide-core", 115),
    ("vlie-ide-edit", 84),
    ("vlie-ide-extract-local", 35),
    ("vlie-ide-parameter-edits", 81),
    ("vlie-ide-quick-fixes", 95),
    ("vlie-ide-rename", 164),
    ("vlie-ide-symbol-search", 19),
    ("vlie-ide-view", 203),
    ("vlie-inference-bodies", 8),
    ("vlie-inference-constraints", 9),
    ("vlie-inference-constraints-kotlin", 49),
    ("vlie-inference-context", 3),
    ("vlie-inference-refinements", 3),
    ("vlie-ipc", 18),
    ("vlie-item-tree", 105),
    ("vlie-library-index", 90),
    ("vlie-lsp", 33),
    ("vlie-lsp-protocol", 24),
    ("vlie-lsp-scheduling", 2),
    ("vlie-lsp-session", 192),
    ("vlie-mcp", 22),
    ("vlie-metadata-kotlin", 93),
    ("vlie-name-resolution", 203),
    ("vlie-oracle", 149),
    ("vlie-parse-queries", 125),
    ("vlie-parser-java", 4),
    ("vlie-parser-kotlin", 5),
    ("vlie-project-model", 186),
    ("vlie-release-check", 1),
    ("vlie-runtime", 26),
    ("vlie-salsa", 4),
    ("vlie-script", 15),
    ("vlie-service", 35),
    ("vlie-source-index", 22),
    ("vlie-store", 34),
    ("vlie-sync-bazel", 32),
    ("vlie-sync-core", 221),
    ("vlie-sync-dispatch", 6),
    ("vlie-sync-gradle", 152),
    ("vlie-sync-maven", 122),
    ("vlie-syntax", 60),
    ("vlie-syntax-check-java", 2),
    ("vlie-syntax-check-kotlin", 2),
    ("vlie-syntax-kind", 1),
    ("vlie-type-display", 1),
    ("vlie-type-hierarchy", 14),
    ("vlie-type-model", 3),
    ("vlie-type-overrides", 8),
    ("vlie-type-relations", 12),
    ("vlie-vfs", 126),
    ("vlie-workspace", 137),
    ("vlie-workspace-extensions", 28),
    ("vlie-workspace-git", 34),
    ("vlie-workspace-writes", 20),
    ("vlie-xtask", 98),
    ("vlie-xtask-core", 66),
    ("vlie-xtask-release", 180),
    ("vlie-xtask-verify", 159),
    ("vlied", 131),
    ("vlied-engine", 128),
    ("vlied-output", 20),
];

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

/// No crate under `crates/` or the root package carries a `tests/` directory,
/// and no shipped crate (including root `vlie`) may add a single new inline
/// `#[test]` / `#[tokio::test]` beyond its exact recorded count in
/// `INLINE_TEST_COUNTS`.
#[test]
fn no_tests_directories_under_crates_or_root_it() {
    let root = workspace_root();
    assert!(
        !root.join("tests/it").exists(),
        "root `tests/it/` must not exist; integration tests live under `tests/crates/`"
    );
    let expected: BTreeMap<&str, usize> = INLINE_TEST_COUNTS.iter().copied().collect();
    let mut stray = Vec::new();
    let mut added_tests = Vec::new();
    let mut shrunk_tests = Vec::new();
    let mut observed: BTreeMap<String, usize> = BTreeMap::new();

    for dir in sources::all_package_dirs() {
        let is_root = dir == root;
        let is_shipped = is_root || dir.starts_with(root.join("crates"));
        if !is_shipped {
            continue;
        }
        if !is_root && dir.join("tests").exists() {
            stray.push(dir.strip_prefix(root).unwrap_or(&dir).display().to_string());
        }
        let manifest = dir.join("Cargo.toml");
        let src = dir.join("src");
        if manifest.is_file() && src.is_dir() {
            let count = count_inline_tests(&src);
            if count == 0 {
                continue;
            }
            let table: toml::Table = sources::read(&manifest).parse().expect("crate Cargo.toml");
            let name = table["package"]["name"]
                .as_str()
                .expect("package name")
                .to_owned();
            match expected.get(name.as_str()).copied() {
                None => added_tests.push(format!("{name}: 0 -> {count} (unlisted shipped crate)")),
                Some(limit) if count > limit => {
                    added_tests.push(format!("{name}: {limit} -> {count} (+{})", count - limit));
                }
                Some(limit) if count < limit => {
                    shrunk_tests.push(format!(
                        "{name}: {limit} -> {count} (update INLINE_TEST_COUNTS)"
                    ));
                }
                Some(_) => {}
            }
            observed.insert(name, count);
        }
    }
    for (&name, &limit) in &expected {
        if !observed.contains_key(name) {
            shrunk_tests.push(format!(
                "{name}: {limit} -> 0 (remove from INLINE_TEST_COUNTS)"
            ));
        }
    }

    assert!(
        stray.is_empty(),
        "crates under `crates/` must not own a `tests/` directory (move to `tests/crates/`):\n    {}",
        stray.join("\n    ")
    );
    assert!(
        added_tests.is_empty(),
        "shipped crates added new inline tests (place new tests under `tests/crates/`):\n    {}",
        added_tests.join("\n    ")
    );
    assert!(
        shrunk_tests.is_empty(),
        "INLINE_TEST_COUNTS is out of date after migrating inline tests out:\n    {}",
        shrunk_tests.join("\n    ")
    );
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

/// REQ-1008: `vlie-workspace` reads no source file from the filesystem itself:
/// source text arrives through the VFS `TextLoader` / `DiskReader`.
#[test]
fn workspace_reads_source_text_through_the_vfs_only() {
    let source = workspace_root().join("crates/workspace/vlie-workspace/src");
    let files = sources::rust_files(&source, |_| false);
    // Each sentinel must be reached by the production-code scan in its
    // source-relative stage, even when a test-only item precedes it.
    let mut stages = [
        ("bootstrap/model.rs", "fn synced_model(", false),
        ("bootstrap/discovery.rs", "fn discover_workspace(", false),
        ("bootstrap/apply.rs", "fn apply_workspace_scan(", false),
        ("bootstrap/synced.rs", "fn synced_modules(", false),
        ("bootstrap/walk.rs", "fn walk_source_files(", false),
    ];
    for file in files {
        let relative = file.strip_prefix(&source).expect("a workspace source path");
        if relative
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "tests.rs" || n.ends_with("_tests.rs"))
        {
            continue;
        }
        let text = sources::read(&file);
        let code = above_the_tests(&text);
        for (stage, sentinel, visited) in &mut stages {
            if relative == Path::new(*stage) {
                assert!(
                    code.contains(*sentinel),
                    "the scan must reach {sentinel} in {stage}"
                );
                *visited = true;
            }
        }
        for call in ["fs::read(", "fs::read_to_string(", "File::open("] {
            assert!(
                !code.contains(call),
                "{} reads a file with {call} instead of vlie_vfs::DiskReader",
                file.display()
            );
        }
    }
    for (stage, _, visited) in stages {
        assert!(visited, "the scan must visit {stage}");
    }
}
