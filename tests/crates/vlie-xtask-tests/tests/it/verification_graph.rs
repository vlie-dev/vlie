// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use vlie_xtask_verify::verify::{graph::WorkspaceGraph, jobs::TestTool};

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn reads_every_kind_of_dependency_of_a_manifest() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let manifest = r#"
[package]
name = "a"
[package.metadata.vlie]
test-tools = ["gradle", "jdk-11"]
test-binaries = ["vlie"]
[dependencies]
normal = { workspace = true }
alias = { package = "renamed", path = "../renamed" }
[dev-dependencies]
dev = "1"
[build-dependencies]
build = "1"
[target.'cfg(unix)'.dependencies]
unix = "1"
[target.'cfg(windows)'.dev-dependencies]
windows = "1"
"#;
    write(
        root,
        "Cargo.toml",
        r#"
[package]
name = "outer"
[workspace]
members = ["a", "normal", "renamed", "dev", "build", "unix", "windows", "vlie"]
[dependencies]
a = { path = "a" }
"#,
    );
    write(root, "a/Cargo.toml", manifest);
    for name in [
        "normal", "renamed", "dev", "build", "unix", "windows", "vlie",
    ] {
        write(
            root,
            &format!("{name}/Cargo.toml"),
            &format!("[package]\nname = {name:?}\n"),
        );
    }
    write(root, "vlie/src/main.rs", "");
    let graph = WorkspaceGraph::load(root).unwrap();
    // Testing a directly needs every dependency; using its library through
    // another package needs the production dependencies only.
    let direct = graph.tested_dependency_closure(&names(&["a"])).unwrap();
    assert_eq!(
        direct,
        names(&[
            "a", "build", "dev", "normal", "renamed", "unix", "windows", "vlie"
        ])
    );
    let library = graph.tested_dependency_closure(&names(&["outer"])).unwrap();
    assert_eq!(
        library,
        names(&["outer", "a", "build", "normal", "renamed", "unix"])
    );
    assert_eq!(graph.test_tools["a"], [TestTool::Gradle, TestTool::Jdk11]);
    assert_eq!(
        graph.test_programs("a").unwrap(),
        BTreeMap::from([("vlie", "vlie")])
    );
    write(
        root,
        "a/Cargo.toml",
        "[package]\nname = \"a\"\n[package.metadata.vlie]\ntools = []\n",
    );
    assert!(WorkspaceGraph::load(root).is_err());
}

#[test]
fn the_tests_of_a_package_are_named_or_found() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    for file in [
        "counts.rs",
        "layers.rs",
        "it/main.rs",
        "nested/main.rs",
        "notes.txt",
    ] {
        write(root, &format!("tests/{file}"), "");
    }
    let manifest = r#"
[package]
name = "a"
[workspace]
members = ["consumer"]
[[test]]
name = "layers"
harness = false
[[test]]
name = "meta"
path = "tests/it/main.rs"
"#;
    write(root, "Cargo.toml", manifest);
    write(
        root,
        "consumer/Cargo.toml",
        "[package]\nname = \"consumer\"\n",
    );
    let graph = WorkspaceGraph::load(root).unwrap();
    assert_eq!(
        graph.integration_targets["a"],
        ["counts", "layers", "meta", "nested"]
    );
    for file in ["src/main.rs", "src/bin/auto.rs", "src/bin/custom.rs"] {
        write(root, file, "");
    }
    write(
        root,
        "Cargo.toml",
        &format!("{manifest}\n[[bin]]\nname = \"named\"\npath = \"src/bin/custom.rs\"\n"),
    );
    write(
        root,
        "consumer/Cargo.toml",
        r#"
[package]
name = "consumer"
[package.metadata.vlie]
test-binaries = ["a", "auto", "named"]
"#,
    );
    let graph = WorkspaceGraph::load(root).unwrap();
    assert_eq!(
        graph.test_programs("consumer").unwrap(),
        BTreeMap::from([("a", "a"), ("auto", "a"), ("named", "a")])
    );
    write(
        root,
        "consumer/Cargo.toml",
        &fs::read_to_string(root.join("consumer/Cargo.toml"))
            .unwrap()
            .replace("named", "custom"),
    );
    assert!(WorkspaceGraph::load(root).is_err());
}

#[test]
fn the_test_stub_is_built_by_the_test_package_that_owns_it() {
    let root = crate::support::repo_root().unwrap();
    let graph = WorkspaceGraph::load(&root).unwrap();
    assert_eq!(
        graph.test_programs("vlie-xtask-tests").unwrap(),
        BTreeMap::from([
            ("xtask", "vlie-xtask"),
            ("xtask-test-stub", "vlie-xtask-tests"),
        ])
    );
    assert_eq!(
        graph.test_programs("vlie-xtask-release").unwrap(),
        BTreeMap::from([("xtask-test-stub", "vlie-xtask-tests")])
    );
}
