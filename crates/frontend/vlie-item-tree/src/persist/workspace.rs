// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace store identity from the project model and analysis toolchain.

use std::path::{Path, PathBuf};

/// The directory of a workspace's store, scoped to its repository group,
/// model and toolchain.
pub fn workspace_store_dir(project_root: &Path) -> PathBuf {
    workspace_store_dir_in(project_root, &vlie_core::user_cache_dir())
}

/// Resolve the workspace store under an explicit Vlie cache base.
pub fn workspace_store_dir_in(project_root: &Path, cache: &Path) -> PathBuf {
    let model = vlie_project_model::load_workspace_model_fingerprint(project_root);
    let jdk = vlie_binary_archives::detect_jdk();
    let stdlib = vlie_binary_archives::detect_kotlin_stdlib();
    directory_for_model(project_root, cache, model, jdk.path(), stdlib.as_deref())
}

/// Resolve the store from a captured project model and discovered toolchain.
pub fn workspace_store_dir_for_toolchain(
    project_root: &Path,
    model: u64,
    jdk: Option<&Path>,
    stdlib: Option<&Path>,
) -> PathBuf {
    directory_for_model(
        project_root,
        &vlie_core::user_cache_dir(),
        model,
        jdk,
        stdlib,
    )
}

/// Derive the salted directory of the project's repository group in the
/// selected cache base from captured inputs, so worktrees of one repository
/// with one model and toolchain share it.
pub fn directory_for_model(
    project_root: &Path,
    cache: &Path,
    model: u64,
    jdk: Option<&Path>,
    stdlib: Option<&Path>,
) -> PathBuf {
    let home = jdk.and_then(|path| {
        path.ancestors()
            .find(|parent| parent.join("release").is_file())
    });
    let release = home.map(vlie_project_model::jdk_identity);
    let kotlin = stdlib.and_then(|path| {
        vlie_runtime::hash_classpath_entry_cached(path)
            .ok()
            .map(|h| *h.as_bytes())
    });
    let salt = format!("{model:016x}:{release:?}:{kotlin:?}");
    let salt = xxhash_rust::xxh3::xxh3_64(salt.as_bytes());
    vlie_project_model::repo_group_id(project_root)
        .cache_dir(cache)
        .join(format!("{salt:016x}"))
}
