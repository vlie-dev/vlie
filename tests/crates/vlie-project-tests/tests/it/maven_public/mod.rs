// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
mod effective_tests;

#[cfg(unix)]
mod failure;

#[cfg(unix)]
mod fixture;

use std::path::Path;
use vlie_sync_core::{ProjectConfig, SyncError, SyncOptions};

fn sync_maven(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    let options = options
        .clone()
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    vlie_sync_core::sync_alone(root, &options, || vlie_sync_maven::extract(root, &options))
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
            vlie_project_model::BuildSystem::Maven => vlie_sync_maven::extract(root, options),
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
        vlie_sync_maven::package_modules(root, modules, nested_rel, options)
    }
}

fn sync_maven_full(
    root: &Path,
    options: &SyncOptions,
) -> Result<ProjectConfig, SyncError> {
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
