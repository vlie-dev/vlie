// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use anyhow::{Result, ensure};
use clap::Parser;
use serde_json::{Value, json};
use vlie_xtask_release::release::sbom::{SbomArgs, run};

#[derive(Parser)]
struct Command {
    #[command(flatten)]
    args: SbomArgs,
}

/// The server inventory generated for the original fixture's linked crates.
fn fixture() -> Value {
    json!({
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "metadata": {
            "component": {"type": "application", "name": "vlie", "version": "0.0.7", "bom-ref": "pkg:generic/vlie@0.0.7"},
            "tools": {"components": [{"type": "application", "name": "cargo xtask release-sbom"}]},
        },
        "components": [
            {
                "type": "library", "name": "serde", "version": "1.0.1", "scope": "required",
                "bom-ref": "pkg:cargo/serde@1.0.1", "purl": "pkg:cargo/serde@1.0.1",
                "licenses": [{"expression": "MIT OR Apache-2.0"}],
            },
            {
                "type": "library", "name": "vlie", "version": "1.0.0", "scope": "required",
                "bom-ref": "pkg:cargo/vlie@1.0.0", "purl": "pkg:cargo/vlie@1.0.0",
                "licenses": [{"expression": "Apache-2.0"}],
                "properties": [{"name": "vlie:source", "value": "workspace"}],
            },
            {
                "type": "library", "name": "vlied", "version": "1.0.0", "scope": "required",
                "bom-ref": "pkg:cargo/vlied@1.0.0", "purl": "pkg:cargo/vlied@1.0.0",
                "licenses": [{"expression": "Apache-2.0"}],
                "properties": [{"name": "vlie:source", "value": "workspace"}],
            },
        ],
        "dependencies": [
            {"ref": "pkg:generic/vlie@0.0.7", "dependsOn": ["pkg:cargo/vlie@1.0.0", "pkg:cargo/vlied@1.0.0"]},
            {"ref": "pkg:cargo/vlied@1.0.0", "dependsOn": ["pkg:cargo/serde@1.0.1", "pkg:cargo/vlie@1.0.0"]},
            {"ref": "pkg:cargo/vlie@1.0.0", "dependsOn": []},
            {"ref": "pkg:cargo/serde@1.0.1", "dependsOn": []},
        ],
    })
}

fn vsix(server: &Value, lock: &Value, version: &str, platform: &str) -> Result<Value> {
    let dir = tempfile::tempdir()?;
    let server_path = dir.path().join("server.cdx.json");
    let lock_path = dir.path().join("package-lock.json");
    let out = dir.path().join("extension.cdx.json");
    fs::write(&server_path, serde_json::to_vec(server)?)?;
    fs::write(&lock_path, serde_json::to_vec(lock)?)?;
    let args = Command::parse_from([
        "release-sbom",
        "vsix",
        "--server-sbom",
        server_path.to_str().unwrap(),
        "--package-lock",
        lock_path.to_str().unwrap(),
        "--platform",
        platform,
        "--version",
        version,
        "--out",
        out.to_str().unwrap(),
    ]);
    run(args.args)?;
    ensure!(out.is_file(), "the inventory was not written");
    Ok(serde_json::from_slice(&fs::read(out)?)?)
}

#[test]
fn vsix_combines_server_and_production_npm_packages() {
    let lock = json!({"packages":{
        "":{"name":"vlie"},
        "node_modules/vscode-languageclient":{"version":"12.0.0","license":"MIT","integrity":"sha512-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=="},
        "node_modules/@types/node":{"version":"9.9.9","dev":true},
        "node_modules/vscode-languageclient/node_modules/@scope/pkg":{"version":"1.2.3","integrity":"sha512-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=="}
    }});
    let bom = vsix(&fixture(), &lock, "0.0.7", "linux-x64-glibc").unwrap();
    let refs: Vec<_> = bom["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["bom-ref"].as_str().unwrap())
        .collect();
    for r in [
        "pkg:generic/vlie@0.0.7",
        "pkg:cargo/serde@1.0.1",
        "pkg:npm/vscode-languageclient@12.0.0",
        "pkg:npm/%40scope/pkg@1.2.3",
    ] {
        assert!(refs.contains(&r));
    }
    assert!(!refs.contains(&"pkg:npm/%40types/node@9.9.9"));
    assert_eq!(
        bom["metadata"]["component"]["name"],
        "vlie-vscode-linux-x64-glibc"
    );
    assert!(refs.is_sorted());
}

#[test]
fn a_production_npm_package_without_an_integrity_digest_fails() {
    for integrity in [json!(null), json!("sha1-AAAA")] {
        let lock = json!({"packages":{
            "node_modules/semver":{"version":"7.0.0","integrity":integrity}
        }});
        let error = vsix(&fixture(), &lock, "0.0.7", "linux-x64")
            .unwrap_err()
            .to_string();
        assert!(error.contains("semver"), "{error}");
    }
}

#[test]
fn a_vsix_takes_only_the_server_inventory_of_its_own_version() {
    let error = vsix(&fixture(), &json!({"packages":{}}), "0.0.8", "linux-x64")
        .unwrap_err()
        .to_string();
    assert!(error.contains("0.0.7"), "{error}");
}
