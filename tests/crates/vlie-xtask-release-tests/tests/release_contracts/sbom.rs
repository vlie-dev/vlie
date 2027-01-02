// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;
use vlie_xtask_release::release::output;
use vlie_xtask_release::release::sbom::*;

fn metadata() -> (Value, Value) {
    let packages = json!({"packages":[
        {"id":"vlie","name":"vlie","version":"1.0.0","license":"Apache-2.0","source":null},
        {"id":"vlied","name":"vlied","version":"1.0.0","license":"Apache-2.0","source":null},
        {"id":"serde","name":"serde","version":"1.0.1","license":"MIT/Apache-2.0","source":"registry+x"},
        {"id":"cc","name":"cc","version":"2.0.0","license":"MIT","source":"registry+x"},
        {"id":"testonly","name":"testonly","version":"3.0.0","license":"MIT","source":"registry+x"}
    ]});
    let resolve = json!({"nodes":[
        {"id":"vlie","deps":[]},
        {"id":"vlied","deps":[
            {"pkg":"vlie","dep_kinds":[{"kind":null}]},
            {"pkg":"serde","dep_kinds":[{"kind":null}]},
            {"pkg":"cc","dep_kinds":[{"kind":"build"}]},
            {"pkg":"testonly","dep_kinds":[{"kind":"dev"}]}
        ]},
        {"id":"serde","deps":[]},{"id":"cc","deps":[]},{"id":"testonly","deps":[]}
    ]});
    (packages, resolve)
}
fn fixture() -> Value {
    let (meta, resolve) = metadata();
    server(&meta, &resolve, "0.0.7", None).unwrap()
}
fn checksum_lock() -> String {
    format!(
        "[[package]]\nname = \"serde\"\nversion = \"1.0.1\"\nchecksum = \"{}\"\n",
        "ab".repeat(32)
    )
}
#[test]
fn server_lists_only_linked_dependency_closure() {
    let bom = fixture();
    assert_eq!(bom["bomFormat"], "CycloneDX");
    assert_eq!(names(&bom), ["serde", "vlie", "vlied"]);
    assert_eq!(bom["components"][0]["purl"], "pkg:cargo/serde@1.0.1");
    assert_eq!(
        bom["components"][0]["licenses"],
        json!([{"expression":"MIT OR Apache-2.0"}])
    );
    assert_eq!(
        bom["metadata"]["component"]["bom-ref"],
        "pkg:generic/vlie@0.0.7"
    );
    let deps: BTreeMap<_, _> = array(&bom["dependencies"])
        .unwrap()
        .iter()
        .map(|d| (d["ref"].as_str().unwrap(), &d["dependsOn"]))
        .collect();
    assert_eq!(
        deps["pkg:generic/vlie@0.0.7"],
        &json!(["pkg:cargo/vlie@1.0.0", "pkg:cargo/vlied@1.0.0"])
    );
    assert_eq!(
        deps["pkg:cargo/vlied@1.0.0"],
        &json!(["pkg:cargo/serde@1.0.1", "pkg:cargo/vlie@1.0.0"])
    );
}
fn names(bom: &Value) -> Vec<&str> {
    array(&bom["components"])
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect()
}
#[test]
fn inventories_have_attestation_fields() {
    let server = fixture();
    let mut locked = server.clone();
    lock_checksums(&mut locked, &checksum_lock()).unwrap();
    let extension = vsix(&locked, &json!({"packages":{}}), "0.0.7", "linux-x64").unwrap();
    let mut serials = BTreeSet::new();
    for bom in [&server, &locked, &extension] {
        assert_eq!(bom["bomFormat"], "CycloneDX");
        assert_eq!(bom["specVersion"], "1.5");
        let serial = bom["serialNumber"].as_str().unwrap();
        assert!(Uuid::parse_str(serial.strip_prefix("urn:uuid:").unwrap()).is_ok());
        serials.insert(serial);
    }
    assert_eq!(serials.len(), 3);
    assert_eq!(fixture(), server);
}
#[test]
fn lock_checksums_attach_to_registry_crates() {
    let mut bom = fixture();
    lock_checksums(&mut bom, &checksum_lock()).unwrap();
    assert_eq!(
        bom["components"][0]["hashes"],
        json!([{"alg":"SHA-256","content":"ab".repeat(32)}])
    );
}
#[test]
fn linked_set_drops_packages_outside_resolution() {
    let (meta, resolve) = metadata();
    let linked = linked(&[("vlie", "1.0.0"), ("vlied", "1.0.0")]);
    assert_eq!(
        names(&server(&meta, &resolve, "0.0.7", Some(&linked)).unwrap()),
        ["vlie", "vlied"]
    );
    let tree = "vlie v1.0.0 (/w)\nserde v1.0.1\nsyn v2.0.0 (proc-macro) (*)\n";
    assert_eq!(
        parse_tree(tree).unwrap(),
        BTreeSet::from([
            ("vlie".into(), "1.0.0".into()),
            ("serde".into(), "1.0.1".into()),
            ("syn".into(), "2.0.0".into())
        ])
    );
}
fn linked(crates: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    crates
        .iter()
        .map(|&(name, version)| (name.to_owned(), version.to_owned()))
        .collect()
}
#[test]
fn an_inventory_that_misses_a_linked_crate_fails() {
    let (meta, resolve) = metadata();
    for (listed, absent) in [
        // What an empty or unread dependency tree gives.
        (linked(&[]), "vlied 1.0.0"),
        (
            linked(&[("vlie", "1.0.0"), ("vlied", "1.0.0"), ("ghost", "4.0.0")]),
            "ghost 4.0.0",
        ),
    ] {
        let error = server(&meta, &resolve, "0.0.7", Some(&listed))
            .unwrap_err()
            .to_string();
        assert!(error.contains(absent), "{error}");
    }
}
#[test]
fn a_registry_crate_without_a_checksum_fails() {
    let error = lock_checksums(&mut fixture(), "").unwrap_err().to_string();
    assert!(error.contains("pkg:cargo/serde@1.0.1"), "{error}");
}
#[test]
fn cargo_output_is_utf8() {
    let text = r#"{"packages":[],"note":"”quoted”"}"#;
    let directory = tempfile::tempdir().unwrap();
    let raw = output(
        directory.path(),
        "git",
        &[
            "-c",
            &format!("fixture.metadata={text}"),
            "config",
            "--get",
            "fixture.metadata",
        ],
    )
    .unwrap();
    let metadata: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(metadata["note"], "”quoted”");
    assert!(parse_tree(&raw).unwrap().is_empty());
}

#[test]
fn extension_inventory_rejects_a_mismatching_server_version_or_invalid_npm_lock() {
    let server = fixture();
    assert!(vsix(&server, &json!({"packages":{}}), "0.0.8", "linux-x64").is_err());
    assert!(vsix(&server, &json!({}), "0.0.7", "linux-x64").is_err());
    for package in [
        json!({}),
        json!({"version":"1.0.0"}),
        json!({"version":"1.0.0","integrity":"sha512-%%%"}),
    ] {
        let lock = json!({"packages":{"node_modules/example":package}});
        assert!(vsix(&server, &lock, "0.0.7", "linux-x64").is_err());
    }
    let packages = json!({"packages":{
        "node_modules/a":{"dev": true},
        "node_modules/b":{"optional": true},
        "node_modules/c":{"devOptional": true}
    }});
    assert_eq!(
        names(&vsix(&server, &packages, "0.0.7", "linux-x64").unwrap()),
        ["serde", "vlie", "vlied", "vlie"]
    );
}

#[test]
fn inventory_writes_locked_target_graph_through_command_and_file_ports() {
    use super::ports::{ScriptedCommands, output};
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::ReadFileSystem;
    let mut files = MemoryFileSystem::default();
    files.put_file("repo/Cargo.lock", checksum_lock());
    files.put_directory("out");
    let (mut meta, resolve) = metadata();
    meta["resolve"] = resolve;
    let tree = "vlie v1.0.0\nvlied v1.0.0\nserde v1.0.1\n";
    let mut commands =
        ScriptedCommands::new([output(0, meta.to_string(), ""), output(0, tree, "")]);
    write_server_with(
        &mut files,
        &mut commands,
        Path::new("repo"),
        "target",
        "0.0.7",
        Path::new("out/server.json"),
    )
    .unwrap();
    let calls = commands.calls();
    assert_eq!(
        calls[0].args,
        [
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--filter-platform",
            "target"
        ]
    );
    assert_eq!(
        calls[1].args,
        [
            "tree", "--locked", "-p", "vlied", "-e", "normal", "--target", "target", "--prefix",
            "none", "--format", "{p}"
        ]
    );
    assert_eq!(calls[0].directory.as_deref(), Some(Path::new("repo")));
    let bom: Value =
        serde_json::from_str(&files.read_text(Path::new("out/server.json")).unwrap()).unwrap();
    assert_eq!(names(&bom), ["serde", "vlie", "vlied"]);
    for (steps, reason) in [
        (vec![output(1, "", "cargo failed")], "cargo failed"),
        (vec![output(0, "invalid JSON", "")], "expected"),
        (
            vec![
                output(0, meta.to_string(), ""),
                output(1, "", "tree failed"),
            ],
            "tree failed",
        ),
        (
            vec![output(0, meta.to_string(), ""), output(0, "empty", "")],
            "disagree",
        ),
    ] {
        let mut commands = ScriptedCommands::new(steps);
        assert!(
            format!(
                "{:#}",
                write_server_with(
                    &mut files,
                    &mut commands,
                    Path::new("repo"),
                    "target",
                    "0.0.7",
                    Path::new("out/invalid.json")
                )
                .unwrap_err()
            )
            .contains(reason)
        );
        assert!(files.file_len(Path::new("out/invalid.json")).is_none());
    }
}

#[test]
fn inventory_requires_distinct_workspace_roots_valid_hashes_and_consistent_components() {
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::ReadFileSystem;
    let (mut meta, resolve) = metadata();
    meta["packages"][1]["source"] = json!("registry+not-workspace");
    assert!(server(&meta, &resolve, "0.0.7", None).is_err());
    let (mut meta, resolve) = metadata();
    meta["packages"][1]["name"] = json!("vlie");
    assert!(server(&meta, &resolve, "0.0.7", None).is_err());
    assert!(
        lock_checksums(
            &mut fixture(),
            &checksum_lock().replace(&"ab".repeat(32), "bad")
        )
        .is_err()
    );
    let integrity = "sha512-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==";
    let mut files = MemoryFileSystem::default();
    files.put_file("server.json", fixture().to_string());
    files.put_file(
        "lock.json",
        json!({"packages":{"node_modules/@scope/pkg":{"version":"1.0.0","integrity":integrity}}})
            .to_string(),
    );
    write_vsix_with(
        &mut files,
        Path::new("server.json"),
        Path::new("lock.json"),
        Path::new("vsix.json"),
        "0.0.7",
        "linux-x64",
    )
    .unwrap();
    let bom: Value =
        serde_json::from_str(&files.read_text(Path::new("vsix.json")).unwrap()).unwrap();
    let package = bom["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "@scope/pkg")
        .unwrap();
    assert_eq!(package["hashes"][0]["content"], "00".repeat(64));
    for digest in ["sha512-AAAA", "sha512-%%%", "sha512-"] {
        assert!(
            vsix(
                &fixture(),
                &json!({"packages":{"node_modules/x":{"version":"1.0.0","integrity":digest}}}),
                "0.0.7",
                "linux-x64"
            )
            .is_err()
        );
    }
}

#[test]
fn shared_output_contract_preserves_utf8_and_line_endings_and_rejects_bad_commands() {
    use super::ports::{ScriptedCommands, output};
    use std::path::Path;
    use vlie_xtask_release::release::output_with;
    let mut io = ScriptedCommands::new([
        output(0, "quoted ”text”\r\n", ""),
        output(1, "", "failure"),
        output(0, [0xff], ""),
    ]);
    assert_eq!(
        output_with(&mut io, Path::new("repo"), "tool", &["arg"]).unwrap(),
        "quoted ”text”\r\n"
    );
    assert!(
        output_with(&mut io, Path::new("repo"), "tool", &["arg"])
            .unwrap_err()
            .to_string()
            .contains("failure")
    );
    assert!(output_with(&mut io, Path::new("repo"), "tool", &["arg"]).is_err());
    assert_eq!(io.calls()[0].directory.as_deref(), Some(Path::new("repo")));
}
