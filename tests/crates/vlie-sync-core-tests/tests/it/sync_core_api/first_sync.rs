// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_sync_core::{model_file, needs_first_sync};

/// REQ-9953: each Maven, Gradle, and Bazel descriptor marks a folder as
/// needing its first sync until a model is written.
#[test]
fn a_descriptor_without_a_model_needs_a_first_sync() {
    for descriptor in [
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "settings.gradle",
        "settings.gradle.kts",
        "MODULE.bazel",
        "WORKSPACE.bazel",
        "WORKSPACE",
    ] {
        let dir = tempfile::tempdir().unwrap();
        assert!(!needs_first_sync(dir.path()));
        std::fs::write(dir.path().join(descriptor), "").unwrap();
        assert!(needs_first_sync(dir.path()), "{descriptor}");
        std::fs::create_dir(dir.path().join(".vlie")).unwrap();
        std::fs::write(dir.path().join(model_file::PROJECT_CONFIG_PATH), "{}").unwrap();
        assert!(!needs_first_sync(dir.path()), "{descriptor}");
    }
}
