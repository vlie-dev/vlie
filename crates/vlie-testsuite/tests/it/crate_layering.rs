// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference runs before flow diagnostics and cannot depend on the CFG, and
//! the parser depends on no crate that builds a model.

fn check_dependencies(table: &toml::Table) {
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
            assert_ne!(
                package, "vlie-cfg",
                "vlie-infer [{section}] contains {name}"
            );
        }
    }
}

#[test]
fn inference_is_independent_of_control_flow() {
    let manifest = include_str!("../../../vlie-infer/Cargo.toml")
        .parse::<toml::Table>()
        .expect("vlie-infer must have a valid Cargo manifest");
    check_dependencies(&manifest);
    if let Some(targets) = manifest.get("target") {
        let targets = targets.as_table().expect("target must be a table");
        for table in targets.values() {
            check_dependencies(table.as_table().expect("a target must be a table"));
        }
    }
}

/// A syntax analysis check reads only the CST (REQ-2913), so `vlie-parser`
/// depends on no workspace crate that resolves names, builds declarations,
/// lowers bodies or infers types: its only workspace dependencies are the
/// shared types and the database.
#[test]
fn the_parser_depends_on_no_model_builder() {
    const ALLOWED: [&str; 2] = ["vlie-common", "vlie-salsa"];
    let manifest = include_str!("../../../vlie-parser/Cargo.toml")
        .parse::<toml::Table>()
        .expect("vlie-parser must have a valid Cargo manifest");
    let mut sections = vec![&manifest];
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
            assert!(
                !package.starts_with("vlie-") || ALLOWED.contains(&package),
                "vlie-parser [dependencies] contains {name}, a crate a syntax check may not read"
            );
        }
    }
}
