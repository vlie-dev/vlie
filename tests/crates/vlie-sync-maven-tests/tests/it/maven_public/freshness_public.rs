// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven freshness through the reported model and deterministic phase requests.

use std::path::Path;

use super::fixture::{
    COMPILE_RECORDS, age, change, fake_project, fake_reactor, first_sync, generated_for_requests,
    sync_mock_model,
};
use vlie_sync_core::SyncOptions;

/// REQ-9523: an unchanged reactor whose modules don't depend on each other
/// starts no phase, whatever its aggregator and test-less modules lack.
#[test]
fn an_unchanged_reactor_runs_no_phase() {
    let dir = fake_reactor(false);
    let options = SyncOptions::new(dir.path().to_path_buf());
    let (_, requests) = sync_mock_model(&dir, &options);
    assert!(
        generated_for_requests(&requests),
        "no model yet: {requests:?}"
    );
    let (_, requests) = sync_mock_model(&dir, &options);
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(
        !requests[0]
            .args
            .iter()
            .any(|arg| arg == "process-test-sources" || arg == "compile"),
        "{requests:?}"
    );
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
    let (_, requests) = sync_mock_model(&dir, &options);
    assert!(
        requests.iter().any(|request| request
            .args
            .windows(2)
            .any(|pair| pair[0] == "compile" && pair[1] == "-Dmaven.main.skip=true")),
        "{requests:?}"
    );
    assert!(!generated_for_requests(&requests), "{requests:?}");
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
        let (_, requests) = sync_mock_model(&dir, &options);
        assert!(generated_for_requests(&requests), "{name}: {requests:?}");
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
        let (_, requests) =
            sync_mock_model(&dir, &flag(SyncOptions::new(dir.path().to_path_buf())));
        assert!(generated_for_requests(&requests), "{name}: {requests:?}");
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
    let (_, requests) = sync_mock_model(&dir, &options);
    assert!(!generated_for_requests(&requests), "{requests:?}");
}
