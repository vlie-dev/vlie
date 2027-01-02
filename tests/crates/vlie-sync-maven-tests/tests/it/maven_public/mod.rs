// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
mod effective_tests;

#[cfg(unix)]
mod failure;

mod fixture;

use std::path::Path;
use vlie_sync_core::{ProjectConfig, SyncError, SyncOptions};

fn extract_maven(
    root: &Path,
    options: &SyncOptions,
) -> Result<vlie_sync_core::Extracted, SyncError> {
    let process = vlie_sync_core::tool::TimedProcessRunner::new(options);
    vlie_sync_maven::extract_with_process(root, options, &process)
}

fn sync_maven(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    let options = options
        .clone()
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    vlie_test_mocks::sync_backend::publish_extraction(root, &options, || {
        extract_maven(root, &options)
    })
}

mod lifecycle_tests;

#[cfg(unix)]
mod failure_more;

mod compilation_tests;

struct MavenOnlyBackend;

impl vlie_sync_core::SyncBackend for MavenOnlyBackend {
    fn extract(
        &self,
        root: &Path,
        options: &SyncOptions,
        build_system: vlie_project_model::BuildSystem,
        _scope: vlie_project_model::ExtractionScope,
        _input_hashes: &std::collections::BTreeMap<String, String>,
    ) -> Result<vlie_sync_core::Extracted, SyncError> {
        match build_system {
            vlie_project_model::BuildSystem::Maven => extract_maven(root, options),
            _ => Err(SyncError::NoBuild),
        }
    }

    fn package_maven_modules(
        &self,
        root: &Path,
        modules: &[String],
        nested_rel: &str,
        options: &SyncOptions,
    ) -> Result<(), SyncError> {
        let process = vlie_sync_core::tool::TimedProcessRunner::new(options);
        vlie_sync_maven::package_modules_with_process(root, modules, nested_rel, options, &process)
    }
}

fn sync_maven_full(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(
        root,
        options,
        Some(vlie_project_model::BuildSystem::Maven),
        &MavenOnlyBackend,
    )
}

#[cfg(unix)]
mod recovery_public;

#[cfg(unix)]
mod freshness_public;

mod contracts;
