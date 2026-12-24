// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The language server's integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

mod conformance;
mod delivery;
mod invalidation;
mod lifecycle;
mod search;
mod session;
mod window;

thread_local! {
    static WORKSPACE_CACHE: tempfile::TempDir = tempfile::tempdir().expect("workspace test cache");
}

/// Each test's workspace stores remain in its temporary cache, including
/// stores shared by multiple sessions in a restart test.
fn workspace_cache_dir() -> std::path::PathBuf {
    WORKSPACE_CACHE.with(|cache| cache.path().to_path_buf())
}
