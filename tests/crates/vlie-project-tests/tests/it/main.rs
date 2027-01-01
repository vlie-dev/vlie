// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Project model, build input tracking, and Gradle, Maven, Bazel and
//! sync dispatch contract tests.
//!
//! `vlie-sync-dispatch`'s integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `confined_discovery` stays
//! its own binary, because it confines its whole process to one directory.
//!
//! The sync tests stand a shell script in for the build tool, so they run
//! where a shell does.

mod bazel_kotlin_sync;
mod bazel_sync;
#[cfg(unix)]
mod capture_mode;
#[cfg(unix)]
mod concurrency;
#[cfg(unix)]
mod freshness;
mod kotlin_sync;
#[cfg(unix)]
mod nested_builds;
mod path_map;
#[cfg(unix)]
mod private_network;
mod readers;
mod repo_group;
#[cfg(unix)]
mod run_record;
#[cfg(unix)]
mod snapshot;
#[cfg(unix)]
mod support;
#[cfg(unix)]
mod template;
#[cfg(unix)]
mod trust_gate;

use vlie_test_support as _;

use vlie_sync_dispatch::{SyncError, SyncOptions, sync};

/// REQ-8704: an Ant build is no build `vlie sync` reads, so a directory
/// with only a `build.xml` gets no model.
#[test]
fn a_directory_with_only_an_ant_build_gets_no_model() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("build.xml"),
        r#"<project><javac srcdir="src"/></project>"#,
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();

    let synced = sync(root, &SyncOptions::new(root.to_path_buf()));

    assert!(matches!(synced, Err(SyncError::NoBuild)), "{synced:?}");
    assert!(!root.join(".vlie/project.json").exists());
}
mod bazel_public;
mod gradle_public;
mod maven_public;
mod model_api;
mod sync_core_api;
mod project_config_loading_contract;
mod project_rule_schema;
mod project_model_relocation;
mod project_mapped_model;
mod project_path_mapping_grammar;
mod project_repo_filesystem_boundary;
mod project_trust_canonicalization;
mod project_trust_path_helpers;
mod project_format_cache_contract;
mod editorconfig_parser_contract;
mod sync_dispatch_contracts;
