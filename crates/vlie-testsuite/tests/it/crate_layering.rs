// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference runs before flow diagnostics and cannot depend on the CFG.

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
