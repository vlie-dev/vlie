// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod compiler_tests;
mod contracts;
mod invocation_contract;
mod kmp_exports;
mod kotlin_model;
mod kotlin_settings;

use std::path::Path;
use vlie_sync_core::refinement::ExtractionScope;
use vlie_sync_core::{ProjectConfig, SyncError, SyncOptions};

/// Keep public sync tests isolated from the host's Gradle home, using the
/// same prepared store and per-fixture worker and JVM bounds as the unit
/// harness. The real sync consumes these through its environment port.
fn isolated_options(root: &Path, options: &SyncOptions) -> SyncOptions {
    let home = root.join(".gradle-home");
    vlie_test_support::seed_gradle_user_home(&home).expect("seed test Gradle user home from store");
    std::fs::create_dir_all(&home).unwrap();
    let properties = home.join("gradle.properties");
    let mut text = std::fs::read_to_string(&properties).unwrap_or_default();
    let bounds =
        "\norg.gradle.workers.max=1\norg.gradle.jvmargs=-Xmx512m -XX:TieredStopAtLevel=1\n";
    if !text.ends_with(bounds) {
        text.push_str(bounds);
        std::fs::write(properties, text).unwrap();
    }
    let environment = options
        .sync_environment()
        .iter()
        .filter(|(name, _)| {
            !name
                .to_string_lossy()
                .eq_ignore_ascii_case("GRADLE_USER_HOME")
                && !name
                    .to_string_lossy()
                    .eq_ignore_ascii_case("GRADLE_RO_DEP_CACHE")
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .chain([("GRADLE_USER_HOME".into(), home.into_os_string())])
        .collect();
    options.clone().with_environment(environment)
}

fn extract_gradle(
    root: &Path,
    options: &SyncOptions,
    scope: ExtractionScope,
) -> Result<vlie_sync_core::Extracted, SyncError> {
    let cleanup_options = options.cleanup_options();
    let runner = vlie_sync_core::tool::TimedProcessRunner::new(options);
    let cleanup = vlie_sync_core::tool::TimedProcessRunner::new(&cleanup_options);
    vlie_sync_gradle::extract_with_process(root, options, scope, &runner, &cleanup)
}

fn sync_gradle(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    let options = isolated_options(root, options)
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    vlie_test_mocks::sync_backend::publish_extraction(root, &options, || {
        extract_gradle(root, &options, ExtractionScope::Root)
    })
}

mod java_classpath_tests;

mod generation_integration_tests;

mod output_tests;

mod resolution_tests;

#[cfg(unix)]
mod failure_tests;

struct GradleOnlyBackend;

impl vlie_sync_core::SyncBackend for GradleOnlyBackend {
    fn extract(
        &self,
        root: &Path,
        options: &SyncOptions,
        build_system: vlie_project_model::BuildSystem,
        scope: ExtractionScope,
        _input_hashes: &std::collections::BTreeMap<String, String>,
    ) -> Result<vlie_sync_core::Extracted, SyncError> {
        match build_system {
            vlie_project_model::BuildSystem::Gradle => extract_gradle(root, options, scope),
            _ => Err(SyncError::NoBuild),
        }
    }
}

fn sync_gradle_full(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(
        root,
        &isolated_options(root, options),
        Some(vlie_project_model::BuildSystem::Gradle),
        &GradleOnlyBackend,
    )
}
