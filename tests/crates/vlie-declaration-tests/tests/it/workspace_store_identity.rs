// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_store::{Checkout, Store, Table};

use std::path::{Path, PathBuf};
use vlie_item_tree::persist::directory_for_model;

fn directory(root: &Path, cache: &Path, jdk: Option<&Path>, stdlib: Option<&Path>) -> PathBuf {
    directory_for_model(
        root,
        cache,
        vlie_project_model::load_workspace_model_fingerprint(root),
        jdk,
        stdlib,
    )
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
    let lease = Store::open_worktree(&previous, &Checkout::new(root)).unwrap();
    lease
        .store()
        .write(|writer| writer.put(Table::ItemTree, b"key", &42u32))
        .unwrap();
    assert_eq!(
        Store::open_worktree(&newer_jdk, &Checkout::new(root))
            .unwrap()
            .store()
            .get::<u32>(Table::ItemTree, b"key"),
        None
    );
    let reopened = directory(&root.join("."), cache.path(), Some(&jdk17), Some(&kotlin21));
    assert_eq!(previous, reopened);
    assert_eq!(
        Store::open_worktree(&reopened, &Checkout::new(root))
            .unwrap()
            .store()
            .get::<u32>(Table::ItemTree, b"key"),
        Some(42)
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
