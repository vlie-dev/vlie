// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod kmp_exports;
mod kotlin_model;
mod kotlin_settings;

use std::path::Path;
use vlie_sync_core::{ProjectConfig, SyncError, SyncOptions};
use vlie_sync_core::refinement::ExtractionScope;

fn sync_gradle(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    let options = options
        .clone()
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    vlie_sync_core::sync_alone(root, &options, || {
        vlie_sync_gradle::extract(root, &options, ExtractionScope::Root)
    })
}

mod java_classpath_tests;

mod generation_integration_tests;

mod output_tests;

mod resolution_tests;

#[cfg(unix)]
mod failure_tests;

#[cfg(unix)]
struct GradleOnlyBackend;

#[cfg(unix)]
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
            vlie_project_model::BuildSystem::Gradle => vlie_sync_gradle::extract(root, options, scope),
            _ => Err(SyncError::NoBuild),
        }
    }
}

#[cfg(unix)]
fn sync_gradle_full(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(
        root,
        options,
        Some(vlie_project_model::BuildSystem::Gradle),
        &GradleOnlyBackend,
    )
}
