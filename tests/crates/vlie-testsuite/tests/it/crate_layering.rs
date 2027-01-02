// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference runs before flow diagnostics and cannot depend on the CFG, the
//! parser depends on no crate that builds a model, and the extension data
//! model depends on no runtime.

use std::collections::{BTreeMap, BTreeSet};

use vlie_gold::layer::workspace_root;

use crate::sources;

fn cfg_dependency_violations(crate_name: &str, table: &toml::Table) -> Vec<String> {
    let mut violations = Vec::new();
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let Some(dependencies) = table.get(section) else {
            continue;
        };
        let entries = dependencies
            .as_table()
            .expect("a Cargo dependency section must be a table");
        for (name, spec) in entries {
            let package = spec
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(name);
            if package == "vlie-cfg-queries" || package == "vlie-cfg-model" {
                violations.push(format!("{crate_name} [{section}] contains {name}"));
            }
        }
    }
    violations
}

fn check_no_cfg_dependencies(crate_name: &str, table: &toml::Table) {
    let violations = cfg_dependency_violations(crate_name, table);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

fn disallowed_parser_dependencies(manifest: &toml::Table, allowed: &[&str]) -> Vec<String> {
    let mut violations = Vec::new();
    let mut sections = vec![manifest];
    if let Some(targets) = manifest.get("target") {
        let targets = targets.as_table().expect("target must be a table");
        sections.extend(
            targets
                .values()
                .map(|t| t.as_table().expect("a target table")),
        );
    }
    for table in sections {
        let Some(entries) = table.get("dependencies") else {
            continue;
        };
        for (name, spec) in entries.as_table().expect("dependencies must be a table") {
            let package = spec
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(name);
            if package.starts_with("vlie-") && !allowed.contains(&package) {
                violations.push(format!(
                    "vlie-parse-queries [dependencies] contains {name}, a crate a syntax check may not read"
                ));
            }
        }
    }
    violations
}

#[test]
fn inference_is_independent_of_control_flow() {
    let infer_dir = workspace_root().join("crates/infer");
    let mut checked = 0usize;
    for entry in std::fs::read_dir(&infer_dir).expect("crates/infer is readable") {
        let dir = entry.expect("crates/infer entry").path();
        let manifest_path = dir.join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let manifest = sources::read(&manifest_path)
            .parse::<toml::Table>()
            .expect("infer crate must have a valid Cargo manifest");
        let name = manifest["package"]["name"].as_str().expect("package name");
        check_no_cfg_dependencies(name, &manifest);
        if let Some(targets) = manifest.get("target") {
            let targets = targets.as_table().expect("target must be a table");
            for table in targets.values() {
                check_no_cfg_dependencies(
                    name,
                    table.as_table().expect("a target must be a table"),
                );
            }
        }
        checked += 1;
    }
    assert!(
        checked >= 10,
        "expected >= 10 inference crates, found {checked}"
    );
}

/// A syntax analysis check reads only the CST (REQ-2913), so `vlie-parse-queries`
/// depends on no workspace crate that resolves names, builds declarations,
/// lowers bodies or infers types: its only workspace dependencies are the
/// base primitives, syntax crates, and the database.
#[test]
fn the_parser_depends_on_no_model_builder() {
    const ALLOWED: &[&str] = &[
        "vlie-core",
        "vlie-diagnostics",
        "vlie-runtime",
        "vlie-salsa",
        "vlie-syntax-kind",
        "vlie-lexing",
        "vlie-syntax",
        "vlie-ast-java",
        "vlie-ast-kotlin",
        "vlie-parser-java",
        "vlie-parser-kotlin",
        "vlie-documentation-comment",
        "vlie-syntax-check-java",
        "vlie-syntax-check-kotlin",
    ];
    let manifest =
        sources::read(&workspace_root().join("crates/syntax/vlie-parse-queries/Cargo.toml"))
            .parse::<toml::Table>()
            .expect("vlie-parse-queries must have a valid Cargo manifest");
    let violations = disallowed_parser_dependencies(&manifest, ALLOWED);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

/// Every extension runtime reads the data model, so `vlie-extension-abi` brings in
/// neither one of them nor the engine's database or syntax tree, directly or
/// through another crate. `Cargo.lock` names the whole tree.
#[test]
fn the_extension_data_model_depends_on_no_runtime() {
    assert_lock_dependencies(
        &["vlie-extension-abi"],
        &["starlark", "wasmtime", "salsa", "rowan"],
    );
}

/// Declaration and inference crates call extensions through the ABI. The
/// dependency closure in the lockfile includes development dependencies.
#[test]
fn declaration_and_inference_crates_depend_on_no_runtime() {
    assert_lock_dependencies(
        &[
            "vlie-declaration-index",
            "vlie-declarations-kotlin",
            "vlie-extension-declarations",
            "vlie-inference-bodies",
        ],
        &["starlark", "wasmtime"],
    );
}

fn assert_lock_dependencies(roots: &[&str], banned: &[&str]) {
    let lock = sources::read(&workspace_root().join("Cargo.lock"))
        .parse::<toml::Table>()
        .expect("Cargo.lock must be valid TOML");
    let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for package in lock["package"].as_array().expect("packages are an array") {
        let name = package["name"].as_str().expect("a package has a name");
        let dependencies = package
            .get("dependencies")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            // An entry is `name`, or `name version` where versions differ.
            .filter_map(|d| d.as_str()?.split(' ').next());
        graph.entry(name).or_default().extend(dependencies);
    }
    for root in roots {
        assert!(graph.contains_key(root), "the lock names {root}");
        assert_no_dependencies(&graph, root, banned);
    }
}

fn reached_banned_dependencies<'a>(
    graph: &BTreeMap<&'a str, Vec<&'a str>>,
    root: &'a str,
    banned: &[&'a str],
) -> Vec<&'a str> {
    let mut reached = BTreeSet::new();
    let mut pending = vec![root];
    while let Some(krate) = pending.pop() {
        if reached.insert(krate) {
            pending.extend(graph.get(krate).into_iter().flatten());
        }
    }
    banned
        .iter()
        .copied()
        .filter(|b| reached.contains(b))
        .collect()
}

fn assert_no_dependencies(graph: &BTreeMap<&str, Vec<&str>>, root: &str, banned: &[&str]) {
    let found = reached_banned_dependencies(graph, root, banned);
    assert!(found.is_empty(), "{root} depends on {found:?}");
}

#[test]
fn crate_layering_checks_reject_cfg_parser_and_runtime_violations() {
    let bad_infer: toml::Table = r#"
        [dependencies]
        vlie-cfg-queries = { path = "../cfg" }
        [dev-dependencies]
        cfg_alias = { package = "vlie-cfg-model", path = "../cfg-model" }
    "#
    .parse()
    .unwrap();
    let cfg_errs = cfg_dependency_violations("vlie-infer-demo", &bad_infer);
    assert_eq!(cfg_errs.len(), 2, "{cfg_errs:?}");
    assert!(
        cfg_dependency_violations(
            "clean",
            &"[dependencies]\nvlie-core = \"0.1\"\n".parse().unwrap()
        )
        .is_empty()
    );

    let bad_parser: toml::Table = r#"
        [dependencies]
        vlie-core = { path = "../core" }
        vlie-hir-queries = { path = "../hir" }
        [target.'cfg(unix)'.dependencies]
        alias = { package = "vlie-analysis", path = "../analysis" }
    "#
    .parse()
    .unwrap();
    let parser_errs = disallowed_parser_dependencies(&bad_parser, &["vlie-core"]);
    assert_eq!(parser_errs.len(), 2, "{parser_errs:?}");

    let graph = BTreeMap::from([
        ("vlie-extension-abi", vec!["mid"]),
        ("mid", vec!["starlark"]),
        ("clean", vec!["vlie-core"]),
    ]);
    assert_eq!(
        reached_banned_dependencies(&graph, "vlie-extension-abi", &["starlark", "wasmtime"]),
        vec!["starlark"]
    );
    assert!(reached_banned_dependencies(&graph, "clean", &["starlark"]).is_empty());
}
