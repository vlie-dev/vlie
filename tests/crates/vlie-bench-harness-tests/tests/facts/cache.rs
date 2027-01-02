// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which sources the facts cache hashes, and what changes its key.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::json;
use vlie_bench_harness::facts::cache::{java_sources, key};
use vlie_sync_dispatch::ProjectConfig;

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn config(module: serde_json::Value) -> ProjectConfig {
    let mut config = json!({"version": 2});
    config["modules"] = serde_json::Value::Array(vec![module]);
    serde_json::from_value(config).unwrap()
}

fn names(root: &Path, files: BTreeSet<PathBuf>) -> Vec<String> {
    files
        .into_iter()
        .map(|f| {
            f.strip_prefix(root)
                .unwrap()
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect()
}

#[test]
fn only_java_files_of_java_roots_are_sources() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "java/b/B.java",
        "java/a/A.java",
        "java/A.kt",
        "java/notes.txt",
        "java/module-info.java",
        "kotlin/K.java",
        "plain/P.java",
    ] {
        write(dir.path(), name, "");
    }
    let config = config(json!({"id": ":a", "source_roots": [
        {"path": "java", "kind": "source", "language": "java"},
        {"path": "kotlin", "kind": "source", "language": "kotlin"},
        {"path": "plain", "kind": "source"},
        {"path": "java", "kind": "source", "language": "java"},
    ]}));
    let files = java_sources(dir.path(), &config).unwrap();
    assert_eq!(names(dir.path(), files), ["java/a/A.java", "java/b/B.java"]);
}

#[test]
fn a_root_a_compilation_names_without_describing_it_is_read() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "gen/G.java", "");
    let config = config(json!({"id": ":a", "source_roots": [],
        "compilations": [{"name": "main", "source_roots": ["gen"], "scopes": []}]}));
    let files = java_sources(dir.path(), &config).unwrap();
    assert_eq!(names(dir.path(), files), ["gen/G.java"]);
}

#[test]
fn the_key_covers_paths_and_bytes_of_sources_and_the_oracle() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "src/A.java", "class A {}");
    write(dir.path(), "src/A.kt", "class A");
    write(dir.path(), "Oracle.java", "one");
    let config = config(json!({"id": ":a", "source_roots": [
        {"path": "src", "kind": "source", "language": "java"}]}));
    let oracle = dir.path().join("Oracle.java");
    let hash = || key(dir.path(), &config, "25", &oracle).unwrap();
    let before = hash();

    write(dir.path(), "src/A.kt", "class B");
    assert_eq!(hash(), before, "a file javac doesn't compile");
    write(dir.path(), "src/B.java", "");
    let added = hash();
    assert_ne!(added, before, "an added source");
    std::fs::rename(dir.path().join("src/B.java"), dir.path().join("src/C.java")).unwrap();
    assert_ne!(hash(), added, "a renamed source");
    std::fs::remove_file(dir.path().join("src/C.java")).unwrap();
    assert_eq!(hash(), before, "the same inputs again");
    write(dir.path(), "Oracle.java", "two");
    assert_ne!(hash(), before, "another oracle");

    let error = key(dir.path(), &config, "25", &dir.path().join("Gone.java")).unwrap_err();
    assert!(error.to_string().contains("Gone.java"), "{error}");
}
