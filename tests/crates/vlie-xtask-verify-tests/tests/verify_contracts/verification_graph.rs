// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use vlie_test_mocks::xtask_files::MemoryFiles;
use vlie_xtask_core::filesystem::ReadFileSystem;
use vlie_xtask_verify::verify::{graph::WorkspaceGraph, jobs::TestTool};

fn write(fs: &mut MemoryFiles, root: &Path, path: &str, text: &str) {
    fs.insert(root.join(path), text.as_bytes().to_vec());
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn reads_every_kind_of_dependency_of_a_manifest() {
    let mut fs = MemoryFiles::default();
    let root = Path::new("workspace");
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
        &mut fs,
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
    write(&mut fs, root, "a/Cargo.toml", manifest);
    for name in [
        "normal", "renamed", "dev", "build", "unix", "windows", "vlie",
    ] {
        write(
            &mut fs,
            root,
            &format!("{name}/Cargo.toml"),
            &format!("[package]\nname = {name:?}\n"),
        );
    }
    write(&mut fs, root, "vlie/src/main.rs", "");
    let graph = WorkspaceGraph::load_with(root, &fs).unwrap();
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
        &mut fs,
        root,
        "a/Cargo.toml",
        "[package]\nname = \"a\"\n[package.metadata.vlie]\ntools = []\n",
    );
    assert!(WorkspaceGraph::load_with(root, &fs).is_err());
}

#[test]
fn the_tests_of_a_package_are_named_or_found() {
    let mut fs = MemoryFiles::default();
    let root = Path::new("workspace");
    for file in [
        "counts.rs",
        "layers.rs",
        "it/main.rs",
        "nested/main.rs",
        "notes.txt",
    ] {
        write(&mut fs, root, &format!("tests/{file}"), "");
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
    write(&mut fs, root, "Cargo.toml", manifest);
    write(
        &mut fs,
        root,
        "consumer/Cargo.toml",
        "[package]\nname = \"consumer\"\n",
    );
    let graph = WorkspaceGraph::load_with(root, &fs).unwrap();
    assert_eq!(
        graph.integration_targets["a"],
        ["counts", "layers", "meta", "nested"]
    );
    for file in ["src/main.rs", "src/bin/auto.rs", "src/bin/custom.rs"] {
        write(&mut fs, root, file, "");
    }
    write(
        &mut fs,
        root,
        "Cargo.toml",
        &format!("{manifest}\n[[bin]]\nname = \"named\"\npath = \"src/bin/custom.rs\"\n"),
    );
    write(
        &mut fs,
        root,
        "consumer/Cargo.toml",
        r#"
[package]
name = "consumer"
[package.metadata.vlie]
test-binaries = ["a", "auto", "named"]
"#,
    );
    let graph = WorkspaceGraph::load_with(root, &fs).unwrap();
    assert_eq!(
        graph.test_programs("consumer").unwrap(),
        BTreeMap::from([("a", "a"), ("auto", "a"), ("named", "a")])
    );
    let manifest_with_custom = fs
        .read_text(&root.join("consumer/Cargo.toml"))
        .unwrap()
        .replace("named", "custom");
    write(&mut fs, root, "consumer/Cargo.toml", &manifest_with_custom);
    assert!(WorkspaceGraph::load_with(root, &fs).is_err());
}

#[test]
fn the_test_stub_is_built_by_the_test_package_that_owns_it() {
    let root = vlie_xtask_core::workspace::workspace_root().unwrap();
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
        BTreeMap::new()
    );
}

#[test]
fn automatic_test_discovery_respects_manifest_opt_out_and_regular_files() {
    let mut fs = MemoryFiles::default();
    let root = Path::new("workspace");
    write(
        &mut fs,
        root,
        "Cargo.toml",
        "[package]\nname='owner'\n[workspace]\nmembers=[]\n",
    );
    fs.directory(&root.join("tests/directory.rs"));
    write(&mut fs, root, "tests/real.rs", "");
    write(&mut fs, root, "tests/nested/main.rs", "");
    let graph = WorkspaceGraph::load_with(root, &fs).unwrap();
    assert_eq!(graph.integration_targets["owner"], ["nested", "real"]);
    write(
        &mut fs,
        root,
        "Cargo.toml",
        "[package]\nname='owner'\nautotests=false\n[workspace]\nmembers=[]\n[[test]]\nname='declared'\npath='tests/real.rs'\n",
    );
    let graph = WorkspaceGraph::load_with(root, &fs).unwrap();
    assert_eq!(graph.integration_targets["owner"], ["declared"]);
}
