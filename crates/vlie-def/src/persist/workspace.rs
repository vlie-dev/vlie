// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace store identity from the project model and analysis toolchain.

use std::path::{Path, PathBuf};

/// The directory of a workspace's store, scoped to its repository group,
/// model and toolchain.
pub fn workspace_store_dir(project_root: &Path) -> PathBuf {
    workspace_store_dir_in(project_root, &vlie_common::user_cache_dir())
}

/// Resolve the workspace store under an explicit Vlie cache base.
pub fn workspace_store_dir_in(project_root: &Path, cache: &Path) -> PathBuf {
    let model = vlie_project::load_workspace_model_fingerprint(project_root);
    let jdk = vlie_stubs::detect_jdk();
    let stdlib = vlie_stubs::detect_kotlin_stdlib();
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
        &vlie_common::user_cache_dir(),
        model,
        jdk,
        stdlib,
    )
}

/// Derive the salted directory of the project's repository group in the
/// selected cache base from captured inputs, so worktrees of one repository
/// with one model and toolchain share it.
pub(super) fn directory_for_model(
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
    let release = home.map(vlie_project::jdk_identity);
    let kotlin = stdlib.and_then(|path| vlie_project::compute_jar_hash(path).ok());
    let salt = format!("{model:016x}:{release:?}:{kotlin:?}");
    let salt = xxhash_rust::xxh3::xxh3_64(salt.as_bytes());
    vlie_project::repo_group_id(project_root)
        .cache_dir(cache)
        .join(format!("{salt:016x}"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vlie_store::{Checkout, Store, Table};

    use crate::persist::{ItemTreeIndex, erased, open_workspace_store, open_workspace_store_in};

    use super::*;

    fn directory(root: &Path, cache: &Path, jdk: Option<&Path>, stdlib: Option<&Path>) -> PathBuf {
        directory_for_model(
            root,
            cache,
            vlie_project::load_workspace_model_fingerprint(root),
            jdk,
            stdlib,
        )
    }

    #[test]
    fn workspace_cache_maintenance_leaves_missing_store_absent() {
        let root = tempfile::tempdir().unwrap();
        let dir = workspace_store_dir(root.path());
        assert!(
            crate::persist::workspace_cache_status(root.path())
                .unwrap()
                .missing
        );
        assert!(
            crate::persist::compact_workspace_cache(root.path())
                .unwrap()
                .missing
        );
        crate::persist::clear_workspace_cache(root.path()).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn workspace_cache_maintenance_compacts_and_clears_populated_store() {
        let root = tempfile::tempdir().unwrap();
        let dir = workspace_store_dir(root.path());
        let store = Store::shared(&dir).unwrap();
        store
            .write(|w| w.put(Table::ItemTree, b"key", &42u32))
            .unwrap();
        assert_eq!(
            crate::persist::workspace_cache_status(root.path())
                .unwrap()
                .tables["item_tree"]
                .entries,
            1
        );
        drop(store);
        assert!(
            !crate::persist::compact_workspace_cache(root.path())
                .unwrap()
                .missing
        );
        let status = crate::persist::workspace_cache_status(root.path()).unwrap();
        assert!(status.last_compaction.is_some());
        assert_eq!(status.tables["item_tree"].entries, 1);
        crate::persist::clear_workspace_cache(root.path()).unwrap();
        assert!(
            crate::persist::workspace_cache_status(root.path())
                .unwrap()
                .missing
        );
    }

    #[test]
    fn workspace_store_identity_separates_toolchains_and_recovers_warm_store() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let root = root.path();
        let toolchains = tempfile::tempdir().unwrap();
        let jdk = |feature| {
            let home = toolchains.path().join(format!("jdk-{feature}"));
            std::fs::create_dir_all(home.join("lib")).unwrap();
            std::fs::write(
                home.join("release"),
                format!("JAVA_VERSION=\"{feature}.0.1\"\n"),
            )
            .unwrap();
            home.join("lib/modules")
        };
        let jdk17 = jdk(17);
        let jdk25 = jdk(25);
        let kotlin21 = toolchains.path().join("kotlin-2.1.jar");
        let kotlin24 = toolchains.path().join("kotlin-2.4.jar");
        std::fs::write(&kotlin21, b"2.1").unwrap();
        std::fs::write(&kotlin24, b"2.4").unwrap();
        let previous = directory(root, cache.path(), Some(&jdk17), Some(&kotlin21));
        let newer_jdk = directory(root, cache.path(), Some(&jdk25), Some(&kotlin21));
        let newer_kotlin = directory(root, cache.path(), Some(&jdk17), Some(&kotlin24));
        assert_ne!(previous, newer_jdk);
        assert_ne!(previous, newer_kotlin);
        let store = Store::shared_retained(&previous, &Checkout::new(root)).unwrap();
        store
            .write(|writer| writer.put(Table::ItemTree, b"key", &42u32))
            .unwrap();
        assert_eq!(
            Store::shared_retained(&newer_jdk, &Checkout::new(root))
                .unwrap()
                .get::<u32>(Table::ItemTree, b"key"),
            None
        );
        let reopened = directory(&root.join("."), cache.path(), Some(&jdk17), Some(&kotlin21));
        assert_eq!(previous, reopened);
        assert_eq!(
            Store::shared_retained(&reopened, &Checkout::new(root))
                .unwrap()
                .get::<u32>(Table::ItemTree, b"key"),
            Some(42)
        );
    }

    #[test]
    fn default_workspace_store_opens_the_same_salted_store_as_explicit_cache() {
        let root = tempfile::tempdir().unwrap();
        let indexes = [erased::<ItemTreeIndex>()];
        let default = open_workspace_store(root.path(), &indexes).unwrap();
        let explicit =
            open_workspace_store_in(root.path(), &vlie_common::user_cache_dir(), &indexes).unwrap();
        assert!(Arc::ptr_eq(default.shared(), explicit.shared()));
        assert_eq!(
            default.path().parent(),
            Some(
                workspace_store_dir(root.path())
                    .canonicalize()
                    .unwrap()
                    .as_path()
            )
        );
    }

    #[test]
    fn workspace_store_identity_tracks_project_versions() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let config = root.path().join(".vlie.toml");
        std::fs::write(
            &config,
            "[project]\njava_version = 17\nkotlin_version = \"2.1\"\n",
        )
        .unwrap();
        let first = directory(root.path(), cache.path(), None, None);
        std::fs::write(
            &config,
            "[project]\njava_version = 25\nkotlin_version = \"2.1\"\n",
        )
        .unwrap();
        assert_ne!(first, directory(root.path(), cache.path(), None, None));
        std::fs::write(
            &config,
            "[project]\njava_version = 17\nkotlin_version = \"2.0\"\n",
        )
        .unwrap();
        assert_ne!(first, directory(root.path(), cache.path(), None, None));
        std::fs::write(
            &config,
            "[project]\njava_version = 17\nkotlin_version = \"2.1\"\n",
        )
        .unwrap();
        assert_eq!(first, directory(root.path(), cache.path(), None, None));
    }

    #[test]
    fn workspace_store_identity_ignores_sync_freshness_and_report_metadata() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join(".vlie")).unwrap();
        let model = root.path().join(".vlie/project.json");
        let write_model = |timestamp: &str, build: &str, digest: &str, error: &str| {
            std::fs::write(
                &model,
                serde_json::json!({
                    "version": 3,
                    "synced_at": timestamp,
                    "modules": [],
                    "build_system": build,
                    "build_files": {"pom.xml": digest},
                    "failed_builds": [{"path": "nested", "error": error}],
                })
                .to_string(),
            )
            .unwrap();
        };
        write_model(
            "2026-01-01T00:00:00Z",
            "maven",
            "0123456789abcdef",
            "first failure",
        );
        let first = directory(root.path(), cache.path(), None, None);
        write_model(
            "2026-01-02T00:00:00Z",
            "maven",
            "fedcba9876543210",
            "second failure",
        );
        assert_eq!(first, directory(root.path(), cache.path(), None, None));
        write_model(
            "2026-01-02T00:00:00Z",
            "gradle",
            "fedcba9876543210",
            "second failure",
        );
        assert_ne!(first, directory(root.path(), cache.path(), None, None));
        let other = tempfile::tempdir().unwrap();
        assert_ne!(
            first.parent(),
            directory(other.path(), cache.path(), None, None).parent()
        );
    }
}
