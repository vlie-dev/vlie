// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
fn vsix_combines_server_and_production_npm_packages() {
    let lock = json!({"packages":{
        "":{"name":"vlie"},
        "node_modules/vscode-languageclient":{"version":"12.0.0","license":"MIT","integrity":"sha512-AAAA"},
        "node_modules/@types/node":{"version":"9.9.9","dev":true},
        "node_modules/vscode-languageclient/node_modules/@scope/pkg":{"version":"1.2.3","integrity":"sha512-AAAA"}
    }});
    let bom = vsix(&fixture(), &lock, "0.0.7", "linux-x64-glibc").unwrap();
    let refs: Vec<_> = array(&bom["components"])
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
