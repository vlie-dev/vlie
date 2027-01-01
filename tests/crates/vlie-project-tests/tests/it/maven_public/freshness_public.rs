// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven freshness through the real sync's reported model and phases.

use std::path::Path;

use super::fixture::{COMPILE_RECORDS, calls, effective_pom, fake_project, generated_sources};
use super::sync_maven;
use vlie_sync_core::{ProjectConfig, SyncOptions};

/// A built reactor of two aggregators, the root and `g`, and two modules:
/// `a`, with tests, and `b`, which `g` lists, with none, so only its main
/// compile record exists. With `sibling`, `b` depends on `a`. No model has
/// been synced yet.
fn fake_reactor(sibling: bool) -> tempfile::TempDir {
    let dir = fake_project(false);
    let root = dir.path().canonicalize().unwrap();
    std::fs::remove_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><packaging>pom</packaging>\
         <modules><module>a</module><module>g</module></modules></project>",
    )
    .unwrap();
    std::fs::create_dir(root.join("g")).unwrap();
    std::fs::write(
        root.join("g/pom.xml"),
        "<project><packaging>pom</packaging>\
         <modules><module>../b</module></modules></project>",
    )
    .unwrap();
    for source in [
        "a/src/main/java/A.java",
        "a/src/test/java/ATest.java",
        "b/src/main/java/B.java",
    ] {
        let source = root.join(source);
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(source, "").unwrap();
    }
    for module in ["a", "b"] {
        std::fs::write(root.join(module).join("pom.xml"), "<project/>").unwrap();
    }
    std::fs::write(
        root.join("effective-pom.fixture"),
        effective_pom(&[root.clone(), root.join("a"), root.join("b"), root.join("g")]),
    )
    .unwrap();
    let entry = if sibling {
        format!(
            "   x:a:jar:1:compile:{}\\n",
            root.join("a/target/classes").display()
        )
    } else {
        "   none\\n".to_string()
    };
    vlie_test_support::write_executable(
        root.join("mvnw"),
        format!(
            "#!/bin/sh\necho \"$@\" >> calls.log\n\
             case \"$*\" in *help:effective-pom*) mkdir -p .vlie a/.vlie b/.vlie g/.vlie\n\
             cp effective-pom.fixture .vlie/effective-pom.xml\n\
             echo none > .vlie/dependencies.txt\n\
             echo none > a/.vlie/dependencies.txt\n\
             echo none > g/.vlie/dependencies.txt\n\
             printf '\\nThe following files have been resolved:\\n{entry}' \
             > b/.vlie/dependencies.txt;; esac\nexit 0\n"
        ),
    )
    .unwrap();
    age(&root);
    for (module, records) in [("a", &COMPILE_RECORDS[..]), ("b", &COMPILE_RECORDS[..1])] {
        for record in records {
            let path = root.join(module).join("target").join(record);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "A.java\n").unwrap();
        }
    }
    dir
}

/// Sets every file and directory at and under `path` a minute back.
fn age(path: &Path) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).unwrap() {
            age(&entry.unwrap().path());
        }
    }
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    std::fs::File::open(path)
        .unwrap()
        .set_modified(old)
        .unwrap();
}

/// Writes `text` to `path` as a change made after the last build.
fn change(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60))
        .unwrap();
}

/// Syncs, forgets the Maven runs that took, and returns the model.
fn first_sync(dir: &tempfile::TempDir) -> ProjectConfig {
    let options = SyncOptions::new(dir.path().to_path_buf());
    let model = sync_maven(dir.path(), &options).unwrap();
    std::fs::remove_file(dir.path().join("calls.log")).unwrap();
    model
}

/// REQ-9523: an unchanged reactor whose modules don't depend on each other
/// starts no phase, whatever its aggregator and test-less modules lack.
#[test]
fn an_unchanged_reactor_runs_no_phase() {
    let dir = fake_reactor(false);
    let options = SyncOptions::new(dir.path().to_path_buf());
    sync_maven(dir.path(), &options).unwrap();
    assert!(generated_sources(&dir), "no model yet: {}", calls(&dir));
    std::fs::remove_file(dir.path().join("calls.log")).unwrap();
    sync_maven(dir.path(), &options).unwrap();
    let log = calls(&dir);
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(!log.contains("process-test-sources"), "{log}");
    assert!(!log.contains("compile -D"), "{log}");
}

/// REQ-9523: a module that depends on a sibling needs `compile` to have run
/// for Maven to resolve it, and nothing later.
#[test]
fn an_unchanged_reactor_with_a_sibling_dependency_stops_at_compile() {
    let dir = fake_reactor(true);
    let model = first_sync(&dir);
    let b = model.modules.iter().find(|m| m.id == ":b").unwrap();
    assert!(b.module_deps.iter().any(|d| d.id == ":a"), "{b:?}");
    let options = SyncOptions::new(dir.path().to_path_buf());
    sync_maven(dir.path(), &options).unwrap();
    let log = calls(&dir);
    assert!(log.contains(" compile -Dmaven.main.skip=true "), "{log}");
    assert!(!log.contains("process-test-sources"), "{log}");
}

/// REQ-9511, REQ-9523: a reactor changed since it was built, or whose module
/// set the previous model doesn't list, generates.
#[test]
fn a_changed_reactor_generates() {
    type Change = fn(&Path);
    let changes: [(&str, Change); 8] = [
        ("source", |root| {
            change(&root.join("b/src/main/java/B.java"), "");
        }),
        ("generator input", |root| {
            change(&root.join("b/src/main/proto/b.proto"), "");
        }),
        ("first test", |root| {
            change(&root.join("b/src/test/java/BTest.java"), "");
        }),
        ("root POM", |root| {
            let pom = std::fs::read_to_string(root.join("pom.xml")).unwrap();
            change(&root.join("pom.xml"), &pom);
        }),
        ("nested aggregator POM", |root| {
            let pom = std::fs::read_to_string(root.join("g/pom.xml")).unwrap();
            change(&root.join("g/pom.xml"), &pom);
        }),
        ("module set", |root| {
            std::fs::write(
                root.join("pom.xml"),
                "<project><packaging>pom</packaging>\
                 <modules><module>a</module></modules></project>",
            )
            .unwrap();
            age(&root.join("pom.xml"));
        }),
        ("compile record", |root| {
            std::fs::remove_file(root.join("a/target").join(COMPILE_RECORDS[1])).unwrap();
        }),
        ("previous model", |root| {
            std::fs::remove_file(root.join(".vlie/project.json")).unwrap();
        }),
    ];
    for (name, apply) in changes {
        let dir = fake_reactor(false);
        first_sync(&dir);
        apply(dir.path());
        let options = SyncOptions::new(dir.path().to_path_buf());
        sync_maven(dir.path(), &options).unwrap();
        assert!(generated_sources(&dir), "{name}: {}", calls(&dir));
    }
}

/// REQ-9506: `--resync` and `--build` generate on an unchanged reactor.
#[test]
fn resync_and_build_generate_on_an_unchanged_reactor() {
    type Flag = fn(SyncOptions) -> SyncOptions;
    let flags: [(&str, Flag); 2] = [
        ("--resync", SyncOptions::resync),
        ("--build", SyncOptions::build),
    ];
    for (name, flag) in flags {
        let dir = fake_reactor(false);
        first_sync(&dir);
        sync_maven(
            dir.path(),
            &flag(SyncOptions::new(dir.path().to_path_buf())),
        )
        .unwrap();
        assert!(generated_sources(&dir), "{name}: {}", calls(&dir));
    }
}

/// REQ-9504: once a model shows a module has no tests, the main compile
/// record alone says it was built.
#[test]
fn a_built_module_without_tests_runs_no_phase_after_its_first_sync() {
    let dir = fake_project(true);
    std::fs::remove_file(dir.path().join("target").join(COMPILE_RECORDS[1])).unwrap();
    first_sync(&dir);
    let options = SyncOptions::new(dir.path().to_path_buf());
    sync_maven(dir.path(), &options).unwrap();
    assert!(!generated_sources(&dir), "{}", calls(&dir));
}
