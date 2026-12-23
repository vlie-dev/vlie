// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The manifest half of the guard: which dependency tables of a crate's
//! `Cargo.toml` name a Salsa package.

use std::fs;
use std::path::Path;

/// The packages Salsa publishes.
const SALSA_PACKAGES: &[&str] = &["salsa", "salsa-macros", "salsa-macro-rules"];

/// The direct dependencies on a crate of [`SALSA_PACKAGES`] that `manifest`
/// declares in any dependency table, platform-specific ones included, as
/// `table.key`. A `workspace = true` entry names the package the workspace's
/// `[workspace.dependencies]` entry of its key does.
pub(super) fn salsa_dependencies(manifest: &toml::Table, workspace: &toml::Table) -> Vec<String> {
    const TABLES: &[&str] = &[
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "dev_dependencies",
        "build_dependencies",
    ];
    let inherited = workspace
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table);
    let package_of = |key: &str, spec: &toml::Value| -> String {
        let renamed = |spec: &toml::Value| {
            spec.get("package")
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        };
        if spec.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
            return inherited
                .and_then(|t| t.get(key))
                .and_then(renamed)
                .unwrap_or_else(|| key.to_owned());
        }
        renamed(spec).unwrap_or_else(|| key.to_owned())
    };

    let mut scopes: Vec<(String, &toml::Table)> = vec![(String::new(), manifest)];
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for (cfg, table) in targets {
            if let Some(table) = table.as_table() {
                scopes.push((format!("target.{cfg}."), table));
            }
        }
    }
    let mut found = Vec::new();
    for (prefix, scope) in scopes {
        for table in TABLES {
            let Some(deps) = scope.get(*table).and_then(toml::Value::as_table) else {
                continue;
            };
            for (key, spec) in deps {
                let package = package_of(key, spec);
                if SALSA_PACKAGES.contains(&package.as_str()) {
                    found.push(format!("{prefix}{table}.{key}"));
                }
            }
        }
    }
    found
}

pub(super) fn parse_manifest(path: &Path) -> toml::Table {
    let text =
        fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    toml::from_str(&text).unwrap_or_else(|e| panic!("cannot parse {}: {e}", path.display()))
}
