// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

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
