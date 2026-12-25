// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's crate graph keeps its layers (REQ-1000): a crate depends
//! only on crates in a lower layer, and the two inputs of the workspace
//! bridge, `vlie-vfs` and `vlie-salsa`, never depend on each other.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Each crate's layer, lowest first. A crate's `[dependencies]` and
/// `[build-dependencies]` name only crates of a lower layer.
const LAYERS: &[(&str, u8)] = &[
    ("vlie-common", 0),
    ("vlie-ext-abi", 0),
    ("vlie-ipc", 0),
    ("vlie-xtask", 0),
    ("vlie", 1),
    ("vlie-salsa", 1),
    ("vlie-vfs", 1),
    ("vlie-project", 1),
    ("vlie-store", 1),
    ("vlie-starlark", 1),
    ("vlie-parser", 2),
    ("vlie-types", 2),
    ("vlie-stubs", 2),
    ("vlie-formatter", 3),
    ("vlie-def", 3),
    ("vlie-hir", 4),
    ("vlie-resolve", 5),
    ("vlie-infer", 6),
    ("vlie-gold", 7),
    ("vlie-cfg", 7),
    ("vlie-analysis", 8),
    ("vlie-service", 8),
    ("vlie-script", 9),
    ("vlie-workspace", 9),
    ("vlie-lsp", 10),
    ("vlie-mcp", 10),
    ("vlie-corpus", 10),
    ("vlie-oracle", 10),
    ("vlied", 11),
    ("vlie-bench", 12),
    ("vlie-testsuite", 11),
];

fn layer_of(name: &str) -> u8 {
    LAYERS
        .iter()
        .find_map(|&(krate, layer)| (krate == name).then_some(layer))
        .unwrap_or_else(|| panic!("{name} has no layer in LAYERS: place the new crate"))
}

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Every workspace crate, the root package included, with the workspace crates
/// it names in `sections`.
fn dependencies(sections: &[&str]) -> BTreeMap<String, Vec<String>> {
    let mut graph = BTreeMap::new();
    let members = std::fs::read_dir(crates_dir())
        .expect("the crates directory must be readable")
        .map(|entry| entry.expect("a crates entry must be readable").path());
    for dir in members.chain([crates_dir().join("..")]) {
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
        graph.insert(name, named);
    }
    graph
}

/// REQ-1000: no crate depends on a crate of its own layer or a higher one.
#[test]
fn dependencies_flow_to_lower_layers_only() {
    let graph = dependencies(&["dependencies", "build-dependencies"]);
    for krate in graph.keys() {
        layer_of(krate);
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

/// REQ-0762: the client links no crate of the workspace but its transport to
/// the daemon, so none of the engine.
#[test]
fn the_client_depends_on_the_transport_alone() {
    let graph = dependencies(&["dependencies", "build-dependencies"]);
    assert_eq!(graph["vlie"], ["vlie-ipc"]);
    assert_eq!(graph["vlie-ipc"], Vec::<String>::new());
}

/// REQ-1000: the VFS and the Salsa database stay independent of each other,
/// in every dependency section, because `vlie-workspace` bridges them.
#[test]
fn vfs_and_salsa_do_not_depend_on_each_other() {
    let graph = dependencies(&["dependencies", "build-dependencies", "dev-dependencies"]);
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
    let graph = dependencies(&["dependencies"]);
    let bridge = &graph["vlie-workspace"];
    for side in ["vlie-vfs", "vlie-salsa", "vlie-project"] {
        assert!(
            bridge.iter().any(|d| d == side),
            "vlie-workspace must depend on {side}"
        );
    }
}

/// REQ-1008: apart from the extension loader, which reads Starlark
/// extension files, and the repository group reader, which reads Git
/// metadata files, neither of them source text, `vlie-workspace` reads no file from
/// the filesystem itself: source text arrives through `vlie_vfs::DiskReader`.
#[test]
fn workspace_reads_source_text_through_the_vfs_only() {
    fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("a source directory must be readable") {
            let path = entry.expect("a source entry must be readable").path();
            if path.is_dir() {
                rust_files(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }
    let mut files = Vec::new();
    rust_files(&crates_dir().join("vlie-workspace/src"), &mut files);
    assert!(!files.is_empty(), "vlie-workspace sources must be found");
    for file in files {
        if file
            .file_name()
            .is_some_and(|n| n == "extensions.rs" || n == "repo_group.rs")
        {
            continue;
        }
        let text = std::fs::read_to_string(&file).expect("a source file must be readable");
        // Tests write fixtures and read them back; the check covers code
        // above the test module of each file. A `#[cfg(test)]` item before
        // it, such as a test-only helper, doesn't end the scan.
        let code = text
            .split("#[cfg(test)]\nmod tests")
            .next()
            .unwrap_or_default();
        if file.file_name().is_some_and(|n| n == "bootstrap.rs") {
            assert!(
                code.contains("fn synced_model("),
                "the scan must reach the late production code of bootstrap.rs"
            );
        }
        for call in ["fs::read(", "fs::read_to_string(", "File::open("] {
            assert!(
                !code.contains(call),
                "{} reads a file with {call} instead of vlie_vfs::DiskReader",
                file.display()
            );
        }
    }
}
